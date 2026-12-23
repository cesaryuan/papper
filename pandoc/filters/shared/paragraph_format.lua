-- Apply local paragraph formatting without creating named Word styles.
-- For example, ::: {fontSize="10pt" paragraphSpacing.after="6pt"} formats
-- each ordinary paragraph, and : Title {size="9pt" line="1.2"} formats every
-- cell paragraph in that table. Nested Divs inherit fields and override them locally.
-- Border shorthand such as borders="0.75pt solid #666666" uses the same scopes.
-- Rust validates the attributes and renders native Word properties or paragraph CSS.
-- Tables, figures, headings, code, display equations and note contents do not inherit
-- body formatting; a table's own typography attributes or an explicit local Div inside
-- a table/note sets its own format.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local attributes = dofile(pandoc.path.join {directory, 'element_attributes.lua'})
local catalog = attributes.load(pandoc.path.join {directory, 'element-attributes.json'})
local read_div = attributes.reader(catalog.div)
local read_table = attributes.reader(catalog.table)
local roots = {}
for key in pairs(catalog.div.properties) do
  if key ~= 'custom-style' and key ~= 'labels' then roots[key:match('^[^.]+')] = true end
end
local table_text_keys = {}
for key in pairs(catalog.table.properties) do
  if key ~= 'alignment' and roots[key:match('^[^.]+')] then
    table_text_keys[key] = true
  end
end

-- Escape marker text for a Word text node, including JSON strings containing markup.
local function xml_text(value)
  return value:gsub('&', '&amp;'):gsub('<', '&lt;'):gsub('>', '&gt;')
end

-- Keep only typography attributes; IDs, classes and unrelated attributes retain their meaning.
local function local_attributes(div)
  read_div(div)
  local collected, consumed = {}, {}
  for key, value in pairs(div.attributes) do
    if roots[key:match('^[^.]+')] then
      collected[key] = value
      consumed[#consumed + 1] = key
    end
  end
  for _, key in ipairs(consumed) do div.attributes[key] = nil end
  return collected, #consumed > 0
end

-- Extract inline cell typography attributes from a Table without altering table layout attributes.
local function local_table_attributes(tbl)
  read_table(tbl)
  local collected, consumed = {}, {}
  for key, value in pairs(tbl.attributes) do
    if table_text_keys[key] then
      collected[key] = value
      consumed[#consumed + 1] = key
    end
  end
  for _, key in ipairs(consumed) do tbl.attributes[key] = nil end
  return collected, #consumed > 0
end

-- Exclude display math and standalone images from ordinary paragraph formatting.
local function has_display_math(inlines)
  for _, inline in ipairs(inlines) do
    if inline.t == 'Math' and inline.mathtype == 'DisplayMath' then return true end
    if inline.t ~= 'Note' and inline.content and has_display_math(inline.content) then return true end
  end
  return false
end

-- Ignore note contents when deciding whether the containing prose paragraph is eligible.
local function ordinary_paragraph(block)
  return not has_display_math(block.content)
    and not (#block.content == 1 and block.content[1].t == 'Image')
end

-- Annotate one paragraph without wrapping it in a new style or changing its contents.
local function mark_paragraph(block, scopes, base)
  local payload = pandoc.json.encode(scopes)
  local marker
  if FORMAT == 'docx' then
    marker = pandoc.RawInline('openxml', '<w:r><w:rPr><w:vanish/></w:rPr><w:t>'
      .. xml_text('PMT_PARAGRAPH_FORMAT:' .. payload) .. '</w:t></w:r>')
  else
    marker = pandoc.Span({}, pandoc.Attr('', {}, {
      ['data-papper-paragraph-format'] = payload,
      ['data-papper-paragraph-base'] = base,
    }))
  end
  block.content:insert(1, marker)
  -- Tight list items need a real paragraph so HTML can apply paragraph spacing too.
  if block.t == 'Plain' and FORMAT ~= 'docx' then return pandoc.Para(block.content) end
  return block
end

-- Propagate scopes through prose containers while isolating table cells and figure content.
local function process_blocks(blocks, scopes, base)
  for index, block in ipairs(blocks) do
    if block.t == 'Div' then
      local attributes, present = local_attributes(block)
      local nested = scopes
      if present then
        nested = {}
        for _, scope in ipairs(scopes) do nested[#nested + 1] = scope end
        nested[#nested + 1] = attributes
      end
      block.content = process_blocks(block.content, nested, block.attributes['custom-style'] or base)
    elseif block.t == 'Para' or block.t == 'Plain' then
      if #scopes > 0 and ordinary_paragraph(block) then
        blocks[index] = mark_paragraph(block, scopes, base)
      end
    elseif block.t == 'BlockQuote' then
      block.content = process_blocks(block.content, scopes, 'Block Text')
    elseif block.t == 'BulletList' or block.t == 'OrderedList' then
      for item_index, item in ipairs(block.content) do
        block.content[item_index] = process_blocks(item, scopes, 'Compact')
      end
    elseif block.t == 'DefinitionList' then
      for _, item in ipairs(block.content) do
        for definition_index, definition in ipairs(item[2]) do
          item[2][definition_index] = process_blocks(definition, scopes, base)
        end
      end
    elseif block.t == 'Table' then
      local table_attrs, present = local_table_attributes(block)
      local table_scopes = present and {table_attrs} or {}
      local cell_base = block.attributes['custom-text-style']
        or block.attributes['custom_text_style'] or 'Table Text'
      if present and FORMAT:match('html')
        and (table_attrs['paragraphSpacing.before'] or table_attrs['paragraphSpacing.after']) then
        -- Styled p elements supply spacing; omit default Table Text padding on overridden sides.
        local existing = (block.attributes.style or ''):gsub(';?%s*$', '')
        local overrides = {}
        if table_attrs['paragraphSpacing.before'] then
          overrides[#overrides + 1] = '--pmt-table-text-before: 0pt'
        end
        if table_attrs['paragraphSpacing.after'] then
          overrides[#overrides + 1] = '--pmt-table-text-after: 0pt'
        end
        block.attributes.style = (existing ~= '' and existing .. '; ' or '')
          .. table.concat(overrides, '; ') .. ';'
      end
      local sections = {block.head, block.foot}
      for _, body in ipairs(block.bodies) do sections[#sections + 1] = body end
      for _, section in ipairs(sections) do
        local rows = {}
        for _, row in ipairs(section.head or {}) do rows[#rows + 1] = row end
        for _, row in ipairs(section.rows or section.body or {}) do rows[#rows + 1] = row end
        for _, row in ipairs(rows) do
          for _, cell in ipairs(row.cells) do
            cell.contents = process_blocks(cell.contents, table_scopes, cell_base)
          end
        end
      end
    end
  end
  return blocks
end

-- Process body prose and independently authored note blocks for DOCX and HTML only.
function Pandoc(document)
  if FORMAT ~= 'docx' and not FORMAT:match('html') then return document end
  document.blocks = process_blocks(document.blocks, {}, 'Body Text')
  -- Page stories are parsed after the main alias pass. Include their images and
  -- tables here so a header using crop-b has the same crop as an inline picture.
  return document:walk({
    Image = attributes.reader(catalog.image),
    Table = attributes.reader(catalog.table),
    Note = function(note)
      note.content = process_blocks(note.content, {}, 'Footnote Text')
      return note
    end,
  })
end
