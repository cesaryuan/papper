-- Recover per-picture spacing and pair each Visio package with its own preview.
-- Example: a Visio.Drawing.15 object becomes ![](media/a.emf){visio="media/a.vsdx"}.
-- A normal picture can reuse that EMF, so matching by filename alone is unsafe.
local xml = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_xml.lua'})
local images = {}

--- Keep the object's unscaled size to the nearest twip, independent of its preview.
local function original_size(object, axis)
  local twips = tonumber(xml.attr(object, axis) or '')
  if twips and twips > 0 and twips <= 2147483647 and twips % 1 == 0 then
    return ('%.2f'):format(twips / 20):gsub('%.?0+$', '') .. 'pt'
  end
end

--- Attach a marker only to a local VSDX with a visible inline preview.
function images.mark_visio(body, entries, rels, resolve, marker)
  if not entries['word/document.xml']:find('Visio.Drawing.15', 1, true) then return 0 end
  local count = 0
  xml.walk(body, function(paragraph)
    if not xml.is(paragraph, 'p') then return end
    for index = #paragraph.children, 1, -1 do
      local run = paragraph.children[index]
      local object = xml.is(run, 'r') and xml.child(run, 'object')
      if object then
        local ole, shape, image
        xml.walk(object, function(node)
          local name = node.name:match('[^:]+$')
          if name == 'OLEObject' then ole = node end
          if name == 'shape' then shape = node end
          if name == 'imagedata' then image = node end
        end)
        if not ole or not shape or not image or xml.attr(ole,'Type') ~= 'Embed'
          or xml.attr(ole,'ProgID') ~= 'Visio.Drawing.15' then goto continue end
        local rel, preview = rels[xml.attr(ole,'id')], rels[xml.attr(image,'id')]
        if not rel or not preview or rel.attrs.TargetMode == 'External' or preview.attrs.TargetMode == 'External'
          or not rel.attrs.Type:match('/package$') or not preview.attrs.Type:match('/image$') then goto continue end
        local path = resolve('word/document.xml', rel.attrs.Target)
        if not path:lower():match('^word/embeddings/[^/]+%.vsdx$') or not entries[path] then goto continue end
        local style = xml.attr(shape,'style') or ''
        local token = marker({visio=path, width=style:match('width:%s*([%d%.]+pt)'),
          height=style:match('height:%s*([%d%.]+pt)'),
          originalWidth=original_size(object, 'dxaOrig'), originalHeight=original_size(object, 'dyaOrig')})
        -- The DOCX reader ignores sibling text inside an object run.
        table.insert(paragraph.children, index, xml.word(run, 'r', {xml.word(run, 't', {token})}))
        count = count + 1
      end
      ::continue::
    end
  end)
  return count
end

--- Restore picture attributes and stage VSDX bytes for collision-safe export.
function images.restore(doc, records, entries)
  return doc:walk({Inlines=function(inlines)
    local changed = false
    for index = #inlines, 1, -1 do
      local tag, image = inlines[index], inlines[index + 1]
      if tag.t == 'Span' and tag.classes:includes('papper-picture-source') and records[tag.identifier] then
        local info = records[tag.identifier]
        if not image or image.t ~= 'Image' then
          io.stderr:write('[convert] Missing inline picture for ', info.visio or 'caption spacing', '\n')
        elseif info.imageGap then
          image.attributes['paragraphSpacing.after'] = info.imageGap
          inlines[index + 1] = image
        else
          local stem = pandoc.path.split_extension(pandoc.path.filename(image.src))
          local path, bytes = 'media/' .. stem .. '.vsdx', entries[info.visio]
          local _, other = pandoc.mediabag.lookup(path)
          if other and other ~= bytes then path = 'media/' .. stem .. '-' .. pandoc.utils.sha1(bytes) .. '.vsdx' end
          pandoc.mediabag.insert(path, 'application/vnd.ms-visio.drawing', bytes)
          image.attributes.visio = path
          if info.width and info.height then
            image.attributes.width, image.attributes.height = info.width, info.height
          end
          if info.originalWidth and info.originalHeight then
            image.attributes['visio-original-width'] = info.originalWidth
            image.attributes['visio-original-height'] = info.originalHeight
          end
          inlines[index + 1] = image
        end
        inlines:remove(index)
        changed = true
      end
    end
    if changed then return inlines end
  end})
end

return images
