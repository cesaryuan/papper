-- Recover both native Word TOC fields (as ::: {t="toc" title=""}) and static
-- or manual TOC 1..9 directories (as ::: {.manual-toc} nested lists).
-- For automatic TOC fields, cached paragraphs remain as HTML/LaTeX fallback.
-- For static/manual TOC blocks (e.g., hand-translated English Contents using
-- TOC 1..3 styles with right-aligned tab stops and page numbers, or round-tripped
-- Papper manual TOCs with PAGEREF fields), recover nested list items, preserve
-- cached page numbers as {page="..."}, and link entries to heading targets when
-- an exact bookmark or unique chapter/section number match exists.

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

--- Map a paragraph's style ID or display name to a TOC level 1..9.
local function toc_style_level(paragraph, styles)
  local style_node = xml.child(xml.child(paragraph, 'pPr'), 'pStyle')
  local id = style_node and xml.attr(style_node, 'val')
  if not id then return nil end
  local candidates = {id, styles and styles.names and styles.names[id]}
  for _, raw in ipairs(candidates) do
    if raw then
      local key = raw:lower():gsub('%s+', '')
      local level = tonumber(key:match('^toc([1-9])$') or key:match('^目录([1-9])$') or '')
      if level then return level end
    end
  end
  return nil
end

--- Inspect the explicit right-aligned tab leader on a TOC paragraph or its style chain.
local function toc_leader(paragraph, styles)
  local function from_tabs(tabs)
    if not tabs then return nil end
    local leader
    for _, tab in ipairs(tabs.children) do
      if xml.is(tab, 'tab') and xml.attr(tab, 'val') == 'right' then
        leader = xml.attr(tab, 'leader') or 'none'
      end
    end
    return leader
  end
  local direct = from_tabs(xml.child(xml.child(paragraph, 'pPr'), 'tabs'))
  if direct then return direct end
  local style_node = xml.child(xml.child(paragraph, 'pPr'), 'pStyle')
  local style = style_node and styles and styles[xml.attr(style_node, 'val')]
  local seen = {}
  while style and not seen[style] do
    seen[style] = true
    local inherited = from_tabs(xml.child(xml.child(style, 'pPr'), 'tabs'))
    if inherited then return inherited end
    local parent = xml.child(style, 'basedOn')
    style = parent and styles[xml.attr(parent, 'val')] or nil
  end
  return nil
end

--- Parse a PAGEREF target bookmark name from a Word field instruction.
local function pageref_bookmark(instruction)
  local rest = instruction:match('^%s*[Pp][Aa][Gg][Ee][Rr][Ee][Ff]%s+(.+)$')
  if not rest then return nil end
  return rest:match('^"([^"]+)"') or rest:match('^(%S+)')
end

--- Inspect a TOC-styled paragraph for tabs, trailing page token, hyperlinks, and PAGEREF fields.
local function inspect_manual_entry(paragraph)
  local has_tab, has_pageref, bookmark = false, false, nil
  local stack = {}
  local function walk(node)
    if xml.is(node, 'hyperlink') then
      local anchor = xml.attr(node, 'anchor')
      if anchor and anchor ~= '' and not bookmark then bookmark = anchor end
    elseif xml.is(node, 'tab') then
      has_tab = true
    elseif xml.is(node, 'fldSimple') then
      local name = pageref_bookmark(xml.attr(node, 'instr') or '')
      if name then
        has_pageref = true
        bookmark = bookmark or name
      end
    elseif xml.is(node, 'fldChar') then
      local kind = xml.attr(node, 'fldCharType')
      if kind == 'begin' then
        stack[#stack + 1] = {code='', separated=false}
      elseif kind == 'separate' and stack[#stack] then
        stack[#stack].separated = true
      elseif kind == 'end' and stack[#stack] then
        local current = table.remove(stack)
        local name = pageref_bookmark(current.code)
        if name then
          has_pageref = true
          bookmark = bookmark or name
        end
      end
    elseif xml.is(node, 'instrText') and stack[#stack] and not stack[#stack].separated then
      stack[#stack].code = stack[#stack].code .. xml.decode(table.concat(node.children))
    end
    for _, child in ipairs(node.children) do
      if type(child) == 'table' then walk(child) end
    end
  end
  walk(paragraph)
  return has_tab, has_pageref, bookmark
end

--- Unwrap hyperlinks and PAGEREF fields inside a confirmed manual TOC paragraph
--- so Pandoc reads the entry title and cached page number cleanly without nested links or raw fields.
local function flatten_manual_entry(paragraph)
  -- First unwrap w:hyperlink elements inside the paragraph.
  local function unwrap_hyperlinks(node)
    local out = {}
    for _, child in ipairs(node.children) do
      if xml.is(child, 'hyperlink') then
        unwrap_hyperlinks(child)
        for _, grand in ipairs(child.children) do out[#out + 1] = grand end
      else
        if type(child) == 'table' then unwrap_hyperlinks(child) end
        out[#out + 1] = child
      end
    end
    node.children = out
  end
  unwrap_hyperlinks(paragraph)

  -- Unwrap simple and complex PAGEREF fields into their cached display runs.
  local result, i = {}, 1
  local children = paragraph.children
  while i <= #children do
    local child = children[i]
    if xml.is(child, 'fldSimple') and pageref_bookmark(xml.attr(child, 'instr') or '') then
      for _, inner in ipairs(child.children) do result[#result + 1] = inner end
      i = i + 1
    elseif xml.is(child, 'r') then
      local fld = xml.child(child, 'fldChar')
      if fld and xml.attr(fld, 'fldCharType') == 'begin' then
        -- Scan forward to matching end to see if this complex field is a PAGEREF.
        local depth, sep_idx, end_idx, code_parts = 1, nil, nil, {}
        local j = i + 1
        while j <= #children and depth > 0 do
          local node = children[j]
          if xml.is(node, 'r') then
            local marker = xml.child(node, 'fldChar')
            if marker then
              local kind = xml.attr(marker, 'fldCharType')
              if kind == 'begin' then depth = depth + 1
              elseif kind == 'separate' and depth == 1 then sep_idx = j
              elseif kind == 'end' then
                depth = depth - 1
                if depth == 0 then end_idx = j end
              end
            elseif depth == 1 and not sep_idx then
              local instr = xml.child(node, 'instrText')
              if instr then code_parts[#code_parts + 1] = xml.decode(table.concat(instr.children)) end
            end
          end
          j = j + 1
        end
        if end_idx and pageref_bookmark(table.concat(code_parts)) then
          if sep_idx then
            for k = sep_idx + 1, end_idx - 1 do result[#result + 1] = children[k] end
          end
          i = end_idx + 1
        else
          result[#result + 1] = child
          i = i + 1
        end
      else
        result[#result + 1] = child
        i = i + 1
      end
    else
      result[#result + 1] = child
      i = i + 1
    end
  end
  paragraph.children = result
  paragraph.dirty = true
end

--- Detect contiguous static/manual TOC 1..9 blocks outside native Word TOC fields.
function toc.find_manual(children, styles)
  local in_auto_toc = false
  local run, max_depth = {}, 0

  local function flush_run()
    if #run == 0 then return end
    local tab_count, pageref_count = 0, 0
    for _, item in ipairs(run) do
      if item.hasTab then tab_count = tab_count + 1 end
      if item.hasPageref then pageref_count = pageref_count + 1 end
    end
    -- Require at least 2 tabbed TOC entries (or 1 entry carrying an explicit PAGEREF)
    -- so isolated accidental TOC-styled paragraphs stay untouched.
    if tab_count >= 2 or pageref_count >= 1 then
      local leader
      for _, item in ipairs(run) do
        flatten_manual_entry(item.node)
        item.node._manualTocEntry = {
          level = item.level,
          bookmark = item.bookmark,
          hasTab = item.hasTab,
        }
        max_depth = math.max(max_depth, item.level)
        if not leader and item.hasTab then
          leader = toc_leader(item.node, styles)
        end
      end
      run[1].node._manualTocStart = {
        leader = (leader == 'hyphen' or leader == 'underscore' or leader == 'none') and leader or nil,
      }
      run[#run].node._manualTocEnd = true
    end
    run = {}
  end

  for _, child in ipairs(children) do
    if xml.is(child, 'p') then
      if child._tocDepth then
        flush_run()
        in_auto_toc = true
      end
      if not in_auto_toc then
        local level = toc_style_level(child, styles)
        local text = xml.text(child)
        if level and text:find('%S') then
          local has_tab, has_pageref, bookmark = inspect_manual_entry(child)
          run[#run + 1] = {
            node = child,
            level = level,
            hasTab = has_tab,
            hasPageref = has_pageref,
            bookmark = bookmark,
          }
          if xml.child(xml.child(child, 'pPr'), 'sectPr') then flush_run() end
        else
          flush_run()
        end
      end
      if child._tocEnd then in_auto_toc = false end
    else
      flush_run()
    end
  end
  flush_run()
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

--- Replace the last w:tab inside a manual TOC paragraph with a split marker token.
local function mark_last_tab(paragraph, token)
  local last_tab
  xml.walk(paragraph, function(node)
    if xml.is(node, 'tab') then last_tab = node end
  end)
  if not last_tab then return false end
  last_tab.name = last_tab.name:gsub('tab$', 't')
  last_tab.attrs, last_tab.children, last_tab.dirty = {}, {token}, true
  paragraph.dirty = true
  return true
end

--- Mark manual TOC boundaries, entry levels, tab splits, and bookmark probes.
function toc.mark_manual(children, body, marker, insert_marker, boundary)
  local result, probes, probe_tokens = {}, {}, {}
  for _, child in ipairs(children) do
    if child._manualTocStart then
      result[#result + 1] = boundary({manualTocStart=true, leader=child._manualTocStart.leader})
    end
    if child._manualTocEntry then
      local info = child._manualTocEntry
      local probe
      if info.bookmark then
        probe = probe_tokens[info.bookmark]
        if not probe then
          probe = marker({manualTocProbeLink=true})
          probe_tokens[info.bookmark] = probe
          probes[#probes + 1] = {bookmark=info.bookmark, token=probe}
        end
      end
      insert_marker(child, marker({manualTocEntry={level=info.level, probe=probe}}))
      if info.hasTab then
        mark_last_tab(child, marker({manualTocTab=true}))
      end
    end
    result[#result + 1] = child
    if child._manualTocEnd then
      result[#result + 1] = boundary({manualTocEnd=true})
    end
  end
  local probe_paragraph
  if #probes > 0 then
    local probe_marker = marker({manualTocProbe=true})
    probe_paragraph = xml.word(body, 'p', {
      xml.word(body, 'r', {xml.word(body, 't', {probe_marker})}),
    })
    for _, item in ipairs(probes) do
      local link = xml.word(body, 'hyperlink', {
        xml.word(body, 'r', {xml.word(body, 't', {item.token})}),
      })
      local ns_prefix = link.name:match('^(.-):')
      xml.set(link, ns_prefix .. ':anchor', item.bookmark)
      probe_paragraph.children[#probe_paragraph.children + 1] = link
    end
  end
  return result, probe_paragraph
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

--- Trim whitespace inlines at the start and end of an inline list.
local function trim_inlines(inlines)
  local first, last = 1, #inlines
  while first <= last and (inlines[first].t == 'Space' or inlines[first].t == 'SoftBreak') do
    first = first + 1
  end
  while last >= first and (inlines[last].t == 'Space' or inlines[last].t == 'SoftBreak') do
    last = last - 1
  end
  local trimmed = pandoc.Inlines {}
  for i = first, last do trimmed:insert(inlines[i]) end
  return trimmed
end

--- Extract a chapter/section number key from a manual TOC entry label for conservative heading binding.
local function extract_section_number(label_text, level)
  if level == 1 then
    local chapter = label_text:match('^%s*[Cc][Hh][Aa][Pp][Tt][Ee][Rr]%s+(%d+)%f[^%d%.]')
      or label_text:match('^%s*第%s*(%d+)%s*章')
      or label_text:match('^%s*(%d+)%s+%S')
    return chapter
  end
  local num = label_text:match('^%s*(%d+%.%d+[%.%d]*)%f[^%d%.]')
  if not num then return nil end
  local _, dots = num:gsub('%.', '')
  if dots + 1 == level then return num end
  return nil
end

--- Build a nested BulletList tree from flat {level, inlines} manual TOC entries.
local function build_nested_list(entries)
  local function build(start_index, min_level)
    local items, index = {}, start_index
    while index <= #entries and entries[index].level >= min_level do
      local entry = entries[index]
      index = index + 1
      local item = pandoc.Blocks {pandoc.Plain(entry.inlines)}
      if index <= #entries and entries[index].level > entry.level then
        local child
        child, index = build(index, entries[index].level)
        item:insert(child)
      end
      items[#items + 1] = item
    end
    return pandoc.BulletList(items), index
  end
  local list = build(1, entries[1].level)
  return list
end

--- Restore marked static/manual TOC ranges into ::: {.manual-toc} nested lists with bound targets.
function toc.restore_manual(document, records)
  -- Step 1: extract bookmark probe resolutions and remove the temporary probe paragraph.
  local probe_targets = {}
  local cleaned_blocks = pandoc.Blocks {}
  for _, block in ipairs(document.blocks) do
    local is_probe = false
    if block.t == 'Para' and #block.content >= 1 and block.content[1].t == 'Str' then
      local first_record = records[block.content[1].text]
      if first_record and first_record.manualTocProbe then
        is_probe = true
        for _, inline in ipairs(block.content) do
          if inline.t == 'Link' and inline.target:sub(1, 1) == '#' then
            probe_targets[pandoc.utils.stringify(inline.content)] = inline.target:sub(2)
          end
        end
      end
    end
    if not is_probe then cleaned_blocks:insert(block) end
  end
  document.blocks = cleaned_blocks

  -- Step 2: index existing targets, map in-heading bookmarks to their Header IDs,
  -- and index unique numbered headings in document order (skipping blocks inside manual TOCs).
  local valid_ids = {}
  local anchor_to_header = {}
  local heading_by_number = {}
  local counters = {0, 0, 0, 0, 0, 0, 0, 0, 0}
  local function record_id(el)
    if el.identifier and el.identifier ~= '' then valid_ids[el.identifier] = true end
  end
  local in_manual = false
  local indexed_blocks = pandoc.Blocks {}
  for _, block in ipairs(document.blocks) do
    local token = (block.t == 'Para' or block.t == 'Plain') and pandoc.utils.stringify(block) or nil
    local record = token and records[token]
    if record and record.manualTocStart then
      in_manual = true
      indexed_blocks:insert(block)
    elseif record and record.manualTocEnd then
      in_manual = false
      indexed_blocks:insert(block)
    elseif in_manual then
      indexed_blocks:insert(block)
    else
      local walked = pandoc.Div({block}):walk({
        Header = function(header)
          record_id(header)
          if header.identifier ~= '' then
            header = header:walk({
              Span = function(span)
                if span.identifier ~= '' then
                  anchor_to_header[span.identifier] = header.identifier
                  if #span.content == 0 and span.identifier:match('^_?PapperPage_') then
                    return {}
                  end
                end
              end,
            })
          end
          if not header.classes:includes('unnumbered') and header.level >= 1 and header.level <= 9 then
            counters[header.level] = counters[header.level] + 1
            for k = header.level + 1, 9 do counters[k] = 0 end
            local parts = {}
            for k = 1, header.level do parts[k] = tostring(counters[k]) end
            local key = table.concat(parts, '.')
            if heading_by_number[key] == nil and header.identifier ~= '' then
              heading_by_number[key] = header.identifier
            else
              heading_by_number[key] = false -- Ambiguous; never guess.
            end
          end
          return header
        end,
        Div = record_id, Figure = record_id, Table = record_id, Span = record_id,
      })
      indexed_blocks:insert(walked.content[1])
    end
  end
  document.blocks = indexed_blocks

  -- Step 3: reconstruct each marked manual TOC range.
  local result = pandoc.Blocks {}
  local active, active_leader = nil, nil
  for _, block in ipairs(document.blocks) do
    local token = (block.t == 'Para' or block.t == 'Plain') and pandoc.utils.stringify(block) or nil
    local record = token and records[token]
    if record and record.manualTocStart then
      active, active_leader = {}, record.leader
    elseif record and record.manualTocEnd then
      if active and #active > 0 then
        local linked, static_count = 0, 0
        for _, item in ipairs(active) do
          if item.linked then linked = linked + 1 else static_count = static_count + 1 end
        end
        local attrs = {}
        if active_leader then attrs[#attrs + 1] = {'leader', active_leader} end
        result:insert(pandoc.Div({build_nested_list(active)}, pandoc.Attr('', {'manual-toc'}, attrs)))
        io.stderr:write(('[convert] Recovered manual TOC with %d entries (%d linked to headings, %d static)\n')
          :format(#active, linked, static_count))
      end
      active, active_leader = nil, nil
    elseif active then
      -- TOC styles based on Heading 1..9 can be read as Header blocks by Pandoc.
      if block.t == 'Para' or block.t == 'Plain' or block.t == 'Header' then
        local entry_info, seen_tab = nil, false
        local left, right = pandoc.Inlines {}, pandoc.Inlines {}
        for _, inline in ipairs(block.content) do
          if inline.t == 'Span' and inline.classes:includes('papper-manual-toc-entry') then
            entry_info = records[inline.identifier] and records[inline.identifier].manualTocEntry
          elseif inline.t == 'Span' and inline.classes:includes('papper-manual-toc-tab') then
            seen_tab = true
          elseif seen_tab then
            right:insert(inline)
          else
            left:insert(inline)
          end
        end
        local label = trim_inlines(left)
        local page = pandoc.utils.stringify(right):gsub('^%s+', ''):gsub('%s+$', '')
        if #label > 0 then
          local level = entry_info and entry_info.level or 1
          local target = entry_info and entry_info.probe and probe_targets[entry_info.probe] or nil
          if target and anchor_to_header[target] then target = anchor_to_header[target] end
          if target and not valid_ids[target] then target = nil end
          if not target then
            local num = extract_section_number(pandoc.utils.stringify(label), level)
            local matched = num and heading_by_number[num]
            if type(matched) == 'string' and matched ~= '' then target = matched end
          end
          local item_inlines
          if target then
            local link_attrs = page ~= '' and {{'page', page}} or {}
            item_inlines = pandoc.Inlines {
              pandoc.Link(label, '#' .. target, '', pandoc.Attr('', {}, link_attrs)),
            }
          elseif page ~= '' then
            item_inlines = pandoc.Inlines {
              pandoc.Span(label, pandoc.Attr('', {}, {{'page', page}})),
            }
          else
            item_inlines = label
          end
          active[#active + 1] = {level=level, inlines=item_inlines, linked=(target ~= nil)}
        end
      end
    else
      result:insert(block)
    end
  end
  assert(not active, 'Unclosed imported manual TOC')
  document.blocks = result
  return document
end

return toc
