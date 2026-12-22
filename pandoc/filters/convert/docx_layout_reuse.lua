-- Share long, identical paragraph formats across title sheets and plain body text.
-- For example, repeated title-sheet cells can use custom-style="Imported 1"
-- with one docxStyle definition inheriting Table Text. Keep isolated exceptions local.
local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local xml = dofile(pandoc.path.join {directory, 'docx_layout_xml.lua'})
local names = dofile(pandoc.path.join {directory, 'docx_layout_names.lua'})
local reuse = {}

--- Read a simple attribute without treating an omitted value as an explicit zero.
local function attr(node, key)
  if node then return xml.attr(node, key or 'val') end
end

--- Preserve Word's exact spacing and indent lengths in points.
local function points(value)
  local twips = tonumber(value or '')
  if twips then return ('%gpt'):format(twips / 20) end
end

--- Use only font settings shared by every text run, leaving inline emphasis in Markdown.
local function common_fonts(p)
  local common
  for _, run in ipairs(p.children) do
    if xml.is(run,'r') then
      local props = xml.child(run,'rPr')
      if xml.child(props,'rStyle') then return end
      for _, child in ipairs(run.children) do
        if type(child) == 'table' and not (xml.is(child,'rPr') or xml.is(child,'t')) then return end
      end
      if xml.text(run):find('%S') then
        local fonts = xml.child(props,'rFonts')
        local size = tonumber(attr(xml.child(props,'sz')) or '')
        local color = attr(xml.child(props,'color'))
        local current = {
          ['fontFamily.chinese']=attr(fonts,'eastAsia'),
          ['fontFamily.western']=attr(fonts,'ascii') or attr(fonts,'hAnsi'),
          fontSize=size and size > 0 and ('%gpt'):format(size/2) or nil,
          fontColor=color and color:match('^%x%x%x%x%x%x$') and '#' .. color or nil,
        }
        if common then
          for key, value in pairs(common) do
            if current[key] ~= value then common[key] = nil end
          end
        else common = current end
      end
    elseif type(run) == 'table' and not xml.is(run,'pPr') then
      -- Bookmarks, links, math and field runs belong to the semantic importers.
      return
    end
  end
  return common
end

--- Limit new prose recognition to direct formatting on unnumbered ordinary paragraphs.
local function direct(p, styles, property, heading_level)
  if p.coverLayout or not xml.is(p,'p') then return end
  local props = xml.child(p,'pPr')
  local id = attr(xml.child(props,'pStyle'))
  if id and styles[id] ~= styles.default and not ({['body text']=true, ['正文文本']=true})[(styles.names[id] or ''):lower()] then return end
  if heading_level(p,styles) or property(p,'numPr',styles) or xml.child(props,'pBdr')
    or xml.child(props,'sectPr') or xml.child(props,'pageBreakBefore') then return end
  local attrs = common_fonts(p)
  if not attrs then return end
  local align = attr(xml.child(props,'jc'))
  attrs.alignment = ({both='justify',start='left',['end']='right',left='left',right='right',
    center='center',distribute='distribute'})[align]
  local spacing = xml.child(props,'spacing')
  local line = tonumber(attr(spacing,'line') or '')
  local rule = attr(spacing,'lineRule') or 'auto'
  if line and line > 0 then
    if rule == 'exact' then attrs.lineSpacing = points(line)
    elseif rule == 'auto' then attrs.lineSpacing = ('%.8g'):format(line/240) end
  end
  for _, side in ipairs({'before','after'}) do
    if not attr(spacing,side..'Lines') and not attr(spacing,side..'Autospacing') then
      attrs['paragraphSpacing.'..side] = points(attr(spacing,side))
    end
  end
  local indent = xml.child(props,'ind')
  for _, side in ipairs({'left','right'}) do
    attrs['indentation.'..side] = points(attr(indent,side))
  end
  local chars = tonumber(attr(indent,'firstLineChars') or '')
  if chars and chars >= 0 then attrs.firstLineIndentChars = tostring(chars / 100)
  elseif attr(indent,'hanging') then attrs['indentation.hanging'] = points(attr(indent,'hanging'))
  else attrs['indentation.firstLine'] = points(attr(indent,'firstLine')) end
  return attrs
end

--- Compare sorted keys and values, including the base style used by table cells.
local function signature(base, attrs)
  local keys = {}
  for key in pairs(attrs) do keys[#keys+1] = key end
  table.sort(keys)
  local parts = {base}
  for _, key in ipairs(keys) do
    parts[#parts+1] = (names.compact[key] or key) .. '=' .. pandoc.json.encode(attrs[key])
  end
  -- Compare characters, so a Chinese font name is not charged three times per character.
  return table.concat(parts, '\0'), utf8.len(table.concat(parts, ' ', 2))
end

--- Restore dotted local names to nested, canonical configuration fields.
local function definition(base, attrs)
  local result = {type='paragraph', basedOn=base}
  for key,value in pairs(attrs) do
    local group,child = key:match('^([^.]+)%.(.+)$')
    if group then
      result[group] = result[group] or {}
      result[group][child] = value
    else result[key] = value end
  end
  return pandoc.MetaMap(result)
end

--- Estimate the actual YAML overhead before replacing any formatting with references.
local function worthwhile(group, name, style)
  local savings = group.count * (group.length - #('custom-style="' .. name .. '"'))
  if savings <= 0 then return false end
  local meta = {papperSettings={docxStyle={[name]=style}}}
  local header = pandoc.write(pandoc.Pandoc({},meta), 'markdown',
    {template=pandoc.template.compile(pandoc.template.default('markdown')), wrap_text='none'})
  return savings > utf8.len(header)
end

--- Promote only formats whose repeated uses save space. Unmatched prose follows normal import.
function reuse.collect(meta, body, styles, property, heading_level, covers, insert_marker, marker)
  local groups, order = {}, {}
  --- Keep XML paragraphs outside the serializable layout records.
  local function add(attrs, base, entry)
    local key, length = signature(base, attrs)
    local g = groups[key]
    if not g then
      g = {attrs=attrs, base=base, length=length, count=0, entries={}}
      groups[key], order[#order+1] = g, g
    end
    g.count = g.count + 1
    g.entries[g.count] = entry
  end
  for _, record in ipairs(covers) do
    add(record.cover, record.inCell and 'Table Text' or 'Body Text', {record=record})
  end
  for _, p in ipairs(body.children) do
    if type(p)=='table' then
      local attrs = direct(p, styles, property, heading_level)
      if attrs and next(attrs) then add(attrs,'Body Text',{paragraph=p}) end
    end
  end
  local result = meta.papperSettings.docxStyle or {}
  local serial, count, generated = 0, 0, {}
  local reserved = {}
  for _, name in pairs(styles.names) do reserved[name:lower()] = true end
  for _, group in ipairs(order) do
    if group.count < 2 then goto continue end
    local name = 'Imported ' .. (serial+1)
    while reserved[name:lower()] or result[name] do
      serial = serial + 1
      name = 'Imported ' .. (serial+1)
    end
    local style = definition(group.base, group.attrs)
    if worthwhile(group, name, style) then
      serial = serial + 1
      result[name] = style
      generated[name] = true
      for _, entry in ipairs(group.entries) do
        local attrs = {['custom-style']=name}
        if entry.record then entry.record.cover = attrs
        else
          insert_marker(entry.paragraph, marker({cover=attrs}))
          count = count + 1
        end
      end
    end
    ::continue::
  end
  if next(result) then meta.papperSettings.docxStyle = pandoc.MetaMap(result) end
  return count, generated
end

--- Share one fence across consecutive body paragraphs, without crossing section boundaries.
function reuse.merge(blocks, generated)
  local result, previous = pandoc.Blocks {}, nil
  for _, block in ipairs(blocks) do
    local name = block.t == 'Div' and block.attributes['custom-style']
    if name and generated[name] and previous == name then
      local prior = result[#result]
      prior.content:extend(block.content)
      result[#result] = prior
    else
      result:insert(block)
    end
    previous = name
  end
  return result
end

return reuse
