-- Resolve table and image aliases before crossref or image processing reads them.
-- For example, : Results {cols="2cm,4cm"} has the same grid as column_widths.
-- Paragraph aliases are resolved later so they also work in headers and footers.
local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local attributes = dofile(pandoc.path.join {directory, 'element_attributes.lua'})
local catalog = attributes.load(pandoc.path.join {directory, 'element-attributes.json'})
-- An image's attributes can move onto its figure wrapper during Markdown reading.
local image = attributes.reader(catalog.image)
return {{Table=attributes.reader(catalog.table), Image=image, Figure=image}}
