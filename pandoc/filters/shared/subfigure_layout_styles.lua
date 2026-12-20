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

--- Style only tables contained in a crossref subfigure group.
function Figure(figure)
  if not figure.classes:includes("subfigures") then
    return nil
  end
  return figure:walk({ Table = style_layout_table })
end
