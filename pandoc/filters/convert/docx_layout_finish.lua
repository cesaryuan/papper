-- Publish imported page stories after image recovery and media renaming.
-- Global stories become papperSettings.docxHeader/docxFooter. Section stories
-- become Markdown attributes, e.g. footerDefault="- []{t='pageNum'} -".
-- Newlines in attributes use &#10; so multiline lists/tables remain valid.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local fields = dofile(pandoc.path.join {directory, 'docx_layout_fields.lua'})
local borders = dofile(pandoc.path.join {directory, 'docx_layout_borders.lua'})
local tables = dofile(pandoc.path.join {directory, 'docx_layout_tables.lua'})
local names = dofile(pandoc.path.join {directory, 'docx_layout_names.lua'})
local writer = 'markdown-smart-simple_tables-multiline_tables'

--- Keep literal ASCII double quotes from the source DOCX from turning into curly quotes on rebuild.
--- Because the writer disables +smart to preserve CJK curly quotes verbatim, literal `"` in text runs
--- must be escaped as `\"` so Pandoc's +smart reader reproduces straight quotes faithfully.
local function escape_ascii_quotes(node)
  return node:walk({
    Str = function(str)
      if not str.text:find('"', 1, true) then return nil end
      local out, pos = pandoc.Inlines {}, 1
      while true do
        local found = str.text:find('"', pos, true)
        if not found then break end
        if found > pos then out:insert(pandoc.Str(str.text:sub(pos, found - 1))) end
        out:insert(pandoc.RawInline('markdown', '\\"'))
        pos = found + 1
      end
      if pos <= #str.text then out:insert(pandoc.Str(str.text:sub(pos))) end
      return out
    end,
  })
end

--- Format .equation-terms fenced Divs compactly without extra blank lines after
--- the opening fence or between each symbol and its `: description` line.
--- For example:
---   ::: equation-terms
---   $\mathbf{K}$
---   : 整体刚度矩阵；
---
---   $\mathbf{u}$
---   : 结构响应向量。
---   :::
local function indent_lines(text, first_prefix, rest_prefix)
  local lines, index = {}, 0
  for line in (text .. '\n'):gmatch('(.-)\n') do
    index = index + 1
    if index == 1 then
      lines[index] = line ~= '' and (first_prefix .. line) or first_prefix:gsub('%s+$', '')
    else
      lines[index] = line ~= '' and (rest_prefix .. line) or ''
    end
  end
  return table.concat(lines, '\n')
end

--- Render a fenced Div header matching Pandoc's concise class-only or braced syntax.
local function div_fence_header(attr)
  local has_id = attr.identifier ~= ''
  local keys = {}
  for key in pairs(attr.attributes) do keys[#keys + 1] = key end
  if not has_id and #keys == 0 and #attr.classes == 1 then
    return attr.classes[1]
  end
  local parts = {}
  if has_id then parts[#parts + 1] = '#' .. attr.identifier end
  for _, class in ipairs(attr.classes) do
    parts[#parts + 1] = '.' .. class
  end
  table.sort(keys)
  for _, key in ipairs(keys) do
    parts[#parts + 1] = key .. '=' .. fields.quote(attr.attributes[key])
  end
  return '{' .. table.concat(parts, ' ') .. '}'
end

--- Compact all .equation-terms Divs into RawBlock Markdown right before Pandoc serializes output.
local function compact_equation_terms(document)
  return document:walk({
    Div = function(div)
      if not div.classes:includes('equation-terms')
        or #div.content ~= 1 or div.content[1].t ~= 'DefinitionList' then
        return nil
      end
      local items = {}
      for _, entry in ipairs(div.content[1].content) do
        local term_md = pandoc.write(pandoc.Pandoc({pandoc.Plain(entry[1])}), writer, {wrap_text='none'})
          :gsub('\r\n', '\n'):gsub('\r', '\n'):gsub('%s+$', '')
        local def_parts = {}
        for _, blocks in ipairs(entry[2]) do
          local rendered_blocks = {}
          for idx, block in ipairs(blocks) do
            local serialized = pandoc.write(pandoc.Pandoc({block}), writer, {wrap_text='none'})
              :gsub('\r\n', '\n'):gsub('\r', '\n'):gsub('%s+$', '')
            if idx == 1 then
              rendered_blocks[idx] = indent_lines(serialized, ': ', '  ')
            else
              rendered_blocks[idx] = indent_lines(serialized, '  ', '  ')
            end
          end
          def_parts[#def_parts + 1] = table.concat(rendered_blocks, '\n\n')
        end
        items[#items + 1] = term_md .. '\n' .. table.concat(def_parts, '\n\n')
      end
      local body = table.concat(items, '\n\n')
      local fence_len = 3
      for colons in ('\n' .. body):gmatch('\n(:+)') do
        if #colons >= fence_len then fence_len = #colons + 1 end
      end
      local fence = string.rep(':', fence_len)
      return pandoc.RawBlock('markdown', fence .. ' ' .. div_fence_header(div.attr) .. '\n' .. body .. '\n' .. fence)
    end,
  })
end

--- Put each panel image in a subfigGrid row on its own line while keeping blank
--- lines between different rows, even under Pandoc's --wrap=none writer.
--- For example:
---   ::: {#fig:pair}
---   ![Left](a.png){#fig:pair-a width="50%"}
---   ![Right](b.png){#fig:pair-b width="50%"}
---
---   ![Bottom](c.png){#fig:pair-c width="50%"}
---
---   Overall caption
---   :::
local function format_subfigure_rows(document)
  return document:walk({
    Div = function(div)
      if not div.identifier:match('^fig:.+') or #div.content < 2 then return nil end
      local caption = div.content[#div.content]
      if caption.t ~= 'Para' and caption.t ~= 'Plain' then return nil end
      local changed = false
      for i = 1, #div.content - 1 do
        local block = div.content[i]
        if block.t == 'Para' or block.t == 'Plain' then
          local images, ok = {}, true
          for _, inline in ipairs(block.content) do
            if inline.t == 'Image' then
              images[#images + 1] = inline
            elseif inline.t ~= 'Space' and inline.t ~= 'SoftBreak' then
              ok = false
              break
            end
          end
          if ok and #images >= 2 then
            local out = pandoc.Inlines {}
            for idx, image in ipairs(images) do
              if idx > 1 then out:insert(pandoc.RawInline('markdown', '\n')) end
              out:insert(image)
            end
            block.content = out
            changed = true
          end
        end
      end
      return changed and div or nil
    end,
  })
end

--- Serialize story content without adding local paragraph-alignment blocks.
local function story_content(stories, id)
  if not id then return '' end
  local blocks = escape_ascii_quotes(pandoc.Pandoc(stories[id] or pandoc.Blocks {})).blocks
  local text = pandoc.write(pandoc.Pandoc(blocks), writer, {wrap_text='none'})
    :gsub('\r\n', '\n'):gsub('\r', '\n'):gsub('%s+$', '')
  -- A single paragraph is inline Markdown in the page-story reader. All other
  -- content needs a newline so a lone list or fenced Div is parsed as blocks.
  if #blocks ~= 1 or blocks[1].t ~= 'Para' then text = text ~= '' and text .. '\n' or '' end
  return text
end

--- Render one section's supported options in a stable, readable order.
local function section_fragment(section, index, manifest, stories)
  local options = {'t="sectionBreak"', 'kind=' .. fields.quote(index == 1 and 'continuous' or section.kind)}
  for _, key in ipairs({'pageStart', 'pageFormat', 'differentFirstPage', 'headerDistance', 'footerDistance',
    'marginTop', 'marginBottom', 'marginLeft', 'marginRight', 'lineNumbers',
    'gridType', 'gridLinePitch', 'gridCharSpacing'}) do
    if section[key] ~= nil then options[#options + 1] = key .. '=' .. fields.quote(section[key]) end
  end
  for _, kind in ipairs({'header', 'footer'}) do
    local alignment
    for _, suffix in ipairs({'Default', 'Even', 'First'}) do
      local key = kind .. suffix
      local id = section.stories[key]
      if id ~= nil then
        local definition = id and manifest.stories[tonumber(id)] or {alignment='left'}
        options[#options + 1] = key .. '=' .. fields.quote(story_content(stories, id))
        -- One alignment applies to all supplied variants. Prefer the normal
        -- variant, then even/first, without wrapping individual stories in Divs.
        alignment = alignment or definition.alignment
      end
    end
    if alignment then options[#options + 1] = kind .. 'Alignment=' .. fields.quote(alignment) end
  end
  return '[]{' .. table.concat(options, ' ') .. '}'
end

--- Detach imported stories and turn their boundaries into public Papper configuration.
function Pandoc(document)
  document = document:walk({Table=function(tbl) return tables.publish(tbl, names.table) end})
  document = borders.restore(document)
  document = names.publish(document)
  local metadata = document.meta['papper-convert-layout']
  if not metadata then
    return format_subfigure_rows(compact_equation_terms(escape_ascii_quotes(document)))
  end
  document.meta['papper-convert-layout'] = nil
  local manifest = pandoc.json.decode(pandoc.utils.stringify(metadata), false)
  local stories, body, active = {}, pandoc.Blocks {}, nil
  for _, block in ipairs(document.blocks) do
    local token = (block.t == 'Para' or block.t == 'Plain') and pandoc.utils.stringify(block) or ''
    local record = manifest.records[token]
    if record and record.storyBegin then
      assert(not active, 'Nested imported page-story boundaries')
      active = record.storyBegin
      stories[active] = pandoc.Blocks {}
    elseif record and record.storyEnd then
      assert(active == record.storyEnd, 'Mismatched imported page-story boundaries')
      active = nil
    elseif active then stories[active]:insert(block)
    else body:insert(block) end
  end
  assert(not active, 'Unclosed imported page story')
  document.blocks = body
  local has_empty = false
  if manifest.initial or next(manifest.records) then
    local settings = document.meta.papperSettings or {}
    for _, kind in ipairs({'header', 'footer'}) do
      local id = manifest.globals[kind]
      local definition = id and manifest.stories[tonumber(id)] or {alignment='left'}
      local content = story_content(stories, id)
      local metadata_content
      if content == '' then
        has_empty = true
        metadata_content = pandoc.MetaString(manifest.emptyToken)
      else
        metadata_content = pandoc.MetaInlines {pandoc.RawInline('markdown', content)}
      end
      settings['docx' .. kind:sub(1, 1):upper() .. kind:sub(2)] = pandoc.MetaMap {
        content=metadata_content,
        alignment=pandoc.MetaString(definition.alignment),
      }
    end
    document.meta.papperSettings = pandoc.MetaMap(settings)
  end
  document = document:walk({RawBlock=function(block)
    local record = manifest.records[block.text]
    if record and record.section then
      return pandoc.RawBlock('markdown',
        section_fragment(manifest.sections[record.section], record.section, manifest, stories))
    end
  end})
  document = format_subfigure_rows(compact_equation_terms(escape_ascii_quotes(document)))
  if has_empty then
    -- Pandoc omits empty metadata strings entirely. A missing footer content
    -- inherits the bundled page number, so write the header with placeholders
    -- and replace only collision-free empty tokens with explicit YAML ''.
    local template = pandoc.template.compile(pandoc.template.default('markdown'))
    local header = pandoc.write(pandoc.Pandoc({}, document.meta), writer,
      {template=template, wrap_text='none'}):gsub(manifest.emptyToken, "''"):gsub('%s+$', '')
    document.meta = {}
    document.blocks:insert(1, pandoc.RawBlock('markdown', header))
  end
  return document
end
