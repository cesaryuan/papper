-- Shared metadata variable resolver for []{t="meta" key="..." default="..." sep="..."}.
--
-- Used by both the early shared/meta_variables.lua filter (body and metadata
-- fields across DOCX, HTML, and LaTeX) and DOCX page-story filters
-- (docx_footer.lua and docx_fields.lua / docx_directives.lua) so headers,
-- footers, and section stories can reference the same manuscript metadata.
--
-- Examples:
--   []{t="meta" key="title"}                       -> manuscript title inlines
--   []{t="meta" key="project.code"}                -> nested YAML mapping value
--   []{t="meta" key="authors.0.name"}              -> 0-based list item field
--   []{t="meta" key="keywords" sep="、"}            -> joined MetaList items
--   []{t="meta" key="subtitle" default="Draft"}    -> fallback when missing
--   []{t="meta" key="abstract"} (own paragraph)    -> multi-paragraph MetaBlocks

local resolver = {}

local source = debug.getinfo(1, 'S').source
local script_path = source:sub(1, 1) == '@' and source:sub(2) or PANDOC_SCRIPT_FILE
local directory = pandoc.path.directory(script_path)
local attributes = dofile(pandoc.path.join {directory, 'element_attributes.lua'})
local catalog = attributes.load(pandoc.path.join {directory, 'element-attributes.json'})
local meta_variant = assert(
  attributes.variant(catalog.emptySpan, 'meta'),
  'Missing emptySpan.variants.meta definition in element-attributes.json'
)
local MAX_DEPTH = 16

--- Convert plain text (default fallback or list separator) into Pandoc Inlines
--- with proper Space tokens so all writers break and preserve spaces cleanly.
local function plain_inlines(text)
  local inlines = pandoc.Inlines {}
  if not text or text == '' then return inlines end
  local index = 1
  local length = #text
  while index <= length do
    local ch = text:sub(index, index)
    if ch == ' ' then
      inlines:insert(pandoc.Space())
      index = index + 1
    elseif ch == '\n' then
      inlines:insert(pandoc.SoftBreak())
      index = index + 1
    else
      local next_break = text:find('[ \n]', index)
      local stop = next_break and (next_break - 1) or length
      inlines:insert(pandoc.Str(text:sub(index, stop)))
      index = stop + 1
    end
  end
  return inlines
end

--- Validate a t="meta" span against the shared element-attributes catalog.
local function validate_span(span)
  if #span.content ~= 0 then
    error('Metadata directive spans must be empty: use []{t="meta" key="..."}')
  end
  for attr_key, _ in pairs(span.attributes) do
    if attr_key ~= catalog.emptySpan.discriminator and not meta_variant.properties[attr_key] then
      error('Unknown meta directive attribute: ' .. attr_key)
    end
  end
  local key = span.attributes.key
  if not key or not key:match('%S') then
    error('Metadata directive t="meta" requires a non-empty key attribute')
  end
  if key:sub(1, 1) == '.' or key:sub(-1) == '.' or key:find('..', 1, true) then
    error('Invalid metadata key path: "' .. key .. '"')
  end
  local root = key:match('^([^.]+)')
  if root == 'papperSettings' or root == 'papper-settings' then
    error('Metadata key "' .. key .. '" cannot reference papperSettings')
  end
  return key, span.attributes.default, span.attributes.sep
end

--- Recognize both top-level Pandoc Meta and nested MetaMap tables.
local function is_map(value)
  local kind = pandoc.utils.type(value)
  return kind == 'table' or kind == 'Meta' or kind == 'MetaMap'
end

--- Resolve a dot-separated metadata path (with 0-based indices for lists).
--- Exact key matches on the current map take precedence over dot splitting.
local function resolve_path(meta, key)
  if not meta then return nil, false, nil end
  local current = meta
  local remaining = key
  local traversed = ''
  while remaining ~= '' do
    local kind = pandoc.utils.type(current)
    if is_map(current) then
      if current[remaining] ~= nil then
        return current[remaining], true, nil
      end
      local head, tail = remaining:match('^([^.]+)%.(.+)$')
      if not head then
        return nil, false, nil
      end
      local next_value = current[head]
      if next_value == nil then
        return nil, false, nil
      end
      current = next_value
      traversed = traversed == '' and head or (traversed .. '.' .. head)
      remaining = tail
    elseif kind == 'List' then
      local head, tail = remaining:match('^([^.]+)%.(.+)$')
      if not head then
        head, tail = remaining, ''
      end
      if not head:match('^%d+$') then
        error('Metadata path "' .. key .. '" indexes list "' .. traversed
          .. '" with non-integer segment "' .. head .. '"')
      end
      local index = tonumber(head) + 1
      if index < 1 or index > #current then
        return nil, false, 'Metadata key "' .. key .. '": index ' .. head
          .. ' is out of range for list "' .. traversed .. '"'
      end
      current = current[index]
      traversed = traversed == '' and head or (traversed .. '.' .. head)
      remaining = tail
    else
      error('Metadata path "' .. key .. '" cannot traverse into non-mapping value at "' .. traversed .. '"')
    end
  end
  return current, true, nil
end

local expand_blocks_internal
local expand_inlines_internal
local value_to_inlines

--- Push a key onto the active cycle-detection stack.
local function enter_key(state, key)
  if state.visiting[key] then
    error('Circular metadata reference: ' .. table.concat(state.stack, ' -> ') .. ' -> ' .. key)
  end
  if #state.stack >= MAX_DEPTH then
    error('Metadata reference nesting exceeded maximum depth (' .. MAX_DEPTH .. ') at key "' .. key .. '"')
  end
  state.visiting[key] = true
  state.stack[#state.stack + 1] = key
end

--- Pop a key from the active cycle-detection stack.
local function leave_key(state, key)
  state.visiting[key] = nil
  state.stack[#state.stack] = nil
end

--- Convert a resolved Pandoc Meta value into Inlines, expanding nested t="meta" spans.
function value_to_inlines(value, key, sep, meta, state)
  local kind = pandoc.utils.type(value)
  if kind == 'Inlines' then
    return expand_inlines_internal(value:clone(), meta, state)
  elseif kind == 'string' then
    return plain_inlines(value)
  elseif kind == 'boolean' then
    return pandoc.Inlines {pandoc.Str(value and 'true' or 'false')}
  elseif kind == 'number' then
    return pandoc.Inlines {pandoc.Str(tostring(value))}
  elseif kind == 'Blocks' then
    local blocks = expand_blocks_internal(value:clone(), meta, state)
    if #blocks == 0 then
      return pandoc.Inlines {}
    end
    if #blocks == 1 and (blocks[1].t == 'Para' or blocks[1].t == 'Plain') then
      return blocks[1].content
    end
    error('Metadata key "' .. key
      .. '" contains multiple or non-paragraph blocks and must occupy its own paragraph')
  elseif kind == 'List' then
    local joined = pandoc.Inlines {}
    local delimiter = sep ~= nil and sep or ', '
    for index, item in ipairs(value) do
      if is_map(item) then
        error('Metadata list "' .. key .. '" contains mappings; index a specific field such as "'
          .. key .. '.0.<field>"')
      end
      if index > 1 and delimiter ~= '' then
        joined:extend(plain_inlines(delimiter))
      end
      joined:extend(value_to_inlines(item, key .. '.' .. (index - 1), delimiter, meta, state))
    end
    return joined
  elseif is_map(value) then
    error('Metadata key "' .. key .. '" resolves to a mapping; specify a nested key path such as "'
      .. key .. '.<field>"')
  end
  error('Unsupported metadata value type "' .. tostring(kind) .. '" for key "' .. key .. '"')
end

--- Expand a t="meta" span in inline context, returning Pandoc Inlines.
local function expand_inline_span(span, meta, state)
  local key, fallback, sep = validate_span(span)
  local value, found, reason = resolve_path(meta, key)
  if not found then
    if fallback ~= nil then
      return plain_inlines(fallback)
    end
    error(reason or ('Metadata key "' .. key .. '" was not found'))
  end
  enter_key(state, key)
  local ok, result = pcall(value_to_inlines, value, key, sep, meta, state)
  leave_key(state, key)
  if not ok then error(result, 0) end
  return result
end

--- Expand a standalone t="meta" span occupying a Para or Plain block.
--- Multi-block MetaBlocks expand directly into Blocks; inline values preserve
--- the enclosing Para or Plain container (omitting empty results cleanly).
local function expand_standalone_block(block, span, meta, state)
  local key, fallback, sep = validate_span(span)
  local value, found, reason = resolve_path(meta, key)
  if not found then
    if fallback ~= nil then
      local inlines = plain_inlines(fallback)
      if #inlines == 0 then return pandoc.Blocks {} end
      return block.t == 'Plain' and pandoc.Blocks {pandoc.Plain(inlines)}
        or pandoc.Blocks {pandoc.Para(inlines)}
    end
    error(reason or ('Metadata key "' .. key .. '" was not found'))
  end
  enter_key(state, key)
  local ok, result = pcall(function()
    if pandoc.utils.type(value) == 'Blocks' then
      return expand_blocks_internal(value:clone(), meta, state)
    end
    local inlines = value_to_inlines(value, key, sep, meta, state)
    if #inlines == 0 then return pandoc.Blocks {} end
    return block.t == 'Plain' and pandoc.Blocks {pandoc.Plain(inlines)}
      or pandoc.Blocks {pandoc.Para(inlines)}
  end)
  leave_key(state, key)
  if not ok then error(result, 0) end
  return result
end

--- Build the top-down AST walker shared by block and inline expansion.
local function make_walker(meta, state)
  local function handle_paragraph(block)
    if #block.content == 1
        and block.content[1].t == 'Span'
        and block.content[1].attributes.t == 'meta' then
      return expand_standalone_block(block, block.content[1], meta, state), false
    end
    return nil
  end
  return {
    traverse = 'topdown',
    Div = function(div)
      if div.attributes.t == 'meta' then
        error('Metadata directive t="meta" must be an empty span []{t="meta" key="..."}, not a fenced Div')
      end
      return nil
    end,
    Para = handle_paragraph,
    Plain = handle_paragraph,
    Span = function(span)
      if span.attributes.t == 'meta' then
        return expand_inline_span(span, meta, state), false
      end
      return nil
    end,
  }
end

--- Expand t="meta" inside a Pandoc Blocks list using an active recursion state.
function expand_blocks_internal(blocks, meta, state)
  return pandoc.Pandoc(blocks):walk(make_walker(meta, state)).blocks
end

--- Expand t="meta" inside a Pandoc Inlines list using an active recursion state.
function expand_inlines_internal(inlines, meta, state)
  return pandoc.Span(inlines):walk(make_walker(meta, state)).content
end

--- Detect whether an AST container includes any t="meta" span or div so untouched
--- metadata entries remain unmodified.
local function contains_meta_directive(node)
  local found = false
  node:walk({
    Div = function(div)
      if div.attributes.t == 'meta' then found = true end
    end,
    Span = function(span)
      if span.attributes.t == 'meta' then found = true end
    end,
  })
  return found
end

--- Recursively expand t="meta" references inside a Meta value against raw_meta.
local function expand_meta_value(value, path, raw_meta)
  local kind = pandoc.utils.type(value)
  if kind == 'Inlines' then
    if not contains_meta_directive(pandoc.Span(value)) then return value, false end
    local state = {visiting = {[path] = true}, stack = {path}}
    return pandoc.MetaInlines(expand_inlines_internal(value:clone(), raw_meta, state)), true
  elseif kind == 'Blocks' then
    if not contains_meta_directive(pandoc.Pandoc(value)) then return value, false end
    local state = {visiting = {[path] = true}, stack = {path}}
    return pandoc.MetaBlocks(expand_blocks_internal(value:clone(), raw_meta, state)), true
  elseif kind == 'List' then
    local changed = false
    local items = pandoc.List {}
    for index, item in ipairs(value) do
      local item_path = path .. '.' .. (index - 1)
      local expanded, item_changed = expand_meta_value(item, item_path, raw_meta)
      changed = changed or item_changed
      items:insert(expanded)
    end
    if not changed then return value, false end
    return pandoc.MetaList(items), true
  elseif is_map(value) then
    local changed = false
    local updates = {}
    for key, entry in pairs(value) do
      local entry_path = path == '' and key or (path .. '.' .. key)
      local expanded, entry_changed = expand_meta_value(entry, entry_path, raw_meta)
      if entry_changed then
        changed = true
        updates[key] = expanded
      end
    end
    if not changed then return value, false end
    local copy = {}
    for key, entry in pairs(value) do
      copy[key] = updates[key] ~= nil and updates[key] or entry
    end
    return pandoc.MetaMap(copy), true
  end
  return value, false
end

--- Expand t="meta" spans inside an independent block list (such as DOCX headers/footers).
function resolver.expand_blocks(blocks, meta)
  if not blocks or not meta then return blocks end
  local state = {visiting = {}, stack = {}}
  return expand_blocks_internal(blocks, meta, state)
end

--- Expand t="meta" spans across both document body blocks and metadata fields.
function resolver.expand_document(doc)
  local raw_meta = doc.meta
  local state = {visiting = {}, stack = {}}
  doc.blocks = expand_blocks_internal(doc.blocks, raw_meta, state)
  local meta_updates = {}
  local meta_changed = false
  for key, value in pairs(raw_meta) do
    if key ~= 'papperSettings' and key ~= 'papper-settings' then
      local expanded, changed = expand_meta_value(value, key, raw_meta)
      if changed then
        meta_updates[key] = expanded
        meta_changed = true
      end
    end
  end
  if meta_changed then
    for key, expanded in pairs(meta_updates) do
      doc.meta[key] = expanded
    end
  end
  return doc
end

return resolver
