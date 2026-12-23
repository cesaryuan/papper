-- Import local typography on leading title sheets and standalone declaration/statement
-- sheets (e.g. copyright/originality declarations with centered subheadings, intentional
-- blank lines, and right-aligned signature lines), leaving ordinary prose editable.
-- For example, a centered 24 pt line after three empty Word paragraphs becomes a
-- formatted Markdown Div with a single paragraphSpacing.before attribute.
local xml = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_xml.lua'})
local cover = {}
local names = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_names.lua'})

--- Read an optional Word property including namespaced attributes.
local function attr(node, key)
  if node then return xml.attr(node, key or 'val') end
end

--- Format point measurements to the precision of a Word twip.
local function pt(points)
  return ('%.2f'):format(points):gsub('%.?0+$', '') .. 'pt'
end

--- Resolve the first text run through paragraph styles and document defaults.
local function typography(p, styles)
  local props = xml.child(p, 'pPr')
  local style = styles[attr(xml.child(props, 'pStyle'))] or styles.default
  local size, chinese, western
  --- A run can override one font slot while leaving the others inherited.
  local function read(run)
    local fonts = xml.child(run, 'rFonts')
    size = size or attr(xml.child(run, 'sz'))
    chinese = chinese or attr(fonts, 'eastAsia')
    western = western or attr(fonts, 'ascii') or attr(fonts, 'hAnsi')
  end
  local visible = false
  for _, run in ipairs(p.children) do
    if xml.is(run, 'r') and xml.text(run):find('%S') then
      read(xml.child(run,'rPr'))
      visible = true
      break
    end
  end
  if not visible then read(xml.child(props, 'rPr')) end
  local seen = {}
  while style and not seen[style] do
    seen[style] = true
    read(xml.child(style, 'rPr'))
    style = styles[attr(xml.child(style,'basedOn'))]
  end
  read(styles.run_defaults)
  return (tonumber(size) or 22)/2, chinese, western
end

--- Estimate empty line advances before Pandoc discards them. A Word line grid
--- rounds the natural line height up to the next multiple of its pitch.
local function paragraph(p, styles, property, pitch, in_cell, keep_indent)
  local size, chinese, western = typography(p, styles)
  local spacing = property(p, 'spacing', styles)
  local rule = attr(spacing, 'lineRule') or 'auto'
  local line = tonumber(attr(spacing, 'line') or '') or 240
  local before = (tonumber(attr(spacing, 'before') or '') or 0)/20
  local after = (tonumber(attr(spacing, 'after') or '') or 0)/20
  -- Empty lines typed with a CJK font still use its full line box.
  local cjk = xml.text(p):find('[\128-\255]') or (western and western:find('[\128-\255]'))
  local natural = size * (cjk and 1.29 or 1.15)
  local grid = property(p, 'snapToGrid', styles)
  if pitch and pitch > 0 and (not grid or xml.enabled(grid)) then
    natural = math.ceil(natural / pitch) * pitch
  end
  local height = rule == 'auto' and natural * line / 240 or line / 20
  if rule == 'atLeast' then height = math.max(natural, height) end
  local align = attr(property(p, 'jc', styles)) or 'left'
  local attrs = {alignment=({both='justify', start='left', ['end']='right',center='center',
    distribute='distribute',right='right'})[align] or 'left',fontSize=pt(size),lineSpacing=pt(height)}
  if chinese then attrs['fontFamily.chinese'] = chinese end
  if western then attrs['fontFamily.western'] = western end
  if in_cell then
    -- The build template adds space around Table Text even on borderless grids.
    attrs['paragraphSpacing.before'], attrs['paragraphSpacing.after'] = pt(before), pt(after)
  elseif keep_indent then
    local indent = property(p, 'ind', styles)
    local chars = tonumber(attr(indent, 'firstLineChars') or '')
    attrs.firstLineIndentChars = chars and chars > 0 and tostring(chars / 100) or '0'
  else
    attrs.firstLineIndentChars = '0'
  end
  return attrs, height, before, after
end

--- Remove left indentation on centered/right-aligned lines so Pandoc never turns them into BlockQuotes.
local function strip_left_indent(p)
  local ind = xml.child(xml.child(p, 'pPr'), 'ind')
  if not ind then return end
  local changed = false
  for key in pairs(ind.attrs) do
    local local_name = key:match('([^:]+)$')
    if local_name == 'left' or local_name == 'leftChars' then
      ind.attrs[key], changed = nil, true
    end
  end
  if changed then ind.dirty = true end
end

--- Convert runs of two or more ASCII spaces into non-breaking spaces so signature gaps survive Markdown.
local function preserve_multi_spaces(p)
  local texts, combined = {}, {}
  for _, run in ipairs(p.children) do
    if xml.is(run, 'r') then
      for _, child in ipairs(run.children) do
        if xml.is(child, 't') then
          local parts = {}
          for _, item in ipairs(child.children) do
            if type(item) == 'string' then parts[#parts + 1] = xml.decode(item) end
          end
          local raw = table.concat(parts)
          texts[#texts + 1] = {node=child, text=raw}
          combined[#combined + 1] = raw
        end
      end
    end
  end
  local full = table.concat(combined)
  if not full:find('  ', 1, true) then return end
  local nbsp_mask = {}
  local pos = 1
  while true do
    local first, last = full:find('  +', pos)
    if not first then break end
    for i = first, last do nbsp_mask[i] = true end
    pos = last + 1
  end
  local offset = 0
  for _, entry in ipairs(texts) do
    local raw = entry.text
    local changed, out = false, {}
    for i = 1, #raw do
      if nbsp_mask[offset + i] then
        out[i], changed = '\194\160', true
      else
        out[i] = raw:sub(i, i)
      end
    end
    offset = offset + #raw
    if changed then
      entry.node.children = {xml.escape(table.concat(out))}
      xml.set(entry.node, 'xml:space', 'preserve')
    end
  end
end

--- Reuse the title sheet estimate for a blank line inside a picture cell.
function cover.blank_spacing(p, styles, property)
  local _, height, before, after = paragraph(p, styles, property)
  return pt(before + height + after)
end

--- Restrict layout recovery to borderless text grids without merged or nested cells.
local function layout_table(tbl, styles)
  local props = xml.child(tbl, 'tblPr')
  local style = styles[attr(xml.child(props, 'tblStyle'))]
  local edges = xml.child(props, 'tblBorders') or xml.child(xml.child(style,'tblPr'), 'tblBorders')
  if edges then
    for _, edge in ipairs(edges.children) do
      if type(edge)=='table' and attr(edge) ~= 'none' and attr(edge) ~= 'nil' then return end
    end
  end
  local grid = xml.child(tbl, 'tblGrid')
  if not grid then return end
  local widths = {}
  for _, col in ipairs(grid.children) do
    if xml.is(col,'gridCol') then
      local width = tonumber(attr(col,'w') or '')
      if not width or width <= 0 then return end
      widths[#widths+1] = pt(width/20)
    end
  end
  local cells, height, variable = {}, nil, false
  for _, row in ipairs(tbl.children) do
    if xml.is(row,'tr') then
      local h = tonumber(attr(xml.child(xml.child(row,'trPr'),'trHeight')) or '')
      if #cells > 0 and h ~= height then variable = true end
      height = h
      local count = 0
      for _, cell in ipairs(row.children) do
        if xml.is(cell,'tc') then
          local pr = xml.child(cell, 'tcPr')
          local p = xml.child(cell,'p')
          if not p or xml.child(cell,'tbl') or xml.child(pr,'vMerge') or xml.child(pr,'gridSpan')
            or xml.child(pr,'tcBorders') then return end
          cells[#cells+1], count = p, count+1
        end
      end
      if count ~= #widths then return end
    end
  end
  local attrs = {['custom-style']='TableNoBorder',autofit='fixed',
    column_widths=table.concat(widths,','),alignment=attr(xml.child(props,'jc')) or 'left'}
  if height and not variable then attrs.row_height = pt(height/20) end
  local margins = xml.child(props,'tblCellMar')
  for _, side in ipairs({'left','right','top','bottom'}) do
    local value = tonumber(attr(xml.child(margins, side), 'w') or '')
    if value then attrs['cell_margin_' .. side] = pt(value/20) end
  end
  return attrs, cells
end

--- Recover standalone statement/declaration sheets (e.g. originality declarations)
--- that begin with one unnumbered Level-1 heading and use blank paragraphs plus
--- centered subheadings or right-aligned signature lines for page layout.
local function mark_statement_sheets(body, sections, styles, property, heading_level, insert_marker, marker, first_index)
  for index = first_index, #sections do
    local section = sections[index]
    local sec_start = index == 1 and 1 or sections[index - 1].ending + 1
    if section.kind == 'continuous' or (index < #sections and sections[index + 1].kind == 'continuous') then
      goto next_section
    end
    local last = body.children[section.ending]
    local sect_props = xml.is(last, 'sectPr') and last or xml.child(xml.child(last, 'pPr'), 'sectPr')
    local grid = xml.child(sect_props, 'docGrid')
    local pitch = attr(grid, 'type') and attr(grid, 'type') ~= 'default' and tonumber(attr(grid, 'linePitch') or '')
    pitch = pitch and pitch / 20 or nil
    local seen_h1, items, blank, gap, styled_layout = false, {}, 0, 0, false
    for i = sec_start, section.ending do
      local node = body.children[i]
      if xml.is(node, 'tbl') then goto next_section end
      if xml.is(node, 'p') then
        local level = heading_level(node, styles)
        local has_text = xml.text(node):find('%S') ~= nil
        if not seen_h1 then
          if not has_text then
            -- Ignore empty paragraphs before the section's leading title.
          elseif level == 1 and not property(node, 'numPr', styles) then
            seen_h1 = true
          else
            goto next_section
          end
        else
          if level or property(node, 'numPr', styles) then goto next_section end
          local unsupported = false
          xml.walk(node, function(v)
            if xml.is(v, 'drawing') or xml.is(v, 'object') or xml.is(v, 'fldChar')
              or xml.is(v, 'br') or xml.is(v, 'pict') then unsupported = true end
          end)
          if unsupported then goto next_section end
          local attrs, height, before, after = paragraph(node, styles, property, pitch, false, true)
          if has_text then
            local sz = tonumber(attrs.fontSize:match('^[%d.]+')) or 0
            if (attrs.alignment == 'center' and sz >= 14) or attrs.alignment == 'right' then
              styled_layout = true
            end
            attrs['paragraphSpacing.before'], attrs['paragraphSpacing.after'] = pt(before + gap), pt(after)
            items[#items + 1], gap = {p=node, attrs=attrs}, 0
          else
            blank, gap = blank + 1, gap + before + height + after
          end
        end
      end
    end
    if seen_h1 and styled_layout and blank >= 3 and #items >= 2 and #items <= 20 then
      for _, item in ipairs(items) do
        item.p.coverLayout = true
        if item.attrs.alignment == 'right' or item.attrs.alignment == 'center' then
          strip_left_indent(item.p)
        end
        preserve_multi_spaces(item.p)
        insert_marker(item.p, marker({cover=item.attrs}))
      end
    end
    ::next_section::
  end
end

--- Look for isolated, spacious title sheets before the first heading, regardless of language.
function cover.mark(body, sections, styles, property, heading_level, insert_marker, marker)
  local start, next_section = 1, 1
  for index, section in ipairs(sections) do
    next_section = index
    if index == #sections or sections[index+1].kind == 'continuous' then break end
    local last = body.children[section.ending]
    local props = xml.child(xml.child(last,'pPr'),'sectPr')
    local grid = xml.child(props,'docGrid')
    local pitch = attr(grid,'type') and attr(grid,'type') ~= 'default' and tonumber(attr(grid,'linePitch') or '')
    pitch = pitch and pitch/20 or nil
    local items, blank, large, gap, previous = {}, 0, 0, 0, nil
    for i = start, section.ending do
      local node = body.children[i]
      if xml.is(node,'p') then
        if heading_level(node,styles) or xml.child(xml.child(node,'pPr'),'numPr') then
          mark_statement_sheets(body, sections, styles, property, heading_level, insert_marker, marker, index)
          return
        end
        local unsupported = false
        xml.walk(node,function(v)
          if xml.is(v,'drawing') or xml.is(v,'object') or xml.is(v,'fldChar') or xml.is(v,'br')
            or xml.is(v,'pict') then unsupported = true end
        end)
        if unsupported then
          mark_statement_sheets(body, sections, styles, property, heading_level, insert_marker, marker, index)
          return
        end
        local attrs, height, before, after = paragraph(node,styles,property,pitch)
        if xml.text(node):find('%S') then
          if attrs.alignment == 'center' and tonumber(attrs.fontSize:match('^[%d.]+')) >= 16 then large = large + 1 end
          attrs['paragraphSpacing.before'], attrs['paragraphSpacing.after'] = pt(before+gap), pt(after)
          previous = {p=node, attrs=attrs, after=after}
          items[#items+1], gap = previous, 0
        else
          blank, gap = blank+1, gap+before+height+after
        end
      elseif xml.is(node,'tbl') then
        local attrs, cells = layout_table(node,styles)
        if not attrs then
          mark_statement_sheets(body, sections, styles, property, heading_level, insert_marker, marker, index)
          return
        end
        if previous and gap > 0 then previous.attrs['paragraphSpacing.after'] = pt(previous.after+gap) end
        previous, gap = nil, 0
        items[#items+1] = {cells=cells, attrs=attrs, grid=node}
      end
    end
    if large == 0 or blank < 3 or #items > 20 then break end
    for _, item in ipairs(items) do
      if item.p then
        item.p.coverLayout = true
        insert_marker(item.p, marker({cover=item.attrs}))
      else
        -- Cover layouts already supply fixed widths and an attribute-only caption.
        item.grid.coverLayout = true
        local first = true
        for _, p in ipairs(item.cells) do
          if xml.text(p):find('%S') then
            local attrs = paragraph(p,styles,property,pitch,true)
            insert_marker(p,marker({cover=attrs, inCell=true, layoutTable=first and item.attrs or nil}))
            first = false
          end
        end
      end
    end
    start, next_section = section.ending+1, index+1
  end
  mark_statement_sheets(body, sections, styles, property, heading_level, insert_marker, marker, next_section)
end

--- Keep output stable across Lua hash seeds.
local function ordered(attrs)
  local result = {}
  for k,v in pairs(attrs) do result[#result+1] = {k,v} end
  table.sort(result, function(a,b) return a[1] < b[1] end)
  return result
end

--- Materialize only marked paragraphs and table cells using editable Markdown formatting.
function cover.restore(doc, records)
  --- Move the marker onto its enclosing paragraph.
  local function format(p)
    for i, span in ipairs(p.content) do
      if span.t == 'Span' and span.classes:includes('papper-cover-format') then
        local record = records[span.identifier]
        p.content:remove(i)
        return pandoc.Div({pandoc.Para(p.content)}, pandoc.Attr('', {}, ordered(record.cover)))
      end
    end
  end
  return doc:walk({traverse='topdown', Para=format, Plain=format, Table=function(tbl)
    local attrs
    tbl:walk({Span=function(span)
      local record = records[span.identifier]
      if record and record.layoutTable then attrs = record.layoutTable end
    end})
    if not attrs then return end
    -- The Markdown writer drops attributes on captionless grids. Use the same
    -- attribute-only caption accepted for a handwritten, unnumbered table.
    local parts = {}
    for _, pair in ipairs(ordered(attrs)) do
      parts[#parts+1] = (names.table[pair[1]] or pair[1]) .. '="' .. pair[2] .. '"'
    end
    tbl.caption.long = {pandoc.Plain({pandoc.RawInline('markdown','{' .. table.concat(parts,' ') .. '}')})}
    return tbl
  end})
end

return cover
