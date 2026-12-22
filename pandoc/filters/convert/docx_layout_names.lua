-- Shorten only emitted Markdown attribute keys. For example, fontFamily.chinese
-- becomes font-zh, while the nested YAML fontFamily mapping stays unchanged.
local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local attributes = dofile(pandoc.path.join {directory, '../shared/element_attributes.lua'})
local catalog = attributes.load(pandoc.path.join {directory, '../shared/element-attributes.json'})
local names = {div={}, table={}, image={}}
-- Always evaluate style reuse against compact keys so the output switch changes spelling only.
local _, compact = attributes.spellings(catalog.div)
names.compact = compact
if os.getenv('PAPPER_CONVERT_ATTRIBUTE_NAMES') == 'short' then
  for _, kind in ipairs({'div', 'table', 'image'}) do
    local _, short = attributes.spellings(catalog[kind])
    names[kind] = short
  end
  -- Keep native Pandoc image dimensions usable outside Papper.
  names.image.width, names.image.height = nil, nil
end

--- Rename after every consumer of the canonical dimensions, including SVG generation.
function names.publish(document)
  if not next(names.div) then return document end
  return document:walk({
    Div=function(block) return attributes.rename(block, names.div) end,
    Image=function(image) return attributes.rename(image, names.image) end,
    Table=function(tbl) return attributes.rename(tbl, names.table) end,
  })
end

return names
