-- Keep ![](diagram.emf){visio="diagram.vsdx"} editable in Word.
-- Stage exact package bytes beside the temporary writer output. Each occurrence
-- carries a content ID and its own dimensions, never a local staging path.
local resource = dofile(pandoc.path.join {
  pandoc.path.directory(PANDOC_SCRIPT_FILE), '../shared/filter_resources.lua',
})

--- Bind only supported body previews. Notes and cropped pictures keep their ordinary images.
function Pandoc(doc)
  if FORMAT ~= 'docx' or not PANDOC_STATE.output_file or PANDOC_STATE.output_file == '-' then return end
  local roots = resource.roots('PMT_IMAGE_BASE_DIRS')
  local staged = {}
  return doc:walk({
    traverse='topdown',
    Note=function(note) return note, false end,
    Image=function(image)
      local source = image.attributes.visio
      if not source then return end
      for _, side in ipairs({'left','top','right','bottom'}) do
        if image.attributes['crop-' .. side] then
          resource.warn('Keeping cropped preview without Visio attachment: ' .. source)
          return
        end
      end
      local path = resource.local_path(source)
      local file = path and path:lower():match('%.vsdx$') and resource.resolve(path, roots)
      local bytes = file and resource.read(file)
      if not bytes or bytes:sub(1, 4) ~= 'PK\3\4' then
        resource.warn('Cannot read Visio drawing ' .. source .. '; keeping preview')
        return
      end
      local key = pandoc.utils.sha1(bytes)
      if not staged[key] then
        pandoc.system.write_file(PANDOC_STATE.output_file .. '.' .. key .. '.vsdx', bytes)
        staged[key] = true
      end
      local width, height = image.attributes['visio-original-width'], image.attributes['visio-original-height']
      image.title = 'PAPPER_VISIO:' .. pandoc.json.encode({
        key=key, title=image.title, original=width and height and {width, height} or nil,
      })
      return image
    end,
  })
end
