-- Merge table cells marked with the Papper placeholders `!<!` and `!^!`.
--
-- Table cell spans are part of Pandoc's AST, so this transformation is shared
-- by DOCX, HTML, LaTeX, and other writers that support table spans.

-- Return trimmed visible text for one Pandoc table cell.
local function cell_text(cell)
  return pandoc.utils.stringify(cell.contents):match("^%s*(.-)%s*$")
end

-- Add a cell span while respecting Pandoc's default span value of one.
local function add_span(cell, field, amount)
  local current = cell[field] or 1
  cell[field] = current + amount
end

-- Consume left-merge markers in one row from right to left.
local function merge_left(row)
  local count = 0
  for index = #row, 2, -1 do
    local marker = row[index]
    if cell_text(marker) == "!<!" then
      local target = row[index - 1]
      add_span(target, "col_span", marker.col_span or 1)
      table.remove(row, index)
      count = count + 1
    end
  end
  return count
end

-- Consume upward-merge markers within one table section using physical grid columns.
local function merge_up(rows)
  local count = 0
  local grid = {}
  for row_index, row in ipairs(rows) do
    grid[row_index] = grid[row_index] or {}
    local col = 1
    local cell_index = 1
    while cell_index <= #row.cells do
      while grid[row_index][col] ~= nil do
        col = col + 1
      end
      local cell = row.cells[cell_index]
      local cspan = cell.col_span or 1
      local rspan = cell.row_span or 1
      if cell_text(cell) == "!^!" and row_index > 1 then
        local above = grid[row_index - 1] and grid[row_index - 1][col]
        if above ~= nil and above.col == col and above.col_span == cspan then
          add_span(above.cell, "row_span", rspan)
          for r = row_index, row_index + rspan - 1 do
            grid[r] = grid[r] or {}
            for c = col, col + cspan - 1 do
              grid[r][c] = above
            end
          end
          table.remove(row.cells, cell_index)
          count = count + 1
        else
          local entry = { cell = cell, col = col, col_span = cspan }
          for r = row_index, row_index + rspan - 1 do
            grid[r] = grid[r] or {}
            for c = col, col + cspan - 1 do
              grid[r][c] = entry
            end
          end
          col = col + cspan
          cell_index = cell_index + 1
        end
      else
        local entry = { cell = cell, col = col, col_span = cspan }
        for r = row_index, row_index + rspan - 1 do
          grid[r] = grid[r] or {}
          for c = col, col + cspan - 1 do
            grid[r][c] = entry
          end
        end
        col = col + cspan
        cell_index = cell_index + 1
      end
    end
  end
  return count
end

-- Read rows from either the row-based or body-based table section API.
local function section_rows(section)
  -- TableHead/TableFoot expose rows; TableBody exposes body.
  if section == nil then
    return {}
  end
  return section.rows or section.body or {}
end

local function process_section(rows)
  for _, row in ipairs(rows or {}) do
    merge_left(row.cells)
  end
  merge_up(rows or {})
end

function Table(tbl)
  process_section(section_rows(tbl.head))

  for _, body in ipairs(tbl.bodies or {}) do
    process_section(body.head)
    process_section(section_rows(body))
  end

  process_section(section_rows(tbl.foot))

  return tbl
end
