-- Recover dynamic fields before Pandoc replaces them with cached display text.
-- PAGE becomes []{t="pageNum"} in body and stories. Other story fields, e.g.
-- NUMPAGES and STYLEREF, use the existing generic t="field" representation.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local xml = dofile(pandoc.path.join {directory, 'docx_layout_xml.lua'})
local fields = {}
local formats = {
  Arabic='decimal', ROMAN='upperRoman', roman='lowerRoman',
  ALPHABETIC='upperLetter', alphabetic='lowerLetter', ArabicDash='decimalEnclosedDash',
  Ordinal='ordinal', CardText='cardinalText', OrdText='ordinalText', Hex='hex',
}
local attributes = dofile(pandoc.path.join {directory, '../shared/element_attributes.lua'})
local catalog = attributes.load(pandoc.path.join {directory, '../shared/element-attributes.json'})
local section_formats = attributes.page_formats(catalog)
local sequence_kinds = {
  ['图']='fig', ['图表']='fig', figure='fig', fig='fig',
  ['表']='tbl', ['表格']='tbl', table='tbl', tbl='tbl',
  ['公式']='eq', ['式']='eq', equation='eq', eq='eq',
}

--- Identify a visible decimal counter. Hidden and repeated results don't define new targets.
function fields.sequence(record)
  if record.parent or not record.result:match('^%d+$') then return nil end
  local command, name, options = record.instruction:match('^%s*(%a+)%s+"?([^"%s]+)"?(.*)$')
  if command and command:upper() == 'SEQ' and not options:lower():match('\\[ch]%f[%W]') then
    local kind = sequence_kinds[name:lower():gsub('%.$', '')]
    if kind then return {sequence=kind, result=record.result} end
  end
end

--- Word defaults an omitted section format to decimal, while Papper carries formats forward.
function fields.page_format(format, previous)
  local current = section_formats[format] and format or 'decimal'
  local prior = section_formats[previous] and previous or 'decimal'
  if current ~= prior then return current end
end

--- Quote attributes using entities so nested Markdown doesn't consume Word field switches.
function fields.quote(value)
  return '"' .. tostring(value):gsub('&', '&amp;'):gsub('"', '&quot;')
    :gsub('\\', '&#92;'):gsub('\r', '&#13;'):gsub('\n', '&#10;'):gsub('\t', '&#9;') .. '"'
end

--- Express a field in supported Papper syntax, preserving unsupported PAGE switches generically.
local function fragment(record, all_fields)
  local instruction = record.instruction:gsub('%s+', ' '):match('^%s*(.-)%s*$')
  local command, rest = instruction:match('^(%a+)(.*)$')
  if not command then return nil end
  if command:upper() == 'PAGE' then
    -- A bare PAGE follows its section. Only a numeric switch pins the field format.
    local selected, unknown = nil, false
    for switch in rest:gmatch('\\%*%s+([^%s]+)') do
      if formats[switch] then selected = formats[switch]
      elseif switch:upper() ~= 'MERGEFORMAT' and switch:upper() ~= 'CHARFORMAT' then unknown = true end
    end
    -- Other PAGE options cannot be represented by pageNum, so keep the original
    -- Word instruction instead of silently changing the numbering format.
    local remaining = rest:gsub('\\%*%s+[^%s]+', ''):gsub('%s+', '')
    if not unknown and remaining == '' then
      return '[]{t="pageNum"' .. (selected and ' format=' .. fields.quote(selected) or '') .. '}'
    end
  elseif not all_fields then
    return nil
  end
  return '[]{t="field" instruction=' .. fields.quote(instruction)
    .. ' result=' .. fields.quote(record.result or '') .. '}'
end

--- Build a Word text node containing a collision-free marker.
local function text_node(context, text)
  return xml.word(context, 't', {xml.escape(text)})
end

--- Replace supported fields while retaining surrounding Word runs and typography.
function fields.prepare(root, all_fields, marker, recover_ref, recover_style_ref)
  local stack, unwrapped = {}, false
  --- Preserve Word counters and heading references before Pandoc reads the cached text.
  local function replacement(record)
    local reference = (recover_ref and recover_ref(record)) or (recover_style_ref and recover_style_ref(record))
    if type(reference) == 'table' and reference.sequence then
      -- A _Ref bookmark can wrap the cached digits inside SEQ. Mark only
      -- those text nodes so Pandoc can still see the original bookmark range.
      local token = marker(reference)
      for index, text in ipairs(record.runs) do text.children = {index == 1 and token or ''} end
      return nil
    end
    if reference then return reference end
    return fragment(record, all_fields)
  end
  --- Capture each visible result run once, including numbers split across formatting changes.
  local function append_text(record, node)
    record.result = record.result .. xml.decode(table.concat(node.children))
    record.runs[#record.runs + 1] = node
  end
  -- Field instructions may span several runs. Identify the complete field
  -- before editing its cached result; malformed/unclosed fields remain intact.
  local function scan(node)
    node._layout_owner = stack[#stack]
    if xml.is(node, 'fldSimple') then
      local instruction = xml.attr(node, 'instr') or ''
      local record = {instruction=instruction, result='', parent=stack[#stack], runs={}}
      xml.walk(node, function(child)
        if xml.is(child, 't') then append_text(record, child) end
      end)
      node._layout_fragment = replacement(record)
      if not node._layout_fragment then
        -- Pandoc's DOCX reader ignores w:fldSimple (except HYPERLINK), losing
        -- cached text such as STYLEREF/SEQ equation numbers. Unwrap unreplaced
        -- non-hyperlink simple fields into their cached runs.
        local command = instruction:match('^%s*(%a+)')
        if not command or command:upper() ~= 'HYPERLINK' then
          node._layout_unwrap = true
          unwrapped = true
        end
        for _, child in ipairs(node.children) do if type(child) == 'table' then scan(child) end end
      end
      return
    end
    if xml.is(node, 'fldChar') then
      local kind = xml.attr(node, 'fldCharType')
      if kind == 'begin' then
        local record = {instruction='', result='', parent=stack[#stack], runs={}}
        stack[#stack + 1], node._layout_begin = record, record
      elseif kind == 'separate' and stack[#stack] then
        stack[#stack].separated = true
      elseif kind == 'end' and stack[#stack] then
        local record = table.remove(stack)
        record.replacement = replacement(record)
      end
    elseif xml.is(node, 'instrText') and stack[#stack] then
      stack[#stack].instruction = stack[#stack].instruction .. xml.decode(table.concat(node.children))
    elseif xml.is(node, 't') then
      for _, record in ipairs(stack) do
        if record.separated then append_text(record, node) end
      end
    end
    for _, child in ipairs(node.children) do if type(child) == 'table' then scan(child) end end
  end
  scan(root)

  --- Find the outermost replaced field owning a cached result node.
  local function replaced(record)
    if not record then return nil end
    return replaced(record.parent) or (record.replacement and record or nil)
  end

  --- Rewrite only recognized fields; other body fields remain available to crossref recovery.
  local function rewrite(node)
    local owner = replaced(node._layout_owner)
    if node._layout_fragment and not owner then
      local run = xml.word(node, 'r', {text_node(node, marker(node._layout_fragment))})
      local first_run = xml.child(node, 'r')
      if first_run and xml.child(first_run, 'rPr') then table.insert(run.children, 1, xml.child(first_run, 'rPr')) end
      return run
    end
    if node._layout_begin and node._layout_begin.replacement and not owner then
      return text_node(node, marker(node._layout_begin.replacement))
    end
    if owner and not xml.is(node, 'r') and not xml.is(node, 'p') and not xml.is(node, 'hyperlink') then return nil end
    local children = {}
    for _, child in ipairs(node.children) do
      if type(child) == 'table' and child._layout_unwrap and not replaced(child._layout_owner) then
        local flattened = rewrite(child)
        if flattened then
          for _, item in ipairs(flattened.children) do children[#children + 1] = item end
        end
      else
        local value = child
        if type(child) == 'table' then value = rewrite(child) end
        if value then children[#children + 1] = value end
      end
    end
    node.children = children
    return node
  end
  return rewrite(root), unwrapped
end

return fields
