-- Recover a standalone Word TOC across paragraphs, including nested PAGEREF
-- fields. Keep its cached paragraphs as the fallback of ::: {t="toc" title=""}
-- so a separately authored heading is never duplicated on rebuild.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local xml = dofile(pandoc.path.join {directory, 'docx_layout_xml.lua'})
local toc = {}

--- Accept heading lists only. Custom styles, caption lists and partial ranges stay static.
local function heading_depth(instruction)
  local code = instruction:lower():match('^%s*toc%f[^%w_](.*)$')
  if not code then return nil end
  local depth = code:match('\\o%s*"1%-([1-9])"')
  code = code:gsub('\\o%s*"1%-[1-9]"', '', 1)
  code = code:gsub('\\[hzu]', ''):gsub('%s+', '')
  if code == '' then return depth or '3' end
end

--- Locate complete fields occupying whole paragraphs, with no adjacent prose to hide.
function toc.find(children)
  local stack, max_depth = {}, 0
  for _, paragraph in ipairs(children) do
    if xml.is(paragraph, 'p') then
      local occupied, finished = false, nil
      --- Count nested fields but read only the instruction of the outer field.
      local function scan(node)
        local current = stack[#stack]
        if xml.is(node, 'fldChar') then
          local kind = xml.attr(node, 'fldCharType')
          if kind == 'begin' then
            stack[#stack + 1] = {start=paragraph, code='', standalone=not occupied}
            occupied, finished = true, nil
          elseif kind == 'separate' and current then
            current.separated = true
          elseif kind == 'end' and current then
            table.remove(stack)
            if #stack == 0 and current.standalone then finished = current end
            occupied = true
          end
        elseif xml.is(node, 'instrText') and #stack == 1 and not current.separated then
          current.code = current.code .. xml.decode(table.concat(node.children))
        elseif xml.is(node, 'fldSimple') then
          if not current then
            finished = not occupied and {start=paragraph, code=xml.attr(node, 'instr') or ''} or nil
            occupied = true
          end
          return -- Its cached runs are inside the field, not adjacent prose.
        elseif not current and ((xml.is(node, 't') and table.concat(node.children):find('%S'))
            or xml.is(node, 'drawing') or xml.is(node, 'object') or xml.is(node, 'pict') or xml.is(node, 'br')) then
          occupied, finished = true, nil
          return
        end
        for _, child in ipairs(node.children) do
          if type(child) == 'table' then scan(child) end
        end
      end
      scan(paragraph)
      local depth = finished and heading_depth(finished.code)
      if depth then
        finished.start._tocDepth, paragraph._tocEnd = depth, true
        max_depth = math.max(max_depth, tonumber(depth))
      end
      if xml.child(xml.child(paragraph, 'pPr'), 'sectPr') then stack = {} end
    elseif type(paragraph) == 'table' then
      stack = {}
      if xml.is(paragraph, 'sdt') then
        local content = xml.child(paragraph, 'sdtContent')
        if content then max_depth = math.max(max_depth, toc.find(content.children)) end
      end
    end
  end
  return max_depth
end

--- Place boundaries inside Word content controls so their heading stays outside the field.
function toc.mark(children, boundary)
  local result = {}
  for _, child in ipairs(children) do
    if xml.is(child, 'sdt') then
      local content = xml.child(child, 'sdtContent')
      if content then content.children = toc.mark(content.children, boundary) end
    end
    if child._tocDepth then result[#result + 1] = boundary({tocDepth=child._tocDepth}) end
    result[#result + 1] = child
    if child._tocEnd then result[#result + 1] = boundary({tocEnd=true}) end
  end
  return result
end

--- Wrap the reader's formatted blocks, leaving later bookmark cleanup to unwrap Word links.
function toc.restore(blocks, records)
  local result, entries, depth = pandoc.Blocks {}
  for _, block in ipairs(blocks) do
    local record = block.t == 'Para' and records[pandoc.utils.stringify(block)]
    if record and record.tocDepth then
      entries, depth = pandoc.Blocks {}, record.tocDepth
    elseif record and record.tocEnd then
      local attrs = pandoc.Attr('', {}, {{'t','toc'}, {'title',''}, {'depth',depth}})
      result:insert(pandoc.Div(entries, attrs))
      entries = nil
    else
      (entries or result):insert(block)
    end
  end
  assert(not entries, 'Unclosed imported TOC')
  return result
end

return toc
