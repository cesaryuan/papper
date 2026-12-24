-- Resolve fenced directives and clean up DOCX-only empty spans across targets.
-- For example:
--   ::: {t="toc" depth="2"} ... :::  -> standalone []{t="toc" depth="2"} in DOCX;
--                                       unwrapped Markdown fallback in HTML/LaTeX.
--   []{t="sectionBreak"}             -> native section break in DOCX;
--                                       HTML page break divider (or removed when
--                                       kind="continuous"); removed in LaTeX.
--   []{t="pageBreak"}                -> native page break in DOCX;
--                                       HTML page break divider; removed in LaTeX.
--   []{t="toc"} / []{t="date"} / ... -> native Word field in DOCX; removed in
--                                       HTML/LaTeX without leaving empty blocks.
-- Cross-format directives (t="meta", t="include", t="pageRef") are handled by
-- their dedicated filters and left untouched here.

local cross_format_spans = { meta = true, include = true, pageRef = true }

--- Return true when a span is an empty DOCX-only directive (`[]{t="..."}`).
local function is_docx_only_span(inline)
  if inline == nil or inline.t ~= 'Span' or #inline.content ~= 0 then
    return false
  end
  local kind = inline.attributes.t
  return kind ~= nil and not cross_format_spans[kind]
end

--- Discard the entire Div fallback in Word, including any nested directives.
local function directive_div(div)
  if not div.attributes.t or div.attributes.t == 'meta' or div.attributes.t == 'include' then
    return nil
  end
  if FORMAT ~= 'docx' then return div.content end
  return pandoc.Para({pandoc.Span({}, div.attr)}), false
end

--- Remove or render standalone DOCX-only empty span paragraphs for non-DOCX targets.
local function directive_block(block)
  if FORMAT == 'docx' then return nil end
  if #block.content ~= 1 or not is_docx_only_span(block.content[1]) then
    return nil
  end
  local span = block.content[1]
  local kind = span.attributes.t
  if FORMAT:match('html') then
    if kind == 'pageBreak' then
      return pandoc.RawBlock('html', '<div class="pmt-page-break" aria-hidden="true"></div>')
    end
    if kind == 'sectionBreak' then
      -- Continuous breaks only adjust Word section settings without starting a new page.
      if (span.attributes.kind or 'nextPage') == 'continuous' then
        return {}
      end
      return pandoc.RawBlock('html', '<div class="pmt-page-break" aria-hidden="true"></div>')
    end
  end
  return {}
end

--- Remove inline DOCX-only empty spans (or emit an HTML break marker for inline pageBreak).
local function directive_span(span)
  if FORMAT == 'docx' or not is_docx_only_span(span) then
    return nil
  end
  if FORMAT:match('html') and span.attributes.t == 'pageBreak' then
    return pandoc.RawInline('html', '<span class="pmt-page-break" aria-hidden="true"></span>')
  end
  return {}
end

return {
  { traverse = 'topdown', Div = directive_div },
  { Para = directive_block, Plain = directive_block },
  { Span = directive_span },
}
