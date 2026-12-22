-- Carry only differences in the styles Word uses when refreshing a heading TOC.
-- For example, a level inheriting 宋体 like the template but using 1.2 line
-- spacing needs just "TOC 2: {lineSpacing: 1.2}" in papperSettings.docxStyle.
local xml = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_xml.lua'})
local toc_styles = {}

--- Match localized directory style names independently of document-local style IDs.
local function levels(styles)
  local result = {}
  for id, name in pairs(styles.names) do
    local key = name:lower():gsub('%s+', '')
    local level = tonumber(key:match('^toc([1-9])$') or key:match('^目录([1-9])$') or '')
    if level and xml.attr(styles[id], 'type') == 'paragraph' then result[level] = styles[id] end
  end
  return result
end

--- Resolve the font slots Word uses for Latin and East Asian theme references.
local function theme_fonts(entries)
  local theme = entries['word/theme/theme1.xml']
  local fonts = {}
  if not theme then return fonts end
  xml.walk(xml.parse(theme), function(group)
    local kind = group.name:match('([^:]+)Font$')
    if kind ~= 'major' and kind ~= 'minor' then return end
    local family = {}
    for _, face in ipairs(group.children) do
      if type(face) == 'table' then
        local name = xml.attr(face, 'typeface')
        local slot = xml.attr(face, 'script') or face.name:match('[^:]+$')
        if name and name ~= '' then family[slot] = name end
      end
    end
    fonts[kind] = family
  end)
  return fonts
end

--- Resolve each property separately through basedOn and docDefaults, never from a cached entry.
local function typography(style, styles, themes)
  local result, seen, slots = {}, {}, {}
  --- A nearer theme slot must also shadow an inherited literal typeface.
  local function read(props)
    local fonts, lang = xml.child(props, 'rFonts'), xml.child(props, 'lang')
    if lang then slots.lang = slots.lang or xml.attr(lang, 'eastAsia') end
    if fonts then
      for _, key in ipairs({'ascii', 'hAnsi', 'eastAsia'}) do
        if not slots[key] then
          local theme = xml.attr(fonts, key .. 'Theme')
          slots[key] = theme and {theme=theme} or xml.attr(fonts, key)
        end
      end
    end
    local bold, size = xml.child(props, 'b'), xml.child(props, 'sz')
    if bold and result.bold == nil then result.bold = xml.enabled(bold) end
    if size and not result.size then result.size = tonumber(xml.attr(size, 'val') or '') end
  end
  while style and not seen[style] do
    seen[style] = true
    read(xml.child(style, 'rPr'))
    local parent = xml.child(style, 'basedOn')
    style = parent and styles[xml.attr(parent, 'val')]
  end
  read(styles.run_defaults)
  --- Keep unresolved theme fonts implicit instead of guessing a typeface.
  local function family(slot)
    if type(slot) ~= 'table' then return slot end
    local faces = themes[slot.theme:sub(1, 5)]
    if not faces then return end
    if not slot.theme:match('EastAsia$') then return faces.latin end
    local language = (slots.lang or ''):lower()
    local script = ({['zh-cn']='Hans', ['zh-hans']='Hans', ['zh-sg']='Hans',
      ['zh-tw']='Hant', ['zh-hk']='Hant', ['zh-hant']='Hant', ['ja-jp']='Jpan', ['ko-kr']='Hang'})[language]
    return faces.ea or faces[script]
  end
  result.chinese = family(slots.eastAsia)
  result.western = family(slots.ascii or slots.hAnsi)
  result.bold = result.bold or false
  return result
end

--- Normalize common localized font names only for comparison.
local function font_key(name)
  if not name then return end
  local key = name:lower()
  return ({simsun='宋体', simhei='黑体', kaiti='楷体', fangsong='仿宋'})[key] or key
end

--- Use the same units as the build style settings. Minimum line heights have no exact equivalent.
local function line_spacing(values)
  local line = tonumber(values.line or '')
  if not line or line <= 0 then return end
  if values.lineRule == 'exact' then return ('%gpt'):format(line / 20) end
  if (values.lineRule or 'auto') == 'auto' then return ('%.8g'):format(line / 240) end
end

--- Preserve explicit point gaps, excluding automatic and line-relative settings.
local function gap(values, side)
  local auto = values[side .. 'Autospacing']
  if auto == '1' or auto == 'true' or auto == 'on' then return end
  if (tonumber(values[side .. 'Lines'] or '') or 0) ~= 0 then return end
  return tonumber(values[side] or '')
end

--- Compare individual properties so a single difference never freezes an entire style.
local function differences(source, target, spacing, base)
  local result, fonts, gaps = {}, {}, {}
  for _, slot in ipairs({'chinese', 'western'}) do
    if source[slot] and font_key(source[slot]) ~= font_key(target[slot]) then
      fonts[slot] = source[slot]
    end
  end
  if next(fonts) then result.fontFamily = pandoc.MetaMap(fonts) end
  if source.size and source.size > 0 and source.size ~= target.size then
    result.fontSize = ('%gpt'):format(source.size / 2)
  end
  if source.bold ~= target.bold then result.bold = source.bold end
  local line = line_spacing(spacing)
  if line and line ~= line_spacing(base) then result.lineSpacing = line end
  for _, side in ipairs({'before', 'after'}) do
    local amount = gap(spacing, side)
    if amount and amount ~= gap(base, side) then gaps[side] = ('%gpt'):format(amount / 20) end
  end
  if next(gaps) then result.paragraphSpacing = pandoc.MetaMap(gaps) end
  return result
end

--- Compare only levels covered by recovered heading fields against the exact build reference.
function toc_styles.import(meta, depth, styles, entries, styles_from, resolve)
  local path = os.getenv('PAPPER_CONVERT_TOC_REFERENCE')
  if not path then return end
  local reference = {}
  for _, part in ipairs(pandoc.zip.Archive(pandoc.system.read_file(path, true)).entries) do
    if part.path == 'word/styles.xml' or part.path == 'word/theme/theme1.xml' then
      reference[part.path] = part:contents()
    end
  end
  local defaults = styles_from(reference['word/styles.xml'])
  local source, target = levels(styles), levels(defaults)
  local themes, baseline = theme_fonts(entries), theme_fonts(reference)
  local result = meta.papperSettings.docxStyle or {}
  for level = 1, depth do
    local a, b = source[level], target[level]
    if a and b then
      local changes = differences(typography(a, styles, themes), typography(b, defaults, baseline),
        resolve(nil, a, styles), resolve(nil, b, defaults))
      if next(changes) then result['TOC ' .. level] = pandoc.MetaMap(changes) end
    end
  end
  if next(result) then meta.papperSettings.docxStyle = pandoc.MetaMap(result) end
end

return toc_styles
