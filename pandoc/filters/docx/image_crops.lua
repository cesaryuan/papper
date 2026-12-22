-- Preserve editable per-picture crops in DOCX, including notes and page stories.
-- For example, ![](photo.png){width="3in" crop-right="50"} keeps the original
-- photo embedded and shows its left half. Native finalization restores the
-- crop rectangle and adjusts inferred dimensions to the visible aspect ratio.
-- Imported panels retain a physical size, e.g. width="50%" original-width="2in"
-- original-height="1in". Word should fit that size inside its assigned column.

--- Validate percentage attributes and carry them through the DOCX image writer.
local function encode(image, after)
  if FORMAT ~= 'docx' then return nil end
  local crop, present = {}, false
  for index, side in ipairs({'left', 'top', 'right', 'bottom'}) do
    local key = 'crop-' .. side
    local raw = image.attributes[key]
    present = present or raw ~= nil
    local value = 0
    if raw ~= nil then value = tonumber((raw:gsub('%%$', ''))) end
    if not value or value ~= value or math.abs(value) > 2147483 then
      error(key .. ' must be a finite percentage')
    end
    crop[index] = math.floor(value * 1000 + 0.5)
  end
  local width, height = image.attributes.width, image.attributes.height
  local original
  if width and width:match('%%$') and not height and not image.attributes.visio
    and image.attributes['original-width'] and image.attributes['original-height'] then
    original = {image.attributes['original-width'], image.attributes['original-height']}
  end
  if not present and not original and not after then return nil end
  local x, y = 1 - (crop[1] + crop[3]) / 100000, 1 - (crop[2] + crop[4]) / 100000
  if x <= 0 or y <= 0 then error('Image crop must leave a positive visible width and height') end
  local scale = width and height and {1, 1} or width and {1, y / x}
    or height and {x / y, 1} or {x, y}
  image.title = 'PAPPER_IMAGE_CROP:' .. pandoc.json.encode({
    crop=crop, title=image.title, scale=scale, original=original, after=after,
  })
  return image
end

-- Adding a formatting run beside a single picture makes Pandoc emit a table.
-- Carry paragraphSpacing.after="12pt" on the image instead, before walking its inlines.
traverse = 'topdown'

--- Set the local gap on just this captioned picture, preserving any crop.
function Figure(figure)
  if FORMAT ~= 'docx' or #figure.content ~= 1 then return end
  local block = figure.content[1]
  if (block.t ~= 'Para' and block.t ~= 'Plain') or #block.content ~= 1 then return end
  local image = block.content[1]
  if image.t ~= 'Image' or image.attributes.visio then return end
  local key = 'paragraphSpacing.after'
  local gap = image.attributes[key] or figure.attributes[key]
  if gap then
    block.content[1] = encode(image, gap)
    figure.content[1] = block
    return figure, false
  end
end

--- Other images carry only their crop and original dimensions.
function Image(image)
  return encode(image)
end
