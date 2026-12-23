-- Import Word pagination, page stories, and numbered heading references before
-- the ordinary Convert filters.
-- For example, a Word page break becomes []{t="pageBreak"}, and the following
-- section's footer becomes sectionBreak footerDefault="...". A temporary ZIP
-- is built entirely in memory and reread once with Pandoc, retaining formatted
-- paragraphs, tables, links, pictures, and math in headers and footers.
-- docx_layout_finish.lua serializes stories after media paths have been finalized.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local xml = dofile(pandoc.path.join {directory, 'docx_layout_xml.lua'})
local fields = dofile(pandoc.path.join {directory, 'docx_layout_fields.lua'})
local heading_refs = dofile(pandoc.path.join {directory, 'heading_refs.lua'})
local borders = dofile(pandoc.path.join {directory, 'docx_layout_borders.lua'})
local outline = dofile(pandoc.path.join {directory, 'docx_layout_outline.lua'})
local toc = dofile(pandoc.path.join {directory, 'docx_layout_toc.lua'})
local toc_styles = dofile(pandoc.path.join {directory, 'docx_layout_toc_styles.lua'})
local images = dofile(pandoc.path.join {directory, 'docx_layout_images.lua'})
local cover = dofile(pandoc.path.join {directory, 'docx_layout_cover.lua'})
local reuse = dofile(pandoc.path.join {directory, 'docx_layout_reuse.lua'})
local tables = dofile(pandoc.path.join {directory, 'docx_layout_tables.lua'})
local spacing = dofile(pandoc.path.join {directory, 'docx_layout_spacing.lua'})
local R = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'

--- Resolve internal package targets relative to their source part.
local function resolve(part, target)
  local path = target:sub(1, 1) == '/' and target:sub(2)
    or (part:match('^(.*)/') or '') .. '/' .. target
  local components = {}
  for component in path:gmatch('[^/]+') do
    if component == '..' then table.remove(components)
    elseif component ~= '.' then components[#components + 1] = component end
  end
  return table.concat(components, '/')
end

--- Read a part's relationships without assuming a relationship namespace prefix.
local function relationships(part, entries)
  local folder, name = part:match('^(.*)/([^/]+)$')
  local source = entries[folder .. '/_rels/' .. name .. '.rels']
  local result = {}
  if not source then return result end
  for _, node in ipairs(xml.parse(source).children) do
    if type(node) == 'table' and xml.attr(node, 'Id') then result[xml.attr(node, 'Id')] = node end
  end
  return result
end

--- Index Word styles for inherited alignment, paragraph page-break properties, and display names.
local function styles_from(source)
  local result = {names={}}
  if not source then return result end
  local root = xml.parse(source)
  for _, style in ipairs(root.children) do
    if xml.is(style, 'style') then
      local id = xml.attr(style, 'styleId')
      result[id] = style
      local name_node = xml.child(style, 'name')
      if id and name_node and xml.attr(name_node, 'val') then
        result.names[id] = xml.attr(name_node, 'val')
      end
      if xml.attr(style, 'type') == 'paragraph'
        and ({['1']=true, ['true']=true, on=true})[xml.attr(style, 'default') or ''] then
        result.default = style
      end
    end
  end
  result.defaults = xml.child(xml.child(xml.child(root, 'docDefaults'), 'pPrDefault'), 'pPr')
  result.run_defaults = xml.child(xml.child(xml.child(root, 'docDefaults'), 'rPrDefault'), 'rPr')
  return result
end

--- Index visible titles and keep a custom heading reference dynamic only when its level is unique.
local function collect_section_style_texts(body, sections, styles, heading_level, document)
  local current_last = {}
  local section_styles = {}
  local section_index = 1
  local headings = {}
  for _, block in ipairs(document.blocks) do
    if block.t == 'Header' then
      headings[block.level .. ':' .. pandoc.utils.stringify(block.content):gsub('%s+', '')] = true
    end
  end
  for i = 1, #sections do
    section_styles[i] = {own={}, inherited={}, levels={}, counts={}}
  end
  for index, node in ipairs(body.children) do
    while section_index < #sections and index > sections[section_index].ending do
      section_index = section_index + 1
    end
    if xml.is(node, 'p') then
      local style_node = xml.child(xml.child(node, 'pPr'), 'pStyle')
      local style_id = style_node and xml.attr(style_node, 'val')
      if style_id then
        local text = xml.text(node):match('^%s*(.-)%s*$')
        if text ~= '' then
          local section = section_styles[section_index]
          local own = section.own
          local id_key = style_id:lower()
          local level = heading_level(node, styles)
          if level then
            section.counts[level] = (section.counts[level] or 0) + 1
            if headings[level .. ':' .. text:gsub('%s+', '')] then
              section.levels[id_key] = level
              if styles.names[style_id] then section.levels[styles.names[style_id]:lower()] = level end
              if level == 1 then section.title = text end
            end
          end
          if not own[id_key] then own[id_key] = text end
          current_last[id_key] = text
          local style_name = styles.names[style_id]
          if style_name then
            local name_key = style_name:lower()
            if not own[name_key] then own[name_key] = text end
            current_last[name_key] = text
          end
        end
      end
    end
    if index == sections[section_index].ending then
      for key, value in pairs(current_last) do
        section_styles[section_index].inherited[key] = value
      end
    end
  end
  return section_styles
end

--- Detect whether a body paragraph starts a Zotero/CSL bibliography field stripped by docx+citations.
local function starts_zotero_bibliography(node)
  if not xml.is(node, 'p') then return false end
  local stack = {}
  local found = false
  xml.walk(node, function(child)
    if found then return end
    if xml.is(child, 'fldChar') then
      local kind = xml.attr(child, 'fldCharType')
      if kind == 'begin' then
        stack[#stack + 1] = {instruction='', separated=false}
      elseif kind == 'separate' and stack[#stack] then
        stack[#stack].separated = true
      elseif kind == 'end' and stack[#stack] then
        table.remove(stack)
      end
    elseif xml.is(child, 'instrText') and stack[#stack] and not stack[#stack].separated then
      stack[#stack].instruction = stack[#stack].instruction .. xml.decode(table.concat(child.children))
      local upper = stack[#stack].instruction:upper()
      if upper:find('ZOTERO_BIBL', 1, true) or upper:find('CSL_BIBLIOGRAPHY', 1, true) then
        found = true
      end
    end
  end)
  return found
end

--- Resolve a paragraph property through its style ancestry and document defaults.
local function property(paragraph, name, styles)
  local props = xml.child(paragraph, 'pPr')
  local direct = xml.child(props, name)
  if direct then return direct end
  local style_node = xml.child(props, 'pStyle')
  local style = style_node and styles[xml.attr(style_node, 'val')] or styles.default
  local seen = {}
  while style and not seen[style] do
    seen[style] = true
    local value = xml.child(xml.child(style, 'pPr'), name)
    if value then return value end
    local parent = xml.child(style, 'basedOn')
    style = parent and styles[xml.attr(parent, 'val')] or nil
  end
  return xml.child(styles.defaults, name)
end

--- Read the first paragraph's alignment for the overall page-story setting.
local function alignment(paragraph, styles)
  local node = property(paragraph, 'jc', styles)
  local value = node and xml.attr(node, 'val') or 'left'
  value = ({start='left', ['end']='right', both='justify'})[value] or value
  if not ({left=true, center=true, right=true, justify=true, distribute=true})[value] then
    io.stderr:write('[convert] Unsupported page-story paragraph alignment ', value, '; using left\n')
    return 'left'
  end
  return value
end

--- Read active section properties in document order, excluding historical revisions.
local function collect_sections(body, rels, entries)
  local result = {}
  for index, node in ipairs(body.children) do
    local props = xml.is(node, 'sectPr') and node
      or (xml.is(node, 'p') and xml.child(xml.child(node, 'pPr'), 'sectPr'))
    if props then
      local type_node, number = xml.child(props, 'type'), xml.child(props, 'pgNumType')
      local kind = type_node and xml.attr(type_node, 'val') or 'nextPage'
      if not ({nextPage=true, continuous=true, oddPage=true, evenPage=true})[kind] then
        io.stderr:write('[convert] Unsupported section start ', kind, '; using nextPage\n')
        kind = 'nextPage'
      end
      local record = {ending=index, kind=kind, stories={}, refs={},
        differentFirstPage=tostring(xml.enabled(xml.child(props, 'titlePg'))),
        format=number and xml.attr(number, 'fmt') or 'decimal'}
      local margins, lines = xml.child(props, 'pgMar'), xml.child(props, 'lnNumType')
      local grid = xml.child(props, 'docGrid')
      local mode = grid and xml.attr(grid, 'type') or 'default'
      local previous = result[#result]
      if mode ~= 'default' and ({lines=true, linesAndChars=true, snapToChars=true})[mode] then
        record.gridType = mode
        local pitch = tonumber(xml.attr(grid, 'linePitch') or '')
        local spacing = tonumber(xml.attr(grid, 'charSpace') or '0')
        if pitch and pitch > 0 then record.gridLinePitch = tostring(pitch / 20) .. 'pt' end
        if spacing then record.gridCharSpacing = ('%.5fpt'):format(spacing / 4096) end
      elseif previous and previous.gridType and previous.gridType ~= 'default' then
        -- Word often disables the cover grid at the first chapter by omitting its type.
        record.gridType = 'default'
      end
      record.margins = {}
      for _, side in ipairs({'top', 'bottom', 'left', 'right'}) do
        local value = margins and tonumber(xml.attr(margins, side))
        if value and value >= 0 then record.margins[side] = tostring(value / 20) .. 'pt' end
      end
      local restart = lines and (xml.attr(lines, 'restart') or 'newPage')
      local count = lines and tonumber(xml.attr(lines, 'countBy') or '0')
      record.lineNumbers = count and count > 0
        and ({continuous='continuous', newPage='restart-page', newSection='restart-section'})[restart] or 'false'
      local size = xml.child(props, 'pgSz')
      record.pageWidth = size and tonumber(xml.attr(size, 'w') or '')
      local svg_mode = os.getenv('PAPPER_CONVERT_SUBFIGURE_SVG')
      if #result == 0 and (svg_mode == '1' or svg_mode == 'all' or svg_mode == 'irregular') then
        local w = record.pageWidth
        local l = margins and tonumber(xml.attr(margins, 'left'))
        local r = margins and tonumber(xml.attr(margins, 'right'))
        if w and l and r and w > l + r then record.figureWidth = (w - l - r) / 20 end
      end
      record.pageStart = number and xml.attr(number, 'start') or nil
      record.pageFormat = fields.page_format(record.format, previous and previous.format)
      for _, story in ipairs({'header', 'footer'}) do
        record.refs[story] = {}
        for _, ref in ipairs(props.children) do
          if xml.is(ref, story .. 'Reference') then
            local rel = rels[xml.attr(ref, 'id')]
            local part = rel and resolve('word/document.xml', xml.attr(rel, 'Target') or '')
            assert(part and entries[part], 'Cannot resolve DOCX ' .. story .. ' reference')
            record.refs[story][xml.attr(ref, 'type') or 'default'] = part
          end
        end
        local distance = margins and tonumber(xml.attr(margins, story))
        if distance then record[story .. 'Distance'] = tostring(distance / 20) .. 'pt' end
      end
      result[#result + 1] = record
    end
  end
  return result
end

--- Resolve a paragraph's Word outline level (1..9) from outlineLvl or built-in Heading styles.
local function heading_level(paragraph, styles)
  local outline_node = property(paragraph, 'outlineLvl', styles)
  local level = outline_node and tonumber(xml.attr(outline_node, 'val'))
  if level and level >= 0 and level < 9 then return level + 1 end
  local style_node = xml.child(xml.child(paragraph, 'pPr'), 'pStyle')
  local style = style_node and styles[xml.attr(style_node, 'val')] or nil
  local seen = {}
  while style and not seen[style] do
    seen[style] = true
    local name_node = xml.child(style, 'name')
    local name = name_node and xml.attr(name_node, 'val') or ''
    local matched = name:lower():match('^heading%s+([1-9])$') or name:match('^标题%s*([1-9])$')
    if matched then return tonumber(matched) end
    local parent = xml.child(style, 'basedOn')
    style = parent and styles[xml.attr(parent, 'val')] or nil
  end
  return nil
end

--- Record centered alignment in papperSettings.docxStyle when every non-empty heading at a level is centered.
local function import_heading_alignments(meta, body, styles)
  local counts, centered = {}, {}
  for _, paragraph in ipairs(body.children) do
    if xml.is(paragraph, 'p') and xml.text(paragraph):match('%S') then
      local level = heading_level(paragraph, styles)
      if level then
        counts[level] = (counts[level] or 0) + 1
        local jc = property(paragraph, 'jc', styles)
        if jc and xml.attr(jc, 'val') == 'center' then
          centered[level] = (centered[level] or 0) + 1
        end
      end
    end
  end
  local lang = meta.lang and pandoc.utils.stringify(meta.lang):lower() or ''
  local prefix = lang:match('^zh') and '标题 ' or 'Heading '
  local docx_style = nil
  for level = 1, 9 do
    if counts[level] and counts[level] > 0 and centered[level] == counts[level] then
      if not docx_style then
        local settings = meta.papperSettings or {}
        docx_style = settings.docxStyle or {}
        settings.docxStyle = docx_style
        meta.papperSettings = pandoc.MetaMap(settings)
      end
      local style_name = prefix .. tostring(level)
      local entry = docx_style[style_name] or {}
      entry.alignment = pandoc.MetaString('center')
      docx_style[style_name] = pandoc.MetaMap(entry)
    end
  end
  if docx_style then
    meta.papperSettings.docxStyle = pandoc.MetaMap(docx_style)
  end
end

--- Put document defaults in YAML and retain changes at later section boundaries.
local function import_page_settings(meta, sections)
  local settings = meta.papperSettings or {}
  local first = sections[1]
  if next(first.margins) then settings.docxPageMargins = pandoc.MetaMap(first.margins) end
  -- A global page width cannot express a mixture of portrait and landscape sections.
  local width = first.pageWidth
  for _, section in ipairs(sections) do
    if section.pageWidth ~= width then width = nil; break end
  end
  if width and width > 0 then settings.docxPageWidth = ('%gpt'):format(width / 20) end
  settings.docxShowLineNumbers = first.lineNumbers ~= 'false' and first.lineNumbers or false
  meta.papperSettings = pandoc.MetaMap(settings)
  for index = #sections, 2, -1 do
    local section, previous = sections[index], sections[index - 1]
    for side, value in pairs(section.margins) do
      if value ~= previous.margins[side] then
        section['margin' .. side:sub(1, 1):upper() .. side:sub(2)] = value
      end
    end
    if section.lineNumbers == previous.lineNumbers then section.lineNumbers = nil end
  end
  first.lineNumbers = nil
end

--- Insert a marker run after paragraph properties, keeping it outside hyperlinks.
local function insert_marker(paragraph, token)
  local text = xml.word(paragraph, 't', {token})
  local run = xml.word(paragraph, 'r', {text})
  local index = xml.is(paragraph.children[1], 'pPr') and 2 or 1
  table.insert(paragraph.children, index, run)
end

--- Create a standalone marker paragraph using the document's Word prefix.
local function marker_paragraph(context, token)
  local paragraph = xml.word(context, 'p')
  insert_marker(paragraph, token)
  return paragraph
end

--- Capture paragraph borders and body/note page breaks before Pandoc reads them.
local function prepare_paragraphs(root, styles, marker, page_breaks)
  local border_count = 0
  xml.walk(root, function(node)
    if page_breaks and xml.is(node, 'br') and xml.attr(node, 'type') == 'page' then
      node.name = node.name:gsub('br$', 't')
      node.attrs, node.children, node.dirty = {}, {marker({inline='[]{t="pageBreak"}'})}, true
    elseif xml.is(node, 'p') then
      if borders.prepare(node, insert_marker, marker) then border_count = border_count + 1 end
      if page_breaks and xml.enabled(property(node, 'pageBreakBefore', styles)) then
        insert_marker(node, marker({inline='[]{t="pageBreak"}'}))
      end
    end
  end)
  return border_count
end

--- Split markers out of merged Str nodes without changing surrounding punctuation or emphasis.
local function recover_markers(document, prefix, records)
  document = document:walk({Str=function(str)
    if not str.text:find(prefix, 1, true) then return nil end
    local result, position = pandoc.Inlines {}, 1
    while true do
      local first, last = str.text:find(prefix .. '%d+END', position)
      if not first then break end
      if first > position then result:insert(pandoc.Str(str.text:sub(position, first - 1))) end
      local token = str.text:sub(first, last)
      local record = records[token]
      if record and record.secId then
        if record.before ~= '' then result:insert(pandoc.Str(record.before)) end
        result:insert(pandoc.RawInline('markdown', '[-@' .. record.secId .. ']'))
        if record.after ~= '' then result:insert(pandoc.Str(record.after)) end
      elseif record and record.sequence then
        -- Keep the proof of a Word SEQ on its digits, including inside a layout table.
        result:insert(pandoc.Span({pandoc.Str(record.result)},
          pandoc.Attr('', {'papper-word-seq'}, {kind=record.sequence})))
      elseif record and (record.cover or record.layoutTable) then
        result:insert(pandoc.Span({}, pandoc.Attr(token, {'papper-cover-format'})))
      elseif record and (record.visio or record.imageGap) then
        result:insert(pandoc.Span({}, pandoc.Attr(token, {'papper-picture-source'})))
      elseif record and record.inline then
        result:insert(pandoc.RawInline('markdown', record.inline))
      elseif record and record.link then
        result:insert(pandoc.Link({pandoc.Str(record.result)}, record.link))
      elseif record and record.border then
        result:insert(pandoc.Span({}, pandoc.Attr('', {borders.marker_class}, record.border)))
      elseif record and record.manualTocEntry then
        result:insert(pandoc.Span({}, pandoc.Attr(token, {'papper-manual-toc-entry'})))
      elseif record and record.manualTocTab then
        result:insert(pandoc.Span({}, pandoc.Attr('', {'papper-manual-toc-tab'})))
      else
        result:insert(pandoc.Str(token))
      end
      position = last + 1
    end
    if position <= #str.text then result:insert(pandoc.Str(str.text:sub(position))) end
    return result
  end})
  --- Restore block boundaries only after inline fields have been recovered.
  local function paragraph(para)
    local token = pandoc.utils.stringify(para)
    if records[token] and records[token].section then return pandoc.RawBlock('markdown', token) end
    if records[token] and records[token].refs then return pandoc.Div({}, pandoc.Attr('refs')) end
    return para
  end
  return document:walk({Para=paragraph, Plain=paragraph})
end

--- Reread DOCX imports when fields, pagination, or page stories need recovery.
function Pandoc(document)
  local source = PANDOC_STATE.input_files[1]
  if not source or not source:lower():match('%.docx$') then return nil end
  local original = pandoc.zip.Archive(pandoc.system.read_file(source, true))
  local entries, prefix = {}, 'PAPPERLAYOUT'
  for _, entry in ipairs(original.entries) do entries[entry.path] = entry:contents() end
  -- Avoid interpreting authored text as a marker, even in an imported story or note.
  local all_xml = {}
  for name, text in pairs(entries) do if name:match('%.xml$') then all_xml[#all_xml + 1] = text end end
  local authored = table.concat(all_xml)
  while authored:find(prefix, 1, true) do prefix = prefix .. 'X' end
  local records, serial = {}, 0
  --- Allocate markers shared by the preparation and final serialization passes.
  local function marker(record)
    serial = serial + 1
    local token = prefix .. serial .. 'END'
    records[token] = record
    return token
  end
  local root = xml.parse(assert(entries['word/document.xml'], 'DOCX document part is missing'))
  local body = assert(xml.child(root, 'body'), 'DOCX document body is missing')
  local rels = relationships('word/document.xml', entries)
  local sections = collect_sections(body, rels, entries)
  if #sections == 0 then return nil end
  if sections[1].figureWidth then
    document.meta['papper-subfigure-width'] = tostring(sections[1].figureWidth)
    sections[1].figureWidth = nil
  end
  local styles = styles_from(entries['word/styles.xml'])
  local image_count = images.mark_visio(body, entries, rels, resolve, marker)
  local section_styles = collect_section_style_texts(body, sections, styles, heading_level, document)
  import_page_settings(document.meta, sections)
  import_heading_alignments(document.meta, body, styles)
  toc_styles.import_headings(document.meta, body, styles, entries, styles_from, spacing.resolve, heading_level)
  -- Bind blank lines to individual occurrences, even if two figures reuse one file.
  spacing.import(document.meta, body, styles, function(picture, blank)
    insert_marker(picture, marker({imageGap=cover.blank_spacing(blank, styles, property)}))
    image_count = image_count + 1
  end)
  local baselines = reuse.baselines(document.meta, styles_from)
  local covers = {}
  cover.mark(body, sections, styles, property, heading_level, insert_marker, function(record)
    covers[#covers+1] = record
    return marker(record)
  end, baselines)
  local direct_count, generated = reuse.collect(document.meta, body, styles, property, heading_level, covers, insert_marker, marker, baselines)
  local numbered = outline.import(document.meta, body, entries['word/numbering.xml'], function(paragraph, name)
    return property(paragraph, name, styles)
  end)
  local references = {}
  local heading_bookmarks = heading_refs.bookmarks(body, function(paragraph)
    return heading_level(paragraph, styles)
  end)
  local sequence_count = 0
  --- Retain decimal sequence results separately from typed numbers, e.g. 图 2‑{SEQ 图}.
  local function recover_reference(record)
    return (document.meta['papper-fuzzy-crossrefs'] and fields.sequence(record))
      or heading_refs.reference(record, heading_bookmarks)
  end

  --- Only page fields contribute to the layout manifest.
  local function body_field_marker(fragment)
    if type(fragment) == 'table' and fragment.sequence then
      sequence_count = sequence_count + 1
      return marker(fragment)
    elseif type(fragment) == 'table' then
      references[#references + 1] = fragment
      return marker(fragment)
    end
    return marker({inline=fragment})
  end
  local settings = entries['word/settings.xml'] and xml.parse(entries['word/settings.xml'])
  local balance = xml.child(xml.child(settings, 'compat'), 'balanceSingleByteDoubleByteWidth')
  for _, section in ipairs(sections) do
    -- Do not impose East Asian compatibility defaults on a standalone equation or prose import.
    if balance and (section.gridType == 'linesAndChars' or section.gridType == 'snapToChars') then
      document.meta.papperSettings.docxBalanceCharacterWidths = xml.enabled(balance)
      break
    end
  end
  local even = settings and xml.enabled(xml.child(settings, 'evenAndOddHeaders')) or false
  local manifest = {records=records, sections=sections, stories={}, globals={}}
  local appended, inherited, cache, style_targets = {}, {header={}, footer={}}, {}, {}
  local document_rels = xml.parse(assert(entries['word/_rels/document.xml.rels'], 'DOCX relationships are missing'))
  local relation_serial = 0
  local had_story = false

  --- Resolve a non-Heading STYLEREF target in a section, inheriting from earlier sections like Word.
  local function resolve_section_style(section_index, key)
    if section_styles[section_index].own[key] then return section_styles[section_index].own[key] end
    if section_index > 1 then return section_styles[section_index - 1].inherited[key] end
    return nil
  end

  --- Build a stable cache suffix for the resolved non-Heading STYLEREF values in a section.
  local function style_signature(section_index, targets)
    local parts = {}
    local section = section_styles[section_index]
    for _, key in ipairs(targets) do
      local level = section.levels[key]
      local mapped = level and section.counts[level] == 1 and level or ''
      parts[#parts + 1] = key .. ':' .. mapped .. '=' .. (resolve_section_style(section_index, key) or '')
    end
    return table.concat(parts, '\0')
  end

  --- Reuse a linked story unless its resolved custom STYLEREF text changes.
  local function import_story(part, section_index)
    if not part then return false end
    local known_targets = style_targets[part]
    local cache_key = known_targets and (part .. ':' .. style_signature(section_index, known_targets)) or part
    if cache[cache_key] then return cache[cache_key] end
    local story = xml.parse(entries[part])
    local base_alignment = 'left'
    for _, child in ipairs(story.children) do
      if xml.is(child, 'p') then base_alignment = alignment(child, styles); break end
    end
    -- Import content without local formatting blocks; overall story settings
    -- support left/center/right, so other paragraph alignments fall back to left.
    if base_alignment ~= 'left' and base_alignment ~= 'center' and base_alignment ~= 'right' then base_alignment = 'left' end
    local story_rels, mapped = relationships(part, entries), {}
    for id, relation in pairs(story_rels) do
      repeat relation_serial = relation_serial + 1 until not rels['rIdPapperLayout' .. relation_serial]
      local new_id = 'rIdPapperLayout' .. relation_serial
      xml.set(relation, 'Id', new_id)
      for prefix_name, uri in pairs(relation.ns) do
        xml.set(relation, prefix_name == '' and 'xmlns' or 'xmlns:' .. prefix_name, uri)
      end
      if xml.attr(relation, 'TargetMode') ~= 'External' then
        xml.set(relation, 'Target', '/' .. resolve(part, xml.attr(relation, 'Target')))
      end
      document_rels.children[#document_rels.children + 1] = relation
      mapped[id], rels[new_id] = new_id, relation
    end
    xml.walk(story, function(node)
      for name, value in pairs(node.attrs) do
        local attr_prefix = name:match('^(.-):')
        if attr_prefix and node.ns[attr_prefix] == R and mapped[value] then xml.set(node, name, mapped[value]) end
      end
    end)
    local used_targets, seen_targets = {}, {}
    --- Preserve portable STYLEREF fields; resolve custom-style targets per section before caching.
    local function recover_style_ref(record)
      local command, argument = record.instruction:match('^%s*(%a+)%s+(.+)$')
      if not command or command:upper() ~= 'STYLEREF' then return end
      local target, switches = argument:match('^"([^"]+)"(.*)$')
      if not target then target, switches = argument:match('^(%S+)(.*)$') end
      local level = target and (target:match('^[1-9]$') or target:lower():match('^heading%s+([1-9])$')
        or target:match('^标题%s*([1-9])$'))
      local needs_number = switches and switches:match('\\[nrwNRW]%f[%W]')
      if level and (not needs_number or numbered) then
        -- A numeric style identifier resolves in Word regardless of its display language.
        record.instruction = 'STYLEREF ' .. level .. switches
        if needs_number then document.meta.papperSettings.docxNativeCrossref = true end
        return
      end
      local resolved = record.result
      if target then
        local key = target:lower()
        if not seen_targets[key] then
          seen_targets[key] = true
          used_targets[#used_targets + 1] = key
        end
        -- Shared headers only cache one section's snapshot in XML; prefer the active section's heading.
        resolved = resolve_section_style(section_index, key) or record.result
        local section = section_styles[section_index]
        local mapped = section.levels[key]
        -- A heading-derived style can disappear on rebuild while the actual heading survives.
        -- Never broaden a custom search to all headings if it would select another title.
        if mapped and section.counts[mapped] == 1 and not needs_number
          and not switches:match('\\%a') then
          record.instruction = 'STYLEREF ' .. mapped .. switches
          record.result = resolved
          return
        end
      end
      -- Convert does not import arbitrary Word styles, so their STYLEREF targets
      -- would disappear on rebuild and Word would replace the cached title with an error.
      return pandoc.write(pandoc.Pandoc({pandoc.Para {pandoc.Str(resolved)}}),
        'markdown-smart', {wrap_text='none'}):gsub('\n+$', ''), true
    end
    story = fields.prepare(story, true, function(fragment) return marker({inline=fragment}) end,
      nil, recover_style_ref)
    prepare_paragraphs(story, styles, marker, false)
    if #used_targets > 0 then
      table.sort(used_targets)
      style_targets[part] = used_targets
      cache_key = part .. ':' .. style_signature(section_index, used_targets)
    end
    local id = tostring(#manifest.stories + 1)
    local begin_token, end_token = marker({storyBegin=id}), marker({storyEnd=id})
    manifest.stories[#manifest.stories + 1] = {beginToken=begin_token, endToken=end_token, alignment=base_alignment}
    appended[#appended + 1] = marker_paragraph(body, begin_token)
    for _, child in ipairs(story.children) do
      if type(child) == 'table' then
        -- Namespace bindings inherited from a header/footer root must travel
        -- with the content when it is read as a temporary body story.
        for name, value in pairs(story.attrs) do
          if name == 'xmlns' or name:match('^xmlns:') then xml.set(child, name, value) end
        end
      end
      appended[#appended + 1] = child
    end
    appended[#appended + 1] = marker_paragraph(body, end_token)
    cache[cache_key], had_story = id, true
    return id
  end

  local previous_first = false
  local effective = {header={}, footer={}}
  for index, section in ipairs(sections) do
    -- A fixed even header can silently show the previous title after pagination changes.
    local prior = section_styles[index - 1]
    local current = section_styles[index]
    local part = inherited.header.even
    if even and part and not section.refs.header.even and prior and prior.title and current.title then
      local text = xml.text(xml.parse(entries[part])):gsub('%s+', '')
      if not entries[part]:match('instrText') and not entries[part]:match('fldSimple')
        and text == prior.title:gsub('%s+', '') and text ~= current.title:gsub('%s+', '') then
        io.stderr:write(('[convert] Section %d (%s) inherits fixed even-page header "%s"; review after pagination\n')
          :format(index, current.title, text))
      end
    end
    for _, kind in ipairs({'header', 'footer'}) do
      local refs = section.refs[kind]
      for variant, part in pairs(refs) do inherited[kind][variant] = part end
      if index == 1 then
        manifest.globals[kind] = import_story(inherited[kind].default, index)
        effective[kind].default = manifest.globals[kind]
      elseif refs.default then
        section.stories[kind .. 'Default'] = import_story(refs.default, index)
      end
      if even and (index == 1 or refs.even) then
        section.stories[kind .. 'Even'] = import_story(inherited[kind].even, index)
      end
      if section.differentFirstPage == 'true' and (index == 1 or not previous_first or refs.first) then
        section.stories[kind .. 'First'] = import_story(inherited[kind].first, index)
      end
      -- Word resolves PAGE in each section without needing an independent header or footer.
      if index > 1 then
        for variant, suffix in pairs({default='Default', even='Even', first='First'}) do
          local part = inherited[kind][variant]
          if part and style_targets[part]
            and (variant == 'default' or (variant == 'even' and even) or (variant == 'first' and section.differentFirstPage == 'true')) then
            local id = import_story(part, index)
            if id ~= effective[kind][variant] then section.stories[kind .. suffix] = id end
          end
        end
      end
      for variant, suffix in pairs({default='Default', even='Even', first='First'}) do
        local id = section.stories[kind .. suffix]
        if id ~= nil then effective[kind][variant] = id end
      end
    end
    previous_first = section.differentFirstPage == 'true'
  end

  local rewritten, section_index, border_count, refs_count, xml_changed = {}, 1, 0, 0, false
  local table_count = 0
  -- Detect whole directories before per-paragraph field recovery unwraps simple fields.
  local depth = toc.find(body.children)
  local manual_depth = toc.find_manual(body.children, styles)
  if math.max(depth, manual_depth) > 0 then
    toc_styles.import(document.meta, math.max(depth, manual_depth), styles, entries, styles_from, spacing.resolve)
  end
  for index, node in ipairs(body.children) do
    if type(node) == 'table' and not xml.is(node, 'sectPr') then
      if starts_zotero_bibliography(node) then
        -- Preserve bibliography placement before Pandoc's docx+citations strips ZOTERO_BIBL.
        refs_count = refs_count + 1
        rewritten[#rewritten + 1] = marker_paragraph(body, marker({refs=true}))
      end
      if not node._manualTocEntry then
        local did_unwrap
        node, did_unwrap = fields.prepare(node, false, body_field_marker, recover_reference)
        if did_unwrap then xml_changed = true end
      end
      border_count = border_count + prepare_paragraphs(node, styles, marker, true)
      if xml.is(node, 'tbl') and not node.coverLayout then
        tables.mark(node, styles, property, function(info)
          table_count = table_count + 1
          return marker_paragraph(body, marker({tableLayout=info}))
        end)
      end
    end
    rewritten[#rewritten + 1] = node
    if section_index < #sections and index == sections[section_index].ending then
      section_index = section_index + 1
      rewritten[#rewritten + 1] = marker_paragraph(body, marker({section=section_index}))
    end
  end
  for _, kind in ipairs({'footnote', 'endnote'}) do
    local part = 'word/' .. kind .. 's.xml'
    if entries[part] then
      local notes = xml.parse(entries[part])
      for index, note in ipairs(notes.children) do
        if xml.is(note, kind) then
          local did_unwrap
          notes.children[index], did_unwrap = fields.prepare(note, false, body_field_marker, recover_reference)
          if did_unwrap then xml_changed = true end
        end
      end
      border_count = border_count + prepare_paragraphs(notes, styles, marker, true)
      entries[part] = xml.write(notes)
    end
  end
  local first = sections[1]
  manifest.initial = had_story or #sections > 1 or first.pageStart ~= nil or first.pageFormat ~= nil
    or first.differentFirstPage == 'true' or first.gridType == 'linesAndChars' or first.gridType == 'snapToChars'
  local has_layout = manifest.initial or serial > #references + border_count + refs_count + sequence_count + image_count + table_count + direct_count
  -- Directory-only imports must not override the manuscript's default page stories.
  local before_toc = serial
  local manual_probe
  rewritten = toc.mark(rewritten, function(record) return marker_paragraph(body, marker(record)) end)
  local has_toc = serial > before_toc
  local before_manual_toc = serial
  rewritten, manual_probe = toc.mark_manual(rewritten, body, marker, insert_marker,
    function(record) return marker_paragraph(body, marker(record)) end)
  local has_manual_toc = serial > before_manual_toc
  if serial == 0 and not manifest.initial and not xml_changed then return document end
  if has_layout then manifest.emptyToken = marker({empty=true}) end
  local initial_token = manifest.initial and marker({section=1}) or nil
  if manual_probe then appended[#appended + 1] = manual_probe end
  if #references > 0 then appended[#appended + 1] = heading_refs.probe(body, references, marker) end
  -- Insert before the final sectPr rather than the last XML token: pretty
  -- printed packages can end their body with whitespace after that element.
  local combined, inserted = {}, false
  for _, node in ipairs(rewritten) do
    if xml.is(node, 'sectPr') then
      for _, story_node in ipairs(appended) do combined[#combined + 1] = story_node end
      inserted = true
    end
    combined[#combined + 1] = node
  end
  assert(inserted, 'DOCX final section properties are missing')
  body.children = combined
  entries['word/document.xml'], entries['word/_rels/document.xml.rels'] = xml.write(root), xml.write(document_rels)
  local zip_entries = {}
  for _, entry in ipairs(original.entries) do
    zip_entries[#zip_entries + 1] = pandoc.zip.Entry(entry.path, entries[entry.path], entry.modtime)
  end
  -- Layout recovery rereads the package; keep citation parsing enabled here too,
  -- otherwise restored page breaks turn citation fields back into formatted text.
  local parsed = pandoc.read(pandoc.zip.Archive(zip_entries):bytestring(), 'docx+citations', PANDOC_READER_OPTIONS)
  if table_count > 0 then parsed = tables.restore(parsed, records) end
  for name, value in pairs(document.meta) do parsed.meta[name] = value end
  if #references > 0 then parsed = heading_refs.resolve(parsed, references) end
  -- A leading Word paragraph marker interrupts Pandoc's Title/Author metadata
  -- recognition and duplicates that text in the body. Insert initial settings
  -- into the AST after the reader has extracted its normal metadata instead.
  if initial_token then parsed.blocks:insert(1, pandoc.Para {pandoc.Str(initial_token)}) end
  parsed = recover_markers(parsed, prefix, records)
  if image_count > 0 then parsed = images.restore(parsed, records, entries) end
  if #covers > 0 or direct_count > 0 then
    parsed = cover.restore(parsed, records)
    parsed.blocks = reuse.merge(parsed.blocks, generated)
  elseif next(generated) then
    parsed.blocks = reuse.merge(parsed.blocks, generated)
  end
  if has_toc then parsed.blocks = toc.restore(parsed.blocks, records) end
  if has_manual_toc then parsed = toc.restore_manual(parsed, records) end
  if has_layout then parsed.meta['papper-convert-layout'] = pandoc.MetaString(pandoc.json.encode(manifest)) end
  return parsed
end
