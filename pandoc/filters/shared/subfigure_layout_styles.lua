-- Style and normalize subfigure layout tables produced by pandoc-crossref.
-- Run immediately after pandoc-crossref, which marks grouped Figure nodes with
-- the `subfigures` class:
-- 1. Sets `custom-style="TableSubfigure"` on layout tables (DOCX uses the
--    reference table style; HTML keeps `data-custom-style` for CSS).
-- 2. Completes trailing-short rows (e.g. a 2+2+1 grid whose final row has one
--    50% panel) by padding the remaining columns with empty cells. For HTML,
--    where `<col style="width: 50%">` already narrows the `<td>`, a lone
--    panel's authored page-percentage width is also scaled relative to its
--    column width (`50%` in a `0.5` column -> `100%`). For DOCX, Pandoc scales
--    single-panel rows against the page width, so keeping the authored `50%`
--    produces the exact same rendered width as full rows while allowing Word
--    to break tall multi-row grids across pages.
-- 3. Honors `labels="false"` on a `{#fig:...}` subfigure group by stripping
--    auto-generated `(a)`/`(b)` panel labels (e.g. `::: {#fig:grid labels="false"}`).

local bilingual_phase_key = "pmt-bilingual-captions"

local function is_number_span(inline)
  return inline ~= nil and inline.t == "Span" and (
    inline.classes:includes("pmt-bilingual-number")
    or inline.classes:includes("pmt-native-number")
    or inline.classes:includes("pmt-native-child-number")
  )
end

--- Remove the leading panel label produced by pandoc-crossref's subfigureChildTemplate,
--- retaining any authored panel caption text.
local function strip_panel_label(inlines)
  if #inlines == 0 then
    return pandoc.Inlines {}
  end
  local idx = 1
  if inlines[1].t == "Str" and (inlines[1].text == "(" or inlines[1].text == "（")
    and is_number_span(inlines[2]) then
    idx = 3
    if inlines[idx] and inlines[idx].t == "Str"
      and (inlines[idx].text == ")" or inlines[idx].text == "）" or inlines[idx].text == ".") then
      idx = idx + 1
    end
  elseif is_number_span(inlines[1]) then
    idx = 2
    if inlines[idx] and inlines[idx].t == "Str"
      and (inlines[idx].text == ")" or inlines[idx].text == "）" or inlines[idx].text == ".") then
      idx = idx + 1
    end
  elseif inlines[1].t == "Str" and (
    inlines[1].text:match("^%([A-Za-z0-9]+%)$")
    or inlines[1].text:match("^（[A-Za-z0-9]+）$")
    or inlines[1].text:match("^[A-Za-z0-9]+[%.%)]$")
    or inlines[1].text:match("^[A-Za-z]$")
  ) then
    idx = 2
  else
    return inlines
  end
  while inlines[idx] and (inlines[idx].t == "Space" or inlines[idx].t == "SoftBreak") do
    idx = idx + 1
  end
  local remaining = pandoc.Inlines {}
  for i = idx, #inlines do
    remaining:insert(inlines[i])
  end
  return remaining
end

--- Strip auto-generated labels from one child panel Figure while keeping its caption text.
local function strip_child_panel_label(child)
  if #child.caption.long == 1 and (child.caption.long[1].t == "Plain" or child.caption.long[1].t == "Para") then
    local cleaned = strip_panel_label(child.caption.long[1].content)
    if #cleaned == 0 then
      child.caption.long = {}
    else
      child.caption.long = { pandoc.Plain(cleaned) }
    end
    for _, block in ipairs(child.content) do
      if block.t == "Plain" or block.t == "Para" then
        for _, inline in ipairs(block.content) do
          if inline.t == "Image" then
            inline.caption = cleaned:clone()
          end
        end
      end
    end
  end
  return child
end

--- Convert a lone panel's authored page-percentage width into cell-relative width.
local function normalize_lone_panel_width(cell, col_width)
  if type(col_width) ~= "number" or col_width <= 0 then
    return cell
  end
  return cell:walk({
    Image = function(image)
      local raw = image.attributes.width
      local percent = raw and tonumber(raw:match("^([%d%.]+)%%$"))
      if not percent then
        return nil
      end
      local scaled = math.min(100, (percent / (col_width * 100)) * 100)
      if math.abs(scaled - 100) < 0.5 then
        image.attributes.width = "100%"
      else
        image.attributes.width = string.format("%.6g%%", scaled)
      end
      return image
    end,
  })
end

--- Apply TableSubfigure styling and pad short rows to the grid column count.
local function style_layout_table(tbl)
  tbl.attributes["custom-style"] = "TableSubfigure"
  local col_count = #tbl.colspecs
  if col_count >= 2 then
    local first_col_width = tbl.colspecs[1] and tbl.colspecs[1][2]
    for _, body in ipairs(tbl.bodies) do
      for _, row in ipairs(body.body) do
        local occupied = 0
        for _, cell in ipairs(row.cells) do
          occupied = occupied + (cell.col_span or 1)
        end
        if occupied > 0 and occupied < col_count then
          -- pandoc-crossref keeps a lone panel's authored page percentage (e.g.
          -- 50%). Pandoc's DOCX writer already interprets that against the page
          -- width, whereas HTML CSS narrows the <td> via <col width> and needs
          -- a cell-relative percentage (100%) to avoid shrinking it twice.
          if #row.cells == 1 and FORMAT:match("^html") then
            row.cells[1] = normalize_lone_panel_width(row.cells[1], first_col_width)
          end
          for _ = 1, col_count - occupied do
            row.cells:insert(pandoc.Cell({}))
          end
        end
      end
    end
  end
  return tbl
end

--- Style tables and honor labels="false" inside crossref subfigure groups.
function Pandoc(doc)
  local bilingual = doc.meta[bilingual_phase_key]
  return doc:walk({
    Figure = function(figure)
      if not figure.classes:includes("subfigures") then
        return nil
      end
      local hide_labels = false
      local raw_labels = figure.attributes.labels
      if raw_labels ~= nil then
        local normalized = raw_labels:lower()
        if normalized ~= "true" and normalized ~= "false" then
          error("[subfigure-layout] labels must be true or false: " .. tostring(raw_labels))
        end
        hide_labels = normalized == "false"
        -- Keep labels="false" until bilingual_captions pass 2 finishes rendering child translations.
        if not (hide_labels and bilingual) then
          figure.attributes.labels = nil
        end
      end
      return figure:walk({
        Table = style_layout_table,
        Figure = hide_labels and function(child)
          if bilingual and bilingual[child.identifier] then
            return nil
          end
          return strip_child_panel_label(child)
        end or nil,
      })
    end,
  })
end
