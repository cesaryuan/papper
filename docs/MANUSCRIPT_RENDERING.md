# Manuscript Rendering Internals

This document is for maintainers of Papper's manuscript rendering pipeline.
Author-facing syntax lives in
[`manuscript-syntax.md`](manuscript-syntax.md) (`papper guide syntax`), and project
configuration lives in
[`style-configuration.md`](style-configuration.md) (`papper guide style`).
Keep pipeline order, source locations, intermediate artifacts, and rendering
algorithms here rather than in the user guides exposed by `papper guide`.

## Resident DOCX Preview

The editor integration starts `papper __docx_preview_server --token <hex> --work-dir <owned-root>` from
the manuscript project. It announces `papper-docx-preview-v1` and its ephemeral
loopback URL on stdout. Authenticated `POST /preview` accepts `source` and
`source_text`, runs the same retained DOCX builder, and returns PDF bytes plus
DOCX/PDF timing and worker-PID headers. The renderer is the crates.io release
`docxide-pdf` 0.23.0, linked into `papper-server` with its CLI feature disabled.
The visual test CLI is pinned to the same release. Neither a
separate Docxide executable nor arbitrary request-selected output paths are
involved. The service owns its DOCX work file under the editor's temporary root;
the extension owns revision-specific PDF files and removes crash leftovers after
native exit. Stdin EOF closes the service and its native worker. A build error
returns HTTP 422 and leaves the service usable; authentication errors return HTTP
401.

The resident builder is private to this preview service. Both the Lua environment
and final DOCX postprocessing disable native Word cross-references whenever this
builder is present, leaving Pandoc's static numbering visible in PDF. Ordinary
exports still honor `docxNativeCrossref`. PNG SVG fallbacks remain enabled because
unsupported SVG content can otherwise disappear from the PDF. There is no
request-selected output path, arbitrary DOCX option array or standalone DOCX
worker command.

When MathType is enabled, the builder overrides only its effective conversion
method to `rust` before dependency checks and equation-cache selection. SDK WMF
text records are not drawn by Docxide; Rust's polygon outlines avoid missing
formulas without requiring the SDK. The configured `mathtype: false` opt-out,
SVG backend and math-font choices remain effective. Ordinary exports reload and
use the author's conversion method. Formula dimensions and pagination can differ
from SDK-based Word exports. The real HTTP regression checks actual formula
pixels across enabled/native/enabled requests in one retained process.

The extension handles edit debounce, latest-request coalescing and obsolete PDF
rejection. Invalidation reaches PDF.js before a replacement is loaded, so an edit
also rejects a candidate still parsing or drawing. The PDF service is serialized
and owned per preview panel, independently of the shared HTML server.

The service reuses `build_other_with_worker`, so each request reloads
metadata/style/reference inputs and runs the complete image, equation and ZIP
pipeline. One owned Pandoc worker and the existing dependency-aware citation
cache survive between requests. Complete per-request writer arguments avoid
contaminating HTML's startup-options cache. Existing image/MathType disk caches
remain authoritative. Replies still use the normal resolver, which can start
additional one-shot conversions.

Lua filters read mutable request controls through `pandoc.system.environment()`.
On Windows, Lua `os.getenv` can retain the C runtime's startup environment even
after Haskell updates the Windows environment. Removed controls explicitly
restore inherited values, avoiding stale markers and page-story settings.
The preview service owns the native worker and closes it before removing its
private files. See [the preview integration record](DOCX_LIVE_PREVIEW.md) for
service latency and distribution measurements.

## DOCX Import Bibliography

`papper-cli/src/convert_csl.rs` reads numbered `ZOTERO_PREF_*` custom properties
in numeric order, accepting Zotero XML and JSON preferences. It stages recovered
identity metadata before Pandoc reads the document, so layout rereads and empty
page-story YAML serialization retain it. CSL lookup prefers configured/default
local Zotero directories, then a content-validated disk cache, then the public
CSL repository. Local matches use embedded style IDs rather than filenames.
Dependent styles are flattened to their independent parent rules, carrying the
dependent and document locale forward. Only recognized public repository IDs
are downloaded; custom identities require local files. The CLI publishes the
staged CSL after Pandoc succeeds, before the Markdown that selects it. Failure
retains identity metadata and warns without aborting the manuscript import.

Convert reads `docx+citations`. The existing `media_paths.lua` filter serializes
nonempty `references` through `pandoc.write(..., 'biblatex')` into a companion
file in the conversion work directory, then replaces inline references with a
relative `bibliography` filename. This runs before `docx_layout_finish.lua`,
because empty page stories may cause that filter to serialize metadata as a raw
Markdown YAML block. Rust publishes the staged bibliography after Pandoc
succeeds and before publishing the Markdown that refers to it. Reimports
replace regenerated bibliography files, following the generated Markdown policy.

## DOCX Package Finalization

Manuscript and reviewer-reply builds use `docx::finalize_docx` to read the
Pandoc-generated package once. Formatting or mandatory content finalization
edits that package in memory, then MathType injection adds its OLE and WMF parts
to the same package. Ordinary OPC normalization still runs before equation
injection, preserving the former intermediate document's XML and declarations.
The final complete archive is published atomically once; failed conversion
retains the native equation, and failed publication preserves the previous output.
This avoids recompressing unchanged figures into an intermediate formatted DOCX.

When `PMT_MATHTYPE_WORK_DIR` explicitly requests manuscript inspection artifacts,
the build also publishes `<project-name>.marked.docx` before equation injection
and retains formula sidecars. That diagnostic mode intentionally writes an
additional archive. Standalone postprocessing and marked-DOCX conversion APIs
remain available for callers that already have separate input files.

## DOCX Syntax Diagnostics

`docx/syntax.rs` runs at the end of optional DOCX postprocessing, before
MathType injection. Residual Pandoc syntax, raw HTML, and duplicated reference
labels produce stderr warnings rather than an error return. All scanned
paragraphs are checked, and all matching categories in a paragraph are merged
into one traditional Word comment authored by Papper. Hidden `MTLATEX:` source
runs are excluded. Text-box paragraphs are scanned separately from their
enclosing paragraphs.

Body comments surround the affected paragraph without splitting or replacing
runs, preserving formatting, fields, and hyperlinks. Findings in header,
footer, footnote, and endnote parts are reported in comments anchored to the
first body paragraph, with a readable story name, paragraph index, and text in
the comment. Stderr diagnostics retain the exact source part path.
This avoids comments in stories where Word cannot reliably display them.
The comments part is discovered through the document relationship; existing
comments, relationship IDs, and comment IDs are preserved. Newly created parts
receive a relationship and content-type declaration before package normalization.
Repeating postprocessing does not duplicate an unchanged Papper comment.
Malformed XML, package I/O, and other genuine processing errors remain fatal.

## DOCX Custom Property Compatibility

Word treats custom property names case-insensitively. Pandoc may export distinct
metadata keys such as crossref's `numberSections` and the manuscript's
`numbersections` as conflicting entries in `docProps/custom.xml`, causing Word
to reject the document as unreadable even though its ZIP and XML are valid.
The package publisher retains the first name and appends a unique numeric suffix
to later collisions. Existing names are reserved before assigning suffixes;
values, property IDs and value types remain intact. This changes only exported
document properties, after Pandoc has consumed the original metadata keys.
Mandatory content finalization also performs this repair before the unchanged
file-copy shortcut, so disabling optional DOCX postprocessing cannot bypass it.
Equation-free MathType conversion applies the same check before its early return.
Packages without conflicting names keep their custom property part bytes unchanged.

## Author and Style Processing

The shared [`author_info.lua`](../pandoc/filters/shared/author_info.lua) filter
normalizes keyed and inline author affiliations for DOCX and HTML. Templates
place the resulting author content immediately after the title. Reply defaults
exclude this filter; fragment previews do not render metadata.

DOCX uses Pandoc's native `author` inlines for correspondence Notes and a separate
`papper-affiliations` MetaBlocks field for institution paragraphs. Pandoc 3.12
collects DOCX footnotes before rendering arbitrary metadata, so putting a Note
in a custom metadata block creates a dangling reference. Native author Notes
receive unique IDs alongside body notes. The filter places a hidden custom-mark
request in each correspondence Note. `docx/note_marks.rs` consumes that request,
sets `customMarkFollows` on its document reference, and replaces its note label
with `*`. This package finalization also runs when optional DOCX postprocessing
is disabled; author content and note allocation still come from Lua and Pandoc.
HTML uses a `papper-authors` MetaBlocks field and an inline contact paragraph.
The Rust DOCX/HTML postprocessors no longer insert author content or create
author styles. `Author`, `Affiliation`, `Correspondence`, and `Correspondence Text`
are defined in the bundled reference styles and can receive `docxStyle` overrides
before writing.

Caption typography comes from the reference DOCX styles, including
`Image Caption` and `Table Caption`. The bundled editable definitions are in
`pandoc/manuscript-template/reference-doc/word/styles.xml`, with the matching
`reference-doc.docx`. HTML styling also reads the reference DOCX definitions.

`docxStyle` overrides and page margins are applied to a temporary reference
DOCX before Pandoc conversion. Styles are edited in `word/styles.xml`, even
when `docxPageMargins` is null; the final DOCX postprocessor does not reapply
`docxStyle`. Pandoc inherits the prepared styles and sizes images against the
writable width of the final document. The source reference is left unchanged. Page
numbers use Word `PAGE` fields and the `page number` character style. Removing
page-number fields through the legacy visibility setting preserves other footer
content. Page numbers do not require a document-wide field update.

The CLI writes exact `docxHeader.content` and `docxFooter.content` into separate request-local Markdown files.
[`docx_footer.lua`](../pandoc/filters/docx/docx_footer.lua) uses Pandoc's YAML
metadata Markdown reader, preserving single-line inline parsing like `abstract`.
It appends separately bounded header/footer blocks after manuscript numbering/citeproc and before image
filters. The main DOCX writer supplies typography, numbering, media and links.
[`footer.rs`](../crates/papper-document/src/docx/footer.rs) removes boundary
paragraphs and moves the rendered blocks into each header/footer before body-specific
postprocessing. Styled page-marker runs become complex `PAGE` fields with a
validated general-format switch and a format-appropriate initial result;
enclosing Markdown emphasis is preserved. Header/footer relationships are rebuilt from
used body relationships, with shared media bytes and unique picture/bookmark IDs.
Document namespaces are copied to header/footer roots. Outer paragraphs use explicit
alignment; table cells keep their Markdown alignment. A final paragraph is added
after tables. Header/footer finalization runs even with optional postprocessing disabled,
so internal boundaries never become published body content. Word-invalid notes
and unsupported citations fail in the filter before publication.
A missing first-section primary header/footer receives a unique part and
relationship without changing first/even-page modes or section page numbering.
`null` bypasses edits to the corresponding story; bundled headers default to null. Header mappings default to empty content and centered alignment, independently of legacy footer visibility. Header references are inserted before footer references, as required by Word. Papper settings merge the new footer mapping
recursively but remove the lower-priority legacy `docxShowPageNumbers` field
when a new footer layer is supplied, or remove the lower-priority footer when
a legacy layer is supplied. A same-source `docxFooter`, including null, wins.
Explicit header/footer nulls survive reply override serialization and merging.

`convert/docx_layout_toc.lua` matches complete heading TOC fields across
paragraphs before simple fields are unwrapped. Nested PAGEREF fields belong
to the cached result. Boundary paragraphs delimit that result during the
DOCX reread, including inside Word content controls. Restoring the blocks as
a Div keeps any separate heading and following section outside the fallback.

The deepest recovered heading TOC bounds the style comparison. Convert stages
the language-specific build reference (or the requested reference export)
in its temporary directory. `convert/docx_layout_toc_styles.lua` resolves
each font slot, size, bold and spacing component through the paragraph style
chain and document defaults. This avoids freezing cached run formatting or
duplicating settings that the selected reference already supplies.

`papper-core/src/includes.rs` (`expand_markdown_includes`) expands standalone
`[]{t="include" path="..." heading-offset="..."}` (alias `src`) lines across
manuscript, reply, and referenced manuscript inputs before Pandoc runs in the
CLI and `papper-server`. Expansion strips included YAML headers, accumulates
`heading-offset` across nested includes (clamping ATX headings to `1..=6`),
rewrites relative image/Visio paths when assets live next to the included file,
rejects missing files/cycles/unknown attributes, and feeds `included_files`
into `papper-server` dependency/fingerprint tracking.

`shared/directive_fallbacks.lua` resolves manuscript Divs carrying `t` before
cross-references and citations, skipping cross-format `t="meta"` and
`t="include"` Divs. DOCX gets
a standalone empty directive span, so fallback headings and citations cannot
affect numbering. Other writers receive the enclosed blocks.

`shared/meta_variables.lua` runs immediately after `shared/directive_fallbacks.lua`
in DOCX, HTML, and LaTeX defaults (and is retained by reply defaults), delegating
to `shared/meta_resolver.lua`. It expands `[]{t="meta" key="..." default="..." sep="..."}`
across body blocks and metadata fields before crossref, citeproc, and
`author_info.lua`, excluding `papperSettings` / `papper-settings` and tracking
active keys to reject cycles. `docx_footer.lua` and `docx_fields.lua` (`fields.story`,
used by `docx_directives.lua`) call `meta_resolver.expand_blocks` against `doc.meta`
before validating Word fields, notes, and citations in page stories. `element_attributes.rs`
omits cross-format variants from `div.variants` when exporting `elementAttributes`.

`docx_directives.lua` runs before global story rendering, after manuscript
numbering, and before final image handling. `docx_fields.lua` shares PAGE/DATE
and custom `field` validation and cached field markers with `docx_footer.lua`.
Custom instructions are passed through as single-line text, with an optional
plain-text cache; Word performs validation and evaluation on field update.
Native field finalization preserves the writer's enclosing run properties,
escapes instruction/result XML text, and preserves boundary spaces in results.
The result uses `w:t` even when it equals the instruction. Section story
blocks have separately numbered boundaries; `docx/directives.rs` consumes them
after global stories have been applied, creates unique OPC story parts and
relationships, and closes preceding sections with paragraph-level `sectPr`.
Options belong to the following section; page starts are removed when carrying
layout forward. Linked stories omit references; unlinked copies duplicate parts
and media relationships, including default/first/even variants. Shared section
content sets all variants; `headerDefault`/`headerEven`/`headerFirst` and matching
footer keys override individual references. Each separately rendered content
gets its own boundary and OPC part. Omitted variants inherit unless shared
content supplies them; explicit empty content creates a blank story.
First-page content sets section `titlePg`; `differentFirstPage` can disable it
later. On newly enabling first-page mode, unspecified first stories use the
effective normal story rather than a dormant first story. Explicit even content
enables `settings.xml`'s document-wide `evenAndOddHeaders`. If that mode was
previously disabled, the starting section's even references are first mapped to
its normal parts, so unaffected earlier sections and the other story retain
their appearance. Normal-only overrides before the first authored even variant
are also mirrored onto even references. Already enabled reference modes retain
their active variants.
`headerDistance`/`footerDistance` are validated as nonnegative Word lengths and
written as rounded twips in section `pgMar`, without replacing its body margins.
Mode, distance and `pageFormat` overrides carry forward. Numbering starts
apply to one section. Word resolves TOC and PAGEREF page numbers from
`w:pgNumType/@w:fmt` independently of PAGE field switches. Convert emits a
format change when a source section returns to the implicit decimal default
after Roman front matter. This
mandatory finalization runs even with optional body postprocessing disabled.

With native crossrefs enabled, main-caption lists without subfigures use
caption-label fields such as `TOC \h \z \c "Figure"`, reusing existing SEQ
fields even when English captions are present. Labels are shared with native
crossrefs and trimmed identically. English-caption lists (`caption-en="true"`),
expanded panel lists, and static-number builds use TOC `\t` style selectors.
A bare `\c` makes Word apply `Table of Figures` formatting without a SEQ label.

Caption sources are structural: main captions retain `Image Caption` or
`Table Caption`, regardless of their characters. The bilingual-caption filter
marks only lines generated from `caption-en`; mandatory DOCX finalization
removes the markers and applies `Image Caption EN` or `Table Caption EN`, even
when no directory is inserted. Missing EN styles inherit the paragraph's
authored base style; reference-defined EN styles are retained. Applying these
styles after caption grouping preserves existing keep-with-next behavior.
Figure directories additionally mark child panels with the inherited
`Papper Subfigure Caption` style, keeping them out of ordinary main-figure
lists. The EN variant selects caption-en panel lines. Before crossref,
group Div attributes and same-row Image attributes are collected alongside
standalone Figure captions; crossref's resulting Figure IDs reconnect them
after layout. Group and child templates preserve their own number boundaries,
so English group captions mirror the parent's number and English panels mirror
only their letter. Native panel mirrors use the existing child bookmark and
never allocate another SEQ. Directory selection needs no character detection,
CN styles, or authored-language metadata. It preserves live caption content and
does not allocate panel numbers or add SEQ fields to static captions.
After caption styles and local paragraph formatting are finalized, adjacent
`Image Caption` / `Image Caption EN`, `Papper Subfigure Caption` /
`Papper Subfigure Caption EN` and `Table Caption` / `Table Caption EN`
pairs receive zero space after on the main paragraph. Table pairs additionally
receive zero space before on the English paragraph: EN styles inherit the main
table caption's leading gap, so clearing main space-after alone leaves that gap.
Preserve all outer spacing and single-caption spacing. Set each chosen side's
point, line-based, and automatic spacing attributes to zero so inherited
line-based or automatic spacing cannot override it.
The same rule runs in mandatory finalization without optional postprocessing.
All figure/table list placeholders also use `Table of Figures`.
Directory fields carry `w:dirty` individually. For documents with directories,
finalization removes `w:updateFields` from the settings because a global refresh
can activate MathType and replace embedded WMF previews on open. Word computes
the directory results and can require another update after pagination.
DATE results are normalized only in
test snapshots because the actual published cache uses the build date.

Both the DOCX reference and HTML style reader declare typed `docxStyle` entries
before resolving `basedOn` links. This allows forward references and validates
each changed parent chain against the selected reference. Untyped overrides
keep the existing lookup behavior. Convert groups repeated direct formats
by their full properties and base style, using compact Markdown costs in both
attribute modes. The shared attribute catalog supplies the first short spelling
and the accepted names for each element. YAML always uses canonical keys.

Named character styles receive only run typography from `docxStyle`; reference
preparation must not create `w:pPr` on them. Paragraph styles also receive
paragraph formatting. HTML character-style targets likewise exclude paragraph
layout, including line height and alignment.

The shared `paragraph_format.lua` filter carries fenced-Div local typography
to each eligible paragraph after the ordinary style filters. Its payload keeps
the ordered scopes, allowing the Rust core to validate every scope, expand
dotted fields and merge only supplied properties. Inner first-line indent modes
replace inherited modes; conflicts within one scope remain errors. Ordinary
list and block-quote paragraphs inherit scopes; tables, figures and notes form
independent boundaries. The filter preserves IDs/classes and unrelated attributes.

HTML consumes empty span markers into inline CSS on each paragraph after named
style and reply processing. DOCX consumes hidden run markers after body formatting,
including the mandatory finalization path, and merges direct paragraph/run
properties without adding named styles. Existing run properties and properties
declared by the run's character-style ancestry take priority over local text
defaults. Story/note parts are finalized too when they contain markers. Local
and named styles use the same CSS units for exact line spacing and physical
indents, including negative hanging indents.
Direct physical indents explicitly zero their inherited character-unit counterparts;
Word otherwise lets nonzero style character indents override the authored lengths.
Zero character first-line indents also reset inherited physical first-line/hanging
values. The local-format Word visual contract checks PDF text positions as well
as XML values to protect this inheritance boundary.

Paragraph border shorthand is parsed in the core as complete side declarations
with Word eighth-point widths. `all` expands before local scopes merge; a whole
reset includes `between`, while a side declaration replaces its line as a unit.
Named DOCX border changes are collected before resolving `basedOn`, avoiding
configuration-order dependencies when a child changes only text distance.
Direct local borders resolve selected-style and existing paragraph borders first,
so changing a line retains inherited distance and changing distance retains lines.
Fixed-color replacements remove direct theme-color attributes that would otherwise
override the new RGB value. Border children are written in schema order.

HTML keeps paragraph borders separate from table geometry. Reference/configuration
side sets are inherited through typed styles, then combined with local paragraph
markers. A DOM pass joins matching adjacent paragraph sets across transparent
Divs, emits internal separators once, and moves inter-paragraph margin gaps into
padding to keep vertical rules continuous. Tables, cells, list items, quotes and
figures break groups. CSS approximates compound Word line styles and pagination;
it does not claim pixel-identical Word border geometry.

`build docx --reference-doc` overrides `PMT_REFERENCE_DOC`; otherwise the
bundled reference is selected. `docx_pipeline::prepare_reference` returns the
actual reference path, including a temporary copy with effective text styles
and page margins.
`--export-reference-doc [PATH]` atomically publishes that reference and returns
before engine discovery, reply resolution, image processing or MathType checks.
With no selected source and no default manuscript, metadata is loaded from an
empty input using project/bundled styles. Existing Markdown contributes only
its YAML metadata and reply mode. It does not export the
postprocessed manuscript or apply output-only line-number or footer
changes to the reference. Export path aliases are resolved before conversion
to prevent replacement of the manuscript, selected reference or final output.
Project style merges preserve explicitly supplied nulls, so
`docxPageMargins: null` can disable bundled margin overrides for a custom reference.

## Native Word Numbering and Bilingual Captions

The native cross-reference path uses Word `SEQ` fields for Arabic figure,
table, and equation numbers, and `REF` fields for their references. Numbered
headings use a multilevel list linked to heading styles; section references use
`REF ... \r \t \h`; `\t` suppresses list-label decorations such as `第` and
`章` so Word's updated references match crossref's cached numeric results.
Subfigure references combine the parent's number bookmark
with the panel-letter bookmark; panels do not increment the figure sequence.

Figure and table sequence identifiers use trimmed `figureTitle` and
`tableTitle`, with `Figure` and `Table` as empty-label fallbacks. Equation
sequences use `Equation`. Reference bookmarks use `PapperRef-` followed by
nine random lowercase letters or digits, with collision checks within a build.
Numeric bookmark IDs are randomized in matched start/end pairs across XML
parts to reduce collisions when documents are combined.

For standard level-1 chapter prefixes, `STYLEREF` reads the heading number and
`SEQ \s 1` restarts item numbering by chapter. Custom chapter prefixes retain
Pandoc text with explicit sequence resets. Unsupported templates and non-Arabic
numbering retain their Pandoc result with a warning. Field results are cached
at build time so the document has usable numbers before Word updates fields.

With native numbering enabled, a bilingual caption's primary number uses the
item's `SEQ` field and the English caption uses a `REF` to the same bookmark.
Both captions therefore refer to one sequence item. Figure and table lists
retain the primary title once. Rendering is split between the shared
[`bilingual_captions.lua`](../pandoc/filters/shared/bilingual_captions.lua),
[`native_crossrefs.lua`](../pandoc/filters/docx/native_crossrefs.lua), and the
native DOCX post-processor under
[`docx/`](../crates/papper-document/src/docx).

## Table Attributes and Layouts

Pandoc's DOCX writer does not preserve arbitrary table attributes. The
[`docx_metadata.lua`](../pandoc/filters/docx/docx_metadata.lua) filter transports
supported settings through hidden WordprocessingML markers. The native
[`tables.rs`](../crates/papper-document/src/docx/tables.rs) implementation
applies the attributes and removes the markers from the final document.

The shared
[`table_autofit.lua`](../pandoc/filters/shared/table_autofit.lua) filter runs
before crossref creates equation and subfigure layout tables. It supplies
defaults only to authored tables; post-processing does not supply a second
default. HTML retains `data-autofit`, allowing `window` tables to use full
width while other tables retain natural or authored widths.

The shared
[`merge_table_cells.lua`](../pandoc/filters/shared/merge_table_cells.lua)
processes `!<!` before `!^!` and updates the AST before DOCX, HTML, and LaTeX
writers run. A marker cell must contain only its marker.

Pandoc writes a table's `custom-style` value as a Word style ID. The bundled
borderless table style uses `TableNoBorder` for both its display name and ID
to avoid ambiguity. `Table Text` is a separate paragraph style used inside
cells; its definition and inheritance are preserved.

The shared
[`subfigure_layout_styles.lua`](../pandoc/filters/shared/subfigure_layout_styles.lua)
marks tables inside subfigure groups, including nested tables, with
`TableSubfigure`, scales lone-panel widths in trailing-short rows relative to
their column width, and pads short rows with empty cells so DOCX and HTML keep
uniform panel sizing across uneven-row grids. HTML keeps
`data-custom-style="TableSubfigure"` so subfigure layouts can remove ordinary
table borders and cell padding.

## Equations and Revision Markers

The shared [`fix_math.lua`](../pandoc/filters/shared/fix_math.lua) filter runs
before crossref and DOCX MathType markers in all three build defaults. It
converts scoped legacy `\rm` declarations to `\textrm` and moves `\hat` through
complete math-font wrappers before equations reach Word math or MathType.
Unmatched groups and operands with extra terms or scripts are not reordered.

[`equation_revision_attr.lua`](../pandoc/filters/docx/equation_revision_attr.lua)
extracts `revision=true` before crossref handles equation attributes, preserving
the equation label. DOCX metadata transports the revision state to the native
post-processor, which colors the native Word equation. This coloring does not
survive conversion to MathType OLE objects.

Numbered native Word equations use a three-column layout table with a centered
formula and a right-aligned number. All three cell paragraphs use `Para Equation`
and suppress inherited first-line indentation. Both this layout and the tab
layout leave line spacing and space before and after the paragraph to the
style, which defaults to inheriting from `Body Text`.

MathType's manuscript template and the copied-equation reply resolver emit only
tab runs around the formula and number. The native `Para Equation` style supplies
the center/right tab stops measured from the final DOCX section, together with
vertical character alignment. Raw inline XML must not emit
`w:pPr`: Pandoc already owns that paragraph's property block, and a second block
can prevent Word from applying the named style on open.
Reply resolution rewrites copied display math as InlineMath for this tab layout.
The MathType converter recovers display context from the paragraph's selected
`Para Equation` style before generating the object, so it does not apply the
baseline shift used for formulas embedded in prose. Reapplying the paragraph
style in Word otherwise clears that direct shift and changes the visible layout.

Word properties are inserted in schema order rather than appended after existing
layout properties. Each author footnote reference keeps the single `w:rPr`
created for its run. Native math revision color is stored in `m:r/w:rPr`, beside
the math-specific `m:rPr`; nesting Word properties inside `m:rPr` is invalid.

[`paragraph_custom_styles.lua`](../pandoc/filters/shared/paragraph_custom_styles.lua)
recognizes `where` paragraphs after display equations or equation-layout tables
and marks them with `Para Where`. HTML uses this marker to remove the usual
first-line indent.

[`equation_terms.lua`](../pandoc/filters/shared/equation_terms.lua) expands
explicit `.equation-terms` Divs before math normalization, cross-references,
and citations. It validates definition-list entries and preserves their inline
symbols and description blocks in a captionless four-column table. The
generated table sets `TableNoBorder`, the `式中` cell paragraph style, zero cell
margins, and page-width autofit independently of the ordinary table autofit
default. DOCX metadata marks these generated tables so native postprocessing
removes Pandoc's equal-width grid preferences, selects automatic cell widths,
and prevents wrapping in the first three columns. Word measures their contents
and gives the remaining width to descriptions. HTML uses automatic table layout
with narrow, nonwrapping first columns. Both outputs add a 5pt gap after each
of those columns. LaTeX retains the definition list with an introductory
“式中” paragraph. Unmarked definition lists are never transformed.

The Convert filter
[`convert/equation_terms.lua`](../pandoc/filters/convert/equation_terms.lua)
recovers these blocks after MathType decoding and caption pairing, before
cross-reference recovery. It checks all rows across the table head, bodies,
and foot; a header partition created by the DOCX reader is not assumed to be
an authored header. Accepted layouts have a “式中” column or an immediately
preceding label paragraph, followed by a symbol and either a separate dash
column or a description beginning with a dash. Only the label column may span
rows. Captioned and partially matching tables are left intact, including
descriptions inspected while recognizing earlier rows. Recovered symbol math
is inline; description blocks retain their structure for later media and
cross-reference processing. Physical source widths are replaced by the
ordinary `.equation-terms` rendering rules on rebuild.

## Visio geometry on Word startup

For an inline Visio object, `w:dxaOrig` and `w:dyaOrig` give the unscaled
extent in twips. The VML shape gives its displayed size. Using the displayed
size for both makes Word restore the drawing at 100% during automatic field
updates on open. A PDF export from a copy with startup updates disabled can
hide this defect even after an explicit field update.

Convert carries each object's original dimensions alongside its preview.
The DOCX writer uses the laid-out preview for the shape and preserves the
original pair independently. Word rounds the scale in steps of 0.1%, so a
preview that would grow by at least a twip uses the next smaller step on both
axes. For older manuscripts without the pair, the first foreground VSDX page
provides an estimate including the drawing scale and approximately one point
of border on each side. If neither measurement is available, the preview
dimensions remain the only size available.

For a Word regression check, open an unmodified copy with automatic updates
enabled and compare the inline object widths to the actual text area.

## MathType Conversion and Preview Geometry

Conversion orchestration and caches are managed by
[`backend.rs`](../crates/papper-document/src/docx/mathtype/backend.rs).

| Method | Artifact path |
| --- | --- |
| `rust` | LaTeX to `mathtype-rust` OLE/MTEF, plus LaTeX to SVG to `latex2wmf` WMF/JSON. |
| `mathtype` | Installed MathType's Windows TeX input OLE conversion. |
| `rust-sdk` | `mathtype-rust` generates OLE/MTEF, then the prebuilt helper's `sdk-xform-ole` generates WMF/JSON. |
| `auto` | Windows with MathType: try `mathtype`, then `rust`; otherwise use `rust`. |
| `both` | Compare `rust` and `mathtype` MTEF streams extracted from OLE, warn on differences, and use `mathtype` output. |

Rust conversion uses `ConversionProfile::Enhanced` for `rust`, `rust-sdk` and
the Rust fallback of `auto`. It preserves `aligned` for single-relation rows.
When a more complex layout would contain literal TeX, Papper retries the
previous `align` grid and accepts it only if the entire result is native.
The Rust side of `both` retains the compatible parser and the `align` rewrite.

The Rust preview path uses the original binding LaTeX. For MiTeX, it converts
the editable encoder's `\mspace{1mu}` and `\mspace{2mu}` to equivalent
`\hspace` lengths at 18 mu per em. The cache key includes the original input independently of the normalized
OLE payload. A renderer error stops publication with the formula index, source
and backend error. The OLE translator's own failure path can still retain an
existing native Word equation. For `rust-sdk` the helper receives the same
MTEF bytes that go into the OLE. The
[installed MathType check](../scripts/mathtype-rust/README.md#增强转换与本机验收)
exercises the SDK with and without embedded TeX and inspects the resulting WMFs.

When importing Word equations, Papper decodes OLE and WMF with the same
structure-first policy. A source comment can survive edits in MathType.
If only an unverified comment remains, the equation map records a failed
conversion so the original preview can be retained. Recoverable layout
changes produce a warning with an offset into the MTEF stream. Import uses
the Faithful profile.

The `both` comparison excludes WMF previews and JSON metadata. Runtime
conversion does not build the .NET helper; Windows wheels contain its
executable. Paths that use the SDK require Windows, MathType registration, and
the helper.

The public `mathtype` method accepts the historical `set-data` and `setdata`
aliases. The C# helper still receives its `set-data` method argument, and the
equation cache retains that backend identity so the public rename reuses
existing native MathType artifacts.

The Typst preview scope works around
[MiTeX #229](https://github.com/mitex-rs/mitex/issues/229): Typst 0.15 preserves
the baseline of MiTeX's `aligned` block, which can make surrounding stretchy
delimiters excessively tall. Nonempty `aligned` results are wrapped in a
single-element, delimiter-free math vector to center the whole block on the
math axis. The wrapped text uses `bounds` for both vertical edges so multiline
centering includes the full math ink rather than asymmetric text line metrics.
Empty environments retain MiTeX's zero-width result. This override
leaves the bundled upstream scope files and editable OLE source unchanged;
it needs neither a font-specific offset nor image trimming.

### Equation Cache Identity

Equation caches live under
`<PAPPER_HOME>/projects/<project-key>/cache/mathtype/native-v2/`, where
`PAPPER_HOME` defaults to `~/.papper`. The project key hashes the canonical
project directory, with Windows case normalization. Moving a project therefore
selects a different cache namespace. Each entry stores OLE, WMF and metadata;
the manifest verifies all three content digests before reuse. Missing,
incomplete or corrupt entries are regenerated, and failed conversions are not
cached.

All backends key normalized TeX input, effective equation font size, generated
EQP preference file contents and the actual conversion method. Enhanced Rust
conversions use key version 3. The compatible Rust comparison and installed
MathType retain key version 2. This isolates enhanced artifacts from `both`
without changing the cache directory. The backend also determines the following
inputs.

| Backend | Additional cache inputs |
| --- | --- |
| `mathtype` | C# helper executable content digest. |
| `rust-sdk` | Compiled equation-engine fingerprint and C# helper executable content digest. |
| `rust` | Compiled equation-engine fingerprint, SVG renderer, inline/display style, and, for Typst, both font selections plus explicit font-file content digests. |

The engine fingerprint is generated by
[`papper-platform/build.rs`](../crates/papper-platform/build.rs). It covers
equation-library sources/assets, platform integration sources, DOCX MathType
conversion sources, relevant Cargo manifests, the workspace lockfile, target,
build profile, target features and the MiTeX spec-generation feature. The root
`Cargo.toml` contains the Papper version, so even a version-only release bump
changes this fingerprint and invalidates `rust`/`rust-sdk` cache reuse. A cache
schema change can also select a new namespace or key version. Old entries are
left on disk rather than deleted by a key change.

The `mathtype` path does not include the Papper version or this engine
fingerprint. It can reuse entries across updates if conversion inputs, helper
bytes and the cache schema remain unchanged. The installed MathType application's
version/global preferences are not separately fingerprinted. Likewise, Typst
font selections by installed family name are keyed by name rather than the
installed font's bytes; content digests apply to explicit font-file paths.

RaTeX parses LaTeX directly into outlined glyphs and provides layout depth for
Word baseline placement. It preserves inline versus display math style, so
fractions, operators, and limits retain the corresponding layout. Typst uses
the pinned MiTeX 0.2.7 converter and matching official MiTeX scope embedded in
the executable, with separately configurable body and calligraphic fonts.
The bundled defaults select the Typst preview renderer.

Typst reads the labeled formula frame's descent before page composition loses
child baselines, and expands the transparent canvas for overhanging glyph ink.
Both renderers reject SVG features outside the formula vector subset rather
than silently rasterizing unsupported features.

Preview geometry starts with a `0.02em` glyph-overshoot safety margin and expands
transparent canvas space until width and baseline-side extents align with
Word's half-point grid. After Typst's adaptive WMF clipping protection, inline
previews may receive additional bottom whitespace to restore baseline-grid
alignment. This final step does not move, scale, or trim formula paths; display
previews skip it.

## SVG Resources and Metadata Transport

DOCX SVG child-image embedding writes self-contained SVGs under
`.pmt/cache/svg-embedded/`, embedding child resources as data URIs while keeping
text and vector elements. Rasterization writes PNGs under
`.pmt/cache/svg-png/`. Source Markdown and SVG files are not rewritten.
Nested SVG children trigger parent rasterization because Word cannot render an
SVG data URI nested inside an SVG. Global rasterization disables embedding.

The filters are
[`svg_embed_images.lua`](../pandoc/filters/docx/svg_embed_images.lua) and
[`svg_to_png.lua`](../pandoc/filters/docx/svg_to_png.lua). Rasterization is
provided by the native
[`papper-svg`](../crates/papper-svg/src/main.rs) renderer using `skia-safe` CPU
surfaces. `usvg` resolves CSS, DPI-relative units, font outlines and adjacent
resources before serializing a canonical SVG for Skia. Nested SVG images are
rendered recursively with a 16-level limit; WebP images are decoded separately
because the official Windows Skia SVG binary omits the WebP codec. There is no
resvg raster backend or fallback backend.

Image filters receive the same ordered resource roots as Pandoc, including an
explicit `--resource-path`. Font fingerprints are requested only when an SVG
contains text or potentially text-bearing nested images. Both explicit PNG
conversion and Pandoc's fallback cache include font identity for text images;
vector-only rendering skips loading the system font database.

On Windows, `papper-svg` caches its byte-derived font identity under the existing
SVG cache directory. Each lookup validates the exact ordered font inventory used
by fontdb 0.23: system fonts and both per-user roots. File IDs, volume identity,
length, creation/write times and Windows ChangeTime invalidate same-size edits
even when mtime is restored. The helper executable identity is part of the key.
Uncertain metadata, links or inventory errors bypass reuse; cache corruption and
write failures fall back to a full font scan. Installation, removal and directory
enumeration-order changes invalidate the inventory. Before/after validation
prevents publishing a cache across a font change during scanning. Other platforms
retain full font-byte scanning. `PAPPER_SVG_TRACE=1` also reports font cache hits,
misses and bypasses. Source/child SVG image caches continue validating content.

The lexical SVG scanner jumps over complete quoted attributes with native string
searches. Large base64 href values no longer allocate a Lua substring per byte;
quoted greater-than signs and both quote styles retain their original boundaries.
See [the SVG optimization benchmark](SVG_FILTER_BENCHMARK.md) for paired timings
and output-equivalence checks on a real paper.

Office-exported diagrams can contain hundreds of Gaussian-blur shadows whose
`userSpaceOnUse` filter regions cover the whole SVG viewport. Rasterization cost
then follows those intermediate regions, not the SVG file size or the image's
display width in Word. Skia handles these regions on CPU without the former
resvg pixel-loop bottleneck. Its native precompiled libraries are optimized
even in Rust development builds. A new fallback-cache namespace prevents reuse
of pixels produced by the previous backend. For direct helper diagnostics,
`PAPPER_SVG_TRACE=1` reports font loading,
SVG parsing, rasterization, and PNG encoding boundaries on stderr.

Skia 0.153.3 uses the official SVG+textlayout archive with GL enabled; no GPU
context is created. Linux adds X11 and macOS adds Metal to match published
archives. Linux build images provide fontconfig, FreeType and GL development
libraries. Windows helper builds use the dynamic CRT required by that archive;
the existing wheel dependency stage bundles its transitive release CRT DLLs.

On Windows, each Pandoc conversion or persistent worker belongs to an unnamed
kill-on-close Job Object whose non-inherited handle stays in the Rust owner.
The child starts suspended, joins the job, and resumes before conversion begins;
its SVG descendants inherit membership. Owner termination (including Ctrl+C)
closes the job handle even without Rust stack unwinding, and worker cleanup
closes its job before joining the protocol reader. Independent background
services do not belong to a conversion job.

## Import Media and Package Publication

Native image-crop import prepares a private DOCX before the layout reread.
Convert defaults to attribute mode; `--image-crop apply` opts into image changes.
DrawingML `a:srcRect` values are thousandths of a percent. Apply mode creates
lossless PNG crops for raster sources and a new per-picture relationship,
leaving shared original media and uncropped references intact. Negative edges add transparent padding.
Source-coordinate boundaries round to the nearest pixel; empty/subpixel or
unsupported crops warn and preserve the source picture.

Vector apply crops never render pixels. SVG retains its XML inside a full-size
viewport and an outer cropped viewport, preserving original viewBox mapping,
letterboxing and relative dimensions. usvg only measures the original viewport.
Word's `asvg:svgBlip` takes precedence over its PNG fallback; both references are
redirected to the cropped SVG for the private import package. EMF changes its
physical frame and device bounds, then prepends IntersectClipRect/SetMetaRgn
records. Drawing records, including EMF+ comments, remain untouched. Placeable
WMF changes its bounding box, checksum and record sizes, and rewrites anisotropic
window origins/extents while retaining drawing/object records. It tracks saved
DC windows and reapplies the crop after clip-region replacement. Explicit
viewport transforms, scaled windows, clip-region offsets, RTL layouts, and
overriding embedded EMF escapes are rejected rather than risking distortion.
Vector canvas cropping can leave hidden source content in the file; it is not
destructive geometry trimming or data sanitization. All vector paths are native
byte/XML transformations and do not require Windows graphics APIs.
GDI+ playback of ordinary EMF GDI records can omit a reference-device pixel at
lower/right clip edges compared with GDI playback. The EMF pixel regression uses
direct GDI playback; the WMF check uses GDI+ because Pillow's WMF-to-EMF conversion
can refit out-of-frame drawing bounds.

Attribute mode transports each picture's crop and original title temporarily
through `wp:docPr/@title`. The Convert image-crop filter restores the title and
emits `crop-left/top/right/bottom` in percent after layout rereading, so shared
media with different crops does not require filename-based matching. The final
DOCX image filter carries crop attributes through the writer using the same
title transport. Mandatory native finalization removes transport metadata,
inserts `a:srcRect` after `a:blip`, and updates drawing extents when a dimension
was inferred from the uncropped source. It runs after page stories move into
their own parts, including with optional DOCX postprocessing disabled. Neither
mode mutates the input DOCX. Non-DOCX writers currently ignore crop attributes.

The equation-table filter flattens confirmed layout rows to InlineMath, retaining
their labels and bookmarks. The cross-reference filter owns promotion to
DisplayMath: a confirmed bookmarked equation at the start of its paragraph is
promoted, including one with a descriptive label, so its exported ID resolves on
rebuild. Equations with preceding prose retain their inline context; unbookmarked
flattened equations remain inline unless fuzzy reference recovery identifies them.

The media-finalization convert filter,
[`media_paths.lua`](../pandoc/filters/convert/media_paths.lua), compares imported
media with the destination before Pandoc extracts it. Conflicting bytes receive
a content-hash suffix; an edited hash-named file receives an additional numeric
suffix. References and media-bag entries change together. Native publication
uses no-clobber writes and permits identical bytes, so a concurrent conflicting
import fails safely and can be retried without replacing prior media.

DOCX layout import runs in two Lua passes. `docx_layout.lua` reads the source
package with `pandoc.zip`, edits an in-memory copy, and rereads that copy once
with the DOCX reader. A small namespace-aware XML helper retains untouched
OOXML tags, handles quoted attributes, and only treats active body/paragraph
`sectPr` nodes as sections; `sectPrChange` history is excluded. Paragraph-level
properties close the preceding section, so a boundary points to the next
section's properties. Authored page breaks and resolved `pageBreakBefore`
properties become collision-free tokens; `lastRenderedPageBreak` is ignored.
Simple and complex PAGE fields are recognized before cached text is discarded,
including instructions split across runs. Other body fields remain available
to the existing cross-reference recovery; story fields may use generic field
syntax with their source instruction and cached result.

Active page stories are appended between temporary body boundaries so ordinary
Pandoc reading preserves rich content and the established conversion/media
filters process it. Relationships are remapped into the temporary main part,
and inherited namespace declarations travel with copied story content.
Import deliberately omits per-paragraph alignment markers and Div wrappers,
including inside tables, to keep story Markdown focused on content. The first
paragraph supplies overall alignment. Section overrides choose a shared
alignment in default/even/first order rather than wrapping individual variants.
Story import is cached by part and resolved custom STYLEREF text. A PAGE
field without an explicit number switch follows the section at display time.
Changing the section format alone keeps linked stories shared. The source
file is never written. Documents without imported layout
return their original AST without ZIP recompression or a second DOCX read.
`docx_layout_finish.lua` runs after media renaming, removes story boundaries,
and writes global settings and section directives using entity-escaped
attributes for multiline content. Raw Markdown metadata keeps generated T
fragments active rather than escaping them as literal text.
Pandoc drops empty metadata strings, so the finish pass renders a complete YAML
header with collision-free placeholders when a global story is empty, then
replaces those placeholders with explicit empty strings. This prevents an empty
imported footer from inheriting the bundled page-number default. Initial section
markers are inserted after DOCX reading so they do not interrupt Title/Author
metadata recognition. Native inline-field finalization also visits note parts,
preventing imported PAGE or generic fields in notes from leaking marker text.

A leading standalone continuous section directive is marked as initial by the
DOCX writer filter. Native section finalization applies its options but removes
the marker instead of closing an empty section. Global references must be
retained explicitly for this first section because it has no preceding section
from which to inherit. Subsequent section directives retain normal behavior.

DOCX package saves borrow unchanged binary parts and stream ZIP members and the
central directory into a temporary file beside the destination. XML parts that
require normalization are serialized separately. Only a completed archive
replaces the output; an interrupted write retains the previous document. This
avoids cloning every image and retaining a second complete compressed archive
in memory during publication.

LaTeX resource copying uses the effective resource roots and the actual output
file's parent directory. Absolute paths and paths outside the relative output
tree receive portable URLs under `resources/<source-path-hash>/`.

## Pandoc Metadata Transport

The shared effective-metadata loader extracts the exact `papperSettings` key
from the input header and validates it through the same style-domain parser
used for files. Alternate container spellings are rejected before transport.
File-based base and reply settings are applied before this manuscript layer;
its own `reply` mapping is applied last for replies. Explicit nullable settings
are retained during this merge, and `reply: null` clears inherited reply
configuration. Font paths resolve against the Markdown source. Ordinary
header fields are merged last into the Pandoc domain, and the `papperSettings`
container is excluded from transported metadata. CLI and persistent HTML
requests both consume this effective snapshot.

Generated Pandoc-only metadata is written under `.pmt/work/`; source
`style.yml` is preserved. Citation range formatting passes the top-level
`citationNumberRangeDelimiter` to the filter through
`PMT_CITATION_NUMBER_RANGE_DELIMITER` rather than adding it to Pandoc metadata.
Language selection similarly removes `lang` from metadata passed to Pandoc;
a temporary cleaned Markdown copy avoids localization warnings when the
manuscript header contains `lang`.

## Automatic Reply Builds

HTML/DOCX builds recognize only the input header `reply` path. Paths are resolved
beside the reply, and the selector is excluded from transported Pandoc metadata.
HTML reply postprocessing mirrors Word's blue italic captions/table runs and
blue `Para Where` styling after custom CSS generation. Inline declarations on
text-bearing elements also override nested character and revision styles;
formula, SVG, script and stylesheet contents are left to their own renderers.
Shared reply resolution and PDF line lookup live in `papper-document::reply`.
DOCX output applies reply styling and disables manuscript-native bookmarks.
HTML uses the same defaults with crossref/citeproc numbering passes omitted;
copied equations retain their source number through a display-math tag.

Persistent HTML requests resolve replies against current manuscript and line-source
contents on every request, bypassing the manuscript-only output cache. This also
supports editor buffers that add or remove the reply header without restarting
the server. `build-reply` remains hidden for compatibility and TXT exports.
