-- Carry only differences in the styles Word uses for heading TOCs (TOC 1..9)
-- and used heading levels (Heading 1..9 / 标题 1..9).
-- For example, a level inheriting 宋体 like the template but using 1.2 line
-- spacing needs just "TOC 2: {lineSpacing: 1.2}" in papperSettings.docxStyle,
-- and a thesis using 18pt / 1.25-spaced Heading 1 emits
-- "标题 1: {fontSize: 18pt, lineSpacing: 1.25}".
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

--- Match built-in Heading 1..9 style definitions independently of localized style IDs.
local function heading_levels(styles)
  local result = {}
  for id, name in pairs(styles.names) do
    local key = name:lower():gsub('%s+', '')
    local level = tonumber(key:match('^heading([1-9])$') or key:match('^标题([1-9])$') or '')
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
  return ({
    simsun='宋体', nsimsun='新宋体', simhei='黑体', kaiti='楷体', fangsong='仿宋',
    ['microsoft yahei']='微软雅黑', dengxian='等线',
  })[key] or key
end

--- Use the same units as the build style settings. Minimum line heights have no exact equivalent.
local function line_spacing(values)
  local line = tonumber(values.line or '')
  if not line or line <= 0 then return end
  if values.lineRule == 'exact' then return ('%gpt'):format(line / 20) end
  if (values.lineRule or 'auto') == 'auto' then return ('%.8g'):format(line / 240) end
end

--- Resolve before/after spacing as either native lines ("0.5 lines") or points ("12pt").
local function gap_spec(values, side)
  local auto = values[side .. 'Autospacing']
  if auto == '1' or auto == 'true' or auto == 'on' then return nil end
  local lines = tonumber(values[side .. 'Lines'] or '')
  if lines and lines > 0 then
    local amount = lines / 100
    return {kind='lines', value=lines, text=('%g lines'):format(amount)}
  end
  local twips = tonumber(values[side] or '')
  if twips ~= nil then
    return {kind='pt', value=twips, text=('%gpt'):format(twips / 20)}
  end
  return {kind='pt', value=0, text='0pt'}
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
    local src = gap_spec(spacing, side)
    local tgt = gap_spec(base, side)
    if src and tgt and (src.kind ~= tgt.kind or src.value ~= tgt.value) then
      -- Only emit when the source style explicitly specifies spacing or overrides a non-zero target.
      if spacing[side] ~= nil or spacing[side .. 'Lines'] ~= nil or tgt.value ~= 0 then
        gaps[side] = src.text
      end
    end
  end
  if next(gaps) then result.paragraphSpacing = pandoc.MetaMap(gaps) end
  return result
end

--- Compare used Heading 1..9 typography, line spacing, and before/after spacing against the build reference.
local function heading_differences(source, target, spacing, base)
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
  local base_line = line_spacing(base)
  -- Word defaults to single spacing (1) when neither the style chain nor docDefaults
  -- specifies w:line; emit it explicitly if the build reference uses a different spacing.
  if not line and base_line then line = '1' end
  if line and line ~= base_line then result.lineSpacing = line end
  for _, side in ipairs({'before', 'after'}) do
    local src = gap_spec(spacing, side)
    local tgt = gap_spec(base, side)
    if src and tgt and (src.kind ~= tgt.kind or src.value ~= tgt.value) then
      gaps[side] = src.text
    end
  end
  if next(gaps) then result.paragraphSpacing = pandoc.MetaMap(gaps) end
  return result
end

--- Load reference styles and theme fonts from the staged build reference.
local function load_reference(styles_from)
  local path = os.getenv('PAPPER_CONVERT_TOC_REFERENCE')
  if not path then return nil end
  local reference = {}
  for _, part in ipairs(pandoc.zip.Archive(pandoc.system.read_file(path, true)).entries) do
    if part.path == 'word/styles.xml' or part.path == 'word/theme/theme1.xml' then
      reference[part.path] = part:contents()
    end
  end
  return {
    styles = styles_from(reference['word/styles.xml']),
    themes = theme_fonts(reference),
  }
end

--- Compare only levels covered by recovered heading fields against the exact build reference.
function toc_styles.import(meta, depth, styles, entries, styles_from, resolve)
  local ref = load_reference(styles_from)
  if not ref then return end
  local source, target = levels(styles), levels(ref.styles)
  local themes = theme_fonts(entries)
  local result = meta.papperSettings.docxStyle or {}
  for level = 1, depth do
    local a, b = source[level], target[level]
    if a and b then
      local changes = differences(typography(a, styles, themes), typography(b, ref.styles, ref.themes),
        resolve(nil, a, styles), resolve(nil, b, ref.styles))
      if next(changes) then result['TOC ' .. level] = pandoc.MetaMap(changes) end
    end
  end
  if next(result) then meta.papperSettings.docxStyle = pandoc.MetaMap(result) end
end

--- Compare used heading styles (Level 1..9) against the exact build reference and merge differences.
function toc_styles.import_headings(meta, body, styles, entries, styles_from, resolve, heading_level)
  local ref = load_reference(styles_from)
  if not ref then return end
  local used = {}
  for _, paragraph in ipairs(body.children) do
    if xml.is(paragraph, 'p') and xml.text(paragraph):match('%S') then
      local level = heading_level(paragraph, styles)
      if level and level >= 1 and level <= 9 then used[level] = true end
    end
  end
  if not next(used) then return end
  local source, target = heading_levels(styles), heading_levels(ref.styles)
  local themes = theme_fonts(entries)
  local lang = meta.lang and pandoc.utils.stringify(meta.lang):lower() or ''
  local prefix = lang:match('^zh') and '标题 ' or 'Heading '
  local settings = meta.papperSettings or {}
  local result = settings.docxStyle or {}
  local changed = false
  for level = 1, 9 do
    if used[level] then
      local a, b = source[level], target[level]
      if a and b then
        local diffs = heading_differences(
          typography(a, styles, themes), typography(b, ref.styles, ref.themes),
          resolve(nil, a, styles), resolve(nil, b, ref.styles))
        if next(diffs) then
          local style_name = prefix .. tostring(level)
          local entry = result[style_name] or {}
          for key, value in pairs(diffs) do entry[key] = value end
          result[style_name] = pandoc.MetaMap(entry)
          changed = true
        end
      end
    end
  end
  if changed then
    settings.docxStyle = pandoc.MetaMap(result)
    meta.papperSettings = pandoc.MetaMap(settings)
  end
end

return toc_styles
