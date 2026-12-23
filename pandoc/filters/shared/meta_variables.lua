-- Expand []{t="meta" key="..." default="..." sep="..."} metadata references in
-- manuscript body content and metadata fields across DOCX, HTML, and LaTeX.
--
-- Examples:
--   []{t="meta" key="title"}                    -> inserts the manuscript title
--   []{t="meta" key="project.code"}             -> reads a nested mapping value
--   []{t="meta" key="authors.0.name"}           -> reads the first author's name
--   []{t="meta" key="keywords" sep="、"}         -> joins a YAML list with "、"
--   []{t="meta" key="subtitle" default="Draft"} -> uses "Draft" if missing
--
-- Runs right after directive_fallbacks.lua so DOCX discards unused Div fallbacks
-- first, while expanded values still participate in cross-references, citations,
-- custom styles, and author processing.

local directory = pandoc.path.directory(PANDOC_SCRIPT_FILE)
local resolver = dofile(pandoc.path.join {directory, 'meta_resolver.lua'})

--- Resolve all t="meta" spans in the manuscript body and metadata fields.
function Pandoc(doc)
  return resolver.expand_document(doc)
end
