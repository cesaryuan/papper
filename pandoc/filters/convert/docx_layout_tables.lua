-- Preserve Word's table widths, automatic column adjustment, cell text alignment,
-- and borderless layout tables (e.g. resume grids outside cover sheets).
-- For example, a full-width borderless table may become width="100%" cols="72pt,216pt"
-- autofit="content" custom-style="TableNoBorder". Publish only tables left after figure
-- and equation recovery.
local xml = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_xml.lua'})
local tables = {}
local key = 'papper-convert-table-layout'

--- Resolve table properties through the assigned table style when Word omitted a local override.
local function property(props, styles, name, group)
  local id = xml.child(props, 'tblStyle')
  -- A table's own jc positions the table on the page, never its cell text.
  local seen, value = {}, group ~= 'pPr' and xml.child(props, name)
  while not value and id do
    local style = styles[xml.attr(id, 'val')]
    if not style or seen[style] then break end
    seen[style] = true
    value = xml.child(xml.child(style, group or 'tblPr'), name)
    id = xml.child(style, 'basedOn')
  end
  return value
end

local directions = {left='AlignLeft', center='AlignCenter', right='AlignRight'}
local aliases = {start='left', ['end']='right', both='justify'}

--- Keep paragraph order so two paragraphs in the same cell can differ.
local function paragraph_alignments(cell, styles, paragraph_property, fallback, counts)
  local values = {}
  for _, p in ipairs(cell.children) do
    if xml.is(p, 'p') then
      local jc = paragraph_property(p, 'jc', styles) or fallback
      local value = jc and xml.attr(jc, 'val') or 'default'
      value = aliases[value] or value
      values[#values + 1] = value
      counts[value] = (counts[value] or 0) + 1
    end
  end
  return values
end

--- Count effective paragraph alignments by physical column. Word includes a
--- placeholder for a continued vertical merge, whereas Pandoc omits that cell.
local function cell_alignment(tbl, styles, paragraph_property)
  local fallback = property(xml.child(tbl, 'tblPr'), styles, 'jc', 'pPr')
  local counts, paragraphs, rows = {}, {}, 0
  for _, row in ipairs(tbl.children) do
    if xml.is(row, 'tr') then
      rows = rows + 1
      local before = xml.child(xml.child(row, 'trPr'), 'gridBefore')
      local column, index = 1 + (before and tonumber(xml.attr(before, 'val')) or 0), 0
      for _, cell in ipairs(row.children) do
        if xml.is(cell, 'tc') then
          local props = xml.child(cell, 'tcPr')
          local span, merge = xml.child(props, 'gridSpan'), xml.child(props, 'vMerge')
          if not merge or xml.attr(merge, 'val') == 'restart' then
            index = index + 1
            counts[column] = counts[column] or {}
            paragraphs[#paragraphs + 1] = {
              row=rows, cell=index, column=column,
              values=paragraph_alignments(cell, styles, paragraph_property, fallback, counts[column]),
            }
          end
          column = column + (span and tonumber(xml.attr(span, 'val')) or 1)
        end
      end
    end
  end

  -- Markdown has one alignment per column. Only exceptions need a local
  -- paragraph format, e.g. a centered heading above right-aligned numbers.
  local columns, overrides = {}, {}
  for column, count in pairs(counts) do
    local best = 'default'
    -- The bundled Table Text style already justifies text. Avoid a fenced
    -- block in every cell when that is the source column's default as well.
    for _, value in ipairs({'left', 'center', 'right', 'justify'}) do
      if (count[value] or 0) > (count[best] or 0) then best = value end
    end
    columns[tostring(column)] = best
  end
  for _, entry in ipairs(paragraphs) do
    local base = columns[tostring(entry.column)]
    for i, value in ipairs(entry.values) do
      if value == 'default' and base ~= 'default' then value = 'left' end
      if value ~= base and (directions[value] or value == 'justify' or value == 'distribute') then
        overrides[#overrides + 1] = {
          row=entry.row, cell=entry.cell, paragraph=i, count=#entry.values, alignment=value,
        }
      end
    end
  end
  return {columns=columns, overrides=overrides, rows=rows}
end

--- Apply column markers and existing fenced paragraph formats after layout tables are gone.
local function align_cells(tbl, layout)
  local specs = tbl.colspecs
  for i, spec in ipairs(specs) do
    local value = layout.columns[tostring(i)]
    if value then spec[1] = directions[value] or 'AlignDefault' end
  end
  tbl.colspecs = specs
  if #layout.overrides == 0 then return end
  local rows = pandoc.List {}
  rows:extend(tbl.head.rows)
  for _, body in ipairs(tbl.bodies) do
    rows:extend(body.head)
    rows:extend(body.body)
  end
  rows:extend(tbl.foot.rows)
  if #rows ~= layout.rows then return end
  for _, change in ipairs(layout.overrides) do
    local cell = rows[change.row].cells[change.cell]
    -- A list or a removed blank paragraph can break the one-block-per-paragraph mapping.
    if cell and #cell.contents == change.count then
      local block = cell.contents[change.paragraph]
      if block.t == 'Plain' or block.t == 'Para' then
        cell.contents[change.paragraph] = pandoc.Div({pandoc.Para(block.content)},
          pandoc.Attr('', {}, {alignment=change.alignment}))
      end
    end
  end
end

--- Keep a relative width relative, including OOXML's explicit percent spelling.
local function preferred(node)
  if not node then return 'auto' end
  local kind, raw = xml.attr(node, 'type'), xml.attr(node, 'w') or ''
  if kind == 'auto' then return 'auto' end
  if kind == 'pct' then
    local pct = tonumber(raw:match('^([%d.]+)%%$') or '') or (tonumber(raw) or 0) / 50
    if pct > 0 and pct <= 100 then return ('%g%%'):format(pct) end
  elseif kind == 'dxa' and (tonumber(raw) or 0) > 0 then
    return ('%gpt'):format(tonumber(raw) / 20)
  end
end

--- Never shift later widths into a missing or unsized column.
local function saved_columns(grid)
  local columns = {}
  for _, col in ipairs(grid and grid.children or {}) do
    if xml.is(col, 'gridCol') then
      local width = tonumber(xml.attr(col, 'w') or '')
      if not width or width <= 0 then return {} end
      columns[#columns + 1] = ('%gpt'):format(width / 20)
    end
  end
  return columns
end

--- Return true when a tblBorders/tcBorders node defines at least one visible line.
local function has_visible_border(borders)
  if not borders then return false end
  for _, edge in ipairs(borders.children) do
    if type(edge) == 'table' then
      local val = xml.attr(edge, 'val')
      if val and val ~= 'none' and val ~= 'nil' then
        local sz = tonumber(xml.attr(edge, 'sz') or '')
        if not sz or sz > 0 then return true end
      end
    end
  end
  return false
end

--- Detect tables that render with no visible borders in Word (neither table/style nor cell borders).
local function is_borderless(tbl, styles)
  local props = xml.child(tbl, 'tblPr')
  if has_visible_border(xml.child(props, 'tblBorders')) then return false end
  local style_node = xml.child(props, 'tblStyle')
  if style_node then
    local id = xml.attr(style_node, 'val')
    local seen = {}
    while id do
      local style = styles[id]
      -- Stay conservative if a referenced table style is absent from styles.xml.
      if not style then return false end
      if seen[style] then break end
      seen[style] = true
      if has_visible_border(xml.child(xml.child(style, 'tblPr'), 'tblBorders')) then return false end
      for _, child in ipairs(style.children) do
        if xml.is(child, 'tblStylePr') then
          if has_visible_border(xml.child(xml.child(child, 'tblPr'), 'tblBorders'))
            or has_visible_border(xml.child(xml.child(child, 'tcPr'), 'tcBorders')) then
            return false
          end
        end
      end
      local parent = xml.child(style, 'basedOn')
      id = parent and xml.attr(parent, 'val') or nil
    end
  end
  for _, row in ipairs(tbl.children) do
    if xml.is(row, 'tr') then
      for _, cell in ipairs(row.children) do
        if xml.is(cell, 'tc') then
          if has_visible_border(xml.child(xml.child(cell, 'tcPr'), 'tcBorders')) then
            return false
          end
        end
      end
    end
  end
  return true
end

--- Bind each grid to its first cell. Adjacent captions must remain next to their tables.
function tables.mark(tbl, styles, paragraph_property, paragraph)
  local cell = xml.child(xml.child(tbl, 'tr'), 'tc')
  if not cell then return end
  local props = xml.child(tbl, 'tblPr')
  local layout = property(props, styles, 'tblLayout')
  local borderless = is_borderless(tbl, styles)
  local record = {
    width=preferred(property(props, styles, 'tblW')),
    autofit=layout and xml.attr(layout, 'type') == 'fixed' and 'fixed' or 'content',
    columns=saved_columns(xml.child(tbl, 'tblGrid')),
    alignment=cell_alignment(tbl, styles, paragraph_property),
    borderless=borderless or nil,
    ['custom-text-style']=tbl.customTextStyle or nil,
  }
  if tbl.backMatterCellStyle and not tbl.customTextStyle then
    for attr_key, attr_val in pairs(tbl.backMatterCellStyle) do
      record[attr_key] = attr_val
    end
  end
  if borderless then
    local margins = xml.child(props, 'tblCellMar')
    for _, side in ipairs({'left', 'right', 'top', 'bottom'}) do
      local edge = xml.child(margins, side)
      local value = edge and tonumber(xml.attr(edge, 'w') or '')
      if value then record['cell_margin_' .. side] = ('%gpt'):format(value / 20) end
    end
  end
  -- A separate paragraph keeps the marker out of links, equations and image runs.
  table.insert(cell.children, xml.is(cell.children[1], 'tcPr') and 2 or 1, paragraph(record))
end

--- Remove temporary paragraphs before recognizing layout grids, even if a grid cannot be restored.
function tables.restore(doc, records)
  return doc:walk({Table=function(tbl)
    local info
    --- Extract the marker from this table only, leaving actual cell contents intact.
    local function strip(p)
      if #p.content ~= 1 or p.content[1].t ~= 'Str' then return end
      local record = records[p.content[1].text]
      if record and record.tableLayout then
        info = record.tableLayout
        return {}
      end
    end
    tbl = tbl:walk({Para=strip, Plain=strip})
    if not info then return end
    -- Keep the preferred total and AutoFit even if Pandoc changed the grid.
    if #info.columns > 0 and #info.columns == #tbl.colspecs then
      info.column_widths = table.concat(info.columns, ',')
    end
    info.columns = nil
    tbl.attributes[key] = pandoc.json.encode(info)
    return tbl
  end})
end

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

--- Captionless grids need an attribute-only caption or Pandoc drops all table attributes.
function tables.publish(tbl, names)
  local payload = tbl.attributes[key]
  if not payload then return end
  tbl.attributes[key] = nil
  local info = pandoc.json.decode(payload)
  align_cells(tbl, info.alignment)
  if info.column_widths and pipe_eligible(tbl) then
    local specs = tbl.colspecs
    for _, spec in ipairs(specs) do spec[2] = nil end
    tbl.colspecs = specs
  end
  local parts = {}
  local captioned = #tbl.caption.long > 0 or tbl.caption.short
  -- Captionless tables with no Word borders are layout grids (e.g. resume tables);
  -- keep them borderless instead of styling them as academic three-line tables.
  if info.borderless and not captioned then
    info['custom-style'] = 'TableNoBorder'
  end
  for _, name in ipairs({
    'width', 'column_widths', 'autofit', 'custom-style', 'custom-text-style',
    'fontFamily', 'fontFamily.chinese', 'fontFamily.western',
    'fontSize', 'fontColor', 'bold', 'lineSpacing',
    'paragraphSpacing.before', 'paragraphSpacing.after',
    'cell_margin_left', 'cell_margin_right', 'cell_margin_top', 'cell_margin_bottom',
  }) do
    if info[name] and (captioned or name ~= 'custom-style' or info.borderless) then
      if captioned then
        if name == 'width' or name == 'column_widths' or name == 'autofit' then
          tbl.attributes[name] = info[name]
        end
      else
        parts[#parts+1] = (names[name] or name) .. '="' .. info[name] .. '"'
      end
    end
  end
  if not captioned then
    tbl.caption.long = {pandoc.Plain({pandoc.RawInline('markdown', '{' .. table.concat(parts, ' ') .. '}')})}
  end
  return tbl
end

return tables
