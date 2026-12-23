-- Resolve fenced directives before numbering, cross-references and citations.
-- For example, ::: {t="toc" depth="2"} becomes a standalone []{t="toc" depth="2"}
-- in DOCX. Other targets render the enclosed Markdown without the wrapper.

--- Discard the entire fallback in Word, including any nested directives.
--- Cross-format directives such as t="meta" and t="include" are handled directly across targets.
local function directive(div)
  if not div.attributes.t or div.attributes.t == 'meta' or div.attributes.t == 'include' then
    return nil
  end
  if FORMAT ~= 'docx' then return div.content end
  return pandoc.Para({pandoc.Span({}, div.attr)}), false
end

return {{traverse='topdown', Div=directive}}
