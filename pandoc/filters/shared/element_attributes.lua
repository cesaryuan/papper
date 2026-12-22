-- Read the shared manuscript attribute catalog used by native filters and the editor export.
-- Callers supply the resource path so loading works both in checkouts and unpacked releases.

local attributes = {}

--- Load the authored catalog and fail explicitly if packaged resources are incomplete
function attributes.load(path)
  local ok, source = pcall(pandoc.system.read_file, path)
  if not ok or not source then
    error('Cannot read Papper element attributes: ' .. tostring(source))
  end
  return pandoc.json.decode(source)
end

--- Compile per-element spellings once. The first alias is the preferred Markdown form.
function attributes.spellings(element)
  local canonical, short = {}, {}
  for name, property in pairs(element.properties) do
    for index, alias in ipairs(property.aliases or {}) do
      canonical[alias] = name
      -- The historical hyphen/underscore variants are already understood by
      -- their consumers. Preserve their spelling in HTML data attributes.
      if index == 1 and alias:gsub('_','-') ~= name:gsub('_','-') then short[name] = alias end
    end
  end
  return canonical, short
end

--- Rewrite only known keys, preserving unrelated attributes, order, identifiers and classes.
function attributes.rename(element, names, equivalents)
  local pairs_out, seen, changed = {}, {}, false
  for key, value in pairs(element.attributes) do
    local name = names[key] or key
    local property = equivalents and equivalents[key] or name
    if seen[property] then
      error(('Duplicate %s attribute: %s and %s refer to %s'):format(element.t, seen[property], key, property))
    end
    seen[property] = key
    changed = changed or name ~= key
    pairs_out[#pairs_out+1] = {name, value}
  end
  if changed then
    element.attr = pandoc.Attr(element.identifier, element.classes, pairs_out)
    return element
  end
end

--- Expand compact keys and detect duplicates across all accepted spellings.
function attributes.reader(definition)
  local equivalents, short = attributes.spellings(definition)
  local names = {}
  for key, alias in pairs(short) do names[alias] = key end
  return function(element) return attributes.rename(element, names, equivalents) end
end

--- Use the same Word section formats for conversion, validation and editor completion.
function attributes.page_formats(catalog)
  local formats = {}
  for _, name in ipairs(catalog.emptySpan.variants.sectionBreak.properties.pageFormat.values) do
    formats[name] = true
  end
  return formats
end

--- Resolve canonical discriminator values and their documented aliases
function attributes.variant(element, kind)
  if element.variants[kind] then return element.variants[kind] end
  for _, variant in pairs(element.variants) do
    for _, alias in ipairs(variant.aliases or {}) do
      if alias == kind then return variant end
    end
  end
end

--- Collect the canonical and alias keys transported to native table postprocessing
function attributes.table_metadata_keys(element)
  local keys = {}
  for name, property in pairs(element.properties) do
    if property.docxMetadata then
      keys[name] = true
      for _, alias in ipairs(property.aliases or {}) do keys[alias] = true end
    end
  end
  return keys
end

return attributes
