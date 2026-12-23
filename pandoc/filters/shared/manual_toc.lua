-- Render authored manual tables of contents (::: {.manual-toc}) and inline
-- page-number references ([] {t="pageRef" target="sec:intro"}).
--
-- Manual TOC example:
--   # Contents {.unnumbered}
--
--   ::: {.manual-toc}
--   - [Abstract (in Chinese)](#sec:zh-abstract){page="I"}
--   - [Chapter 1 Introduction](#sec:intro)
--     - [1.1 Background](#sec:bg)
--   - [Appendix A Dataset]{page="152"}
--   - Part I Foundations
--   :::
--
-- Inline page reference example:
--   See page []{t="pageRef" target="sec:intro" result="1"}.
--
-- In DOCX, each manual TOC entry uses Word's TOC 1..9 style with a hidden
-- PMT_MANUAL_TOC marker so Rust postprocessing adds an exact section-width
-- right-aligned tab stop (default dot leader) and optional hyperlink wrapper,
-- while each linked target receives an ASCII bookmark referenced by a dirty
-- PAGEREF field. In HTML, manual TOC renders as a clean nested link list.
-- In LaTeX, manual TOC renders with \dotfill and \pageref{...}.

local request_environment = pandoc.system.environment()
local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local attributes = dofile(pandoc.path.join {directory, 'element_attributes.lua'})
local catalog = attributes.load(pandoc.path.join {directory, 'element-attributes.json'})
local helpers = dofile(pandoc.path.join {directory, '../docx/native_field_helpers.lua'})

local valid_leaders = {dot = true, hyphen = true, underscore = true, none = true}

--- Parse strict boolean attributes matching Papper's directive conventions.
local function parse_bool(value, fallback, label)
  if value == nil then return fallback end
  if value ~= 'true' and value ~= 'false' then
    error(label .. ' must be true or false')
  end
  return value == 'true'
end

--- Strip an optional leading # from a target identifier.
local function normalize_target(raw, label)
  if not raw then error(label .. ' requires a target attribute') end
  local target = raw:gsub('^%s+', ''):gsub('%s+$', ''):gsub('^#', '')
  if target == '' then error(label .. ' target must not be empty') end
  return target
end

--- Decode URL percent-escapes when an author writes an encoded fragment target.
local function percent_decode(text)
  return text:gsub('%%(%x%x)', function(hex)
    return string.char(tonumber(hex, 16))
  end)
end

--- Validate an inline pageRef empty span against the shared attribute catalog.
local function validate_page_ref(span)
  if #span.content ~= 0 then error('DOCX pageRef spans must be empty') end
  local variant = attributes.variant(catalog.emptySpan, 'pageRef')
  for key, _ in pairs(span.attributes) do
    if key ~= catalog.emptySpan.discriminator and not variant.properties[key] then
      error('Unknown DOCX pageRef attribute: ' .. key)
    end
  end
  local target = normalize_target(span.attributes.target, 'DOCX pageRef')
  local result = span.attributes.result
  if result == nil or result == '' then result = '1' end
  local link = parse_bool(span.attributes.link, true, 'DOCX pageRef link')
  return {target = target, result = result, link = link}
end

--- Trim leading and trailing whitespace tokens from an inline sequence.
local function trim_inlines(inlines)
  local first, last = 1, #inlines
  while first <= last and (inlines[first].t == 'Space' or inlines[first].t == 'SoftBreak') do
    first = first + 1
  end
  while last >= first and (inlines[last].t == 'Space' or inlines[last].t == 'SoftBreak') do
    last = last - 1
  end
  local trimmed = pandoc.Inlines {}
  for index = first, last do trimmed:insert(inlines[index]) end
  return trimmed
end

--- Parse one manual-toc list item paragraph into {label, target, page, link}.
local function parse_entry(inlines, default_link)
  local trimmed = trim_inlines(inlines)
  if #trimmed == 0 then
    error('manual-toc: each entry must contain visible text')
  end

  -- Form 1: sole internal Link [Label](#target){page="..."}
  if #trimmed == 1 and trimmed[1].t == 'Link' then
    local link_node = trimmed[1]
    if not link_node.target:match('^#') then
      error('manual-toc: entry link target must start with "#" (got "' .. link_node.target .. '")')
    end
    local target = normalize_target(link_node.target, 'manual-toc entry')
    local label = trim_inlines(link_node.content)
    if #label == 0 then
      error('manual-toc: entry link text must not be empty for #' .. target)
    end
    for key, _ in pairs(link_node.attributes) do
      if key ~= 'page' and key ~= 'result' and key ~= 'link' then
        error('manual-toc: unknown entry link attribute: ' .. key)
      end
    end
    local page = link_node.attributes.page or link_node.attributes.result
    local is_link = parse_bool(link_node.attributes.link, default_link, 'manual-toc entry link')
    return {label = label, target = target, page = page, link = is_link}
  end

  -- Form 2: sole Span carrying a static page number [Label]{page="152"}
  if #trimmed == 1 and trimmed[1].t == 'Span'
      and trimmed[1].attributes.t == nil
      and (trimmed[1].attributes.page ~= nil or trimmed[1].attributes.result ~= nil) then
    local span = trimmed[1]
    local label = trim_inlines(span.content)
    if #label == 0 then
      error('manual-toc: static entry text must not be empty')
    end
    for key, _ in pairs(span.attributes) do
      if key ~= 'page' and key ~= 'result' then
        error('manual-toc: unknown static entry attribute: ' .. key)
      end
    end
    local page = span.attributes.page or span.attributes.result
    return {label = label, target = nil, page = page ~= '' and page or nil, link = false}
  end

  -- Form 3: trailing inline []{t="pageRef" target="..."}
  local tail = trimmed[#trimmed]
  if tail.t == 'Span' and tail.attributes.t == 'pageRef' then
    local ref = validate_page_ref(tail)
    local label_inlines = pandoc.Inlines {}
    for index = 1, #trimmed - 1 do label_inlines:insert(trimmed[index]) end
    local label = trim_inlines(label_inlines)
    if #label == 0 then
      error('manual-toc: entry text before pageRef must not be empty')
    end
    return {label = label, target = ref.target, page = ref.result, link = ref.link}
  end

  -- Form 4: plain entry without page number
  return {label = trimmed, target = nil, page = nil, link = false}
end

--- Validate and flatten a nested BulletList tree into ordered entries with levels 1..9.
local function parse_manual_toc(div)
  local leader = div.attributes.leader or 'dot'
  if not valid_leaders[leader] then
    error('manual-toc: leader must be one of dot, hyphen, underscore, or none (got "' .. leader .. '")')
  end
  local default_link = parse_bool(div.attributes.link, true, 'manual-toc link')
  local title = div.attributes.title or ''

  local entries = {}
  local function walk_list(list, level)
    if level > 9 then
      error('manual-toc: nesting depth cannot exceed 9 levels')
    end
    for _, item in ipairs(list.content) do
      if #item == 0 or (item[1].t ~= 'Plain' and item[1].t ~= 'Para') then
        error('manual-toc: each list item must start with entry text')
      end
      local entry = parse_entry(item[1].content, default_link)
      entry.level = level
      entries[#entries + 1] = entry
      for index = 2, #item do
        if item[index].t ~= 'BulletList' then
          error('manual-toc: only nested bullet lists are allowed inside an entry')
        end
        walk_list(item[index], level + 1)
      end
    end
  end

  for _, block in ipairs(div.content) do
    if block.t ~= 'BulletList' then
      error('manual-toc: expected a bullet list of TOC entries')
    end
    walk_list(block, 1)
  end
  if #entries == 0 then
    error('manual-toc: add at least one TOC entry')
  end

  return {title = title, leader = leader, entries = entries}
end

--- Build a vanished OpenXML run for internal Rust postprocessing markers.
local function vanished_run(text)
  return pandoc.RawInline('openxml',
    '<w:r><w:rPr><w:vanish/></w:rPr><w:t>' .. helpers.xml_escape(text) .. '</w:t></w:r>')
end

--- Build a dirty PAGEREF complex field referencing a Word bookmark name.
local function pageref_field(bookmark_name, result, is_link)
  local instruction = 'PAGEREF ' .. bookmark_name .. (is_link and ' \\h' or '')
  local nodes = helpers.field(instruction, {pandoc.Str(result)})
  nodes[1].text = nodes[1].text:gsub('w:fldCharType="begin"', 'w:fldCharType="begin" w:dirty="true"')
  return nodes
end

--- Insert an empty bookmark span into the first content paragraph of a block list.
local function insert_bookmark_into_blocks(blocks, bookmark_span)
  for _, block in ipairs(blocks) do
    if block.t == 'Para' or block.t == 'Plain' or block.t == 'Header' then
      block.content:insert(bookmark_span)
      return true
    elseif block.t == 'Div' or block.t == 'BlockQuote' then
      if insert_bookmark_into_blocks(block.content, bookmark_span) then return true end
    elseif block.t == 'BulletList' or block.t == 'OrderedList' then
      for _, item in ipairs(block.content) do
        if insert_bookmark_into_blocks(item, bookmark_span) then return true end
      end
    elseif block.t == 'Figure' then
      if insert_bookmark_into_blocks(block.content, bookmark_span) then return true end
      if block.caption and block.caption.long
          and insert_bookmark_into_blocks(block.caption.long, bookmark_span) then
        return true
      end
    elseif block.t == 'Table' then
      if block.caption and block.caption.long
          and insert_bookmark_into_blocks(block.caption.long, bookmark_span) then
        return true
      end
      for _, section in ipairs({block.head, block.foot}) do
        for _, row in ipairs(section.rows or {}) do
          for _, cell in ipairs(row.cells) do
            if insert_bookmark_into_blocks(cell.contents, bookmark_span) then return true end
          end
        end
      end
      for _, body in ipairs(block.bodies) do
        for _, row in ipairs(body.body) do
          for _, cell in ipairs(row.cells) do
            if insert_bookmark_into_blocks(cell.contents, bookmark_span) then return true end
          end
        end
      end
    end
  end
  return false
end

--- Remove manual-toc-only attributes while keeping local paragraph formatting attributes.
local function clear_toc_attributes(div)
  div.attributes.leader = nil
  div.attributes.link = nil
  div.attributes.title = nil
end

--- Resolve an authored target ID against actual document IDs, accounting for
--- URL percent-encoding and pandoc-crossref's autoSectionLabels "sec:" prefix.
local function resolve_target_id(raw_id, target_present)
  if target_present[raw_id] then return raw_id end
  local decoded = percent_decode(raw_id)
  if target_present[decoded] then return decoded end
  if not raw_id:match('^sec:') then
    if target_present['sec:' .. raw_id] then return 'sec:' .. raw_id end
    if target_present['sec:' .. decoded] then return 'sec:' .. decoded end
  end
  return nil
end

--- Render a manual-toc block for HTML as clean nested links without static page numbers.
local function render_html(div, parsed, target_present)
  clear_toc_attributes(div)
  local function build_list(start_index, level)
    local items, index = {}, start_index
    while index <= #parsed.entries and parsed.entries[index].level >= level do
      local entry = parsed.entries[index]
      index = index + 1
      local target = entry.target and (resolve_target_id(entry.target, target_present) or entry.target) or nil
      local inlines = target
        and pandoc.Inlines {pandoc.Link(entry.label, '#' .. target)}
        or entry.label
      local item = pandoc.Blocks {pandoc.Plain(inlines)}
      if index <= #parsed.entries and parsed.entries[index].level > level then
        local nested
        nested, index = build_list(index, parsed.entries[index].level)
        item:insert(nested)
      end
      items[#items + 1] = item
    end
    return pandoc.BulletList(items), index
  end

  local blocks = pandoc.Blocks {}
  if parsed.title ~= '' then
    blocks:insert(pandoc.Div({pandoc.Para({pandoc.Str(parsed.title)})},
      pandoc.Attr('', {'manual-toc-title'})))
  end
  local list = build_list(1, parsed.entries[1].level)
  blocks:insert(list)
  div.content = blocks
  return div
end

--- Escape plain LaTeX special characters for section titles or static page strings.
local function latex_escape(text)
  return text:gsub('([\\{}#$_%%&~^])', {
    ['\\'] = '\\textbackslash{}', ['{'] = '\\{', ['}'] = '\\}', ['#'] = '\\#',
    ['$'] = '\\$', ['_'] = '\\_', ['%'] = '\\%', ['&'] = '\\&',
    ['~'] = '\\textasciitilde{}', ['^'] = '\\textasciicircum{}',
  })
end

--- Render a manual-toc block for LaTeX with dotted leaders and \pageref.
local function render_latex(div, parsed)
  clear_toc_attributes(div)
  local blocks = pandoc.Blocks {}
  if parsed.title ~= '' then
    blocks:insert(pandoc.RawBlock('latex', '\\section*{' .. latex_escape(parsed.title) .. '}'))
  end
  for _, entry in ipairs(parsed.entries) do
    local inlines = pandoc.Inlines {}
    if entry.level > 1 then
      inlines:insert(pandoc.RawInline('latex', '\\noindent\\hspace*{' .. ((entry.level - 1) * 1.5) .. 'em}'))
    else
      inlines:insert(pandoc.RawInline('latex', '\\noindent '))
    end
    inlines:extend(entry.label)
    if entry.target then
      inlines:insert(pandoc.RawInline('latex', '\\dotfill\\pageref{' .. entry.target .. '}'))
    elseif entry.page then
      inlines:insert(pandoc.RawInline('latex', '\\dotfill ' .. latex_escape(entry.page)))
    end
    blocks:insert(pandoc.Para(inlines))
  end
  div.content = blocks
  return div
end

--- Process all manual-toc blocks and inline pageRef spans across DOCX, HTML, and LaTeX.
function Pandoc(doc)
  local is_docx = FORMAT == 'docx'
  local is_html = FORMAT:match('html') ~= nil

  if not is_docx then
    local target_present = {}
    if is_html then
      local function collect_id(el)
        if el.identifier and el.identifier ~= '' then target_present[el.identifier] = true end
      end
      doc:walk({
        Header = collect_id, Div = collect_id, Figure = collect_id,
        Table = collect_id, Span = collect_id, CodeBlock = collect_id,
      })
    end
    -- Empty DOCX-only pageRef spans produce no content in HTML/LaTeX, matching other t-spans.
    doc = doc:walk({
      Div = function(div)
        if not div.classes:includes('manual-toc') then return nil end
        local parsed = parse_manual_toc(div)
        if is_html then return render_html(div, parsed, target_present) end
        return render_latex(div, parsed)
      end,
      Span = function(span)
        if span.attributes.t == 'pageRef' then
          validate_page_ref(span)
          return {}
        end
      end,
    })
    return doc
  end

  -- Pass 1: collect all existing identifiers and all referenced pageRef targets.
  local existing_ids = {}
  local target_present = {}
  local function record_id(element)
    if element.identifier and element.identifier ~= '' then
      existing_ids[element.identifier] = true
      target_present[element.identifier] = true
    end
  end

  local parsed_tocs = {}
  local needed_targets = {}
  local needed_order = {}
  local function need_target(id)
    if not needed_targets[id] then
      needed_targets[id] = true
      needed_order[#needed_order + 1] = id
    end
  end

  doc:walk({
    traverse = 'topdown',
    Div = function(div)
      record_id(div)
      if div.classes:includes('manual-toc') then
        local parsed = parse_manual_toc(div)
        parsed_tocs[#parsed_tocs + 1] = parsed
        for _, entry in ipairs(parsed.entries) do
          if entry.target then need_target(entry.target) end
        end
        return nil, false
      end
    end,
    Header = record_id,
    Figure = record_id,
    Table = record_id,
    CodeBlock = record_id,
    Code = record_id,
    Link = record_id,
    Image = record_id,
    Span = function(span)
      record_id(span)
      if span.attributes.t == 'pageRef' then
        local ref = validate_page_ref(span)
        need_target(ref.target)
      end
    end,
  })

  if #parsed_tocs == 0 and #needed_order == 0 then
    return nil
  end

  -- Pass 2: allocate Word-safe ASCII bookmark names for every resolved target.
  local bookmark_namespace = request_environment['PMT_DOCX_BOOKMARK_NAMESPACE']
    or pandoc.utils.sha1(tostring({}) .. os.time() .. os.clock()):sub(1, 24)
  local next_bookmark = 0
  local target_bookmarks = {}
  local resolved_id_map = {}

  for _, id in ipairs(needed_order) do
    local canonical = resolve_target_id(id, target_present)
    if canonical then
      resolved_id_map[id] = canonical
      if not target_bookmarks[canonical] then
        local name
        repeat
          next_bookmark = next_bookmark + 1
          name = 'PapperPage_' .. helpers.bookmark_suffix(bookmark_namespace, next_bookmark)
        until not existing_ids[name]
        existing_ids[name] = true
        target_bookmarks[canonical] = name
      end
    else
      io.stderr:write('[WARNING] Unresolved pageRef target "#' .. id .. '"\n')
    end
  end

  -- Pass 3: inject empty ASCII bookmark spans at each resolved target element.
  local injected = {}
  local function inject_for(id, attach)
    local name = target_bookmarks[id]
    if not name or injected[id] then return false end
    local ok = attach(pandoc.Span({}, pandoc.Attr(name)))
    if ok then injected[id] = true end
    return ok
  end

  if next(target_bookmarks) then
    doc = doc:walk({
      traverse = 'topdown',
      Div = function(div)
        if div.classes:includes('manual-toc') then return div, false end
        if div.identifier ~= '' then
          inject_for(div.identifier, function(bm)
            return insert_bookmark_into_blocks(div.content, bm)
          end)
        end
        return div
      end,
      Header = function(header)
        if header.identifier ~= '' then
          inject_for(header.identifier, function(bm)
            header.content:insert(bm)
            return true
          end)
        end
        return header
      end,
      Figure = function(figure)
        if figure.identifier ~= '' then
          inject_for(figure.identifier, function(bm)
            return insert_bookmark_into_blocks(figure.content, bm)
              or (figure.caption and figure.caption.long
                and insert_bookmark_into_blocks(figure.caption.long, bm))
          end)
        end
        return figure
      end,
      Table = function(tbl)
        if tbl.identifier ~= '' then
          inject_for(tbl.identifier, function(bm)
            return insert_bookmark_into_blocks({tbl}, bm)
          end)
        end
        return tbl
      end,
      Span = function(span)
        if span.identifier ~= '' then
          inject_for(span.identifier, function(bm)
            span.content:insert(bm)
            return true
          end)
        end
        return span
      end,
    })
  end

  -- Mark any target whose container could not hold a bookmark (e.g. bare CodeBlock) as missing.
  for id, _ in pairs(target_bookmarks) do
    if not injected[id] then
      target_bookmarks[id] = nil
      io.stderr:write('[WARNING] Could not place pageRef bookmark on target "#' .. id .. '"\n')
    end
  end

  local function bookmark_for(raw_id)
    local canonical = resolved_id_map[raw_id]
    return canonical and target_bookmarks[canonical] or nil
  end

  -- Pass 4: materialize manual-toc blocks and inline pageRef spans into DOCX XML.
  local function render_docx_toc(div, parsed)
    clear_toc_attributes(div)
    local blocks = pandoc.Blocks {}
    for _, entry in ipairs(parsed.entries) do
      local inlines = pandoc.Inlines {}
      local bookmark = entry.target and bookmark_for(entry.target) or nil
      local has_page = entry.target ~= nil or entry.page ~= nil
      local record = {
        leader = has_page and parsed.leader or 'none',
        tab = has_page,
      }
      if bookmark and entry.link then
        record.anchor = helpers.bookmark_target_name(bookmark)
      end
      inlines:insert(vanished_run('PMT_MANUAL_TOC:' .. pandoc.json.encode(record)))
      inlines:extend(entry.label)
      if entry.target then
        inlines:insert(pandoc.RawInline('openxml', '<w:r><w:tab/></w:r>'))
        if bookmark then
          inlines:extend(pageref_field(bookmark, entry.page or '1', entry.link))
        else
          inlines:insert(vanished_run('PMT_PAPPER_WARNING:Unresolved manual-toc target "#' .. entry.target .. '"'))
          inlines:insert(pandoc.Str(entry.page or '?'))
        end
      elseif entry.page then
        inlines:insert(pandoc.RawInline('openxml', '<w:r><w:tab/></w:r>'))
        inlines:insert(pandoc.Str(entry.page))
      end
      blocks:insert(pandoc.Div({pandoc.Para(inlines)},
        pandoc.Attr('', {}, {['custom-style'] = 'TOC ' .. entry.level})))
    end
    div.content = blocks
    if parsed.title ~= '' then
      -- Emit TOC Heading outside the entry Div so entry-only local formatting does not alter the title.
      local title_div = pandoc.Div({pandoc.Para({pandoc.Str(parsed.title)})},
        pandoc.Attr('', {}, {['custom-style'] = 'TOC Heading'}))
      return {title_div, div}
    end
    return div
  end

  local toc_cursor = 0
  doc = doc:walk({
    traverse = 'topdown',
    Div = function(div)
      if div.classes:includes('manual-toc') then
        toc_cursor = toc_cursor + 1
        return render_docx_toc(div, parsed_tocs[toc_cursor]), false
      end
    end,
    Span = function(span)
      if span.attributes.t == 'pageRef' then
        local ref = validate_page_ref(span)
        local bookmark = bookmark_for(ref.target)
        if bookmark then
          return pageref_field(bookmark, ref.result, ref.link)
        end
        return pandoc.Inlines {
          vanished_run('PMT_PAPPER_WARNING:Unresolved pageRef target "#' .. ref.target .. '"'),
          pandoc.Str(ref.result or '?'),
        }
      end
    end,
  })

  return doc
end
