-- Share long, identical paragraph formats across title sheets, back-matter layout
-- sheets, and plain body text, after removing attributes already matched by the
-- effective Body Text / Table Text baseline.
-- For example, repeated title-sheet cells can use custom-style="Imported 1"
-- with one docxStyle definition inheriting Table Text, while body paragraphs whose
-- direct formatting merely duplicates Body Text emit no wrapper at all.
local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local xml = dofile(pandoc.path.join {directory, 'docx_layout_xml.lua'})
local names = dofile(pandoc.path.join {directory, 'docx_layout_names.lua'})
local spacing_mod = dofile(pandoc.path.join {directory, 'docx_layout_spacing.lua'})
local reuse = {}

local font_aliases = {
  simsun='宋体', nsimsun='新宋体', simhei='黑体', kaiti='楷体', fangsong='仿宋',
  ['microsoft yahei']='微软雅黑', dengxian='等线',
}

--- Normalize localized East Asian font aliases and ASCII case for baseline comparison.
local function font_key(name)
  if not name then return nil end
  local lower = tostring(name):lower()
  return font_aliases[lower] or lower
end

--- Parse a length string in pt into a number for tolerant baseline comparison.
local function parse_pt(value)
  if type(value) == 'number' then return value end
  if type(value) ~= 'string' then return nil end
  local n = tonumber(value:match('^([%d.]+)%s*pt$'))
  return n
end

--- Parse a lineSpacing string as either exact pt or an auto multiplier.
local function parse_line(value)
  if value == nil then return nil end
  local text = tostring(value)
  local pt_val = parse_pt(text)
  if pt_val then return 'exact', pt_val end
  local mult = tonumber(text)
  if mult then return 'auto', mult end
end

--- Read a simple attribute without treating an omitted value as an explicit zero.
local function attr(node, key)
  if node then return xml.attr(node, key or 'val') end
end

--- Resolve one named paragraph style from reference.docx plus meta overrides into flat keys.
local function resolve_reference_baseline(ref_styles, style_name, meta_styles, aliases)
  local base = {}
  local target
  if ref_styles then
    for id, name in pairs(ref_styles.names) do
      if name:lower() == style_name:lower() then target = ref_styles[id]; break end
    end
  end
  if target then
    -- Resolve alignment, spacing, indentation, and run defaults through basedOn chain.
    local function resolve_ppr(prop_name)
      local cur, seen = target, {}
      while cur and not seen[cur] do
        seen[cur] = true
        local node = xml.child(xml.child(cur, 'pPr'), prop_name)
        if node then return node end
        cur = ref_styles[attr(xml.child(cur, 'basedOn'))]
      end
      return xml.child(ref_styles.defaults, prop_name)
    end
    local jc = resolve_ppr('jc')
    local align = attr(jc)
    base.alignment = ({both='justify', start='left', ['end']='right', left='left',
      right='right', center='center', distribute='distribute'})[align] or 'left'
    local sp = spacing_mod.resolve(nil, target, ref_styles)
    local line = tonumber(sp.line or '')
    local rule = sp.lineRule or 'auto'
    if line and line > 0 then
      if rule == 'exact' then base.lineSpacing = ('%gpt'):format(line / 20)
      elseif rule == 'auto' then base.lineSpacing = ('%.8g'):format(line / 240) end
    end
    base['paragraphSpacing.before'] = ('%gpt'):format((tonumber(sp.before or '') or 0) / 20)
    base['paragraphSpacing.after'] = ('%gpt'):format((tonumber(sp.after or '') or 0) / 20)
    local ind = resolve_ppr('ind')
    local flc = tonumber(attr(ind, 'firstLineChars') or '')
    if flc and flc > 0 then base.firstLineIndentChars = tostring(flc / 100)
    else base.firstLineIndentChars = '0' end
    base['indentation.left'] = ('%gpt'):format((tonumber(attr(ind, 'left') or '') or 0) / 20)
    base['indentation.right'] = ('%gpt'):format((tonumber(attr(ind, 'right') or '') or 0) / 20)
    local size, chinese, western
    local cur, seen = target, {}
    while cur and not seen[cur] do
      seen[cur] = true
      local rpr = xml.child(cur, 'rPr')
      local fonts = xml.child(rpr, 'rFonts')
      size = size or attr(xml.child(rpr, 'sz'))
      chinese = chinese or attr(fonts, 'eastAsia')
      western = western or attr(fonts, 'ascii') or attr(fonts, 'hAnsi')
      cur = ref_styles[attr(xml.child(cur, 'basedOn'))]
    end
    local rdef = ref_styles.run_defaults
    if rdef then
      local fonts = xml.child(rdef, 'rFonts')
      size = size or attr(xml.child(rdef, 'sz'))
      chinese = chinese or attr(fonts, 'eastAsia')
      western = western or attr(fonts, 'ascii') or attr(fonts, 'hAnsi')
    end
    if tonumber(size or '') then base.fontSize = ('%gpt'):format(tonumber(size) / 2) end
    if chinese then base['fontFamily.chinese'] = chinese end
    if western then base['fontFamily.western'] = western end
  end
  -- Overlay overrides already recorded in meta.papperSettings.docxStyle (e.g. Body Text lineSpacing).
  if meta_styles then
    for _, key in ipairs(aliases) do
      local entry = meta_styles[key]
      if type(entry) == 'table' then
        for field, val in pairs(entry) do
          if field == 'fontFamily' and type(val) == 'table' then
            for slot, fv in pairs(val) do
              base['fontFamily.' .. slot] = pandoc.utils.stringify(fv)
            end
          elseif field == 'paragraphSpacing' and type(val) == 'table' then
            for side, sv in pairs(val) do
              base['paragraphSpacing.' .. side] = pandoc.utils.stringify(sv)
            end
          elseif field == 'indentation' and type(val) == 'table' then
            for side, iv in pairs(val) do
              base['indentation.' .. side] = pandoc.utils.stringify(iv)
            end
          else
            base[field] = pandoc.utils.stringify(val)
          end
        end
      end
    end
  end
  return base
end

--- Compute effective Body Text and Table Text baselines from the staged build reference and YAML meta.
function reuse.baselines(meta, styles_from)
  local ref_styles
  local path = os.getenv('PAPPER_CONVERT_TOC_REFERENCE')
  if path and styles_from then
    local ok, bytes = pcall(pandoc.system.read_file, path, true)
    if ok and bytes then
      for _, part in ipairs(pandoc.zip.Archive(bytes).entries) do
        if part.path == 'word/styles.xml' then
          ref_styles = styles_from(part:contents())
          break
        end
      end
    end
  end
  local meta_styles = meta and meta.papperSettings and meta.papperSettings.docxStyle or nil
  return {
    ['Body Text'] = resolve_reference_baseline(ref_styles, 'Body Text', meta_styles, {'Body Text', '正文文本'}),
    ['Table Text'] = resolve_reference_baseline(ref_styles, 'Table Text', meta_styles, {'Table Text', '表格文本'}),
  }
end

--- Strip attributes from `attrs` that already match the effective baseline style.
function reuse.diff(attrs, base)
  if not attrs or not base or not next(base) then return attrs end
  local out = {}
  for key, value in pairs(attrs) do
    local bval = base[key]
    local same = false
    if key == 'fontFamily.chinese' or key == 'fontFamily.western' then
      same = bval ~= nil and font_key(value) == font_key(bval)
    elseif key == 'fontSize' or key == 'paragraphSpacing.before' or key == 'paragraphSpacing.after'
      or key == 'indentation.left' or key == 'indentation.right' then
      local a, b = parse_pt(value), parse_pt(bval)
      same = a ~= nil and b ~= nil and math.abs(a - b) < 0.05
    elseif key == 'indentation.hanging' then
      local a = parse_pt(value)
      same = a ~= nil and a < 0.05
    elseif key == 'indentation.firstLine' then
      local a = parse_pt(value)
      local b_flc = tonumber(base.firstLineIndentChars or '0') or 0
      same = a ~= nil and a < 0.05 and b_flc < 0.01
    elseif key == 'firstLineIndentChars' then
      local a, b = tonumber(value), tonumber(bval)
      same = a ~= nil and b ~= nil and math.abs(a - b) < 0.01
    elseif key == 'lineSpacing' then
      local ak, av = parse_line(value)
      local bk, bv = parse_line(bval)
      same = ak ~= nil and ak == bk and math.abs(av - bv) < (ak == 'auto' and 0.005 or 0.05)
    else
      same = bval ~= nil and tostring(value) == tostring(bval)
    end
    if not same then out[key] = value end
  end
  return out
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
local function worthwhile(group, name, style, reference_key)
  local key = reference_key or 'custom-style'
  local uses = group.blocks or group.count
  local savings = uses * (group.length - #(key .. '="' .. name .. '"'))
  if savings <= 0 then return false end
  local meta = {papperSettings={docxStyle={[name]=style}}}
  local header = pandoc.write(pandoc.Pandoc({},meta), 'markdown',
    {template=pandoc.template.compile(pandoc.template.default('markdown')), wrap_text='none'})
  return savings > utf8.len(header)
end

--- Return true when a body paragraph is visible to Pandoc or ends a section.
local function breaks_run(node)
  if not xml.is(node, 'p') then return true end
  if xml.text(node):find('%S') then return true end
  if xml.child(xml.child(node, 'pPr'), 'sectPr') then return true end
  local visible = false
  xml.walk(node, function(child)
    if xml.is(child, 'drawing') or xml.is(child, 'object') or xml.is(child, 'pict') then
      visible = true
    end
  end)
  return visible
end

--- Promote only formats whose repeated uses save space. Unmatched prose follows normal import.
function reuse.collect(meta, body, styles, property, heading_level, covers, insert_marker, marker, baselines)
  local groups, order = {}, {}
  --- Keep XML paragraphs outside the serializable layout records.
  local function add(attrs, base, entry, starts_block)
    local key, length = signature(base, attrs)
    local g = groups[key]
    if not g then
      g = {attrs=attrs, base=base, length=length, count=0, blocks=0, entries={}}
      groups[key], order[#order+1] = g, g
    end
    g.count = g.count + 1
    if starts_block then g.blocks = g.blocks + 1 end
    g.entries[g.count] = entry
    return key
  end
  for _, record in ipairs(covers) do
    -- Skip empty markers and cell overrides whose table already carries inline hoisted typography
    -- (direct table formatting overrides paragraph styles in Word, so those overrides stay inline).
    if record.inCell and not record.hoistedParent and record.cover and next(record.cover) then
      add(record.cover, 'Table Text', {record=record}, true)
    end
  end
  local body_base = baselines and baselines['Body Text'] or nil
  local prev_key = nil
  for _, p in ipairs(body.children) do
    if type(p) == 'table' then
      local key = nil
      if p._coverRecord then
        key = add(p._coverRecord.cover, 'Body Text', {record=p._coverRecord}, false)
        if key ~= prev_key then groups[key].blocks = groups[key].blocks + 1 end
        prev_key = xml.child(xml.child(p, 'pPr'), 'sectPr') and nil or key
      elseif xml.is(p, 'p') then
        local attrs = direct(p, styles, property, heading_level)
        if attrs and next(attrs) and next(reuse.diff(attrs, body_base)) then
          key = add(attrs, 'Body Text', {paragraph=p}, false)
          if key ~= prev_key then groups[key].blocks = groups[key].blocks + 1 end
          prev_key = xml.child(xml.child(p, 'pPr'), 'sectPr') and nil or key
        elseif breaks_run(p) then
          prev_key = nil
        end
      else
        prev_key = nil
      end
    end
  end
  local result = meta.papperSettings.docxStyle or {}
  local serial, count, generated = 0, 0, {}
  local reserved = {}
  for _, name in pairs(styles.names) do reserved[name:lower()] = true end
  for _, group in ipairs(order) do
    if group.blocks < 2 then goto continue end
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
  -- Promote repeated uniform table cell styles (cover or back-matter tables) to
  -- text-style="Imported N" only when sharing a named style saves space over inline attributes.
  local table_groups, table_order = {}, {}
  for _, node in ipairs(body.children) do
    if xml.is(node, 'tbl') then
      local cell_attrs, kind
      if node.coverTableMeta and node.coverTableMeta.uniform and next(node.coverTableMeta.hoisted) then
        cell_attrs, kind = node.coverTableMeta.hoisted, 'cover'
      elseif node.backMatterCellStyle and next(node.backMatterCellStyle) then
        cell_attrs, kind = node.backMatterCellStyle, 'backmatter'
      end
      if cell_attrs then
        local key, length = signature('Table Text', cell_attrs)
        local g = table_groups[key]
        if not g then
          g = {attrs=cell_attrs, length=length, count=0, targets={}}
          table_groups[key], table_order[#table_order + 1] = g, g
        end
        g.count = g.count + 1
        g.targets[g.count] = {node=node, kind=kind}
      end
    end
  end
  for _, group in ipairs(table_order) do
    if group.count >= 2 then
      local name = 'Imported ' .. (serial + 1)
      while reserved[name:lower()] or result[name] do
        serial = serial + 1
        name = 'Imported ' .. (serial + 1)
      end
      local style = definition('Table Text', group.attrs)
      if worthwhile(group, name, style, 'text-style') then
        serial = serial + 1
        result[name] = style
        generated[name] = true
        for _, target in ipairs(group.targets) do
          if target.kind == 'cover' then
            target.node.coverTableMeta.attrs['custom-text-style'] = name
            target.node.coverTableMeta.hoisted = {}
          else
            target.node.customTextStyle = name
            target.node.backMatterCellStyle = nil
          end
        end
      end
    end
  end
  if next(result) then meta.papperSettings.docxStyle = pandoc.MetaMap(result) end
  return count, generated
end

--- Build a stable merge key for consecutive generated-style or inline-format Divs.
local function merge_key(block, generated)
  if block.t ~= 'Div' or block.identifier ~= '' or #block.classes > 0 then return nil end
  local style = block.attributes['custom-style']
  if style then
    return generated[style] and ('style\0' .. style) or nil
  end
  if block.attributes.t ~= nil then return nil end
  local keys = {}
  for key in pairs(block.attributes) do keys[#keys + 1] = key end
  if #keys == 0 then return nil end
  table.sort(keys)
  local parts = {}
  for index, key in ipairs(keys) do
    parts[index] = key .. '=' .. tostring(block.attributes[key])
  end
  return 'inline\0' .. table.concat(parts, '\0')
end

--- Share one fence across consecutive body paragraphs with identical formatting,
--- without crossing section boundaries.
function reuse.merge(blocks, generated)
  local result, previous = pandoc.Blocks {}, nil
  for _, block in ipairs(blocks) do
    local key = merge_key(block, generated)
    if key and previous == key then
      local prior = result[#result]
      prior.content:extend(block.content)
      result[#result] = prior
    else
      result:insert(block)
    end
    previous = key
  end
  return result
end

return reuse
