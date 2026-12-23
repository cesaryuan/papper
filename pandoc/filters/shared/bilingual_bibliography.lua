-- Localize English bibliography entries in Chinese (bilingual) CSL outputs.
-- Pandoc's citeproc implements standard CSL 1.0.2 with a single bibliography
-- layout and document-wide locale, so English entries under default-locale="zh-CN"
-- render Chinese terms such as "等.", "卷", and "版".
-- For example, in a Chinese GB/T 7714 bibliography:
--   [1] 李惠，鲍跃全，李顺龙，等. ...        (kept as Chinese: 等.)
--   [2] Aktan E，Bartoli I，Glišić B，等. ...  -> [2] Aktan E，Bartoli I，Glišić B，et al. ...
--   [3] ...：卷 10.                           -> [3] ...：Vol. 10.
--   [4] ... 2nd 版.                           -> [4] ... 2nd ed.
-- Runs after citeproc so citation order, numbering, and Chinese entries stay intact.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local resources = dofile(pandoc.path.join {directory, 'filter_resources.lua'})

--- Return true when UTF-8 text contains CJK Unified Ideographs or Kana/Hangul.
local function has_cjk(text)
  if type(text) ~= 'string' or text == '' then return false end
  for _, cp in utf8.codes(text) do
    if (cp >= 0x3400 and cp <= 0x4DBF)
      or (cp >= 0x4E00 and cp <= 0x9FFF)
      or (cp >= 0xF900 and cp <= 0xFAFF)
      or (cp >= 0x3040 and cp <= 0x30FF)
      or (cp >= 0xAC00 and cp <= 0xD7AF) then
      return true
    end
  end
  return false
end

--- Recursively collect string leaves from a CSL-JSON field (title, author names, etc.).
local function collect_text(value, out)
  local kind = type(value)
  if kind == 'string' then
    out[#out + 1] = value
  elseif kind == 'table' then
    for _, item in pairs(value) do
      collect_text(item, out)
    end
  end
end

--- Decide whether a parsed CSL-JSON reference should be formatted with the English locale.
--- Inspects source metadata rather than rendered text so citeproc-injected Chinese terms
--- (such as "等" or "版") never disguise an English reference that omits `langid`.
local function is_english_reference(ref)
  if type(ref) ~= 'table' then return false end
  local lang = ref.language
  if type(lang) == 'string' and lang ~= '' then
    local lower = lang:lower()
    if lower:match('^en') then return true end
    return false
  end
  local parts = {}
  for _, key in ipairs {
    'title', 'container-title', 'collection-title', 'event-title',
    'publisher', 'author', 'editor', 'translator', 'composer', 'director',
  } do
    if ref[key] ~= nil then
      collect_text(ref[key], parts)
    end
  end
  local combined = table.concat(parts, ' ')
  if combined == '' or has_cjk(combined) then return false end
  return combined:match('[A-Za-z]') ~= nil
end

--- Read the active CSL XML using Unicode-safe filesystem I/O with Pandoc resource-path fallback.
local function read_csl_xml(csl_path)
  if not csl_path or csl_path == '' then return nil end
  local bytes = resources.read(csl_path)
  if bytes then return bytes end
  local ok, _, fetched = pcall(pandoc.mediabag.fetch, csl_path)
  return ok and fetched or nil
end

--- Rewrite the CSL root `<style ...>` tag to use `default-locale="en-US"`.
local function english_locale_csl(csl_xml)
  local open_tag = csl_xml:match('<style%s[^>]->')
  if not open_tag then return nil end
  local updated_tag
  if open_tag:match('default%-locale%s*=') then
    updated_tag = open_tag:gsub('default%-locale%s*=%s*"[^"]*"', 'default-locale="en-US"', 1)
  else
    updated_tag = open_tag:gsub('>$', ' default-locale="en-US">', 1)
  end
  local start_pos, end_pos = csl_xml:find(open_tag, 1, true)
  if not start_pos then return nil end
  return csl_xml:sub(1, start_pos - 1) .. updated_tag .. csl_xml:sub(end_pos + 1)
end

--- Locate the first `#refs` bibliography Div in a block list.
local function find_refs_div(blocks)
  for _, blk in ipairs(blocks) do
    if blk.t == 'Div' then
      if blk.identifier == 'refs' then return blk end
      local nested = find_refs_div(blk.content)
      if nested then return nested end
    end
  end
  return nil
end

--- Collect cited entry IDs in their exact rendered order inside `#refs`.
local function collect_entry_ids(refs_div)
  local ordered = {}
  for _, blk in ipairs(refs_div.content) do
    if blk.t == 'Div' and blk.classes:includes('csl-entry') and blk.identifier:match('^ref%-') then
      ordered[#ordered + 1] = blk.identifier:sub(5)
    end
  end
  return ordered
end

--- Replace the rendered body of one `#refs` entry while preserving its original left-margin number.
local function replace_entry_body(target_div, en_div)
  if #target_div.content == 1 and target_div.content[1].t == 'Para'
    and #en_div.content == 1 and en_div.content[1].t == 'Para' then
    local orig = target_div.content[1].content
    local en = en_div.content[1].content
    if #orig >= 2 and orig[1].t == 'Span' and orig[1].classes:includes('csl-left-margin')
      and #en >= 2 and en[1].t == 'Span' and en[1].classes:includes('csl-left-margin') then
      local merged = pandoc.List {orig[1]}
      for i = 2, #en do
        merged:insert(en[i])
      end
      target_div.content[1].content = merged
      return
    end
  end
  target_div.content = en_div.content
end

function Pandoc(doc)
  local refs_div = find_refs_div(doc.blocks)
  if not refs_div then return nil end

  local csl_meta = doc.meta.csl or doc.meta['citation-style']
  if not csl_meta then return nil end
  local csl_xml = read_csl_xml(pandoc.utils.stringify(csl_meta))
  if not csl_xml then return nil end

  local style_tag = csl_xml:match('<style%s[^>]->') or ''
  local default_locale = style_tag:match('default%-locale%s*=%s*"([^"]+)"')
  local doc_lang = doc.meta.lang and pandoc.utils.stringify(doc.meta.lang) or ''
  local is_chinese_style = (default_locale and default_locale:lower():match('^zh') ~= nil)
    or (not default_locale and doc_lang:lower():match('^zh') ~= nil)
  if not is_chinese_style then return nil end

  local ordered_ids = collect_entry_ids(refs_div)
  if #ordered_ids == 0 then return nil end

  local ok_refs, parsed_refs = pcall(pandoc.utils.references, doc)
  if not ok_refs or not parsed_refs or #parsed_refs == 0 then return nil end

  local ref_by_id = {}
  for _, ref in ipairs(parsed_refs) do
    if ref.id then ref_by_id[ref.id] = ref end
  end

  local ordered_refs, english_ids = {}, {}
  local english_count = 0
  for _, id in ipairs(ordered_ids) do
    local ref = ref_by_id[id]
    if ref then
      ordered_refs[#ordered_refs + 1] = ref
      if is_english_reference(ref) then
        english_ids['ref-' .. id] = true
        english_count = english_count + 1
      end
    end
  end
  if english_count == 0 then return nil end

  local en_csl_xml = english_locale_csl(csl_xml)
  if not en_csl_xml then return nil end

  -- Re-render the exact cited reference set with an en-US locale copy of the same CSL
  -- so citation numbers and year-suffix disambiguation stay aligned with the main pass.
  local rendered_en = {}
  local ok_run = pcall(function()
    pandoc.system.with_temporary_directory('papper-csl-en', function(dir)
      local en_csl_file = pandoc.path.join {dir, 'en.csl'}
      pandoc.system.write_file(en_csl_file, en_csl_xml)
      local cites = {}
      for _, ref in ipairs(ordered_refs) do
        cites[#cites + 1] = pandoc.Cite({}, {pandoc.Citation(ref.id, 'NormalCitation')})
      end
      local mini = pandoc.Pandoc({pandoc.Para(cites)}, {
        csl = en_csl_file,
        lang = 'en-US',
        references = ordered_refs,
        ['link-bibliography'] = doc.meta['link-bibliography'],
        ['link-citations'] = false,
      })
      local processed = pandoc.utils.citeproc(mini)
      local en_refs_div = find_refs_div(processed.blocks)
      if not en_refs_div then return end
      for _, entry in ipairs(en_refs_div.content) do
        if entry.t == 'Div' and english_ids[entry.identifier] then
          rendered_en[entry.identifier] = entry
        end
      end
    end)
  end)
  if not ok_run or next(rendered_en) == nil then return nil end

  for _, blk in ipairs(refs_div.content) do
    local en_entry = blk.t == 'Div' and rendered_en[blk.identifier] or nil
    if en_entry then
      replace_entry_body(blk, en_entry)
    end
  end
  return doc
end
