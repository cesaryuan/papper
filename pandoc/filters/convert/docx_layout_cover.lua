-- Import local typography on leading title sheets and back-matter layout/form/list
-- sheets (e.g. copyright/originality declarations, resumes, and publication lists),
-- leaving core numbered chapters and ordinary long prose clean and editable.
-- Back-matter layout sheets are diffed against the effective Body Text style so only
-- genuinely non-default attributes (such as flush-left/hanging indents or centered
-- subheadings) are emitted.
local xml = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_xml.lua'})
local cover = {}
local names = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_names.lua'})
local reuse = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_reuse.lua'})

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

--- Collapse identical chinese/western font slots into the shorthand fontFamily key.
local function collapse_font_family(attrs)
  local zh, west = attrs['fontFamily.chinese'], attrs['fontFamily.western']
  if zh and west and zh == west then
    attrs.fontFamily = zh
    attrs['fontFamily.chinese'] = nil
    attrs['fontFamily.western'] = nil
  end
  return attrs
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
  -- In table cells, preserve Word's proportional auto line spacing directly (e.g. 1 or 1.5)
  -- instead of approximating different pt heights for CJK vs ASCII text.
  local line_value = (in_cell and rule == 'auto') and ('%g'):format(line / 240) or pt(height)
  local attrs = {alignment=({both='justify', start='left', ['end']='right',center='center',
    distribute='distribute',right='right'})[align] or 'left',fontSize=pt(size),lineSpacing=line_value}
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

--- Convert runs of two or more ASCII spaces into full-width CJK spaces (U+3000, two
--- ASCII spaces per U+3000, keeping a single trailing ASCII space for odd counts) so
--- signature gaps survive Markdown without introducing NBSP markers in Word.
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
  local replace_at, skip = {}, {}
  local pos = 1
  while true do
    local first, last = full:find('  +', pos)
    if not first then break end
    local count = last - first + 1
    replace_at[first] = string.rep('\227\128\128', math.floor(count / 2))
      .. (count % 2 == 1 and ' ' or '')
    for i = first + 1, last do skip[i] = true end
    pos = last + 1
  end
  local offset = 0
  for _, entry in ipairs(texts) do
    local raw = entry.text
    local changed, out = false, {}
    for i = 1, #raw do
      local idx = offset + i
      if replace_at[idx] then
        out[#out + 1], changed = replace_at[idx], true
      elseif skip[idx] then
        changed = true
      else
        out[#out + 1] = raw:sub(i, i)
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
          count = count + 1
          cells[#cells+1] = {p=p, col=count}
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
  return attrs, cells, #widths
end

--- Return true when a table has no visible table, style, or cell borders.
local function table_is_borderless(tbl, styles)
  local function visible(borders)
    if not borders then return false end
    for _, edge in ipairs(borders.children) do
      if type(edge) == 'table' then
        local val = attr(edge)
        if val and val ~= 'none' and val ~= 'nil' then
          local sz = tonumber(attr(edge, 'sz') or '')
          if not sz or sz > 0 then return true end
        end
      end
    end
    return false
  end
  local props = xml.child(tbl, 'tblPr')
  if visible(xml.child(props, 'tblBorders')) then return false end
  local style_node = xml.child(props, 'tblStyle')
  if style_node then
    local id, seen = attr(style_node), {}
    while id do
      local style = styles[id]
      if not style then return false end
      if seen[style] then break end
      seen[style] = true
      if visible(xml.child(xml.child(style, 'tblPr'), 'tblBorders')) then return false end
      for _, child in ipairs(style.children) do
        if xml.is(child, 'tblStylePr') then
          if visible(xml.child(xml.child(child, 'tblPr'), 'tblBorders'))
            or visible(xml.child(xml.child(child, 'tcPr'), 'tcBorders')) then
            return false
          end
        end
      end
      id = attr(xml.child(style, 'basedOn'))
    end
  end
  for _, row in ipairs(tbl.children) do
    if xml.is(row, 'tr') then
      for _, cell in ipairs(row.children) do
        if xml.is(cell, 'tc') and visible(xml.child(xml.child(cell, 'tcPr'), 'tcBorders')) then
          return false
        end
      end
    end
  end
  return true
end

--- Compute editable paragraph properties for back-matter layout sheets, keeping auto
--- line-spacing multipliers and hanging indents so style diffing against Body Text works cleanly.
local function back_matter_paragraph(p, styles, property, pitch)
  local size, chinese, western = typography(p, styles)
  local spacing = property(p, 'spacing', styles)
  local rule = attr(spacing, 'lineRule') or 'auto'
  local line = tonumber(attr(spacing, 'line') or '') or 240
  local before = (tonumber(attr(spacing, 'before') or '') or 0) / 20
  local after = (tonumber(attr(spacing, 'after') or '') or 0) / 20
  local cjk = xml.text(p):find('[\128-\255]') or (western and western:find('[\128-\255]'))
  local natural = size * (cjk and 1.29 or 1.15)
  local grid = property(p, 'snapToGrid', styles)
  if pitch and pitch > 0 and (not grid or xml.enabled(grid)) then
    natural = math.ceil(natural / pitch) * pitch
  end
  local height = rule == 'auto' and natural * line / 240 or line / 20
  if rule == 'atLeast' then height = math.max(natural, height) end
  local align = attr(property(p, 'jc', styles)) or 'left'
  local attrs = {
    alignment = ({both='justify', start='left', ['end']='right', center='center',
      distribute='distribute', right='right'})[align] or 'left',
    fontSize = pt(size),
  }
  if rule == 'exact' and line > 0 then
    attrs.lineSpacing = pt(line / 20)
  elseif rule == 'auto' and line > 0 then
    attrs.lineSpacing = ('%.8g'):format(line / 240)
  end
  if chinese then attrs['fontFamily.chinese'] = chinese end
  if western then attrs['fontFamily.western'] = western end
  local indent = property(p, 'ind', styles)
  local hanging = tonumber(attr(indent, 'hanging') or '') or 0
  local left = tonumber(attr(indent, 'left') or '') or 0
  local flc = tonumber(attr(indent, 'firstLineChars') or '')
  local fl = tonumber(attr(indent, 'firstLine') or '') or 0
  local is_hanging, is_flush = false, false
  if hanging > 0 then
    attrs['indentation.hanging'] = pt(hanging / 20)
    if left > 0 then attrs['indentation.left'] = pt(left / 20) end
    is_hanging = true
  elseif flc ~= nil then
    attrs.firstLineIndentChars = ('%g'):format(flc / 100)
    if flc == 0 then is_flush = true end
  elseif fl > 0 then
    attrs['indentation.firstLine'] = pt(fl / 20)
  else
    attrs.firstLineIndentChars = '0'
  end
  return attrs, height, before, after, is_hanging, is_flush
end

--- Detect whether a section contains a Zotero/CSL bibliography field.
local function has_bibliography_field(body, sec_start, sec_end)
  for i = sec_start, sec_end do
    local node = body.children[i]
    if xml.is(node, 'p') then
      local found = false
      xml.walk(node, function(child)
        if found then return end
        if xml.is(child, 'instrText') then
          local txt = table.concat(child.children):upper()
          if txt:find('ZOTERO_BIBL', 1, true) or txt:find('CSL_BIBLIOGRAPHY', 1, true) then
            found = true
          end
        end
      end)
      if found then return true end
    end
  end
  return false
end

--- Structural zoning: find the last section containing a numbered Level-1 chapter heading
--- so core numbered chapters stay semantic-first while back-matter sheets can be classified.
local function last_numbered_chapter_section(body, sections, styles, property, heading_level)
  local last_numbered = 0
  for index, section in ipairs(sections) do
    local sec_start = index == 1 and 1 or sections[index - 1].ending + 1
    for i = sec_start, section.ending do
      local node = body.children[i]
      if xml.is(node, 'p') and xml.text(node):find('%S')
        and heading_level(node, styles) == 1
        and property(node, 'numPr', styles) ~= nil then
        last_numbered = index
        break
      end
    end
  end
  return last_numbered
end

--- Compute a uniform cell text style diff against Table Text for borderless back-matter grids.
local function uniform_table_cell_style(tbl, styles, property, pitch, table_base)
  local common_key, common_attrs
  for _, row in ipairs(tbl.children) do
    if xml.is(row, 'tr') then
      for _, cell in ipairs(row.children) do
        if xml.is(cell, 'tc') then
          for _, p in ipairs(cell.children) do
            if xml.is(p, 'p') and xml.text(p):find('%S') then
              local attrs, _, before, after = back_matter_paragraph(p, styles, property, pitch)
              -- Keep alignment/indentation out of table text-style; table colspecs own column alignment.
              local cell_attrs = {
                fontSize = attrs.fontSize,
                lineSpacing = attrs.lineSpacing,
                ['fontFamily.chinese'] = attrs['fontFamily.chinese'],
                ['fontFamily.western'] = attrs['fontFamily.western'],
                ['paragraphSpacing.before'] = pt(before),
                ['paragraphSpacing.after'] = pt(after),
              }
              local diffed = reuse.diff(cell_attrs, table_base)
              local keys = {}
              for k in pairs(diffed) do keys[#keys + 1] = k end
              table.sort(keys)
              local parts = {}
              for _, k in ipairs(keys) do parts[#parts + 1] = k .. '=' .. tostring(diffed[k]) end
              local sig = table.concat(parts, '\0')
              if common_key == nil then
                common_key, common_attrs = sig, diffed
              elseif common_key ~= sig then
                return nil
              end
            end
          end
        end
      end
    end
  end
  if common_attrs and next(common_attrs) then return common_attrs end
  return nil
end

--- Recover back-matter layout/form/list sheets (e.g. originality declarations, resumes,
--- and publication lists) after the last numbered chapter, diffing every paragraph
--- against the effective Body Text baseline so ordinary prose stays unwrapped.
local function mark_back_matter_sheets(body, sections, styles, property, heading_level, insert_marker, marker, first_index, baselines)
  local last_numbered = last_numbered_chapter_section(body, sections, styles, property, heading_level)
  local start_index = math.max(first_index, last_numbered + 1)
  local body_base = baselines and baselines['Body Text'] or nil
  local table_base = baselines and baselines['Table Text'] or nil
  for index = start_index, #sections do
    local section = sections[index]
    local sec_start = index == 1 and 1 or sections[index - 1].ending + 1
    if section.kind == 'continuous' or (index < #sections and sections[index + 1].kind == 'continuous') then
      goto next_section
    end
    if has_bibliography_field(body, sec_start, section.ending) then
      goto next_section
    end
    local last = body.children[section.ending]
    local sect_props = xml.is(last, 'sectPr') and last or xml.child(xml.child(last, 'pPr'), 'sectPr')
    local grid = xml.child(sect_props, 'docGrid')
    local pitch = attr(grid, 'type') and attr(grid, 'type') ~= 'default' and tonumber(attr(grid, 'linePitch') or '')
    pitch = pitch and pitch / 20 or nil
    local seen_h1, items, blank, gap = false, {}, 0, 0
    local styled_layout, hanging_count, flush_count = false, 0, 0
    local tbl_count, borderless_tbl_count, section_tables = 0, 0, {}
    for i = sec_start, section.ending do
      local node = body.children[i]
      if xml.is(node, 'tbl') then
        if not seen_h1 then goto next_section end
        tbl_count = tbl_count + 1
        if table_is_borderless(node, styles) then
          borderless_tbl_count = borderless_tbl_count + 1
          section_tables[#section_tables + 1] = node
        else
          goto next_section
        end
        -- Blank lines before a table do not attach to the following paragraph after the table.
        gap = 0
      elseif xml.is(node, 'p') then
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
          local attrs, height, before, after, is_hanging, is_flush = back_matter_paragraph(node, styles, property, pitch)
          if has_text then
            local sz = tonumber(attrs.fontSize:match('^[%d.]+')) or 0
            if (attrs.alignment == 'center' and sz >= 14) or attrs.alignment == 'right' then
              styled_layout = true
            end
            if is_hanging then hanging_count = hanging_count + 1 end
            if is_flush then flush_count = flush_count + 1 end
            attrs['paragraphSpacing.before'], attrs['paragraphSpacing.after'] = pt(before + gap), pt(after)
            items[#items + 1], gap = {p=node, attrs=attrs}, 0
          else
            blank, gap = blank + 1, gap + before + height + after
          end
        end
      end
    end
    if not seen_h1 or #items == 0 or #items > 60 then goto next_section end
    -- Three structural layout signals (excluding pure long-prose sections like 结论/致谢
    -- and ordinary unnumbered English chapters whose paragraphs are naturally flush-left):
    local body_has_indent = body_base and (tonumber(body_base.firstLineIndentChars or '0') or 0) > 0
    local is_statement = tbl_count == 0 and styled_layout and blank >= 3 and #items >= 2 and #items <= 20
    local is_resume = borderless_tbl_count >= 1 and borderless_tbl_count == tbl_count and #items <= 20
    local is_list_sheet = tbl_count == 0 and #items >= 3 and (
      hanging_count * 2 >= #items
      or (last_numbered > 0 and body_has_indent and (hanging_count + flush_count) * 5 >= #items * 3)
    )
    if not (is_statement or is_resume or is_list_sheet) then goto next_section end
    for _, item in ipairs(items) do
      item.p.coverLayout = true
      local align = item.attrs.alignment
      if align == 'right' or align == 'center' then
        strip_left_indent(item.p)
      end
      if is_statement then
        preserve_multi_spaces(item.p)
      end
      local diffed = reuse.diff(item.attrs, body_base)
      if next(diffed) then
        local rec = {cover=diffed}
        item.p._coverRecord = rec
        insert_marker(item.p, marker(rec))
      end
    end
    if is_resume then
      for _, tbl in ipairs(section_tables) do
        tbl.backMatterCellStyle = uniform_table_cell_style(tbl, styles, property, pitch, table_base)
      end
    end
    ::next_section::
  end
end

--- Look for isolated, spacious title sheets before the first heading, regardless of language.
function cover.mark(body, sections, styles, property, heading_level, insert_marker, marker, baselines)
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
          mark_back_matter_sheets(body, sections, styles, property, heading_level, insert_marker, marker, index, baselines)
          return
        end
        local unsupported = false
        xml.walk(node,function(v)
          if xml.is(v,'drawing') or xml.is(v,'object') or xml.is(v,'fldChar') or xml.is(v,'br')
            or xml.is(v,'pict') then unsupported = true end
        end)
        if unsupported then
          mark_back_matter_sheets(body, sections, styles, property, heading_level, insert_marker, marker, index, baselines)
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
        local attrs, cells, col_count = layout_table(node,styles)
        if not attrs then
          mark_back_matter_sheets(body, sections, styles, property, heading_level, insert_marker, marker, index, baselines)
          return
        end
        if previous and gap > 0 then previous.attrs['paragraphSpacing.after'] = pt(previous.after+gap) end
        previous, gap = nil, 0
        items[#items+1] = {cells=cells, colCount=col_count, attrs=attrs, grid=node}
      end
    end
    if large == 0 or blank < 3 or #items > 20 then break end
    for _, item in ipairs(items) do
      if item.p then
        item.p.coverLayout = true
        collapse_font_family(item.attrs)
        local rec = {cover=item.attrs}
        item.p._coverRecord = rec
        insert_marker(item.p, marker(rec))
      else
        -- Hoist shared column alignments and table-wide/majority cell typography onto the table,
        -- leaving only minimal per-cell overrides so uniform tables can use pipe syntax or text-style.
        item.grid.coverLayout = true
        local entries = {}
        local col_counts = {}
        for _, cell in ipairs(item.cells) do
          if xml.text(cell.p):find('%S') then
            local attrs = paragraph(cell.p, styles, property, pitch, true)
            local has_cjk = xml.text(cell.p):find('[\128-\255]') ~= nil
            entries[#entries + 1] = {p=cell.p, col=cell.col, attrs=attrs, has_cjk=has_cjk}
            local al = attrs.alignment
            if al == 'left' or al == 'center' or al == 'right' then
              col_counts[cell.col] = col_counts[cell.col] or {}
              col_counts[cell.col][al] = (col_counts[cell.col][al] or 0) + 1
            end
          end
        end
        local col_alignments = {}
        for c = 1, item.colCount do
          local counts = col_counts[c]
          if counts then
            local best, best_n = nil, 0
            for _, dir in ipairs({'left', 'center', 'right'}) do
              if (counts[dir] or 0) > best_n then best, best_n = dir, counts[dir] end
            end
            col_alignments[c] = best
          end
        end
        for _, entry in ipairs(entries) do
          if col_alignments[entry.col] and entry.attrs.alignment == col_alignments[entry.col] then
            entry.attrs.alignment = nil
          end
        end
        local hoist_keys = {
          'fontFamily.chinese', 'fontFamily.western', 'fontSize', 'fontColor',
          'bold', 'lineSpacing', 'paragraphSpacing.before', 'paragraphSpacing.after',
        }
        local hoisted = {}
        if #entries > 0 then
          for _, k in ipairs(hoist_keys) do
            local counts, cjk_counts, total_cjk = {}, {}, 0
            for _, entry in ipairs(entries) do
              local val = entry.attrs[k]
              if val ~= nil then
                counts[val] = (counts[val] or 0) + 1
                if k == 'fontFamily.chinese' and entry.has_cjk then
                  cjk_counts[val] = (cjk_counts[val] or 0) + 1
                  total_cjk = total_cjk + 1
                end
              end
            end
            local source = (k == 'fontFamily.chinese' and total_cjk > 0) and cjk_counts or counts
            local denom = (k == 'fontFamily.chinese' and total_cjk > 0) and total_cjk or #entries
            local best, best_n = nil, 0
            for val, n in pairs(source) do
              if n > best_n or (n == best_n and (best == nil or val < best)) then
                best, best_n = val, n
              end
            end
            if best ~= nil and best_n * 2 >= denom then
              hoisted[k] = best
            end
          end
        end
        local has_overrides = false
        for _, entry in ipairs(entries) do
          for k, v in pairs(hoisted) do
            if entry.attrs[k] == v then
              entry.attrs[k] = nil
            elseif k == 'fontFamily.chinese' and not entry.has_cjk then
              -- East Asian font has no effect on pure-ASCII cells when the table supplies one.
              entry.attrs[k] = nil
            end
          end
          collapse_font_family(entry.attrs)
          if next(entry.attrs) then has_overrides = true end
        end
        collapse_font_family(hoisted)
        local table_meta = {
          attrs = item.attrs,
          hoisted = hoisted,
          colAlignments = col_alignments,
          uniform = not has_overrides,
        }
        item.grid.coverTableMeta = table_meta
        local has_hoisted = next(hoisted) ~= nil
        for idx, entry in ipairs(entries) do
          if idx == 1 or next(entry.attrs) then
            local rec = {
              cover = next(entry.attrs) and entry.attrs or nil,
              inCell = true,
              hoistedParent = has_hoisted or nil,
              layoutTable = idx == 1 and item.attrs or nil,
              tableMeta = idx == 1 and table_meta or nil,
            }
            insert_marker(entry.p, marker(rec))
          end
        end
      end
    end
    start, next_section = section.ending+1, index+1
  end
  mark_back_matter_sheets(body, sections, styles, property, heading_level, insert_marker, marker, next_section, baselines)
end

--- Keep output stable across Lua hash seeds.
local function ordered(attrs)
  local result = {}
  for k,v in pairs(attrs) do result[#result+1] = {k,v} end
  table.sort(result, function(a,b) return a[1] < b[1] end)
  return result
end

local align_to_pandoc = {left='AlignLeft', center='AlignCenter', right='AlignRight'}

--- Return true when a table can serialize cleanly as a Markdown pipe table without losing structure.
local function pipe_eligible(tbl)
  if #tbl.head.rows ~= 1 or #tbl.foot.rows > 0 then return false end
  local function check_rows(rows)
    for _, row in ipairs(rows or {}) do
      for _, cell in ipairs(row.cells or {}) do
        if cell.row_span ~= 1 or cell.col_span ~= 1 or #cell.contents > 1 then return false end
        if #cell.contents == 1 then
          local block = cell.contents[1]
          if block.t ~= 'Plain' and block.t ~= 'Para' then return false end
          local unsupported = false
          pandoc.Div({block}):walk({
            LineBreak = function() unsupported = true end,
            Math = function(m) if m.mathtype == 'DisplayMath' then unsupported = true end end,
          })
          if unsupported then return false end
        end
      end
    end
    return true
  end
  if not check_rows(tbl.head.rows) then return false end
  for _, body in ipairs(tbl.bodies or {}) do
    if not check_rows(body.head) or not check_rows(body.body) then return false end
  end
  return true
end

--- Materialize only marked paragraphs and table cells using editable Markdown formatting.
function cover.restore(doc, records)
  --- Move the marker onto its enclosing paragraph, or just strip it when no overrides remain.
  local function format(p)
    for i, span in ipairs(p.content) do
      if span.t == 'Span' and span.classes:includes('papper-cover-format') then
        local record = records[span.identifier]
        p.content:remove(i)
        if record and record.cover and next(record.cover) then
          return pandoc.Div({pandoc.Para(p.content)}, pandoc.Attr('', {}, ordered(record.cover)))
        end
        return p
      end
    end
  end
  return doc:walk({traverse='topdown', Para=format, Plain=format, Table=function(tbl)
    local attrs, meta
    tbl:walk({Span=function(span)
      local record = records[span.identifier]
      if record and record.layoutTable then
        attrs = record.layoutTable
        meta = record.tableMeta
      end
    end})
    if not attrs then return end
    tbl = tbl:walk({Para=format, Plain=format})
    if meta and meta.colAlignments then
      local specs = tbl.colspecs
      for c, spec in ipairs(specs) do
        local dir = meta.colAlignments[c]
        if dir and align_to_pandoc[dir] then spec[1] = align_to_pandoc[dir] end
      end
      tbl.colspecs = specs
    end
    if meta and meta.hoisted and not attrs['custom-text-style'] then
      for k, v in pairs(meta.hoisted) do attrs[k] = v end
    end
    if attrs.column_widths and pipe_eligible(tbl) then
      local specs = tbl.colspecs
      for _, spec in ipairs(specs) do spec[2] = nil end
      tbl.colspecs = specs
    end
    -- The Markdown writer drops attributes on captionless grids. Use the same
    -- attribute-only caption accepted for a handwritten, unnumbered table.
    local parts = {}
    for _, pair in ipairs(ordered(attrs)) do
      parts[#parts+1] = (names.table[pair[1]] or pair[1]) .. '="' .. pair[2] .. '"'
    end
    tbl.caption.long = {pandoc.Plain({pandoc.RawInline('markdown','{' .. table.concat(parts,' ') .. '}')})}
    return tbl, false
  end})
end

return cover
