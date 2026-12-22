-- Recover the prevailing manuscript spacing without promoting one paragraph's overrides.
-- For example, a body style with line=300 becomes Body Text lineSpacing: 1.25.
-- Repeated Word layout tables can also reveal single-spaced figures and compact captions.
local xml = dofile(pandoc.path.join {pandoc.path.directory(PANDOC_SCRIPT_FILE), 'docx_layout_xml.lua'})
local spacing = {}
local names = {
  ['body text']='Body Text', ['正文内容']='Body Text', ['正文文本']='Body Text',
  ['正文样式']='Body Text', bibliography='Bibliography', ['参考文献']='Bibliography',
  ['endnote bibliography']='Bibliography',
}

--- Resolve each spacing component independently. A local after value can inherit line.
function spacing.resolve(props, style, styles)
  local result, seen = {}, {}
  --- Accumulate only properties not already set by a nearer style.
  local function read(p)
    local node = xml.child(p, 'spacing')
    if not node then return end
    for _, key in ipairs({'line', 'lineRule', 'before', 'after', 'beforeLines', 'afterLines',
        'beforeAutospacing','afterAutospacing'}) do
      result[key] = result[key] or xml.attr(node, key)
    end
  end
  read(props)
  while style and not seen[style] do
    seen[style] = true
    read(xml.child(style, 'pPr'))
    local parent = xml.child(style, 'basedOn')
    style = parent and styles[xml.attr(parent, 'val')]
  end
  read(styles.defaults)
  return result
end

--- Omitted spacing is not evidence that the writer explicitly requested a compact layout.
local function compact(values)
  if values.before ~= '0' or values.after ~= '0' then return false end
  for _, key in ipairs({'beforeLines','afterLines','beforeAutospacing','afterAutospacing'}) do
    if values[key] and values[key] ~= '0' and values[key] ~= 'false' then return false end
  end
  return true
end

--- Recognize one blank paragraph under a picture in a single-column layout.
--- A field, break, or other run can look empty while carrying real content.
local function picture_spacer(tbl, picture)
  local row = xml.child(tbl, 'tr')
  local cell = xml.child(row, 'tc')
  if not cell or xml.child(cell, 'p') ~= picture then return end
  for _, child in ipairs(row.children) do
    if xml.is(child, 'tc') and child ~= cell then return end
  end
  local blank
  for _, child in ipairs(cell.children) do
    if xml.is(child, 'tbl') then return end
    if xml.is(child, 'p') and child ~= picture then
      if blank then return end
      blank = child
    end
  end
  if not blank then return end
  for _, child in ipairs(blank.children) do
    if type(child) == 'table' and not xml.is(child, 'pPr') then return end
  end
  if not xml.enabled(xml.child(xml.child(blank, 'pPr'), 'pageBreakBefore')) then return blank end
end

--- Sample only numbered layout tables and the data tables following numbered captions.
local function table_spacing(body, styles, result, mark_gap)
  local samples, matches = {}, {}
  --- Require a majority across repeated examples before overriding a build style.
  local function sample(key, p)
    local props = xml.child(p, 'pPr')
    local id = xml.child(props, 'pStyle')
    local style = id and styles[xml.attr(id, 'val')] or styles.default
    local values = spacing.resolve(props, style, styles)
    local match = compact(values)
    if key == 'Figure' then
      match = (values.lineRule or 'auto') == 'auto' and tonumber(values.line or '240') == 240
    end
    samples[key] = (samples[key] or 0) + 1
    matches[key] = (matches[key] or 0) + (match and 1 or 0)
  end
  local captions, figures, tables = {}, 0, 0
  for _, node in ipairs(body.children) do
    if xml.is(node, 'p') then
      local text = xml.text(node):lower()
      if text:match('^%s*表%s*%d') or text:match('^%s*table%.?%s*%d') then
        captions[#captions+1] = node
      else
        captions = {}
      end
    elseif xml.is(node, 'tbl') then
      if #captions > 0 then
        tables = tables + 1
        for _, p in ipairs(captions) do sample('Table Caption', p) end
        xml.walk(node, function(p)
          if xml.is(p,'p') and xml.text(p):find('%S') then sample('Table Text',p) end
        end)
      else
        local images, titles = {}, {}
        xml.walk(node, function(p)
          if not xml.is(p,'p') then return end
          local text = xml.text(p):lower()
          if text:match('^%s*图%s*%d') or text:match('^%s*fig%.?%s*%d') or text:match('^%s*figure%s*%d') then
            titles[#titles+1] = p
          elseif not text:find('%S') then
            for _, run in ipairs(p.children) do
              if xml.is(run,'r') and (xml.child(run,'drawing') or xml.child(run,'pict')) then
                images[#images+1] = p
                break
              end
            end
          end
        end)
        if #images > 0 and #titles > 0 then
          figures = figures + 1
          for _, p in ipairs(images) do sample('Figure', p) end
          for _, p in ipairs(titles) do sample('Image Caption', p) end
          if #images == 1 and #titles == 2 then
            local blank = picture_spacer(node, images[1])
            if blank then mark_gap(images[1], blank) end
          end
        end
      end
      captions = {}
    end
  end
  for key, count in pairs(samples) do
    local groups = key:match('^Table') and tables or figures
    if groups >= 2 and matches[key] * 2 > count then
      result[key] = key == 'Figure' and pandoc.MetaMap{lineSpacing='1'}
        or pandoc.MetaMap{paragraphSpacing=pandoc.MetaMap{before='0pt', after='0pt'}}
    end
  end
end

--- Use named styles actually assigned to prose, ignoring direct line overrides on individual paragraphs.
function spacing.import(meta, body, styles, mark_gap)
  local counts, best = {}, {}
  for _, p in ipairs(body.children) do
    if xml.is(p, 'p') then
      local node = xml.child(xml.child(p,'pPr'), 'pStyle')
      local id = node and xml.attr(node, 'val')
      local key = names[(styles.names[id] or ''):lower()]
      if key and xml.text(p):find('%S') then
        counts[id] = (counts[id] or 0) + 1
        if not best[key] or counts[id] > counts[best[key]] then best[key] = id end
      end
    end
  end
  local result = meta.papperSettings.docxStyle or {}
  for key, id in pairs(best) do
    local values = spacing.resolve(nil, styles[id], styles)
    local line, rule = tonumber(values.line), values.lineRule or 'auto'
    if line and line > 0 and (rule == 'auto' or rule == 'exact') then
      result[key] = pandoc.MetaMap{lineSpacing=rule == 'auto' and ('%.6g'):format(line / 240)
        or ('%.2fpt'):format(line / 20)}
    end
  end
  table_spacing(body, styles, result, mark_gap)
  if next(result) then meta.papperSettings.docxStyle = pandoc.MetaMap(result) end
end

return spacing
