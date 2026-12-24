# Style Configuration

Use `style.yml` to configure reusable formatting and build behavior for a
Papper project. For manuscript Markdown and YAML syntax, see
[`manuscript-syntax.md`](manuscript-syntax.md).

## Exporting Configuration Information

Use `papper config describe --format json` to export configuration information for
an editor or another tool. It works from any directory without a manuscript or a
build engine. The result includes field descriptions, suggested values, supported
configuration shapes, the commented project `style.yml` template, and the bundled
ordinary and Chinese default configurations.

The template is a starting configuration; language defaults fill unspecified
settings during a build. This command does not resolve a particular manuscript's
overrides or report its final Word styles. Use the precedence rules below when
reading project overrides, and `papper build docx manuscript.md --export-reference-doc
reference.docx` when you need the effective reference document.

## Configuration Placement and Precedence

Keep Papper settings at the top level and Pandoc settings under
`pandocMetadata`. Use `papperSettings` in manuscript YAML for formatting overrides
that apply only to that Markdown file.

`style.yml` separates two configuration domains. Its top-level Papper settings control
build behavior such as MathType conversion, SVG handling, page margins, line
numbers, and DOCX styles. Metadata consumed by Pandoc, citeproc, or
pandoc-crossref belongs under `pandocMetadata`, including CSL, reference titles,
cross-reference labels and prefixes, numbering, and subfigure layout.

Ordinary fields in the YAML header in `manuscript.md` are manuscript/Pandoc
metadata. They recursively override `style.yml:pandocMetadata`. Papper-owned
settings in that header belong inside a `papperSettings` mapping, which accepts
the same settings and values as `style.yml`, including
`pandocMetadata` and `reply`. The optional style `reply:` section can override both Papper settings and its own
`reply.pandocMetadata` when `papper build html/docx` detects a `reply` path in
the input Markdown header. The Markdown `reply` field is a manuscript path;
the style `reply` section contains formatting overrides.

Without an explicit style file, Papper loads the project-root `style.yml`, then
overlays a `style.yml` beside the input Markdown if it is in a different
directory. Values beside the manuscript take priority. Bundled language
defaults fill in settings that the project does not specify. To select one
file instead of this discovery, use:

```powershell
papper build docx manuscript.md --style-file journal-style.yml
```

A relative `--style-file` path is resolved from the project directory.
`PMT_STYLE_FILE` provides the same selection when the command-line option is
absent. Papper-owned configuration keys must use the exact camelCase names
shown below, such as `docxPageWidth` and `pandocMetadata`. Kebab-case,
snake_case, abbreviations, and case variations are errors, even if a canonical
key is also present. This applies to `style.yml`, `reply`, manuscript
`papperSettings`, and nested typography properties. Pandoc-owned metadata
keeps its native names, such as `link-citations`, under `pandocMetadata`.
Unknown top-level style fields are errors; put custom Pandoc metadata in
`pandocMetadata`.

For example:

```yaml
mathtype: true
docxNativeCrossref: false
pandocMetadata:
  csl: pandoc/csl/elsevier-vancouver.csl
  subfigGrid: true
reply:
  tableAutofit: content
  docxStyle:
    Body Text:
      firstLineIndentChars: 0
      paragraphSpacing: {before: 6pt, after: 6pt}
  pandocMetadata:
    reference-section-title: References cited in this reply
```

Reply overrides affect reply builds only. Ordinary fields in the reply Markdown's
YAML header still have the highest priority for Pandoc metadata. Keep manuscript-specific
title, author, abstract, and bibliography values in the manuscript YAML.

HTML and DOCX reply formatting sets table text and figure/table captions to
blue italic text, and `Para Where` explanations to blue. These reply effects
take priority over configured colors for those elements; ordinary manuscript
builds keep their configured colors.

When both the project root and the reply Markdown directory contain `style.yml`,
their `reply` sections are merged recursively too. Reply-directory values override
project-root values, while unspecified reply settings remain inherited. Within
the merged style, `reply.pandocMetadata` overrides top-level `pandocMetadata`;
the reply Markdown's ordinary YAML fields can override both.

### Per-Manuscript Style Overrides

Put a `papperSettings` mapping in the YAML header of the Markdown file passed to
`papper build` to override project styles for that file, without editing
`style.yml`. It also works when no project style file exists.


```yaml
---
title: A manuscript with its own formatting
papperSettings:
  mathtype: false
  docxFooter:
    content: ''
  docxPageMargins:
    left: 2cm
  docxStyle:
    Normal:
      fontSize: 11pt
  pandocMetadata:
    tableTitle: Table
---
```

This manuscript uses native Word equations, hides DOCX page numbers, sets its
left margin to `2cm`, and changes the `Normal` font size to `11pt`. Other
margins and style properties remain inherited. `pandocMetadata.tableTitle`
sets its table caption prefix in supported outputs.

Mappings merge recursively; scalars and lists replace inherited values.
Explicit `false`, zero, and `null` are preserved where the corresponding
setting accepts them. `papperSettings` must be a mapping and uses the same
validation rules and output-specific limits as `style.yml`. Relative font
file paths inside it resolve beside the Markdown file.

For Papper settings, precedence from lower to higher is bundled language
defaults, discovered or explicitly selected style files, file-based reply
overrides when applicable, and `papperSettings`. In a reply build,
`papperSettings.reply` overrides the other values in `papperSettings` and inherits
unspecified reply settings from the files. Explicit build command-line
overrides still take priority.
Set `papperSettings.reply: null` to clear inherited reply configuration for
this file; reply recognition and its automatic blue styling still apply.

Pandoc metadata follows the same style layers, then ordinary manuscript YAML
fields take highest priority. For example, a top-level `title` overrides
`papperSettings.pandocMetadata.title`. A `lang` in
`papperSettings.pandocMetadata` can select language defaults when the ordinary
header does not supply one. The `papperSettings` mapping itself is configuration
and does not appear as document metadata.

## MathType Equations

Choose native Word or editable MathType equations for DOCX, with conversion
methods, preview renderers, and math fonts.

Set `mathtype: true` at the top level of `style.yml` to generate editable
MathType equations in DOCX. Set it to `false` to keep native Word equations.
If the conversion environment is unavailable, the build keeps native Word
equations and reports the fallback. If MathType returns a translation failure
message for an individual formula and no selected converter succeeds, Papper
keeps that formula as a native Word equation, even if a preview is available.

Numbered display equations in both modes use the `Para Equation` paragraph
style. By default, it inherits line spacing and space before and after the
paragraph from `Body Text`. To use 1.25-line spacing for body text and single
spacing with extra space around numbered equations, set the following in
`style.yml`.

```yaml
docxStyle:
  Body Text:
    lineSpacing: 1.25
  Para Equation:
    lineSpacing: 1
    paragraphSpacing:
      before: 3pt
      after: 6pt
```

Each property inherits independently. For example, setting only
`paragraphSpacing.after` on `Para Equation` leaves line spacing and space
before the equation under the control of `Body Text`. Inline equations keep
the spacing of their surrounding paragraph.

When `papper convert` detects MathType objects or recovers MathType equations,
it writes `mathtype: true` under `papperSettings` in the generated manuscript.
This overrides a project-level `mathtype: false`. Remove the manuscript setting
to follow `style.yml` again. The project still selects the conversion method.

Choose `mathtypeConversionMethod` according to your environment:

| Value | When to use it |
| --- | --- |
| `rust` | The default, available across platforms without a MathType installation. |
| `mathtype` | Use installed MathType on Windows for conversion. |
| `rust-sdk` | Use Rust for the editable equation and installed MathType on Windows for its preview. |
| `auto` | On Windows with MathType available, try `mathtype` and then fall back to `rust`; elsewhere, use `rust`. |
| `both` | Diagnose conversion differences on Windows with MathType installed; the document uses the `mathtype` result. |

With `rust`, previews use the original LaTeX. Typst renders `\mspace{1mu}`
and `\mspace{2mu}` as equivalent horizontal spaces while the editable
equation retains the original commands.
If it rejects a formula, DOCX generation stops and identifies the formula
and renderer error. Edit the source to use supported syntax. For example,
replace `\norm{x}` with `\left\|x\right\|` for Typst. The same rule applies
when `auto` or `both` runs the Rust preview renderer.

The editable body in `rust` and `rust-sdk` supports commands such as `\norm{x}`,
`\argmin_x`, `\boxed{x+1}`, `\braket{x}{y}`, `\pdv{f}{x}` and `\pmqty{\imat{3}}`. See the [equation examples](manuscript-syntax.md#equations)
for supported forms. Choose `rust-sdk` when you need MathType itself to render
these equations on Windows. The `mathtype` method relies on MathType's own TeX
input. The `both` diagnostic compares that input with the compatible Rust mode.
With `auto`, the extra mappings apply when the Rust fallback runs.

The experimental editor DOCX preview uses `rust` whenever MathType conversion is
enabled, so formulas remain visible without a MathType installation. It keeps
`mathtype: false` as native Word equations. Normal DOCX exports still use your
selected conversion method; preview formula fonts, sizes and pagination can differ.

For installed MathType on Windows, use:

```yaml
mathtype: true
mathtypeConversionMethod: mathtype
```

The former names `set-data` and `setdata` remain accepted as aliases for
`mathtype`, so existing project configurations continue to work. `mathtype: true`
enables conversion; `mathtypeConversionMethod: mathtype` selects the Windows
MathType application as the conversion method.

For the `rust` method, `mathtypeSvgBackend` selects the equation preview
renderer: `typst` (the default) or `ratex`. With `typst`, use
`mathtypeTypstMathFont` to select fonts:

```yaml
mathtype: true
mathtypeConversionMethod: rust
mathtypeSvgBackend: typst
mathtypeTypstMathFont:
  font: XITS Math
  calligraphicFont: New Computer Modern Math
```

The font object requires both fields. `calligraphicFont` controls `\mathcal`,
`\mathscr`, and `\cal`; `font` controls the other symbols. A string such as
`mathtypeTypstMathFont: STIX Two Math` selects one font for both roles.
XITS Math, New Computer Modern Math, and STIX Two Math are bundled. You can also
use an installed family name or a font file path relative to the style file.
These settings change the `rust` method's Typst previews; they do not change
the previews produced by installed MathType or the `ratex` renderer.

## Native Word Cross-References

Enable `docxNativeCrossref` for updateable Word numbering and references in
manuscript DOCX, including numeric citations.

The experimental editor DOCX preview always uses static numbers and references,
even when this setting is enabled. Normal Word exports still follow the setting.

This setting is opt-in. Set it at the top level of `style.yml`:

```yaml
docxNativeCrossref: true
```

With `false` (the default), numbers and references are resolved when you build
and require rebuilding after source changes. With `true`, Word can update
figure, table, equation, and heading numbers and their references after edits.
After inserting or moving items in Word, update its fields; forward references
may need two updates. Both lines of a bilingual caption use the same number.

Heading numbering respects `numberSections`, `sectionsDepth`, and unnumbered
`{-}` headings. Subfigure panels share the parent's number and add panel letters.
Text added around heading numbers, such as `第 1 章`, stays in the headings;
section references keep numeric values such as `1` and `1.1` after Word updates
its fields. Reference prefixes still follow `pandocMetadata.secPrefix`.
Non-Arabic numbering and unsupported custom templates keep their build-time
numbers with a warning. Custom bilingual caption templates require exactly one
`$$i$$` number placeholder.

With a numeric CSL, bibliography entry numbers and numeric citation links also
become updateable Word numbers and references. Author-date citations and
unsupported citation forms keep their ordinary CSL-formatted output.

Set `pandocMetadata.linkReferences: false` to use plain reference text. Native
Word cross-references apply only to manuscript DOCX builds, not reviewer replies
or other output formats.

## Language Defaults

Select English or Chinese build defaults; explicit formatting settings
override bundled values, and DOCX `--lang` selects language for one build.

The bundled English and Chinese style YAML files provide build defaults.
`papper init` creates a project `style.yml` with explicit settings for MathType,
SVG handling, line numbers, headers, footers, and table autofit, plus an empty
`pandocMetadata` mapping. These explicit project values override the bundled
defaults for either language. Remove a setting from the project file when you
want it to follow the selected language's bundled default.

Papper chooses the built-in Pandoc defaults from the effective language first,
then overlays `style.yml:pandocMetadata` and manuscript YAML. This lets explicit
caption labels, cross-reference prefixes, bibliography titles, and CSL paths
override either language's defaults. DOCX `--lang zh-cn` selects Chinese defaults
for one build while preserving explicit non-language metadata.

Older projects may still keep Pandoc keys at the top level of `style.yml`. Papper
continues to load those keys and prints a deprecation warning, but new and updated
projects should move them under `pandocMetadata`. Your source `style.yml` is not
rewritten by the build.

## Pandoc Metadata and Numbering

Use `pandocMetadata` for caption labels, reference prefixes and links, section
and item numbering, subfigure layouts, CSL citation settings, and shared custom
metadata fields referenced via `[]{t="meta" key="..."}` (see
[Metadata Variables](manuscript-syntax.md#metadata-variables)).

For example:

```yaml
pandocMetadata:
  figureTitle: Figure
  tableTitle: Table
  titleDelim: ""
  figPrefix: Figure
  tblPrefix: Table
  secPrefix: Section
  eqnPrefix: Equation
  linkReferences: true
  autoSectionLabels: true
  autoEqnLabels: true
  numberSections: true
  sectionsDepth: 3
  subfigGrid: true
  subfigureChildTemplate: "($$i$$) $$t$$"
  subfigureTemplate: "$$figureTitle$$ $$i$$$$titleDelim$$ $$t$$"
  reference-section-title: References
  link-citations: true
  csl: pandoc/csl/elsevier-vancouver.csl
```

| Keys | Purpose |
| --- | --- |
| `figureTitle`, `tableTitle`, `titleDelim` | Caption labels and the separator between the number and caption text. |
| `figPrefix`, `tblPrefix`, `secPrefix`, `eqnPrefix` | The words used when referencing figures, tables, sections, and equations. |
| `linkReferences` | Make cross-references clickable; `false` keeps plain reference text. |
| `autoSectionLabels`, `autoEqnLabels` | Supply section labels automatically and number display equations automatically. Explicit labels are preferable for stable references. |
| `numberSections`, `sectionsDepth` | Enable heading numbering and choose how many heading levels are numbered. |
| `secHeaderTemplate`, `secHeaderPrefix`, `secHeaderDelim` | Format numbered headings. The template can read array values with `[n]`, where `n` is the zero-based heading level. A configuration using these keys can render level-1 headings as `第 1 章 标题` and keep deeper levels as `1.1 标题` and `1.1.1 标题`. Use `&#32;` for spaces at the edge of a template value. |
| `chapters`, `chaptersDepth`, `chapDelim` | Use chapter-based item numbers, choose the chapter heading depth, and set the separator; Chinese defaults use numbers such as `3-1`. |
| `subfigGrid` | Enable the grouped Markdown subfigure layout described in the syntax guide. |
| `subfigureChildTemplate`, `subfigureTemplate` | Format panel captions and the shared parent caption. `$$i$$` is the number or panel letter, and `$$t$$` is caption text. |
| `reference-section-title` | Bibliography heading text. |
| `link-citations` | Link citations to bibliography entries in supported outputs. |
| `csl` | The citation style file used for DOCX and HTML. |
| `lang` | Document language and selection of English or Chinese defaults. |

The bundled defaults enable reference links, automatic section labels,
automatic equation numbering, heading numbering through level 3, and subfigure
grids. Manuscript YAML can override these values for one manuscript. For
document-class options and bibliography input syntax, see
[`manuscript-syntax.md`](manuscript-syntax.md).

To add `第 n 章` only to level-1 headings while keeping ordinary numeric
subheadings, use the level-indexed template variables provided by
pandoc-crossref:

```yaml
pandocMetadata:
  numberSections: true
  sectionsDepth: 3
  secHeaderTemplate: "$$secHeaderPrefix[n]$$$$i$$$$secHeaderDelim[n]$$$$t$$"
  secHeaderPrefix:
    - "第&#32;"
    - ""
  secHeaderDelim:
    - "&#32;章&#32;"
    - "&#32;"
```

Here `n` is the zero-based heading level. The first array item applies to
level 1, and the second applies to level 2 and deeper because pandoc-crossref
reuses the last array item when a level is beyond the array length. The result
is `第 1 章 标题`, followed by `1.1 小标题` and `1.1.1 更深的小标题`.
`&#32;` represents a normal space at the edge of a template value.

## Numeric Citation Formatting

Configure DOCX numeric citation range delimiters in `style.yml`; edit the CSL
layout delimiter for commas between separate numeric citations.

Set the delimiter for collapsed numeric citation ranges at the top level of
`style.yml`:

```yaml
citationNumberRangeDelimiter: "-"  # [1-3]
```

Manuscript YAML cannot override this top-level setting. This control applies
to numeric citation ranges in DOCX and HTML; omit it to retain the CSL's range
delimiter.

To add a space after commas between non-consecutive numeric citations, edit the active CSL file's citation layout delimiter. For example, in `pandoc/csl/elsevier-vancouver.csl`, change:

```xml
<layout prefix="[" suffix="]" delimiter=",">
```

to:

```xml
<layout prefix="[" suffix="]" delimiter=", ">
```

This changes citations such as `[1,3]` to `[1, 3]`. It does not control collapsed ranges such as `[1-3]`, which are handled by `citationNumberRangeDelimiter`.

## Table Layout Defaults

Set `tableAutofit` for ordinary DOCX/HTML tables using `window`, `content`,
`fixed`, or `none`; per-table attributes take priority.

```yaml
tableAutofit: none
```

| Value | Behavior |
| --- | --- |
| `window` | Fit the table to the available page width. |
| `content` | Size the table to its contents. |
| `fixed` | Preserve authored column widths and disable automatic resizing. |
| `none` | Leave tables without an explicit autofit attribute at their own settings; this is the default. |

A table caption's `autofit` attribute takes priority over the manuscript's
`papperSettings.tableAutofit` and the project's `tableAutofit`.
In DOCX, `width="12cm" autofit="content"` gives Word a preferred total of
12 cm while allowing columns to adapt. Long unbreakable content can expand
the table. Use `autofit="fixed"` for a fixed layout. Without `width`,
`column_widths` fixes both the columns and their sum regardless of AutoFit.
The global default does not change generated equation or subfigure layouts.
Set `reply.tableAutofit` to
choose a different default for reviewer replies. Table styles, cell margins,
cell merging, and revision attributes are documented in
[`manuscript-syntax.md`](manuscript-syntax.md#advanced-table-formatting).

## SVG Images in DOCX

Embed SVG child images or rasterize SVGs to PNG in DOCX; configure PNG
resolution globally or enable conversion on individual images.

When SVG files link to local child images, enable embedding so the generated
DOCX includes those images while SVG text and vector elements stay sharp:

```yaml
docxEmbedSvgImages: true
```

For journal submission systems that reject SVG image files entirely, enable
DOCX-only SVG rasterization instead. If only one SVG needs rasterization, add
`to-png=true` to that Markdown image instead of enabling the global option. Use
`to-png-scale=2` on an image without a width attribute to override the global
PNG scale:

```yaml
docxConvertSvgToPng: true
# Optional rasterization control; enable at most one:
docxSvgToPngWidth: 1600
# docxSvgToPngDpi: 300
# docxSvgToPngScale: 1
```

`docxSvgToPngWidth` is a positive integer pixel width. `docxSvgToPngDpi` and
`docxSvgToPngScale` are positive numbers; their fallback values are 300 DPI and
scale 1. Set at most one of these three global controls. A global pixel width,
or a width derived from the Markdown image's `width` attribute, takes priority
over scaling. A per-image `to-png-scale` is ignored when such a width is used.
Increasing PNG resolution does not change the image's authored display width.

The per-image aliases `to_png` / `toPng` and `to_png_scale` / `toPngScale` are
also accepted. These settings affect SVG images in DOCX, not other image
formats or the HTML/LaTeX outputs. New projects enable child-image embedding
and leave global SVG-to-PNG conversion disabled.

Global SVG rasterization takes priority over child-image embedding. If a
linked child image is itself an SVG, the composed parent is converted to PNG
for Word compatibility. Source Markdown and SVG files are not rewritten.

SVG selection follows the effective resource search order: the input Markdown's
directory, then the project directory by default. `--resource-path` replaces this
order for both SVG processing and other image formats. A same-named project image
therefore does not override an image beside the manuscript.

## DOCX Character Widths

By default, DOCX builds follow Word's language defaults: Chinese documents
(`lang: zh-CN`, `zh-Hans`, etc.) enable punctuation compression and Word's
standard East Asian layout compatibility options (including balancing
single-byte and double-byte character widths), while non-Chinese documents
leave them disabled.

Set `docxBalanceCharacterWidths: false` in `style.yml` to disable Word's
character-width balancing (for tighter spaces between Chinese and Latin text or
numbers), or `true` to enable it in non-Chinese documents. Omitting it or
setting it to `null` uses the language default. The manuscript's
`papperSettings.docxBalanceCharacterWidths` overrides the project value.

## DOCX Line Numbers

Use `docxShowLineNumbers` for continuous, per-page, or per-section DOCX line
numbers; `false` preserves the reference DOCX's settings.

Set it at the top level of `style.yml`:

```yaml
docxShowLineNumbers: continuous
```

| Value | Behavior |
| --- | --- |
| `true` or `continuous` | Number lines continuously through the document. |
| `restart-page` | Restart numbering on each page. |
| `restart-section` | Restart numbering in each Word section. |
| `false` | Do not enable or alter line numbering; retain the reference DOCX's settings. |

The Chinese values `连续`, `每页`, `每节`, and `关闭` are accepted equivalents.
The English bundled default is continuous numbering; the Chinese bundled
default is `false`. The generated project `style.yml` explicitly uses
`continuous`, so set it to `false` or remove that entry if you want to follow
the Chinese default. A reference document that already has line numbers needs
those numbers disabled in Word when you want `false` to produce no line numbers.

## DOCX Page Layout

Configure DOCX page margins and custom headers and footers, including how to retain
reference DOCX settings; margins also determine image sizing width.

Set `docxPageWidth: 18cm` to change the paper width in DOCX (keeping height and
orientation from the reference DOCX) and the page canvas width in HTML. Omit
the setting or use `null` to keep the default width. The width must exceed the
combined left and right margins and cannot exceed 22 inches. With 3 cm margins
on both sides of an 18 cm page, a full-width table has 12 cm available.

Set DOCX page margins under `docxPageMargins`. Image sizing uses the resulting
writable page width. Omitted sides preserve the corresponding reference DOCX
margin when no bundled or project value supplies that side:

```yaml
docxPageMargins:
  top: 2.54cm
  bottom: 2.54cm
  left: 3.17cm
  right: 3.17cm
```

Lengths accept `pt`, `cm`, `mm`, and `in`; numbers without a unit mean points.
Use only `top`, `bottom`, `left`, and `right` as margin keys.
The bundled margins are 2.54 cm at the top/bottom and 3.17 cm at the left/right.
Project settings merge with these defaults. To preserve all margins from a
custom reference DOCX, use `docxPageMargins: null`.
An explicit `null` in the selected project style or manuscript `papperSettings`
overrides inherited margins, including the bundled defaults.

Use `docxHeader` to set header text and paragraph alignment. Its `content`
supports the same Markdown and page-number formats as `docxFooter` below:

```yaml
docxHeader:
  content: '**Review copy** · Page []{t="pageNum" format="upperRoman"}'
  alignment: right
```

The bundled header default is `null`, preserving reference header content.
Set `docxHeader: null` explicitly to override inherited header configuration, or
`docxHeader: {content: ''}` to clear it. Header mappings merge content and
alignment across sources. With a mapping, omitted alignment defaults to `center`;
omitted content defaults to an empty string when no source supplies content.
A configured header replaces each existing primary, first-page, and even-page
header, and supplies a primary header when missing and content is nonempty.
The reference's first-page and odd/even-page settings remain in effect.
Ordinary header paragraphs use the `Header` style, configurable with `docxStyle`.
Header and footer configuration are independent; `docxShowPageNumbers` affects
only footer page numbers. Both options work in manuscript `papperSettings`
and reply styles and apply to DOCX output only.

Use `docxFooter` to set footer text and paragraph alignment. Insert the current
page number with `[]{t="pageNum"}`; for example, the following footer displays
`- 1 -` on the first page and `- 2 -` on the second:

```yaml
docxFooter:
  content: '- []{t="pageNum"} -'
  alignment: center
```

`content` supports Pandoc Markdown that can be rendered in DOCX, including bold,
italic, strikethrough, superscript/subscript, inline code, links, images, native
Word math, multiple paragraphs, lists, and tables. Image paths use the same
resource search paths as manuscript images. A single-line string is inline
Markdown, so `'- []{t="pageNum"} -'` keeps the decorative hyphens. Multiline
strings support block Markdown; use a YAML block string for paragraphs or tables:

```yaml
docxFooter:
  content: |
    **Confidential** · [Project website](https://example.org)

    Page []{t="pageNum" format="upperRoman"}
  alignment: center
```

Ordinary newlines and spaces follow Markdown rules. For a visible line break
inside a paragraph, end the line with a backslash or two spaces. A literal
Markdown character can be escaped with a backslash. Raw HTML and LaTeX have the
same DOCX output limitations as ordinary Pandoc Markdown. Header and footer
content are independent of manuscript numbering and bibliography processing.
Citations and footnotes/endnotes are rejected; manuscript cross-references are
unsupported.
Math uses native Word equations even when body equations use MathType.

The placeholder also accepts single quotes or no quotes (`[]{t='pageNum'}` or
`[]{t=pageNum}`); attributes follow Pandoc's normal span syntax, with spaces
between attributes and no spaces around `=`. The span must be empty. Multiple
placeholders each show the current page number. The `format` attribute selects
the numbering format for that placeholder:

| `format` | Example results | Accepted Word spelling |
| --- | --- | --- |
| `decimal` | 1, 2, 3 | `Arabic` |
| `upperRoman` | I, II, III | `ROMAN` |
| `lowerRoman` | i, ii, iii | `roman` |
| `upperLetter` | A, B, C | `ALPHABETIC` |
| `lowerLetter` | a, b, c | `alphabetic` |
| `decimalEnclosedDash` | - 1 -, - 2 - | `ArabicDash` |
| `ordinal` | 1st, 2nd, 3rd | `Ordinal` |
| `cardinalText` | one, two, three | `CardText` |
| `ordinalText` | first, second, third | `OrdText` |
| `hex` | 1, 2, ..., A, B | `Hex` |

Format names are case-sensitive. Omit `format` to retain the reference document's
section page-number format; explicit formats affect only that placeholder, not
page-number starting values or other placeholders. Word chooses the language
of textual numbers from its document/language settings. Unknown formats or
page-number attributes produce an error.

This placeholder is supported in `docxFooter.content`, `docxHeader.content`,
section-specific headers/footers, and manuscript body paragraphs, including
tables and footnotes/endnotes. It affects DOCX only.
Page numbers remain automatic Word page numbers and
use the `page number` character style from the reference DOCX; Pandoc creates
the style when it is missing. Ordinary footer paragraphs use
the `Footer` paragraph style; configure its font and size with `docxStyle`.
Markdown emphasis around a page placeholder is retained.

Use `[]{t="date" format="yyyy-MM-dd"}` in body or page-story content for a
dynamic current date. The default format is `yyyy-MM-dd`; supported pictures
and update behavior are described in
[`DOCX Native Insertions`](manuscript-syntax.md#docx-native-insertions).
Custom fields also work in header/footer content, for example
`content: 'Page []{t="field" instruction="PAGE" result="1"} of []{t="field" instruction="NUMPAGES" result="1"}'`.
The optional `result` is the initial display until Word updates the field;
see [Custom Word Fields](manuscript-syntax.md#custom-word-fields) for quoting,
supported locations, and update behavior.
Metadata variable spans (`[]{t="meta" key="..."}`) also work in `docxHeader.content`,
`docxFooter.content`, and section-specific stories to insert manuscript YAML or
`pandocMetadata` values; see
[Metadata Variables](manuscript-syntax.md#metadata-variables).
Global `docxHeader`/`docxFooter` content applies before section-specific
`[]{t="sectionBreak" ...}` options. A supplied section story overrides that
global story and is inherited by subsequent sections unless overridden again.
Section options can restart page numbers and independently link, copy, replace,
or clear the header and footer. Use `headerDefault`/`headerEven`/`headerFirst`
and the corresponding `footer` options to supply separate Markdown for normal,
even, and first pages. Shared section `header`/`footer` content supplies the
fallback, and individual variants override it. For example, `headerDefault`
and `headerEven` with one shared `footer` give different headers and a common
footer. Supplying an even variant enables document-wide odd/even differences
while preserving other sections' previously uniform content. Supplying a first
variant enables first-page differences for that section; `differentFirstPage`
can explicitly enable or disable that mode in later sections.

Section `headerDistance` and `footerDistance` set the distance from the physical
top/bottom paper edge, accept nonnegative `pt`, `cm`, `mm`, and `in` values, and
carry forward until changed. They are separate from body margins: the global
`docxPageMargins` still accepts only `top`, `bottom`, `left`, and `right`.
These section options do not modify `style.yml` or global defaults; the global
`docxHeader`/`docxFooter` mappings still use only `content` and `alignment`.
Read `papper guide syntax docx-native-insertions/section-breaks` for syntax and defaults.

`papper convert` writes the first section's imported normal stories into
`papperSettings.docxHeader` and `papperSettings.docxFooter`, using the first
paragraph's alignment as the overall setting. It prioritizes content and does
not generate local alignment blocks for individual paragraphs. Section overrides
use one alignment per header/footer kind, taken from the first paragraph of the
supplied normal variant, or otherwise the even/first variant in that order.
Imported empty stories explicitly use empty content so inherited
build defaults do not add content absent from the source. Later section stories,
first/even-page variants, page-number restarts, and story distances use
`sectionBreak` options in the generated Markdown. A leading continuous directive
can configure these options for the first section without creating an extra
section. Imported Markdown uses the same configuration precedence and content
support described here; it does not modify a project's `style.yml`.

Convert also imports the first section's body margins and whether its line
numbers are off, continuous, restarted on each page, or restarted in each
section. Later sections use `marginTop`, `marginBottom`, `marginLeft`,
`marginRight`, and `lineNumbers` on `sectionBreak` when a setting changes.
These margin options adjust the body area; `headerDistance` and
`footerDistance` separately measure from the paper edge to the page story.

`alignment` accepts `left`, `center`, or `right` and applies to paragraphs outside
tables. Table cells retain their Markdown column alignment; list numbering and
explicit custom text styles are retained. The bundled default is a centered
page number: `content: '[]{t="pageNum"}'` and `alignment: center`. Footer mappings
merge across configuration sources, so setting only `alignment: right` retains
the inherited content. If no source supplies content or alignment, a footer
mapping uses the same centered-page-number defaults.

A configured footer replaces the entire reference footer, including any text,
tables, or images, in each existing primary, first-page, and even-page footer.
It also supplies a primary footer when missing. Reference settings for different
first pages, odd/even pages, and page-number starting values are retained; these
cannot be configured separately through `docxFooter`.

Set `docxFooter: null` to preserve all reference footer content and layout. Set
`docxFooter: {content: ''}` to clear the footer, or provide plain text without a
placeholder to show a footer without page numbers. Omitting `docxFooter` follows
inherited configuration, including the bundled centered-page-number default.
An explicit `null` overrides that default. These settings affect DOCX output
only, and can also be placed inside manuscript `papperSettings` or reply styles.

The legacy `docxShowPageNumbers` setting is still accepted: `true` inserts a page
number when missing, `false` removes automatic page numbers while preserving
other footer text, and `null` preserves the reference footer. Prefer `docxFooter`
for new projects. Between these two settings, the higher-priority source wins;
within the same source, `docxFooter` wins, including `null`. Thus an old project's
explicit `docxShowPageNumbers` still overrides the new bundled footer default.

Papper centers display equations and right-aligns their numbers automatically.
Leave `tableEqns`, `eqnBlockTemplate`, and `eqnBlockInlineMath` out of
`pandocMetadata` for DOCX builds.

## One-Off DOCX Builds

Use DOCX command-line flags to override MathType conversion, select Chinese
language defaults, refresh Word directories and fields, or use and export a
Word reference document for one build.

```powershell
papper build docx --mathtype
papper build docx --no-mathtype
papper build docx --lang zh-cn
papper build docx --update-fields
```

The command-line value has higher priority than `style.yml`. These flags apply
only to `papper build docx`.

Use `--update-fields` on Windows when desktop Microsoft Word is installed to
recalculate automatic directories (`toc`, `listofFigures`, `listofTables`),
manual directories (`.manual-toc`), `pageRef`, `REF`, and header/footer fields
after building and save the finalized page numbers into the DOCX. The update
runs on a temporary copy without quitting Word or closing other open documents,
so the output opens immediately with final page numbers. `--update-fields`
cannot be combined with `--export-reference-doc`.

Set `docxReferenceDoc` in `style.yml` to use a Word reference document for the
project. Set `papperSettings.docxReferenceDoc` in Markdown to override it for a
single manuscript. A relative path starts at the file that declares it.

```yaml
docxReferenceDoc: styles/journal.docx
```

Papper selects the reference in this order: `--reference-doc PATH`,
`PMT_REFERENCE_DOC`, `docxReferenceDoc`, then the bundled reference. CLI and
environment paths are relative to the current working directory. A missing
selected file is an error. `docxReferenceDoc: null` clears an inherited YAML path.

With `docxReferenceDoc` set, Word builds use the selected reference's
typography as the base and apply explicit `docxStyle` overrides from the project
or manuscript. When selecting a reference only through the CLI or environment,
set `docxStyle: null` to keep the reference's typography in place of Papper's
bundled style overrides. Set `docxPageMargins: null` to keep the reference's
margins.

Use `--export-reference-doc [PATH]` to save the effective reference DOCX and
skip the actual manuscript build. Omitting `PATH` writes `reference-doc.docx`
in the current project directory. The exported reference includes the page
margins and `docxStyle` settings selected for the build. Line numbers and custom
footers apply to the generated document; the export does not capture
those output formatting changes or the manuscript content.
Export does not run Pandoc, resolve manuscript references, process images or
convert MathType equations. Existing manuscript outputs are left unchanged.
If no Markdown file is selected and `manuscript.md` is absent, export uses the
project style and bundled defaults. An existing or explicitly selected Markdown
file supplies YAML overrides and language/reply settings; its body is not rendered.
Explicitly selected missing Markdown files are errors. `--output-file` does not
select the export destination; use the optional `PATH` argument instead.
Export creates missing destination directories and replaces an existing export
file only after reference preparation succeeds. Its path must differ from the manuscript,
selected reference input and final DOCX output. Both options also work when
`papper build docx` detects a reviewer reply, and neither applies to other targets.

```powershell
# Export the effective reference for editing in Word, without building the manuscript
papper build docx --export-reference-doc

# Build with the edited reference
papper build docx manuscript.md --reference-doc journal-reference.docx

# Export the custom reference with this build's configured margins and text styles
papper build docx manuscript.md --reference-doc journal-reference.docx --export-reference-doc exports/active-reference.docx
```

`--lang zh-cn` marks this DOCX build as Chinese-primary. It enables chapter
numbering for cross-referenced items (`图 3-1`, `表 3-1`) and sets the `标题`,
`副标题`, and `标题 1`–`标题 3` DOCX styles to 黑体 for Chinese text and Times New
Roman for Western text, without bold. Headings and section references use dotted
numbers such as `3.1`; section and equation references use `节` and `式`.
`标题 1` uses 小三 (15 pt), and
`标题 2` uses 小四 (12 pt). The Chinese bundled style does not enable line
numbers; an explicit project `docxShowLineNumbers` value takes priority, as
explained under DOCX Line Numbers.
Explicit `docxStyle` entries in `style.yml` override the corresponding Chinese
DOCX style defaults.

If the command-line option is omitted, `lang` in the manuscript YAML or
`style.yml:pandocMetadata` selects the language mode. The `build docx --lang`
option accepts `zh-cn` or `zhcn`.

Chinese DOCX builds use the bundled GB/T 7714—2015 bilingual numeric CSL by
default. An explicit `csl` in manuscript metadata or `style.yml` takes priority.
The bibliography heading is `参考文献`.

To initialize a project with the translated Chinese manuscript and reviewer
reply starters, use:

```powershell
papper init my-paper --lang zh-cn
```

## DOCX Text Styles

Use `docxStyle` to adjust existing reference styles or declare new paragraph
and character styles. HTML uses the supported text style settings too.

Set style names under the top-level `docxStyle` key in `style.yml` or under
`papperSettings.docxStyle` in one manuscript. Manuscript settings take
priority for the fields they specify. DOCX builds apply these settings to a temporary
reference copy before generating the document, and `--export-reference-doc`
includes the configured styles. The source reference is left unchanged, and
text style settings still apply when page margins are retained with
`docxPageMargins: null`. Set `docxStyle: null` to retain all reference text styles.
The bundled reference DOCX sets `Normal`, `Heading 1`, and `Heading 2`
to `12pt` (小四). Its `Body Text` style has a two-character first-line
indent and no spacing before or after paragraphs.

HTML uses the same supported text style settings for its corresponding
paragraphs and spans. Page margins, footer numbers, and Word line numbers are
DOCX-specific. Style settings do not change LaTeX document-class typography.

Common Chinese built-in names such as `标题 1`, `正文文本`, and `正文` are automatically mapped to the corresponding Word built-in style names like `Heading 1`, `Body Text`, and `Normal`. Custom styles still need to use their exact DOCX style names.

Set `type: paragraph` or `type: character` to create a style if it is missing.
If the name already exists, its type must match. Without `type`, only existing
styles are configured. DOCX builds warn and skip an unknown name in that case.
Use `basedOn` to inherit from a reference style or another declaration of the
same type, even one defined later in the file. An unknown parent, a type
mismatch or a cycle stops the build.

```yaml
docxStyle:
  Cover entry:
    type: paragraph
    basedOn: Table Text
    fontFamily: {chinese: 黑体, western: Times New Roman}
    fontSize: 14pt
    lineSpacing: 22pt
    paragraphSpacing: {before: 0pt, after: 0pt}
  Cover label:
    type: paragraph
    basedOn: Cover entry
    bold: true
  Project code:
    type: character
    fontColor: "#115588"
```

`Cover label` inherits the fonts, size and spacing of `Cover entry`. Without
`basedOn`, an existing style keeps its current parent. A new style uses the
reference's default style of the same type when available. Each style's own
properties override inherited ones. A local block such as
`::: {custom-style="Cover label" size="12pt"}` changes only that block.
Always use full YAML field names such as `fontSize`. Short names such as
`size` apply only to Markdown attributes.

Use `TOC 1` through `TOC 9` (also `目录 1` through `目录 9`) for the entries in
both automatic Word tables of contents (`[]{t="toc"}`) and manual tables of
contents (`::: {.manual-toc}`). The bundled reference uses 黑体 for level 1 and
宋体 for levels 2 and 3, and bases `TOC 1` through `TOC 9` on `Normal` rather
than `Heading 1` through `Heading 3`. Changing heading styles therefore does not
affect directory entries, and setting the directory font leaves the
corresponding headings in the body unchanged. To style a manual directory differently from an
automatic one in the same document, attach local paragraph formatting attributes
directly on the `::: {.manual-toc}` block. This `style.yml` example changes
level 2 only.

```yaml
docxStyle:
  TOC 2:
    fontFamily: {chinese: 楷体, western: Times New Roman}
    fontSize: 12pt
    bold: false
    lineSpacing: 1.2
    paragraphSpacing: {before: 3pt, after: 0pt}
```

Rebuild the DOCX and update the entire table in Word. A custom reference supplies
its own defaults. Converted Markdown can override individual properties in
`papperSettings.docxStyle`, which takes precedence over `style.yml`.

Figure and table lists inserted with `listofFigures` and `listofTables` use the
`Table of Figures` paragraph style (`图表目录` also works as a configuration
name). Configure this style to change list entries; `TOC 1` and other numbered
TOC styles apply to the heading contents list.
The insertion lists main captions by default; `caption-en="true"` instead lists
the English captions supplied through the figure or table's `caption-en`
attribute. Main captions can be written in any language. This selection also
applies with `docxNativeCrossref` enabled and does not change caption numbering.
With `includeSubfigures="true"`, a figure list also includes panel captions
from the selected source. Groups and individual panels may supply `caption-en`
independently; an English-caption list omits targets without an English caption.
Main figure and table captions use `Image Caption` and `Table Caption`.
The bundled reference uses single line spacing and the following paragraph gaps.

| Word style | Before | After |
| --- | ---: | ---: |
| `Image Caption` | 0 pt | 6 pt |
| `Table Caption` | 6 pt | 2 pt |
| `Table Text` | 2.5 pt | 2.5 pt |

Custom reference documents and `docxStyle` overrides can change these values.
English captions use `Image Caption EN` and `Table Caption EN`, inheriting their
corresponding main style when absent from the reference document. Define these
EN styles in a reference DOCX to configure their appearance independently;
`docxStyle` overrides can configure them when they exist in that reference.
When a figure directory is inserted with `listofFigures`, panel captions use `Papper Subfigure Caption`
and `Papper Subfigure Caption EN` to keep them separate from total captions.
Both inherit `Image Caption` unless defined in the reference document.
For adjacent `Image Caption` / `Image Caption EN` or `Table Caption` /
`Table Caption EN` paragraphs, the generated DOCX sets the main caption's
space after to 0. For tables it also sets the English caption's space before to 0.
Paired main and English panel captions also have zero space after the main caption.
Each rule overrides the relevant style or local setting for that paragraph
only. Single captions and all other spacing retain their configured values.
These rules also apply with optional postprocessing disabled.

Author metadata uses the bundled `Author` paragraph style (12pt, centered,
0pt spacing before) and `Affiliation` paragraph style (10pt Western text,
italic, centered, 6pt spacing
before and after). Institutions inherit the `Normal` style's line spacing and
East Asian font, and have no default keep-with-next or keep-lines-together rule.
DOCX correspondence notes use the `Correspondence Text` character style
(10pt, italic); HTML contact
paragraphs use `Correspondence`. These styles default to Times New Roman for
Western text and accept the same `docxStyle` overrides as other named styles.
A custom reference
DOCX should include these styles when using structured author metadata.

```yaml
docxStyle:
  正文文本:
    firstLineIndentChars: 2
    paragraphSpacing:
      before: 0pt
      after: 0pt
```

Paragraph spacing accepts physical length units (`pt`/`磅`, `cm`/`厘米`, `mm`/`毫米`, `in`/`英寸`, with bare numbers treated as points) as well as Word line units (`lines`/`line`/`行`, such as `0.5 lines` or `0.8行`). The first-line indent is written as a Word character-based indent, so `2` means two characters rather than a fixed centimeter or inch value. Fields that are omitted from a style block are left unchanged in the DOCX style.

Common style fields under `docxStyle` include:

- `fontFamily`: a font name string applies to both Western and Chinese text; a mapping sets either or both independently, such as `{western: "Times New Roman", chinese: "黑体"}`
- `bold`: `true` or `false`
- `fontSize`: font size such as `10.5pt` or Chinese Word sizes like `小五` and `四号`
- `fontColor`: font color such as `"#000000"`, `"rgb(0, 0, 0)"`, or `[0, 0, 0]`; quote a hexadecimal value so YAML does not treat it as a comment
- `lineSpacing`: a positive line multiple such as `1.5` or `1.5 lines`, the named values `single`, `one-half`, or `double`, or an exact length such as `18pt`, `0.7cm`, or `8mm`
- `alignment`: `left`, `center`, `right`, `justify`, or `distribute`; `centre` is an alias for `center`
- `firstLineIndentChars`: Word character-based first-line indent
- `indentation`: `left`, `right`, `firstLine`, or `hanging` indent values in physical lengths (`pt`, `cm`, `mm`, `in`, such as `0.5cm`); `left` and `right` also accept character widths (`ch`, `chars`, `字符`, such as `2ch`)
- `paragraphSpacing`: `before` and `after` spacing values in physical lengths (`pt`, `cm`, `mm`, `in`) or line counts (`lines`, `line`, `行`), such as `6pt`, `0.3cm`, or `0.5 lines`
- `borders`: a CSS-like border string, or a mapping of individual paragraph borders

Character styles accept only the text properties `fontFamily`, `fontSize`,
`fontColor`, and `bold`. Paragraph styles
accept these text properties as well as paragraph formatting. Paragraph
spacing, line spacing, alignment, indentation, and tab stops do not apply to
character styles. Declaring `type: character` together with paragraph settings
is an error. `docxStyle` does not provide a tab-stop configuration field.
Set paragraph tab stops in the reference DOCX when needed.

Give paragraph and character styles different names. Reusing one name for
both can prevent the intended `custom-style` formatting from taking effect.
For example, pair the bundled `Revision Para` paragraph style with the
`Revision Char` character style.

Do not combine `firstLineIndentChars` with length-based `firstLine` or
`hanging` in the same style. Length-based `firstLine` and `hanging` are also
mutually exclusive. Left and right indents may be used with either approach.
Font sizes must be positive; point sizes and the Chinese Word size names are
accepted. Use the exact property names above: for example, `fontFamily`
replaces the former `fontName` and `font.family` forms. Nested indentation
uses `indentation.firstLine` or `indentation.hanging`; alternative spellings
and unknown typography properties are errors.

For example, configure body text and a revision character style:

```yaml
docxStyle:
  Body Text:
    fontFamily: {western: Times New Roman, chinese: 宋体}
    fontSize: 10.5pt
    lineSpacing: 1.5
    alignment: justify
    firstLineIndentChars: 2
    paragraphSpacing: {before: 0pt, after: 0pt}
  Revision Char:
    fontColor: "#FF0000"
```

Apply named paragraph or character styles in Markdown using `custom-style`.
Mark a phrase with `[revised text]{custom-style="Revision Char"}`, or wrap one
or more paragraphs in `::: {custom-style="Revision Para"}` and a closing `:::`.
Configure the corresponding names under `docxStyle` to change all text that
uses them. See [Custom Text Styles](manuscript-syntax.md#custom-text-styles)
for complete inline, paragraph, and configuration examples.
To change a table's cell paragraph style, use `custom-text-style`; table
appearance is a separate `custom-style`. See the syntax guide for examples.

The optional [thesis-style equation terms](manuscript-syntax.md#thesis-style-equation-terms)
block uses the `式中` paragraph style for its DOCX and HTML cells. The bundled
style has no first-line indent and zero paragraph spacing before/after.
In DOCX, fixed column widths are computed from the resolved `式中` font size,
each block's widest symbol (with a shared minimum width), and the page text
width, keeping “式中” and “——” aligned across every block; font-size changes
therefore scale the computed column widths automatically.
Configure its font and line spacing under `docxStyle` when a thesis requires
this special layout:

```yaml
docxStyle:
  式中:
    fontFamily: {western: Times New Roman, chinese: 宋体}
    fontSize: 12pt
    lineSpacing: 1.5
```

This style is for documents with special equation-explanation formatting
requirements. For ordinary documents, explain symbols in normal paragraphs.

For a local exception, put supported typography fields directly on a Markdown
fenced block, for example
`::: {custom-style="Quote" fontSize="10pt" paragraphSpacing.after="6pt"}`.
These attributes override the selected paragraph style and its `docxStyle`
settings for the enclosed ordinary paragraphs in DOCX and HTML. Omitted fields
retain their existing formatting; nested blocks inherit local fields and may
override them individually. Explicit inline text formatting and character
styles retain their own properties. Local attributes neither change the named
style nor add a style to the reference DOCX. See
[Local Paragraph Formatting](manuscript-syntax.md#local-paragraph-formatting)
for supported attributes, nested examples, and scope restrictions.

### Paragraph Borders

Set `borders` to a compact string for all four outer edges, or use a mapping
when only one edge needs a line or some edges need different settings. These
settings apply to existing and newly declared paragraph styles in DOCX and
their supported HTML counterparts. Use a paragraph style for borders.

```yaml
docxStyle:
  Quote:
    borders: "0.75pt solid #666666"
  Heading 2:
    borders:
      bottom: "0.75pt double #666666"
      space: 4pt
```

In a border mapping, `all` sets the four outer edges before explicit `top`,
`bottom`, `left` and `right` declarations override them. `between` controls the
horizontal separators between adjacent paragraphs with identical border sets.
For example:

```yaml
docxStyle:
  Quote:
    borders:
      all: "0.5pt solid #808080"
      bottom: "1.5pt double #333333"
      between: none
      space: 4pt
```

The line string accepts width, style and color in any order, with defaults of
`0.5pt solid #000000` for omitted tokens. It replaces the selected edge's line
settings as one declaration. Omitted edges and distances retain reference/style
inheritance. `space` changes the distance from text for all four outer sides,
using whole points between `0pt` and `31pt`. Widths use `0.25pt`–`12pt` in
`0.125pt` steps. Use `none` or `nil` alone to remove a side; `borders: none`
clears the whole paragraph border set and distances, including inherited
internal separators. Omitting `borders` or setting it to `null` leaves it unchanged.

All Word paragraph line styles are supported, with `solid` as an alias for
`single`. Special line styles have documented HTML approximations. See
[Paragraph Borders](manuscript-syntax.md#paragraph-borders) for the complete
line-style list, color syntax, connected-paragraph behavior, and local Markdown
examples. Paragraph borders do not configure page or table borders, shadows,
frames, or theme colors. These settings do not affect LaTeX.

## Changing Citation Styles

Choose or download a CSL file and set `pandocMetadata.csl` to its path for
DOCX/HTML citations and bibliography formatting.

1. **Browse styles**: Visit [Zotero Style Repository](https://www.zotero.org/styles)
2. **Download CSL file**: Save to `pandoc/` directory
3. **Update `style.yml`**:
   ```yaml
   pandocMetadata:
     csl: pandoc/your-style.csl
   ```

Common styles included:

- `elsevier-vancouver.csl`: Numeric citations (Vancouver style)
- `engineering-applications-of-artificial-intelligence.csl`: EA-AI journal style
