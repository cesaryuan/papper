# Manuscript Syntax

This guide describes the Markdown and YAML syntax available when writing a
Papper manuscript. For reusable project formatting and build settings, see
[`style-configuration.md`](style-configuration.md).

Papper Tools provides attribute-name/value completion and hover help in table
captions and empty native insertion spans such as `[]{t="toc" depth="3"}`.
Help follows the selected `t` type and indicates supported output formats.
Editor integrations can obtain these definitions with
`papper config describe --format json`; its `elementAttributes` member describes
available attributes, choices and accepted aliases without requiring a build.

## Basic Markdown and Manuscript Metadata

Use Pandoc Markdown for manuscript text and a YAML header for title, authors,
abstract, keywords, bibliography, and language.

Ordinary headings, paragraphs, emphasis, bold,
links, block quotes, numbered and bulleted lists, fenced code blocks, pipe
tables, footnotes, and inline/display math are available. Keep a blank line
between blocks.

```markdown
# Methods {#sec:methods}

An *emphasized* phrase, **bold** text, and a [link](https://example.com).
Water is H~2~O; a squared quantity is x^2^.

Text with a footnote.[^note]

[^note]: The footnote text.

> A quoted paragraph.
```

Normal DOCX builds flag suspected unrendered syntax or duplicated reference
labels with warnings and Word comments authored by **Papper**, without failing
the build.

Start the manuscript with a YAML header between `---` lines. Keep
manuscript-specific information here:

```yaml
---
title: "A Study of Adaptive Sampling"
authors:
  - name: First Author
    affiliation: Department of Example, University Name
abstract: |
  This study evaluates an adaptive sampling method.
keywords: [sampling, evaluation, reproducibility]
bibliography: references.bib
lang: en-US
---
```

`title`, `abstract`, and `keywords` describe the manuscript; `bibliography`
selects its reference database. `lang` selects language defaults, including
Chinese defaults for `zh-CN`. Use the author mappings described below for
affiliations and correspondence details. Reusable formatting belongs in
`style.yml`; see [`style-configuration.md`](style-configuration.md).

YAML headers follow YAML 1.2 rules: write boolean options as `true` or `false`
(`yes`, `no`, `on`, and `off` are treated as plain strings), avoid duplicate
keys within the same mapping, and metadata fields retain the order in which they
are written.

### Per-Manuscript Style Overrides

Use a `papperSettings` mapping in the YAML header to override formatting and
build settings for the Markdown file being built. It accepts every setting
and value supported by `style.yml`, including `pandocMetadata` and `reply`.


```yaml
---
title: A manuscript with local formatting
papperSettings:
  mathtype: false
  tableAutofit: content
  docxPageMargins:
    left: 2cm
  docxStyle:
    Normal:
      fontSize: 11pt
  pandocMetadata:
    tableTitle: Table
---
```

This example selects native Word equations, makes ordinary tables fit their
content, and overrides the DOCX left margin and `Normal` font size. Settings
retain their usual output scope: DOCX-only settings do not affect HTML.

`papperSettings` has higher priority than `style.yml`, including a file selected
with `--style-file`. Nested mappings merge recursively, so other margins and
style properties remain inherited; scalars and lists replace existing values.
Allowed `false`, zero, and `null` values are preserved. It also works without
a project style file. Relative font file paths resolve beside this Markdown.

Ordinary YAML fields such as `title`, `authors`, and `lang` retain higher
priority than values inside `papperSettings.pandocMetadata`. Papper settings
such as `mathtype` must be inside `papperSettings` to affect build behavior.
For reply builds, local `papperSettings.reply` settings override the other local
style values. Explicit build command-line overrides retain their priority.
See [`style-configuration.md`](style-configuration.md) for setting values,
validation rules, and reply precedence.

### Metadata Variables

Use an empty span `[]{t="meta" key="..."}` to insert values from the
manuscript's YAML header or `style.yml` (`pandocMetadata`) into body text,
headings, tables, lists, footnotes, other metadata fields, and DOCX
headers/footers. Unlike DOCX-only native insertions, `t="meta"` expands in
DOCX, HTML, and LaTeX output.

```markdown
---
modelName: "*FastNet*"
title: '[]{t="meta" key="modelName"}: Adaptive Sampling'
project:
  code: P-2026
authors:
  - name: Alice Chen
keywords: [sampling, evaluation, reproducibility]
summary: |
  First paragraph.

  Second paragraph.
papperSettings:
  docxHeader:
    content: '**[]{t="meta" key="title"}** · []{t="meta" key="project.code"}'
---

Study **[]{t="meta" key="title"}** (code: []{t="meta" key="project.code"}),
by []{t="meta" key="authors.0.name"}.

Keywords: []{t="meta" key="keywords" sep="、"}.
Subtitle: []{t="meta" key="subtitle" default="Draft"}.
Optional note: []{t="meta" key="note" default=""}

[]{t="meta" key="summary"}
```

| Option | Meaning |
| --- | --- |
| `key` | Required, nonblank metadata field name or dot-separated path (for example `title`, `project.code`, or `authors.0.name`). |
| `default` | Optional plain-text fallback used when `key` is missing, null, or out of range; an empty string `""` omits the placeholder silently. |
| `sep` | Optional plain-text separator used when the resolved value is a YAML list; defaults to `", "`. |

Path segments descend through nested YAML mappings and 0-based YAML lists
(`authors.0.name` selects the first author's `name`). If the current mapping
contains an exact key with dots, that exact key matches before dot splitting.
Formatted Markdown inside metadata values (such as emphasis, inline math, or
links) and surrounding Markdown styles (such as `**...**` or `custom-style`)
are preserved. Booleans render as `true` or `false`.

A multi-paragraph or non-paragraph block metadata value (such as a multiline
YAML `|` field with blank lines) expands into multiple blocks when the span
occupies its own paragraph; placing a multi-block value inline inside another
paragraph is an error. A single-paragraph block string unwraps inline cleanly.
Metadata fields may reference other metadata fields, and circular references
fail the build.

The span must be empty (`[]{t="meta" ...}`); fenced Div wrappers (`::: {t="meta"}`)
are not accepted. Missing keys without `default`, unknown options, direct
references to mappings or lists of mappings, non-integer list indices, and
references to `papperSettings` fail the build with an explanation. To include
a leading space in `sep` or `default`, use a character reference such as
`sep="&#32;/&#32;"`. When used inside DOCX headers or footers (`docxHeader`,
`docxFooter`, or `sectionBreak` stories), header/footer restrictions on
footnotes and citations still apply to the expanded value.

### Including Markdown Files

Use a standalone empty span `[]{t="include" path="..."}` on its own line to
insert another Markdown file into the manuscript before building. Unlike
DOCX-only native insertions, `t="include"` works across DOCX, HTML, LaTeX,
reviewer replies, and live HTML preview.

```markdown
[]{t="include" path="front/abstract.md"}

[]{t="include" path="chapters/01-intro.md"}
[]{t="include" path="chapters/02-method.md" heading-offset="1"}
[]{t="include" src="back/appendix.md"}
```

| Option | Meaning |
| --- | --- |
| `path` | Required path to the included Markdown file, resolved relative to the file that contains the directive (alias: `src`). |
| `heading-offset` | Optional integer shifting ATX heading levels (`#`–`######`) inside the included file and its nested includes, clamped to levels 1–6 (for example `1` turns `#` into `##`; defaults to `0`). |

Included files are expanded recursively, so chapter files can include section
files of their own. If an included file has its own YAML metadata header (for
example so the chapter can also be built standalone), that header is stripped
automatically while keeping the root manuscript's metadata, bibliography,
numbering, and `t="meta"` variables active across the whole document.

Relative Markdown image paths (`![](...)`) and `visio="..."` attributes inside
an included file are resolved relative to that included file's directory when
the asset exists there, allowing sibling chapters to keep independent
`images/` folders even with identical filenames. If the asset exists only
relative to the root manuscript directory, that shared root path is kept as-is.

The directive must occupy its own line outside fenced code blocks; fenced Div
wrappers (`::: {t="include"}`) are not used. Missing files, circular includes,
unknown options, and invalid `heading-offset` values fail the build before
replacing existing output. Cross-file footnotes share one document namespace,
so prefer file-scoped footnote identifiers such as `[^ch1-1]` when splitting a
manuscript across multiple files.

### DOCX Footer Page Numbers

Define footer text and dynamic page numbers in `papperSettings.docxFooter` when
the formatting belongs to one manuscript, or in `style.yml` for reusable output
settings. For example:

```yaml
---
title: My manuscript
papperSettings:
  docxFooter:
    content: '- []{t="pageNum"} -'
    alignment: center
---
```

This produces a centered footer such as `- 1 -`, with the number changing on
each page. `alignment` also accepts `left` and `right`. The content supports
Pandoc Markdown, including emphasis, links, images, lists, tables, and native Word
math. A single-line string is inline Markdown; a multiline YAML block string
supports paragraphs and other blocks. Newlines and spaces follow Markdown rules.
Footnotes/endnotes and bibliography citations are rejected; manuscript
cross-references are unsupported. The page placeholder also works in
`docxHeader.content` and body paragraphs (including tables and notes), and is not supported in HTML/LaTeX output. A configured footer replaces
reference footer content. Use `docxFooter: null` to preserve it or
`docxFooter: {content: ''}` to clear it. Read
`papper guide style docx-page-layout` for defaults, style requirements, and
configuration priority.

Add `format` to an empty page span to choose its numbering format:

```yaml
papperSettings:
  docxFooter:
    content: '**Draft** - []{t="pageNum" format="lowerRoman"} -'
    alignment: right
```

This produces a bold `Draft` label followed by `- i -`, `- ii -`, and so on.
Supported formats are `decimal`, `upperRoman`, `lowerRoman`, `upperLetter`,
`lowerLetter`, `decimalEnclosedDash`, `ordinal`, `cardinalText`, `ordinalText`,
and `hex`. Omit `format` to follow the current section's numbering format.
Attributes use ordinary Pandoc span syntax, for example `t="pageNum"` followed
by `format="lowerRoman"`. Format names are case-sensitive; invalid formats and
unknown page-number attributes are errors. Read `papper guide style docx-page-layout`
for the corresponding Word spellings and layout rules.

Define `papperSettings.docxHeader` in the same way to customize the DOCX header:

```yaml
papperSettings:
  docxHeader:
    content: '**Review copy** · []{t="pageNum" format="upperRoman"}'
    alignment: right
```

The header supports the same Markdown, alignment, page-number formats, and
content restrictions as the footer. It uses the `Header` paragraph style.
Omitting header configuration or setting `docxHeader: null` preserves reference
headers by default; an empty `content` clears them. Header mappings merge across
sources, with empty content and centered alignment when no source supplies them.
Configured headers replace all existing header variants and add a primary header
when needed, while reference first-page and odd/even-page settings stay in effect.
Read `papper guide style docx-page-layout` for configuration priority and defaults.

### Bracketed Numbered Lists

Write consecutive `[1]`, `[2]` items for square-bracket numbered lists in DOCX
and HTML; at least two items are required.

Put a space after each marker:

```markdown
[1] Collect the samples.
[2] **Validate** the measurements.
[3] Report the results.
```

DOCX and HTML display an ordered list with square-bracket markers. The first
number can be any starting value, such as `[4]` followed by `[5]`. Each item
occupies its own source line; blank lines between items are also accepted.
A single item, non-consecutive numbers, or a bracketed number within prose
remains ordinary text. LaTeX receives an ordered list with its normal marker
format rather than the DOCX/HTML square-bracket styling.

### Custom Text Styles

For DOCX and HTML, mark selected inline text or whole paragraphs with
`custom-style`, then configure the matching name under `docxStyle` in
`style.yml`. Reuse the same name wherever that formatting should apply;
changing its configuration updates all text that uses it.

Use character styles for inline text and paragraph styles for whole paragraphs.
Character and paragraph styles must have different names: using one name for
both can prevent the intended style from taking effect. For example, use
`Revision Char` for a phrase and `Revision Para` for paragraphs. Both styles
are available in the bundled reference DOCX.

#### Selected Inline Text

Put only the text to be styled inside brackets, followed immediately by the
character style attribute. The surrounding text keeps its normal formatting.

```markdown
Text with [revised wording]{custom-style="Revision Char"}.

The same style can mark [another revised phrase]{custom-style="Revision Char"}.
```

#### One or More Paragraphs

Wrap one paragraph or several paragraphs in a fenced block. Separate paragraphs
with blank lines; each paragraph inside the block uses the selected paragraph
style.

```markdown
::: {custom-style="Revision Para"}
A single revised paragraph.
:::

::: {custom-style="Revision Para"}
The first paragraph in a longer revision.

The second paragraph uses the same style.
:::

::: {custom-style="Quote"}
A paragraph using the Quote style.
:::
```

An inline character style can also be used inside a styled paragraph:

```markdown
::: {custom-style="Quote"}
A quoted paragraph with [a revised phrase]{custom-style="Revision Char"}.
:::
```

#### Configure the Selected Styles

Set the same style names under `docxStyle` to control their appearance. This
example makes revised phrases red and bold, revised paragraphs red with
paragraph spacing, and quoted paragraphs smaller with a left indent.

```yaml
docxStyle:
  Revision Char:
    fontFamily: Times New Roman
    fontSize: 11pt
    fontColor: "#FF0000"
    bold: true
  Revision Para:
    fontColor: "#FF0000"
    paragraphSpacing: {before: 6pt, after: 6pt}
    firstLineIndentChars: 0
  Quote:
    fontSize: 10pt
    indentation: {left: 0.5cm}
```

Character styles support text properties such as `fontFamily`, `fontSize`,
`fontColor`, and `bold`. They do not support paragraph spacing, line spacing,
alignment, indentation, or tab stops. A declaration with `type: character`
rejects paragraph settings.
Paragraph styles can configure both text properties and paragraph formatting.

Select an existing reference style by name or declare a new one in the
manuscript header. A paragraph style goes on a fenced block and a character
style goes on a span. This example shares the font and spacing across two
paragraphs and changes only the size of the second one.

```markdown
---
papperSettings:
  docxStyle:
    Cover entry:
      type: paragraph
      basedOn: Table Text
      alignment: left
      fontFamily: {chinese: 黑体, western: Times New Roman}
      fontSize: 14pt
      lineSpacing: 22pt
      paragraphSpacing: {before: 0pt, after: 0pt}
    Project code:
      type: character
      bold: true
---

::: {custom-style="Cover entry"}
Project [P-10]{custom-style="Project code"}
:::

::: {custom-style="Cover entry" size="12pt"}
Department of Engineering
:::
```

For several manuscripts, move the `docxStyle` mapping to `style.yml`.
See [DOCX text styles](style-configuration.md#docx-text-styles) for
inheritance, defaults and the rules for missing styles.

Explicit paragraph styles take priority over the automatic
equation-explanation and post-table paragraph styles. These text styles do not
change LaTeX typography. For table appearance and cell text, use the separate
attributes described under Advanced Table Formatting.

### Local Paragraph Formatting

Set formatting directly on a fenced block when only a few paragraphs need an
exception. DOCX and HTML apply these attributes to each ordinary paragraph in
the block; no extra named style or reference DOCX edit is needed.

```markdown
::: {align="center" size="10pt" indent-ch="0" after="6pt"}
This paragraph is centered, uses 10pt text, has no first-line indent,
and has 6pt spacing after it.

The same settings apply to this paragraph.
:::
```

Short and full names take the same values. Mix them freely for different
properties. Writing `size="10pt" fontSize="12pt"` on the same block is an
error, even if both values are equal. Use full names and nested mappings in
YAML. The fields `type` and `basedOn` belong only in named style definitions.

| Short name | Full name | Example |
| --- | --- | --- |
| `font` | `fontFamily` | `font="Times New Roman"` (both font slots) |
| `font-west`, `font-zh` | `fontFamily.western`, `fontFamily.chinese` | `font-zh="SimSun"` |
| `size` | `fontSize` | `size="10.5pt"` or `size="小五"` |
| `color` | `fontColor` | `color="#005588"` |
| `bold` | `bold` | `bold="true"` or `bold="false"` |
| `line` | `lineSpacing` | `line="1.5"`, `line="double"`, `line="18pt"`, or `line="0.7cm"` |
| `align` | `alignment` | `align="left"`, `"center"`, `"right"`, `"justify"`, or `"distribute"` |
| `indent-ch` | `firstLineIndentChars` | `indent-ch="0"` |
| `indent-left`, `indent-right` | `indentation.left`, `indentation.right` | `indent-left="0.5cm"` or `indent-left="2ch"` |
| `indent`, `hanging` | `indentation.firstLine`, `indentation.hanging` | `hanging="6pt"` |
| `before`, `after` | `paragraphSpacing.before`, `paragraphSpacing.after` | `after="6pt"`, `after="0.3cm"`, or `before="0.5 lines"` |
| `border` | `borders` | `border="0.75pt solid #666666"` |
| `border-all`, `border-top`, `border-bottom`, `border-left`, `border-right` | `borders.all`, `borders.top`, `borders.bottom`, `borders.left`, `borders.right` | `border-left="2pt solid #808080"` |
| `border-mid`, `border-gap` | `borders.between`, `borders.space` | `border-mid="none" border-gap="4pt"` |

Only specified fields change. Local attributes override the selected paragraph
style, including its `docxStyle` configuration. They can be combined with
`custom-style`:

```markdown
::::: {custom-style="Quote" fontSize="10pt" alignment="center" paragraphSpacing.after="6pt"}
A Quote paragraph with local formatting.

::: {alignment="right" paragraphSpacing.after="0pt"}
This paragraph retains 10pt text, but is right aligned with no spacing after it.
:::

This paragraph uses the outer block's settings again.
:::::
```

Nested blocks inherit local fields individually; inner attributes replace only
the corresponding inherited fields. Switching an inner block to another
first-line indent mode replaces the inherited mode. In one block,
`firstLineIndentChars`, `indentation.firstLine`, and `indentation.hanging` are
mutually exclusive. Do not combine the `fontFamily` shorthand with either
`fontFamily.western` or `fontFamily.chinese` in the same block.

Paragraphs in lists and block quotes also receive local settings. Explicit
inline emphasis, bold text, links, and character styles retain their formatting.
Headings, code blocks, figures and captions, display equations, table cells,
and footnotes do not inherit an enclosing body's local settings. A local block
inside a table cell or footnote can set its own paragraph formatting. Attributes
also work in multiline Markdown `docxHeader.content` and `docxFooter.content`,
where a local alignment overrides the story's configured alignment for that
paragraph. Attributes do not change LaTeX output. Invalid recognized formatting
fields or values fail the build; unrelated attributes, IDs, and classes keep
their normal meaning.

These attributes describe paragraph typography; they do not interpret arbitrary
CSS. `style="..."` remains HTML-specific. Use named styles for formatting that
should be maintained consistently throughout a manuscript. See
[DOCX Text Styles](style-configuration.md#docx-text-styles) for values and units.

#### Paragraph Borders

Use a compact `width style color` string to add paragraph borders in DOCX and
HTML. A whole-group string sets the four outer edges; individual sides override
only that edge. Borders follow the same ordinary-paragraph scope as other local
formatting, including explicitly authored blocks in notes and DOCX page stories.

```markdown
::: {borders="0.75pt solid #666666" borders.space="4pt" firstLineIndentChars="0"}
Two paragraphs share an outer border.

This paragraph continues the same box.
:::

::: {borders.left="2pt solid rgb(0, 85, 136)" borders.space="6pt"}
A paragraph with only a left-side rule.
:::
```

Use `borders.all` when mixing a common outer border with exceptions, for example
`borders.all="0.5pt solid #808080" borders.bottom="1.5pt double #333333"`.
The whole-group `borders="..."` shorthand may also coexist with side attributes
and `borders.space` in one block. Specific sides take priority over the common
outer declaration. Nested blocks inherit unchanged sides and distances; each
side string replaces that side's line width, style and color as a unit.

The width, style and color tokens may appear in any order. Omitted tokens default
to `0.5pt`, `solid`, and black. Colors accept three- or six-digit hex and
`rgb(...)` strings; `auto` uses the output's automatic text color. Widths must be
between `0.25pt` and `12pt` in steps of `0.125pt`. `borders.space` is the distance
from the four outer borders to the text, using whole points from `0pt` to `31pt`;
an omitted distance retains the selected style's setting, or uses zero when
there is no inherited setting. It is separate from paragraph spacing.

Supported styles are all Word paragraph line styles: `single` (`solid` is its
CSS alias), `thick`, `double`, `dotted`, `dashed`, `dotDash`, `dotDotDash`,
`triple`, `thinThickSmallGap`, `thickThinSmallGap`, `thinThickThinSmallGap`,
`thinThickMediumGap`, `thickThinMediumGap`, `thinThickThinMediumGap`,
`thinThickLargeGap`, `thickThinLargeGap`, `thinThickThinLargeGap`, `wave`,
`doubleWave`, `dashSmallGap`, `dashDotStroked`, `threeDEmboss`, `threeDEngrave`,
`outset`, and `inset`. Names are case-sensitive. `none` and `nil` explicitly
remove a border and must be used alone. `borders="none"` clears every inherited
paragraph border and its text distance; `borders.bottom="none"` clears just the
bottom edge. `borders.all="none"` clears the four outer edges while retaining
the separately configured `between` edge.

Adjacent paragraphs with matching border settings form a connected group in
Word. Their internal horizontal line comes from `borders.between`, rather than
each paragraph's top/bottom edge. Set it to `none` for an uninterrupted box or
to a line string such as `"0.5pt dotted #AAAAAA"` for internal separators.
Different settings split the group. Word ignores text distance for the between
line, so `borders.between.space` is not supported.

HTML joins matching adjacent paragraphs within ordinary prose containers too;
tables, list items, quotes and figures form separate groups. It preserves
solid, dotted, dashed, double, inset and outset borders. Dot/dash combinations
use dashed lines; triple, double-wave and thick/thin combinations use double
lines; wave and thick use solid lines; the two 3D styles use inset/outset.
These are approximations: line geometry and pagination need not match Word.
Page-art borders, mirrored-page bar borders, shadows, frames and theme-color
controls are not configurable. Borders do not change LaTeX output.

### Ordinary Tables

Write pipe tables with a separator row, and put a caption on a separate line
after the table when needed:

```markdown
| Method | Accuracy | Notes |
| :----- | -------: | :---: |
| Baseline | 78.3% | Reference |
| Proposed | 92.4% | Improved |

: Prediction accuracy. {#tbl:accuracy}
```

Colons in the separator choose left, right, or centered cell text. Escape a
literal pipe inside a cell as `\|`. A `tbl:` label enables numbered table
references; an attribute-only caption applies formatting without visible
caption text. For merged cells and custom appearance, see Advanced Table
Formatting below.

## DOCX Native Insertions

Use an empty span `[]{t="..."}` to insert a Word feature in DOCX. HTML and
LaTeX display nothing for an empty span (except `[]{t="meta" key="..."}` and
`[]{t="include" path="..."}`, which expand across DOCX, HTML, and LaTeX; see
[Metadata Variables](#metadata-variables) and
[Including Markdown Files](#including-markdown-files)). To supply alternative content for
other formats, put the same attributes on a fenced Div in the manuscript body.
The Div acts like a standalone directive in DOCX. Type and option names are
case-sensitive. Unknown types, unknown options, nonempty directive spans and
invalid option values fail the DOCX build with an explanation.

For example, keep a shared title above a table of contents and use
`title=""` to suppress the automatic Word title.

```markdown
**Contents**

::: {t="toc" title="" depth="2"}
Introduction 1

**Methods** 5
:::
```

DOCX replaces the whole Div with an updatable two-level directory. HTML and
LaTeX render the two paragraphs with their formatting. Only the text outside
the Div appears in every format. The fallback page numbers are static.
Edit them if pagination changes. The same form works for other standalone
insertions, including `listofFigures`, `listofTables` and `field`. A field's
`result` still controls its initial Word display independently of the fallback.

### Contents and Figure or Table Lists

Put each directory on its own paragraph, with blank lines before and after it.
Titles are ordinary text; `title=""` omits the title. A title does not become
a numbered heading or an entry in the contents.

```markdown
[]{t="toc" title="Contents" depth="3"}

[]{t="listofFigures" title="Figures" includeSubfigures="false"}

[]{t="listofFigures" title="English captions" caption-en="true"}

[]{t="listofFigures" title="Figures and panels" includeSubfigures="true"}

[]{t="listofTables" title="Tables"}

[]{t="listofTables" title="English table captions" caption-en="true"}
```

`toc` lists headings through `depth`, an integer from 1 to 9 (default 3).
The default titles are `Contents`, `List of Figures`, and `List of Tables`.
Figure lists include captioned standalone figures and grouped-figure captions;
`includeSubfigures="true"` additionally includes panel captions. All figure and
table list entries use Word's **Table of Figures** style (**图表目录** in Chinese
Word). The default for `includeSubfigures` is `false`. Table lists include
captioned manuscript tables, excluding tables used to lay out subfigures.

Both list types select captions by their source. By default, or with
`caption-en="false"`, they include only **main captions**: the text inside
`![...]` for figures, or the table's `: Caption` line. Main captions may be
written in any language. With `caption-en="true"`, the directory includes only
the **English captions** supplied by the figure or table's `caption-en`
attribute. The text's characters do not determine its source. A figure or table
without a nonempty `caption-en` has no entry in an English-caption directory;
its main caption is not used as a fallback.

Main-caption and English-caption lists can coexist in one document. This
selection does not translate text or change the directory title. The boolean
accepts only `true` or `false`; `lang` is not a directory option.
`includeSubfigures="true"` additionally selects panel captions from the chosen
source. With `caption-en="true"`, only panels with a nonempty `caption-en`
are included; a group's English total caption and its panels' English captions
are supplied independently.

These lists work with both ordinary caption numbers and `docxNativeCrossref`.
With `docxNativeCrossref: true`, main-caption lists without subfigures use
Word's native caption-label lists, following the configured primary figure or
table label (for example, `Figure` or `图`), including when English captions
are present. English-caption lists, lists including subfigures, and builds
without native crossrefs select caption paragraphs by style.

Directories are dynamic Word fields. Papper marks each directory for an update
on open without requesting an update of all fields in the document. Word can
update a directory before it finishes paginating a long document. If you see
`Update field in Word.` or repeated page numbers, wait for pagination to finish,
right-click the directory in desktop Word and choose **Update Field**, then
**Update entire table**. If the directory changes length, update its page
numbers again after pagination. On Windows with desktop Word installed, you can
also pass `papper build docx --update-fields` to recalculate all directories and
fields automatically after building so the DOCX opens with final page numbers.
Other viewers may require a manual update or
may lack support for Word fields.

### Manual Table of Contents

Use a `.manual-toc` fenced block when you want to author every directory entry
yourself—for example, a hand-translated English table of contents in a Chinese
thesis—while keeping page numbers dynamically synchronized with the manuscript
in Word.

Write a nested bullet list inside `::: {.manual-toc}` to express levels 1
through 9. Link each entry to the target heading or anchored element (`#id`) so
DOCX generates an updatable right-aligned page number for that target:

```markdown
# Contents {.unnumbered}

::: {.manual-toc}
- [Abstract (in Chinese)](#sec:zh-abstract){page="I"}
- [Abstract (in English)](#sec:en-abstract){page="III"}
- [Chapter 1 Introduction](#sec:intro)
  - [1.1 Background and Significance](#sec:background)
    - [1.1.1 Structural Health Monitoring](#sec:shm)
- [Appendix A Dataset]{page="152"}
- Part I Foundations
:::
```

Four entry forms are supported:

- **Dynamic linked entry**: `[Title](#target)` (optional `{page="I"}` sets the
  initial cached page display before Word updates fields; defaults to `1`).
  Inline formatting such as emphasis and math inside the title is preserved.
- **Inline `pageRef` entry**: `Title []{t="pageRef" target="sec:intro"}` is also
  accepted as an equivalent dynamic entry.
- **Static page entry**: `[Title]{page="152"}` renders the entry with a right-aligned
  leader and fixed page text without linking to a manuscript target.
- **Plain entry**: `Part I Foundations` renders the entry text without a leader
  or page number.

| Option | Default and effect |
| --- | --- |
| `title` | Omitted or `""`: no automatic heading is added. Supply text such as `title="Contents"` to emit a directory title using the `TOC Heading` style. |
| `leader` | `dot` (dotted leader); also accepts `hyphen`, `underscore`, and `none`. |
| `link` | `true`: entries with a target are clickable internal hyperlinks in DOCX. Set `link="false"` on the block or an individual entry link to disable click navigation while keeping dynamic page numbers. |

In DOCX, levels 1 through 9 use Word's `TOC 1` through `TOC 9` styles, so
settings under `docxStyle` apply automatically. The right-aligned tab stop
adapts to the enclosing section's text width. Because `.manual-toc` is a fenced
Div, you can also attach local paragraph formatting attributes such as
`font-west="Times New Roman"` or `line="1.25"` on the block to style an English
directory independently of the Chinese directory.

Each linked page number respects the target section's `pageFormat` (such as
Roman front matter and decimal chapters). In desktop Word, select the manual
directory (or press `Ctrl+A`) and press `F9` to recalculate all page numbers
after pagination changes, or run `papper build docx --update-fields` on Windows
to save updated page numbers directly into the output DOCX. If a linked `#target` does not exist in the
manuscript, the DOCX build emits a warning and attaches a review comment by
**Papper** on that entry instead of failing the build.

In HTML, `.manual-toc` renders as a clean nested list of clickable internal
links without page numbers. In LaTeX, it renders indented entries with dotted
leaders and `\pageref{...}`.

`papper convert` automatically recognizes contiguous static or previously
exported `TOC 1`–`TOC 9` directories and restores them to `::: {.manual-toc}`
blocks, preserving cached page numbers as `{page="..."}` and linking entries
whose original bookmark or unique chapter/section number matches a heading in
the document.

### Section Breaks

Put a section break on its own top-level body paragraph, outside tables, lists,
quotes, and notes. Its options apply to the section **after** the break and
override global page-story content for that section.

A continuous section break at the very beginning of the body configures the
first section without creating an empty preceding section. Convert uses this
form to preserve initial page-number starts, first/even-page stories, and
header/footer distances. Keep it before headings, paragraphs, and other insertions.

```markdown
[]{t="sectionBreak" kind="nextPage" pageStart="1" header="**Methods**" footer='Page []{t="pageNum"}' headerAlignment="left" footerAlignment="right"}

# Methods

This section starts on a new page, restarts at page 1, and has its own stories.

[]{t="sectionBreak" kind="continuous" headerLink="false" footerLink="true"}

This section has an independent copy of the preceding header and inherits its footer.

[]{t="sectionBreak" kind="oddPage" header="" footer=""}

This section starts on an odd page and has empty headers and footers.
```

| Option | Default and effect |
| --- | --- |
| `kind` | `nextPage`; also accepts `continuous`, `oddPage`, and `evenPage`. Odd/even starts may leave a blank intervening page. |
| `pageStart` | Omitted: continue the preceding section's page numbering. An integer from 0 to 2147483647 restarts this section only. Existing page-number format remains in use. |
| `pageFormat` | Sets the page-number format for this section and following sections until changed. Omit it to keep the current format. Use `upperRoman` for I, II, III, `lowerRoman` for i, ii, iii, or `decimal` for 1, 2, 3. Also accepts `upperLetter`, `lowerLetter`, `decimalEnclosedDash`, `ordinal`, `cardinalText`, `ordinalText` and `hex`. |
| `headerLink`, `footerLink` | Omitted: inherit the preceding section unless content is supplied. `true` inherits and cannot be combined with any corresponding content option. `false` without content creates independent copies of all three variants. With content options, supplied variants are replaced and unspecified variants continue to inherit. |
| `header`, `footer` | Shared Markdown for all three page variants. `""` clears all variants. Individual variant options below override this shared content. |
| `headerDefault`, `footerDefault` | Normal-page content, used on odd pages when odd/even differences are enabled. Overrides shared content; `""` clears this variant. |
| `headerEven`, `footerEven` | Even-page content. Overrides shared content; `""` clears this variant. Supplying either option automatically enables odd/even page differences. |
| `headerFirst`, `footerFirst` | First-page content for this section. Overrides shared content; `""` clears this variant. Supplying either option automatically enables different-first-page mode for this section. |
| `differentFirstPage` | `true` enables different-first-page mode; `false` disables it and cannot be combined with `headerFirst` or `footerFirst`. Omitted: retain the preceding section's mode, unless first-page content is supplied. |
| `headerAlignment`, `footerAlignment` | `center` for all newly supplied content of that kind; also accepts `left` and `right`. Requires at least one corresponding content option. Local paragraph alignment in multiline Markdown can override it. |
| `headerDistance`, `footerDistance` | Nonnegative distance from the physical top/bottom edge of the paper to the header/footer. Accepts `pt`, `cm`, `mm`, and `in`; numbers without units mean points. Zero is allowed. Omitted: retain the preceding section's distance. |
| `marginTop`, `marginBottom`, `marginLeft`, `marginRight` | Nonnegative body margins for the following section. Use the same length units as `headerDistance`. Omitted sides retain the preceding section's value. |
| `gridType` | Word document grid for this section. Use `lines`, `linesAndChars`, `snapToChars`, or `default` to turn the grid off. Omitted grid settings carry over from the preceding section. |
| `gridLinePitch`, `gridCharSpacing` | Positive line pitch and signed character width adjustment. For example, `[]{t="sectionBreak" gridType="linesAndChars" gridLinePitch="19pt" gridCharSpacing="-0.8pt"}` enables a compact grid. Use `gridType="default"` on the next section to resume normal layout. |
| `lineNumbers` | `false`, `continuous`, `restart-page`, or `restart-section`. Omitted: retain the preceding section's mode. |

For Roman front matter and decimal chapters, set the format on each section
where it changes. Use `pageStart="1"` to restart the count at each transition.

```markdown
[]{t="sectionBreak" kind="continuous" pageFormat="upperRoman" pageStart="1" footer='[]{t="pageNum"}'}

# Abstract {.unnumbered}

[]{t="toc" depth="3"}

[]{t="sectionBreak" pageFormat="decimal" pageStart="1"}

# Introduction
```

After updating the directory in Word, the abstract starts on I and the
introduction on 1. The directory and page references use the referenced
section's `pageFormat`. A `format` on `pageNum` overrides only that field.
Leave it off when the footer should follow the section.

Content supports the same Pandoc Markdown as `docxHeader.content` and
`docxFooter.content`, including page, date, and custom Word fields. When neither
shared nor individual content is supplied for a variant, it follows the preceding
section's corresponding variant. The first-page variant takes precedence on the
section's first page when different-first-page mode is enabled. On the other pages,
Word chooses the normal or even variant. Without odd/even differences, normal
content is used on both odd and even pages.

For different headers but a common footer, supply two header variants and one
shared footer. These options apply after the break:

```markdown
[]{t="sectionBreak" headerDefault="**Chapter title**" headerEven="University doctoral dissertation" footer='- []{t="pageNum"} -' headerDistance="3cm" footerDistance="2.3cm" marginTop="3.7cm" lineNumbers="false"}
```

Supply all six options to give the first, normal, and even pages their own
Markdown. Here bold, italic, and a page field are rendered separately:

```markdown
[]{t="sectionBreak" headerFirst="**Chapter opening**" headerDefault="**Odd-page title**" headerEven="*Even-page title*" footerFirst="" footerDefault='Odd · []{t="pageNum"}' footerEven='Even · []{t="pageNum"}'}
```

For multiline Markdown, encode line breaks inside the attribute as `&#10;`,
for example `headerFirst="**Opening**&#10;&#10;Second paragraph"`. Two line breaks
separate paragraphs; tables and lists use the same Markdown as global stories.
To change alignment for one variant, wrap its paragraphs in a local-formatting
block using these encoded line breaks.

Word's odd/even switch applies to the whole document. When these options enable
it for the first time, other sections retain their previous normal header/footer
on even pages. The other story also keeps its normal content when only a header
or only a footer gains first-page differences. If the reference document already
enables those differences, its existing active variants remain available for
inheritance. Hidden even/first variants in a reference do not automatically become
active content when a previously disabled mode is newly enabled.

Subsequent sections inherit the effective preceding stories, first-page mode,
and edge distances unless their own options override them. To restore uniform
content in a later section, supply shared stories and disable first-page differences:

```markdown
[]{t="sectionBreak" header="Common header" footer='- []{t="pageNum"} -' differentFirstPage="false"}
```

Header/footer distances do not change the body's page margins. Set sufficient
top/bottom margins in `docxPageMargins` for the intended content. Paper size,
other margins, and layout settings carry forward. A page-number restart does
not automatically repeat at the next break. Word may move a continuous break
onto a new page when layout constraints require it. In HTML, non-continuous
section breaks and `pageBreak` emit a visual page-break divider on screen and a
page break when printing, while continuous section breaks and other DOCX-only
empty span fields are omitted; HTML and LaTeX do not reproduce Word page
stories or section distances.

### Page Breaks and Inline Fields

Use `pageBreak` to start the following content on a new page without changing
sections. It accepts no options and works as a standalone paragraph or inline.
Page numbers and dates work in body paragraphs, tables, footnotes/endnotes,
and configured headers/footers;
surrounding Markdown emphasis is retained.

```markdown
[]{t="pageBreak"}

Current page: []{t="pageNum" format="upperRoman"}

See details on page []{t="pageRef" target="sec:methods" result="1"}.

Prepared on **[]{t="date" format="yyyy-MM-dd"}**.

Chinese date: []{t="date" format="yyyy年M月d日"}.
```

`pageNum` has the same optional `format` values described under **DOCX Footer
Page Numbers**. Omit it to use the section's format. Its initial display is
`1` (or the selected format's first value), and Word calculates the actual page.
`pageRef` inserts a dynamic Word page-number reference to the element identified
by `target` (such as a numbered or unnumbered heading, figure, table, or anchor
span, with or without a leading `#`). It works in body paragraphs, tables, and
footnotes/endnotes, and is not supported in configured headers or footers.
Optional `result` sets the initial display before Word updates fields (default
`1`), and optional `link` (`true` by default) controls whether clicking the page
number jumps to the target. The calculated number follows the target section's
`pageFormat`. If `target` is missing in the manuscript, DOCX emits a warning and
a **Papper** review comment while displaying `result` (or `?`).
`date` (alias `currentDate`) inserts a dynamic current-date field, with a build-time
cached date and default format `yyyy-MM-dd`. Word can update the date later;
use ordinary text for a fixed date. Supported date-picture tokens are `yyyy`,
`yy`, `MMMM`, `MMM`, `MM`, `M`, `dddd`, `ddd`, `dd`, and `d`, with punctuation,
spaces, or non-Latin literal text between them. Month and weekday names in the
build-time display follow the build machine's locale; Word's updated display
follows its language settings. Other ASCII letters, quotes, backslashes, and
newlines in a date format are rejected.

### Custom Word Fields

Use `field` to insert a Word field with an instruction you supply. It works
inline or on its own paragraph, including in tables, footnotes/endnotes, configured headers/footers,
and section-specific headers/footers. Surrounding Markdown emphasis is retained.

```markdown
Total pages: []{t="field" instruction="NUMPAGES" result="1"}.

Figure []{t="field" instruction='SEQ Figure \\* ARABIC' result="1"}.

Prepared on **[]{t="field" instruction='DATE \\@ "yyyy-MM-dd"' result="2000-01-02"}**.

[]{t="field" instruction="FILENAME"}
```

| Option | Meaning |
| --- | --- |
| `instruction` | Required, nonblank, single-line Word field instruction, without the outer `{ }` shown by Word. Control characters are rejected. |
| `result` | Optional plain text displayed before Word updates the field; defaults to an empty string. Markdown inside this value is not interpreted. |

Use single quotes around an attribute containing double quotes, as in the DATE
example. In Markdown attributes, write a literal backslash as `\\`: for example,
`\\*` in Markdown becomes `\*` in Word. The examples above include this escaping.
To retain leading or trailing spaces in `result`, use `&#32;`, for example
`result="&#32;1&#32;"`. Attribute values follow Pandoc's Markdown escaping and
character-reference rules; YAML double-quoted strings require an additional
layer of backslash escaping. After Markdown decoding, Word field names and
switches are passed through without Papper interpreting or calculating them. For example,
`NUMPAGES` calculates the document's total page count, and `SEQ Figure \* ARABIC`
advances a sequence named `Figure` when Word updates it. If `result` is omitted,
the field initially displays no text.

In desktop Word, right-click the field and choose **Update Field** to calculate
its value. The supplied `result` is only an initial display and is replaced by
Word's calculation. Papper does not check whether the instruction is a valid
Word command, create referenced bookmarks or external resources, or construct
nested fields from braces in the instruction. Supply one field instruction per
span; nested fields require a different representation. Other viewers may keep
the initial display or may not support updating the field. Like other native
insertions, these spans produce no content in HTML or LaTeX.

## Author Metadata

Use `authors` in manuscript YAML to format names, affiliations, and
corresponding-author notes in DOCX and HTML.

Author names and affiliations appear below the title. `author` is also
accepted as an alias for `authors`.

Each author must be written as a YAML mapping with at least a `name` field. Optional fields are:

- `affiliation`: One affiliation key/string or a list of affiliation keys/strings.
- `affiliations`: One affiliation key/string or a list of affiliation keys/strings.
- `email`: Used in the generated corresponding-author footnote.
- `title`: Added in parentheses in the generated corresponding-author footnote.
- `corresponding`: Use `true` to generate the default correspondence footnote, or provide a string to use as the complete footnote text.

Affiliations can be written inline under each author, or defined once in a top-level `affiliations` map and then referenced by key. The singular top-level alias `affiliation` is also accepted when using keyed affiliations.

### Format 1: Inline Single Affiliation

Set each author's `affiliation` to a single institution string when the author
has one affiliation:

```yaml
authors:
  - name: First Author
    email: first.author@university.edu
    affiliation: Department of Example, University Name, City, Country

  - name: Second Author
    email: second.author@university.edu
    affiliation: Department of Example, University Name, City, Country
    corresponding: true
```

### Format 2: Inline Multiple Affiliations

Set each author's `affiliations` to a list of institution strings for multiple
affiliations; repeated institutions share a superscript label.

`affiliation` also accepts a list, as in the starter manuscript.

```yaml
authors:
  - name: First Author
    affiliations:
      - Department of Example, University Name, City, Country
      - Research Center, Institute Name, City, Country

  - name: Second Author
    affiliations:
      - Department of Example, University Name, City, Country
      - Research Center, Institute Name, City, Country
    corresponding: true
    email: second.author@university.edu
```

### Format 3: Keyed Affiliations

Define shared institutions in a top-level `affiliations` map, then reference
their keys in each author's `affiliation` or `affiliations`.

```yaml
authors:
  - name: First Author
    affiliations: [a, b]

  - name: Second Author
    affiliation: a
    corresponding: true
    email: second.author@university.edu
    title: Professor

affiliations:
  a: Department of Example, University Name, City, Country
  b: Research Center, Institute Name, City, Country
```

### Format 4: Custom Corresponding-Author Footnote

Set `corresponding` to a string when the journal requires custom wording. The string is used as the complete footnote text.

```yaml
authors:
  - name: First Author
    affiliation: a

  - name: Second Author
    affiliation: a
    corresponding: "Correspondence concerning this article should be addressed to Second Author, Department of Example, University Name. Email: second.author@university.edu."

affiliations:
  a: Department of Example, University Name, City, Country
```

Write each author as a mapping when you want to include affiliations,
correspondence details, or titles. A string-only list such as
`author: [First Author, Second Author]` does not provide Papper's DOCX author
formatting.

DOCX gives each corresponding author a native Word footnote marked with `*`
both beside the author name and at the start of the note. Correspondence notes
do not consume the automatic numbering of body footnotes, including when an
author has no affiliation. HTML marks corresponding authors with `*` and shows
the first corresponding author's contact sentence below the affiliations.
For wording that names several contacts, use one custom `corresponding` string
containing the complete note. Author information also appears when `title` is
omitted; HTML fragment previews omit the title and author metadata.

The bundled author names use the `Author` paragraph style (12pt, centered,
0pt spacing before). Institutions use `Affiliation` (10pt Western text, italic,
centered, 6pt spacing
before and after, with line spacing and East Asian font inherited from `Normal`),
and DOCX contact text uses the `Correspondence Text` character style (10pt,
italic). Configure these
names under `docxStyle` to adjust their supported text and paragraph properties.

## Optional LaTeX Source Configuration

Choose a journal document class and options in manuscript YAML for LaTeX
source, including figure and table layouts spanning two columns.

`papper build latex paper.md -o submission/paper.tex` copies local image resources
beside the selected `.tex` file. Relative paths are resolved from the manuscript
directory first, then the project directory; `--resource-path` replaces this search
order. Files outside the output's relative layout are copied under `resources/`
and their output references are updated, so the output directory can be shared
without the original source folders. Journal classes and external LaTeX packages
still need to be installed in the recipient's LaTeX environment.

### Example 1: Elsevier Journal

Use Elsevier's `elsarticle` class with preprint, 3p layout, and author-date
citation options in the manuscript YAML header:

````yaml
documentclass: elsarticle
classoption: [preprint, 3p, authoryear]
header-includes:
- |
  ```{=latex}
  \journal{Journal of Example Research}
  ```
````

### Example 2: Springer Journal

Use the Springer `svjour3` class with its small extended layout:

```yaml
documentclass: svjour3
classoption: [smallextended]
```

### Example 3: Wiley Journal (e.g., Computer-Aided Civil Engineering)

Use Wiley's `WileyNJDv5` class with Harvard citations and two-column Times text:

````yaml
documentclass: WileyNJDv5
classoption: [HARVARD, Times2COL]
header-includes:
- |
  ```{=latex}
  \journal{Comput Aided Civ Inf.}
  \volume{00}
  \copyyear{2025}
  \startpage{1}
  \articletype{RESEARCH ARTICLE}
  ```
````

### Example 4: IEEE Journal

Use the IEEE journal document class `IEEEtran` with `classoption: [journal]`:

```yaml
documentclass: IEEEtran
classoption: [journal]
```

`papper build latex` generates LaTeX source. Compiling it requires a TeX
environment containing the selected document class and any packages it needs.

### Figures and Tables Across Two Columns

Use `twocol` attributes to control whether figures and tables span both columns
in a two-column LaTeX document; DOCX and HTML are unaffected.

Add `twocol=true` to a figure to make it span both columns:

```markdown
![Full-width comparison.](images/comparison.png){#fig:wide twocol=true}
```

Add `twocol=true` or `twocol=false` to a table's caption attributes to choose
a table spanning both columns or a single-column table. Without this attribute,
tables with more than five columns or image cells use the full-width layout.
The difference is useful with a two-column document class; it does not change
DOCX or HTML layout.

## Cross-References

Give figures, tables, equations, and sections stable labels, then cite them
with `@fig:`, `@tbl:`, `@eq:`, or `@sec:` for numbered references.

- **Figures**: `![Caption](image.png){#fig:label}` -> Reference with `@fig:label`
- **Tables**: `: Caption {#tbl:label}` -> Reference with `@tbl:label`
- **Equations**: `$$ equation $$ {#eq:label}` -> Reference with `@eq:label`
- **Sections**: `# Section {#sec:label}` -> Reference with `@sec:label`

Example:

```markdown
See @fig:results for details. As shown in @tbl:comparison and @eq:model...
```

Use stable, unique labels. Bracketed references such as `[@fig:results]` are
also accepted. Add `{-}` to a heading to leave it unnumbered:

```markdown
# Acknowledgments {-}
```

Reference prefixes, automatic equation labels, chapter numbering, and heading
numbering depth are project settings described in
[`style-configuration.md`](style-configuration.md).

With `docxNativeCrossref: true`, section references keep numeric values when
Word updates fields, even if the heading format adds words around the number.
For example, `@sec:intro` for `第 1 章 Introduction` references `1` with the
configured section-reference prefix; it does not repeat `第` and `章`.

### Bilingual Figure and Table Captions

Add `caption-en` to numbered figures, subfigure groups, panels or tables for an
English caption sharing the main caption's number in DOCX and HTML. The main
caption is the text in the image's square brackets, the table's caption line
or the final caption paragraph in a subfigure group, and may be written in any
language. The additional English caption comes exclusively from `caption-en`;
Papper does not infer caption sources from the characters.

```markdown
![MT-MoE ViT 网络架构图](images/architecture.svg){#fig:architecture caption-en="Architecture diagram of the *MT-MoE ViT* network"}

| 模型 | 准确率 |
| ---- | ------ |
| A | 95.2% |

: 模型性能对比 {#tbl:comparison caption-en="Performance comparison of different models"}
```

Write only the translated title in the attribute. Papper adds `Fig.` or `Table`
and reuses the primary caption's number, including chapter prefixes. The primary
caption appears first and the English caption on its own line. Normal references
such as `@fig:architecture` and `@tbl:comparison` keep the same IDs. Crossref's
figure/table lists written as `\listoffigures` or `\listoftables` contain the
primary title once, without the translation. DOCX lists inserted with
`[]{t="listofFigures"}` or `[]{t="listofTables"}` include main captions by
default; add `caption-en="true"` to list only the additional English captions.
An empty `caption-en` keeps the ordinary single-caption output.

The attribute accepts one paragraph of inline Markdown, including emphasis and
math. Escape double quotes and backslashes as required by Markdown attributes;
for example, use `caption-en="Error for $\\alpha$"` for a TeX command. A numbered
`fig:` or `tbl:` identifier is required. Bilingual captions are supported for
figures, grouped subfigures and tables in HTML and DOCX.
LaTeX output does not support `caption-en`.

For a subfigure group, put `caption-en` on the group's `fig:` container for the
English total caption and on each panel image for its English panel caption.
Either can be supplied independently. The total caption uses `Fig.` and the
group's number. English panel captions normally repeat the main panel's letter.
If a translation starts with a letter in parentheses followed by a space, such
as `caption-en="(c) Mutation"`, that letter appears once and stays fixed even
when the main panel is labeled `(d)`. Omit the letter to keep both in sync.

```markdown
:::: {#fig:model-comparison caption-en="Comparison of baseline and proposed models"}

![基线模型](figures/model-a.png){#fig:model-a width=49% caption-en="Baseline *model*"}
![改进模型](figures/model-b.png){#fig:model-b width=49% caption-en="Proposed model"}

基线模型与改进模型比较。

::::
```

The same attributes work on an HTML `<div id="fig:..." caption-en="...">`
group. Enable `subfigGrid` as described in [Subfigure Layouts](#subfigure-layouts).
Panel translations accept the same inline Markdown as ordinary captions.
When you convert the group to an editable SVG in Papper Tools, the English
overall caption stays on the Markdown image. Each supported English panel
caption becomes a new editable line inside its panel and shares its letter.
The SVG editor supports basic formatting such as bold, italics, superscript
and subscript in panel captions.

In DOCX, main captions use `Image Caption` for figures or `Table Caption` for
tables. Additional English captions use `Image Caption EN` or `Table Caption EN`,
inheriting the corresponding main-caption style unless the reference document
defines their own appearance. For caption fonts and Word numbering options, see
[`style-configuration.md`](style-configuration.md).
When a DOCX figure directory is inserted with `[]{t="listofFigures"}`, panel captions use
`Papper Subfigure Caption` and `Papper Subfigure Caption EN` so they appear only
in directories with `includeSubfigures="true"`. These styles also inherit
`Image Caption` unless defined in the reference document.

When an `Image Caption` paragraph is immediately followed by `Image Caption EN`,
or `Table Caption` is immediately followed by `Table Caption EN`, Papper sets
the main caption's space after to 0 in DOCX. For tables it also sets the English
caption's space before to 0. The same zero space-after rule applies to paired
main and English panel captions. Single captions and all other spacing retain
their configured values.

## Equations

Write inline/display math and labeled equations, with DOCX/HTML `where`
styling, optional thesis-style symbol explanations, legacy `\rm` support,
and `\hat` fixes around font macros.

Use `$...$` for inline math and `$$...$$` for display math. Add an `eq:` label
to a display equation when you need a numbered cross-reference:

```markdown
$$
\mathbf{y} = \mathbf{A}\mathbf{x} + \mathbf{b}
$$ {#eq:linear-model}

See @eq:linear-model for the prediction model.
```

In DOCX, numbered display equations use the `Para Equation` paragraph style
for both native Word and MathType equations, including copied numbered equations
in reviewer replies. The formula is centered and the number is aligned to the
right edge of the text area. Line spacing and space before and after the
equation inherit from `Body Text` by default. Set any of these properties on
`Para Equation` in `docxStyle` to override it. Inline equations keep the spacing
of their surrounding paragraph.

A paragraph beginning with the standalone word `where` immediately after a
display equation uses the `Para Where` style in DOCX and HTML. In HTML, it
also omits the normal body first-line indent:

```markdown
$$
y = ax + b
$$ {#eq:line}

where $a$ is the slope and $b$ is the intercept.
```

`Where` is also recognized. Body paragraphs immediately after ordinary tables
use `Para After Table` in DOCX
and HTML. Customize these styles when different paragraph spacing is needed.

Legacy TeX roman declarations such as `$x^{\rm T}$` are accepted in inline and
display math. Papper renders the declaration's remaining brace-group contents
as roman text. Prefer explicit `\mathrm{T}` for mathematical symbols or
`\textrm{...}` for text when writing new formulas.

Papper automatically moves `\hat` inside mathematical font commands when the
whole hat operand is styled, including nested font wrappers:

```tex
\hat{\mathbf{C}}           -> \mathbf{\hat{C}}
\hat{\mathcal{C}}          -> \mathcal{\hat{C}}
\hat{\mathbf{\mathcal{C}}} -> \mathbf{\mathcal{\hat{C}}}
```

This avoids a MathType preview issue that can hide the hat. The correction applies
to inline and display math in DOCX, HTML, and LaTeX builds, while leaving source
Markdown unchanged. Supported wrappers are `\mathbf`, `\mathcal`, `\mathbb`,
`\mathfrak`, `\mathit`, `\mathrm`, `\mathsf`, `\mathscr`, `\mathtt`, `\mathbfit`,
`\boldsymbol`, and `\bm`. Writing the corrected form directly is also supported.
Operands with extra terms or scripts outside the style wrapper, such as
`\hat{\mathbf{x}+y}` or `\hat{\mathbf{x}_i}`, keep their original scope.

In a DOCX build with MathType enabled, a formula can preview correctly even
when MathType cannot translate it. For example, the Rust converter reports
a translation failure for `$\cfrac[l]{a}{b}$`. If no selected converter succeeds,
Papper keeps that formula editable as a Word equation and continues converting
the remaining formulas.

With `mathtypeConversionMethod: rust`, the preview renderer also needs to
understand your original LaTeX. If Typst or the selected RaTeX renderer fails,
the DOCX build stops with the formula number, source and renderer error.
Edit that formula in the manuscript. For example, try `$\left\|x\right\|_2$`
when Typst rejects `$\norm{x}_2$`, or `$x\hspace{0.1em}y$` for a thin gap.

The editable equation in `rust` and `rust-sdk` supports the extra commands
below. Use `rust-sdk` on Windows with MathType installed to render these
examples directly from the editable equation.

```markdown
The distance is $\abs{x-y}$ and the norm is $\norm{x}_2$.

$$
\begin{aligned}
u &= \argmin_x \norm{Ax-b}_2 \\
v &= \boxed{\textcolor{blue}{x+1}}
\end{aligned}
$$
```

- Use `\qty(x)`, `\qty[x]`, `\qty{x}` or `\qty|x|` for scalable delimiters.
  `\quantity` also works. This syntax does not format units such as `\qty{10}{kg}`.
- `\comm{A}{B}` and `\acomm{A}{B}` produce `[A,B]` and `{A,B}`.
  The longer forms `\commutator` and `\anticommutator` also work.
- `\argmax`, `\argmin`, `\operatorname*{maximize}` and
  `\operatornamewithlimits{argmax}` place scripts beside inline operators and above
  or below display operators. Use `\limits` or `\nolimits` to override the placement.
- Use `$...$` for inline equations and `$$...$$` for display equations. Both styles
  are preserved in the editable MathType formula. For thin gaps, use `\,`,
  `\hspace{1pt}`, or `\hspace{0.05em}` (each preserves a distinct MathType space
  width and works in both Word OMML and MathType builds). Other `\hspace`,
  `\kern`, and `\mkern` lengths are not supported as editable spacing.
- `${\textstyle\sum}_i x_i$` uses a text-sized sum with an index at the side.
  Use `$\mathop{\textstyle\sum}\limits_i x_i$` to center the index underneath.
  When importing a Word formula, `\mathit{\mathcal{G}}` preserves a slanted
  calligraphic letter and `\mathit{\mathcal{}}_t` keeps a separate empty base
  for the subscript. Very thin gaps can appear as `\hspace{1pt}` or `\hspace{0.05em}`.
- `\textcolor` supports `black`, `red`, `green`, `blue` and `purple`. For custom
  colors, use `\textcolor[rgb]{1,0.5,0}{x}` or `\textcolor[cmyk]{0,0.5,1,0}{x}`.
  Each component ranges from 0 to 1 in steps of 0.001. The previous color
  resumes at the end of the group.
- Use `\begin{array}{|r|r|}\hline a&b\\\hline c&d\\\hline\end{array}` for a
  right-aligned grid with solid borders. Use the same alignment for all columns
  (`l`, `c` or `r`), a single `|` per vertical boundary and one `\hline` per
  horizontal boundary. Mixed alignments and dashed rules may be lost.
- `\mathtt{A}` selects a monospaced letter. Use `\underleftarrow{x}`,
  `\underrightarrow{x}` or `\underleftrightarrow{x}` for arrows below a group.
  Typst can reject these arrow commands. Use `rust-sdk` to retain the exact
  MathType arrow or write `\underset{\leftarrow}{x}` for a fixed-width arrow.
- For relation alignment in `aligned` or `split`, put one `&` per row immediately
  before `=`, `<`, `>`, `\le`, `\leq`, `\ge`, `\geq`, `\ne`, `\neq` or `\approx`.
  Omit position options and row tags. Use `\leq` and `\geq` for alignment,
  since the explicitly slanted forms can leave the two rows misaligned.

You can also use these forms in editable DOCX equations.

```markdown
$$
\begin{aligned}
Q &= \sum_{i=1}^{n}[x_i] \\
D &= \pdv{f}{x}{y} \\
M &= \mqty(a&b\\c&d)
\end{aligned}
$$

The inner product is $\braket{x}{y}$ and the matrix element is $\mel{x}{H}{y}$.
```

- `\sum` and `\prod` accept square-bracketed operands. `\cfrac[c]{a}{bbb}`
  centers the numerator. Left and right numerator alignment remain unsupported.
- `\cancel[color=red]{x}`, `\bcancel[mathcolor=blue]{x}` and
  `\xcancel[color=green]{x}` color both the stroke and its contents.
  Use one named color with no background setting.
- `\dd{x}` is a differential. `\dv{x}` gives a derivative operator, `\dv[n]{f}{x}`
  an nth derivative, `\pdv{f}{x}{y}` a mixed second derivative, and `\fdv{F}{g}`
  a functional derivative. The long forms `\differential`, `\derivative`,
  `\partialderivative` and `\functionalderivative` also work.
- `\bra{x}\ket{y}`, `\braket{x|y}` and `\braket{x}{y}` share one separator.
  Use `\innerproduct{x}` for a state paired with itself. `\braket{x}` alone
  is ambiguous. Use `\ketbra{x}{y}` for an outer product, `\ev{H}{x}` for
  an expectation value, and `\matrixelement{x}{H}{y}` or `\braket{x|H|y}`
  for a matrix element.
- `\mqty{a&b\\c&d}` gives a plain matrix. Parentheses, square brackets or
  vertical bars around the contents select the corresponding delimiters.
  `\smqty` gives a small matrix. To fill an entire matrix, use `\pmqty{\imat{3}}`
  for an identity matrix, `\bmqty{\zmat{2}{3}}` for a rectangular zero matrix,
  or `\mqty(\pmat{y})` for a Pauli matrix. Use integers from 1 to 255 for each dimension.
  Pauli indices are `0` (identity), `x`, `y`, `z` or `1`, `2`, `3`.
- Use `\begin{gathered}a=b\\x+y=z\end{gathered}` to center each row.
  Use a single column without `&`, position options or row tags. For a small
  gap, `x\mspace{2mu}y` uses MathType's thin space (about 0.1 em).
  Both `\mspace{1mu}` and `\mspace{2mu}` work with Typst previews and keep
  the original command in the editable equation.
- Wrap Chinese labels and full-width punctuation in `\text{...}`, as in
  `\text{概率（}x\text{）}`. The selected East Asian font must contain the glyphs.
- `\vb{v}`, `\va{v}` and `\vu{v}` produce a bold vector, an arrow over a
  bold vector and a hatted unit vector. The long names are `\vectorbold`,
  `\vectorarrow` and `\vectorunit`. A star selects bold italic Latin letters,
  as in `\vb*{v}`. Greek letters such as `\va*{\theta}` also work.
  Use a letter or expression as the argument. Avoid empty accents and nested
  font overrides such as `\vb{\mathcal{B}}`.
- Write `\vb{a}\vdot\vb{b}` for a dot product or `\vb{a}\cross\vb{b}` for a
  cross product. `\grad{f}`, `\divergence{\vb{F}}`, `\curl{\vb{F}}` and
  `\laplacian{f}` give the gradient, divergence, curl and Laplacian.
  Use `\divergence` explicitly because `\div` still means division.
- `\tr(A)`, `\Tr[B]`, `\rank A`, `\erf(x)` and `\Res_{z=0}f(z)` use upright
  operator names. Function aliases include `\sine`, `\arccosine`,
  `\hyptangent`, `\logarithm` and `\exponential`. In `\asin[2](x)` the
  bracketed value becomes a power on the function.
- `\order{\frac{1}{x}}` produces a calligraphic O with scalable parentheses.
  Use `\order*{x^2}` for fixed parentheses. Explicit sizes such as `\Bigg`
  after `\order` are unsupported.

Use the unstarred forms of the other physics commands.

These extensions apply to MathType objects in DOCX. Other output formats and
the installed MathType TeX input box can accept different sets of commands.

For MathType conversion settings and math font choices, see
[`style-configuration.md`](style-configuration.md#mathtype-equations).

### Thesis-Style Equation Terms

Use an `.equation-terms` block only when a doctoral thesis or another document
requires specially aligned “式中” symbol explanations. Ordinary documents should
explain symbols in normal paragraphs, for example
`式中，$k$ 为高斯模糊核大小，$\sigma$ 为标准差。`; no special block is needed.

For the aligned layout, write a definition list inside the fenced block:

```markdown
::: {.equation-terms}
$M_{\mathrm{soft}}$
: 软掩码连续权重矩阵，$M_{\mathrm{soft}}\in[0,1]^{1\times H_1\times W_1}$；

$\mathrm{GaussianBlur}(\cdot)$
: 二维高斯滤波算子；

$k$
: 高斯模糊核大小；

$\sigma$
: 标准差，控制平滑范围。
:::
```

Each symbol goes on its own line, followed by `: ` and its description on the
next line. Separate entries with a blank line. Put only definition-list entries
inside the block and give each symbol exactly one nonempty description;
malformed blocks stop the build with an error. To continue a description with
another paragraph or a list, leave a blank line and indent the continuation
by four spaces. Symbols and descriptions retain inline math, emphasis, links,
citations, and cross-references. Write punctuation such as `；` and `。`
yourself; Papper does not insert it.

DOCX and HTML render a borderless four-column layout: “式中” on the first row
only, right-aligned symbols, centered “——”, and left-aligned descriptions.
Descriptions wrap within their own column. There is no header row, visible
caption, or table number. A preceding equation is optional. In DOCX, Papper
writes explicit fixed column widths based on the `式中` font size and page text
width: “式中” and “——” keep the same fixed width across every block in the
document, the symbol column starts from a consistent minimum width and expands
to fit each block's widest formula or symbol (capped so descriptions keep ample
room), and descriptions take the remaining width. In HTML, the browser sizes
the narrow columns to their content and assigns the remaining width to
descriptions. For symbols wider than the available page area or a required
manual column layout, use a
[borderless table](#custom-table-styles-and-borderless-layouts).

Cell paragraphs use the bundled `式中` text style, with no first-line indent
or spacing before/after paragraphs. Configure that style under `docxStyle`
to meet a thesis's font and line-spacing requirements. A custom reference
DOCX should include the `式中` paragraph style and `TableNoBorder` table style.
LaTeX output retains an ordinary definition list introduced by “式中”; it does
not reproduce the four-column layout.

`papper convert` restores matching Word symbol-explanation tables to this
syntax. It recognizes “式中 / symbol / —— / description” columns, including a
vertically merged “式中” cell or blank label cells after the first row. The
separator can be repeated hyphens such as `------` and may also begin the
description cell. The “式中” label may end with a colon or comma, and may be a
standalone paragraph immediately before a table of symbols and explanations.
Every row must contain a symbol, a separator, and a nonempty description.
Formulas, emphasis, links, pictures, and description paragraphs/lists are
retained. Tables with captions, other merged cells, or inconsistent rows remain
ordinary tables. Import recovers the entries; rebuilding applies Papper's
equation-term layout and automatic column widths.

## Images

Insert standalone images with optional captions, `fig:` labels for numbered
references, and percentage or physical widths for sizing.

Put a numbered figure on its own line, separated from surrounding text by
blank lines. Add a `fig:` label for references and a width for sizing:

```markdown
![Prediction accuracy across sampling rates.](images/accuracy.svg){#fig:accuracy width=90%}
```

Widths can use percentages or physical units, for example `width=12cm`.
Subfigure grids require percentage widths. Keep local image paths relative to
the manuscript and make the image files available when building.

For a standalone image without a visible caption, use empty caption text:

```markdown
![](images/logo.png){width=3cm}
```

In DOCX, a standalone captionless image uses the `Figure` paragraph style.
Use a caption and `fig:` label when you need an ordinary numbered figure.
For LaTeX, the figure layout may choose its own width; see the two-column
figure guidance above.

For a standalone captioned image in DOCX, `paragraphSpacing.after` sets the
space between the picture and its first caption. For example, use
`![Overview](media/overview.png){#fig:overview paragraphSpacing.after="12pt"}`.
It leaves the spacing between caption languages and the following paragraph
unchanged. This option excludes inline images and embedded Visio drawings.

### Editable Visio Drawings in DOCX

Use `visio` to attach a local VSDX drawing to an inline preview in the manuscript body.
Word can open the embedded copy with Visio. Other output formats display the preview.

```markdown
![Sensor layout](media/layout.emf){#fig:sensors width="12cm" visio="media/layout.vsdx"}
```

When importing a scaled drawing, `papper convert` also keeps the original
Visio dimensions if Word recorded them.

```markdown
![Sensor layout](media/layout.emf){visio="media/layout.vsdx" width="90pt" height="45pt" visio-original-width="360pt" visio-original-height="180pt"}
```

This drawing stays at one quarter of its original size when Word refreshes
it on opening the DOCX. To resize the picture, change `width` and `height`
and leave both `visio-original-` values unchanged. For older manuscripts
without this pair, Papper estimates the size from the first foreground page
of the VSDX when possible. Reimport the original DOCX for the closest match.

Keep both files with the manuscript. After editing the VSDX, refresh its preview
separately. Edits to the object inside an exported DOCX stay in that copy.
If the drawing is missing or cannot be recognized, the preview remains visible.
Notes, headers, footers, and images with crop attributes use only the preview.

### Editable Image Crops in DOCX

Use `crop-left`, `crop-top`, `crop-right`, and `crop-bottom` on an image to
retain its original file while cropping its display in DOCX. Each value is a
percentage of the **original** image width or height, measured inward from that
edge. Omitted edges default to zero; a trailing `%` is optional.

```markdown
![Detail](media/photo.png){width="3in" crop-left="10" crop-right="25" crop-top="5"}
```

This removes 10% from the left, 25% from the right, and 5% from the top in the
built Word document. The embedded original stays available for further cropping
in Word. Left plus right, and top plus bottom, must each be less than 100%.
Negative values extend the displayed canvas beyond the original image.
When both `width` and `height` are supplied, they describe the final visible
rectangle. When one dimension is omitted, the cropped aspect ratio determines it.

These attributes apply to DOCX images in body text, tables, notes, headers,
footers, and supported figure layouts. HTML, LaTeX, and PDF output currently
display the original image without applying these crop attributes. Use physically
cropped image files when the same visible crop is needed across output formats.
The attributes describe rectangular cropping; they do not reproduce Word's
crop-to-shape masks, picture effects, or rotations.

## Subfigure Layouts

Compose panels in one SVG for explicit layout, or use `subfigGrid` for grouped
Markdown images with separate panel references.

For most multi-panel figures, prefer creating one SVG layout file that
references the child image files. The Markdown manuscript then inserts that SVG
as a normal figure. This approach makes the final layout explicit: panel
positions, labels such as `(a)` and `(b)`, and shared spacing are controlled in
one editable source file rather than inferred from a Word table layout.

Recommended file structure:

```text
manuscript.md
figures/
  model-comparison.svg
  model-comparison-a.png
  model-comparison-b.png
```

Example SVG layout (`figures/model-comparison.svg`):

```xml
<svg xmlns="http://www.w3.org/2000/svg"
     xmlns:xlink="http://www.w3.org/1999/xlink"
     width="160mm"
     height="78mm"
     viewBox="0 0 1600 780">
  <style>
    text {
      font-family: Times New Roman, Times, serif;
      font-size: 42px;
      fill: #000000;
    }
    .panel-label {
      font-weight: bold;
    }
  </style>

  <rect x="0" y="0" width="1600" height="780" fill="#ffffff"/>

  <image href="model-comparison-a.png"
         xlink:href="model-comparison-a.png"
         x="40" y="40" width="720" height="560"
         preserveAspectRatio="xMidYMid meet"/>
  <image href="model-comparison-b.png"
         xlink:href="model-comparison-b.png"
         x="840" y="40" width="720" height="560"
         preserveAspectRatio="xMidYMid meet"/>

  <text x="400" y="710" text-anchor="middle">(a) Baseline setting</text>
  <text x="1200" y="710" text-anchor="middle">(b) Proposed setting</text>
</svg>
```

Reference the composed layout from `manuscript.md` as one figure:

```markdown
@fig:model-comparison compares the baseline setting with the proposed setting.

![Comparison of baseline and proposed model behavior across two experimental settings.](figures/model-comparison.svg){#fig:model-comparison width=90%}
```

Keep the child image paths in the SVG relative to the SVG file itself. In the
example above, `model-comparison-a.png` and `model-comparison-b.png` sit beside
`model-comparison.svg` under `figures/`.

For DOCX builds with linked child images, keep `docxEmbedSvgImages: true` in
`style.yml` so the composed figure includes its panels. SVG text and vector
elements stay sharp. If a child image is itself an SVG, Papper converts the
composed parent figure to PNG for Word compatibility.

To convert just one SVG to PNG for submission, add `to-png=true` to the image.
Use `to-png-scale=2` to increase its PNG scale:

```markdown
![Model comparison.](figures/model-comparison.svg){#fig:model-comparison to-png=true to-png-scale=2}
```

`to-png-scale` applies when no output pixel width has been selected. A global
`docxSvgToPngWidth` or a convertible image `width` (percentage, `px`, `cm`, `mm`,
or `in`) takes priority over the scale. The underscore and camelCase aliases
`to_png`/`toPng` and `to_png_scale`/`toPngScale` are also accepted.

For project-wide SVG settings, see
[`style-configuration.md`](style-configuration.md#svg-images-in-docx).

This SVG-based pattern gives the composed figure one cross-reference label,
`@fig:model-comparison`. The panel markers `(a)` and `(b)` are visual labels
inside the SVG, not separate Pandoc figure labels. If the manuscript must cite
individual child panels with separate references such as `@fig:model-a` and
`@fig:model-b`, use the built-in `subfigGrid` form instead:

```markdown
<div id="fig:model-comparison-grid">
![Baseline setting.](figures/model-comparison-a.png){#fig:model-a width=49%}
![Proposed setting.](figures/model-comparison-b.png){#fig:model-b width=49%}

Comparison of baseline and proposed model behavior.
</div>
```

Enable this layout with `pandocMetadata.subfigGrid: true` in `style.yml`, or
`subfigGrid: true` in the manuscript YAML header. Use percentages for child
image widths, and separate rows with a blank line. Rows after the first may
contain fewer panels (such as a `2+2+1` grid where the last row has one
`width=50%` panel); the remaining cells in that row are padded automatically in
DOCX and HTML while preserving uniform panel widths and cross-page breaks.
In Word, a multi-row grid can break between rows. Each row stays with its
panel captions when it fits on a page. The last row stays with the group caption.
Customize the `TableSubfigure` table style in your reference DOCX to change the
group's appearance; ordinary manuscript tables keep their own style.

Converted panels may include `width="50%" orig-w="2in" orig-h="1in"`.
In DOCX, the percentage sets the available width. The panel keeps its original
dimensions if it fits and scales down proportionally if needed. Remove both
`orig-w` and `orig-h` (`original-width` and `original-height` in full mode)
to let the panel fill its allocation. An explicit height
or a physical width also overrides this behavior.

For bilingual total and panel captions in HTML and DOCX, add `caption-en` to
the group and individual panel images as shown in
[Bilingual Figure and Table Captions](#bilingual-figure-and-table-captions).
Panel captions retain their letters and references, and each translation is
optional.

To hide auto-generated `(a)`/`(b)` panel labels on a `subfigGrid` group in DOCX
and HTML (for example, when panel labels are already drawn inside the images or
when panels have no letters), add `labels="false"` to the group container:

```markdown
::: {#fig:comparison labels="false"}
![](figures/panel-1.png){#fig:comparison-1 width="50%"}
![](figures/panel-2.png){#fig:comparison-2 width="50%"}

Comparison without auto-generated panel letters.
:::
```

Any authored panel caption text and `caption-en` translations are preserved
without leading `(a)`/`(b)` prefixes; panels with empty alt text render without
a caption line. `papper convert` adds `labels="false"` automatically when an
imported Word subfigure table has no panel letters.

## Marking Revisions in Red

Mark revised text, figure captions, and table cells red in DOCX/HTML; native
Word display equations also support revision coloring.

Use the `Revision Char` custom style to mark substantive manuscript revisions
in red in generated DOCX and HTML files:

```markdown
The proposed workflow improves [the adaptive sampling stage]{custom-style="Revision Char"} while keeping the original preprocessing steps unchanged.
```

Recommended revision-marking rules:

- Use `Revision Char` only for modified or newly added words, phrases, sentences, or paragraphs that need to appear in red.
- Do not mark very small edits within one sentence, such as changes under three words.
- When old text is replaced, omit the deleted wording and mark only the new or modified surviving text.
- For heavily revised existing paragraphs, mark only the changed parts. Mark a whole paragraph only when the entire paragraph is newly added.
- Keep cross-reference tokens such as `@fig:result` or `@tbl:comparison` outside the styled span unless the reference text itself is substantively changed.

For a modified or newly added figure, mark the caption rather than the image path. Size-only figure changes do not need revision markup.

```markdown
![[Updated model comparison under the same evaluation protocol.]{custom-style="Revision Char"}](figures/model-comparison.png){#fig:model-comparison}
```

For tables, use revision attributes on the table caption. Use `revision-rows="*"` for a newly added table. For a modified table, list changed or added 1-based row or column numbers with `revision-rows="..."` and `revision-columns="..."`; row numbers include the table header row. DOCX and HTML builds apply these attributes to the corresponding changed cells, while `*` also colors the HTML table caption.

```markdown
| **Method** | **Accuracy (%)** | **Runtime (s)** |
|:----------:|:----------------:|:---------------:|
| Baseline   | 78.3             | 12.4            |
| Proposed   | 92.4             | 10.1            |

: Performance comparison. {#tbl:performance revision-columns="2,3" revision-rows="3"}
```

The underscore forms `revision_rows` and `revision_columns` are equivalent and are documented with the other DOCX table attributes below.

For native Word display equations, add `revision=true` to the equation
attributes to make the equation red in DOCX output:

```markdown
$$
\mathbf{y} = \mathbf{A}\mathbf{x} + \mathbf{b}
$$ {#eq:linear-model revision=true}
```

This revision coloring currently targets native Word equations only. If the DOCX build later converts equations to MathType OLE objects, this equation-level red coloring is not preserved.

## Writing Pseudocode

Write pseudocode as a one-column pipe table with control keywords and optional
line numbers; captions use ordinary table numbering.

This format is easy to edit in Markdown and stays visually stable after DOCX
conversion.

**Recommended conventions**:

- Use a bold first row for the algorithm title, for example `| **Algorithm: ...** |`.
- Use bold label rows such as `**Input:**`, `**Output:**`, and `**Step 1 ...:**` to separate major blocks.
- Put one operation in each table row so the procedure stays readable in both Markdown and DOCX.
- Write control keywords in bold, such as `**for**`, `**if**`, `**else**`, `**end for**`, and `**end if**`.
- Use inline math with `$...$` for symbols and variables, and use `@eq:label` when the pseudocode refers to numbered equations in the manuscript.
- Inside table cells, use escaped spaces such as `\ \ ` to show nesting. This is useful because ordinary leading spaces in Markdown tables may collapse during rendering.
- If line numbers are needed, prefix each operation row with `1.\ \`, `2.\ \`, and so on. For nested operations, add more escaped spaces after the line number, for example `4.\ \ \ \ Train ...`.

Example:

```markdown
| **Algorithm: Library book borrowing workflow** |
|---|
| **Input:** |
| Borrow request list $R=\{r_i \mid i=1,\cdots,N\}$ and catalog records $C$ |
| **Output:** |
| Updated borrowing log $L$ |
| **Step 1 Validation:** |
| Read the next request $r_i$ and extract the member ID and book ID |
| Check whether the member account is active |
| **Step 2 Availability check:** |
| **for** each request $r_i$ in $R$ **do** |
| \ \ Search the catalog record for the requested book |
| \ \ **if** a copy is available **then** |
| \ \ \ \ Mark the copy as borrowed |
| \ \ \ \ Set the due date according to the lending policy |
| \ \ **else** |
| \ \ \ \ Add the request to the waiting list |
| \ \ **end if** |
| **end for** |
| **Step 3 Logging:** |
| Write the transaction result to the borrowing log $L$ |
| **if** an overdue fine is triggered **then** |
| \ \ Notify the member and update the account balance |
| **end if** |
```

Numbered pseudocode rows use the same one-column table format:

```markdown
| **Algorithm: Dataset preparation and model evaluation workflow** |
|---|
| **Input:** Raw dataset $D$, model family $M$, evaluation metric $s$ |
| **Output:** Trained model $\hat{m}$ and evaluation score $\hat{s}$ |
| 1.\ \ Clean and normalize all records in $D$ |
| 2.\ \ Split $D$ into training, validation, and test subsets |
| 3.\ \ **for** each candidate model $m \in M$ **do** |
| 4.\ \ \ \ Train $m$ on the training subset |
| 5.\ \ \ \ Tune hyperparameters using the validation subset |
| 6.\ \ **end for** |
| 7.\ \ Select the best model $\hat{m}$ according to validation performance |
| 8.\ \ Compute $\hat{s}$ for $\hat{m}$ on the test subset |
| 9.\ \ **return** $\hat{m}$ and $\hat{s}$ |
```

Pseudocode uses normal table numbering if you add a caption with a `tbl:` label.
There is no separate algorithm numbering or algorithm cross-reference syntax.

## Citations

Select bibliography files in manuscript YAML and cite their keys with Pandoc
citation syntax; CSL controls DOCX/HTML citation formatting.

Set `bibliography: references.bib` in the manuscript YAML header and use keys
from that database. A list selects several bibliography files. For example,
an entry with the key `smith2023` can be cited as follows:

Use standard Pandoc citation syntax:

- Single citation: `[@smith2023]`
- Multiple citations: `[@smith2023; @jones2024]`
- Narrative citation: `@smith2023 showed that...`
- With page numbers: `[@smith2023, p. 42]`
- Suppress the author's name: `[-@smith2023]`

The active CSL determines how citations and the bibliography appear in DOCX
and HTML. To include uncited entries, add `nocite: '@*'` to the manuscript YAML,
or list selected keys in `nocite`. LaTeX uses its bibliography workflow and
document-class citation settings. See
[`style-configuration.md`](style-configuration.md) for citation styles.

In structured CSL JSON or CSL YAML references, `family` and `given` keep the
complete names you supply. For example, `family: de Gaulle` treats `de Gaulle`
as the full family name, including for sorting. To represent a separate name
particle, write `family: Gaulle` with `non-dropping-particle: de` explicitly.
This applies to DOCX and HTML citation processing; BibTeX name parsing follows
BibTeX's name conventions.

## Advanced Table Formatting

Use table caption attributes for styles, cell text, layout, merging, and
revision marks; support varies between DOCX, HTML, and LaTeX.

Table styles, cell text styles, cell margins, table alignment, preferred width,
column widths, row height, revision attributes, and autofit are supported in
DOCX and HTML. Cell spacing is reserved for DOCX compatibility. Cell merging
also runs for LaTeX output; final layout follows that output's table renderer.

### Custom Table Styles and Borderless Layouts

Use `custom-style="TableNoBorder"` for borderless tables; table appearance and
cell paragraph styles are configured separately.

The bundled `TableNoBorder` table style has no visible borders and can be used
for aligned blocks of text. Add it to the table caption attributes. This
styles the table itself; `Table Text` is the paragraph style for text inside
cells.

For a table with a visible caption:

```markdown
| Left item | Right item |
|:---------:|:----------:|
| First     | Second     |

: Aligned items. {#tbl:aligned-items custom-style="TableNoBorder"}
```

For aligned text without a visible table caption:

```markdown
| | |
|:---|:---|
| Experiment | Baseline |
| Dataset | Sample dataset |

: {custom-style="TableNoBorder" cell_margin="0.05cm" alignment="center" autofit="window"}
```

A completely empty header adds no blank header row to the output. An
attribute-only caption line applies formatting without a visible caption.

If you use a custom reference DOCX, include a table style with the ID
`TableNoBorder` to use this example. This style controls DOCX appearance;
HTML also applies the supported table appearance from the reference styles.
LaTeX uses its own table formatting.

### Table Cell Text Styles

Use `custom-text-style` (short name `text-style`) for a named paragraph style
on table cell paragraphs, or set cell typography attributes directly on the
table (`font`, `font-west`, `font-zh`, `size`, `color`, `bold`, `line`,
`before`, `after`, and their canonical names such as `fontSize` and
`lineSpacing`) in DOCX and HTML.

For example:

```markdown
| Item | Description |
| ---- | ----------- |
| A | A paragraph using Body Text. |

: Styled cells. {#tbl:styled-cells custom-style="TableNoBorder" text-style="Body Text"}

| Period | Institution |
| ------ | ----------- |
| 2020–2025 | Example University |

: {custom-style="TableNoBorder" size="12pt" line="1.25" before="0pt" after="0pt"}
```

The alias `custom_text_style` is also accepted. Named cell styles and inline
table text attributes apply to cell paragraphs, including paragraphs in lists;
table captions and independently styled nested tables keep their own styles.
Inline table text attributes can combine with `text-style` and can be
overridden in individual cells with a local paragraph format block. Without
these attributes, cells use the normal table text style. DOCX and HTML support
these settings.

### Aligning Text Inside Tables

Use colons in the separator row to align each column. In this example,
the item names align left, the groups are centered and the values align
right. The caption's `alignment` positions the entire table on the page.

```markdown
| Item | Group | Value |
|:-----|:-----:|------:|
| A    | Test  |    42 |

: Measurements {#tbl:measurements alignment="center"}
```

For a DOCX exception in one cell, put a paragraph format block inside a
grid table. Here the heading is centered above a right-aligned number.

```markdown
+-------+--------------------------+
| Item  | ::: {alignment="center"} |
|       | Value                    |
|       | :::                      |
+:======+=========================:+
| A     | 42                       |
+-------+--------------------------+
```

Convert uses the same notation for ordinary Word tables, including text
aligned by an inherited paragraph style. Review cells containing lists or
nested tables, where individual paragraph overrides may be lost.

### 1. Table Attributes

Set table caption attributes for cell margins, spacing, row height, alignment,
autofit, and revision coloring; output support varies.

**Syntax**: Add attributes at the end of the Pandoc table caption.
For tables that should not have a visible caption, use an attribute-only caption line such as `: {revision_rows="*"}`.

**Available attribute keys**:

- `cell_margin="0.10cm"` - Set all cell margins (supports cm, mm, in, pt)
- `cell_margin_top="0.10cm"`, `cell_margin_bottom="0.10cm"`, `cell_margin_left="0.10cm"`, `cell_margin_right="0.10cm"` - Individual margins
- `cell_spacing="0pt"` - Historical spacing attribute retained during DOCX conversion; currently it does not change cell spacing in DOCX or HTML
- `row_height="0.5cm"` - Set row height for all rows
- `revision_rows="1,2,3"` - Mark changed or added 1-based rows in red text
- `revision_columns="6,7"` - Mark changed or added 1-based columns in red text
- `revision_rows="*"` or `revision_columns="*"` - Mark the entire table and its caption in red text
- `alignment="center"` positions the table as a whole (left, center, right). See [Aligning Text Inside Tables](#aligning-text-inside-tables) for cell text.
- `autofit="window"` - Autofit behavior (fixed, content, window)
- `width="12cm"` sets the preferred total width in DOCX. Use a positive length (`cm`, `mm`, `in`, `pt`) up to 22 inches, a percentage of the available text width from `0.02%` to `100%`, or `auto` for no preferred width.
- `column_widths="3cm,7cm"` sets fixed DOCX column widths when `width` is omitted. Give one positive length per physical column, including columns joined by merged cells. A merged cell uses the sum of their widths. For a borderless two-column layout, use `: {custom-style="TableNoBorder" column_widths="3cm,7cm"}`.

Revision row and column numbers are 1-based and include the table header row.

Hyphenated aliases such as `cell-margin="0.10cm"` and `revision-columns="6,7"` are also accepted.

**Example**:

```markdown
| **Method** | **Accuracy (%)** |
|:----------:|:----------------:|
| Baseline   | 78.3             |
| Proposed   | 92.4             |

: Performance comparison. {#tbl:results cell_margin="0.10cm" autofit="window" alignment="center" revision_rows="*"}
```

The attributes are applied to the DOCX table without appearing in the final caption.

### 2. Cell Merging

Put `!<!` alone in a cell to merge left, or `!^!` to merge upward; a target cell
must exist in that direction.

- `!<!` - Merge with the cell to the left
- `!^!` - Merge with the cell above

**Example**:

```markdown
| **Category** | **Subcategory** | **Value** |
|:------------:|:---------------:|:---------:|
| Group A      | Item 1          | 10        |
| !^!          | Item 2          | 20        |
| Group B      | Item 3          | 30        |

: Table with merged cells. {#tbl:merged}
```

In this example, "Group A" will span two rows (merging with the cell below containing `!^!`).

The marker cell must contain only the marker and have an existing cell to
merge with in the indicated direction. The markers are replaced by merged
cells in the output.

### 3. Auto-fit Tables

Set `tableAutofit` for DOCX/HTML authored tables; per-table `autofit` takes
priority, and `reply.tableAutofit` can override reply defaults.

Set the top-level string option in `style.yml`:

```yaml
tableAutofit: none
```

The default `none` keeps each table's own settings. `window` fits tables to
the available page width; `content` sizes them to their contents; `fixed`
preserves authored widths. This default applies to tables written in Markdown and
does not affect generated equation or subfigure layouts.

Per-table `autofit="window"`, `autofit="content"`, or `autofit="fixed"` takes
priority over the global switch. `fixed` preserves the authored widths and
disables automatic resizing. Set `alignment` separately to control a table's
alignment. To override the project setting for one manuscript, put
`tableAutofit` under `papperSettings` in its YAML header. Use
`reply.tableAutofit` for reviewer replies.

In DOCX, specify a preferred total width and let Word redistribute the columns
as content changes. For example, this table starts with two columns of 3 and
9 cm and a preferred total of 12 cm.

```markdown
| ID | Description |
|----|-------------|
| A  | Measurement |

: Results {#tbl:results width="12cm" column_widths="3cm,9cm" autofit="content"}
```

You can omit `column_widths` to let Word choose the column split. An explicit
`width` overrides the preferred total implied by `content` or `window`.
Both modes allow Word to expand the table for long unbreakable content.
For a fixed layout, use `width="12cm" autofit="fixed"`. If you specify only
`column_widths` and omit `width`, their sum sets the total and the columns
remain fixed even when a different AutoFit mode is configured.

### Short Attribute Names for Tables and Images

Use these spellings on the element indicated. For example, `: Results {cols="3cm,7cm" padding="2pt"}`
sets table widths and cell margins. `![Detail](detail.png){width="2in" crop-l="20"}`
keeps the displayed width and crops the left edge in DOCX. Each property can
appear only once per element, including its aliases.

| Element | Short names | Full names in the same order |
| --- | --- | --- |
| Table | `align`, `cols`, `row-h` | `alignment`, `column_widths`, `row_height` |
| Table | `padding`, `pad-top`, `pad-bottom`, `pad-left`, `pad-right` | `cell_margin`, `cell_margin_top`, `cell_margin_bottom`, `cell_margin_left`, `cell_margin_right` |
| Table | `rev-rows`, `rev-cols`, `text-style` | `revision_rows`, `revision_columns`, `custom-text-style` |
| Table | `font`, `font-west`, `font-zh`, `size`, `color` | `fontFamily`, `fontFamily.western`, `fontFamily.chinese`, `fontSize`, `fontColor` |
| Table | `line`, `before`, `after` | `lineSpacing`, `paragraphSpacing.before`, `paragraphSpacing.after` |
| Image | `w`, `h`, `after` | `width`, `height`, `paragraphSpacing.after` |
| Image | `orig-w`, `orig-h` | `original-width`, `original-height` |
| Image | `visio-w`, `visio-h` | `visio-original-width`, `visio-original-height` |
| Image | `crop-l`, `crop-r`, `crop-t`, `crop-b` | `crop-left`, `crop-right`, `crop-top`, `crop-bottom` |

## Importing Word Documents

Use `papper convert` to import a DOCX manuscript as Markdown with adjacent media,
recovering supported formula previews, captions, and bookmark references.

```powershell
papper convert existing-paper.docx -o converted
```

This writes `converted/existing-paper.md` and the images it still needs under
`converted/media/`. Importing another document into the same directory preserves
existing media: identical images reuse their filenames, while different images
with the same filename receive a content-based suffix and updated Markdown paths.
Existing edited images are preserved too. Reimporting the same document replaces
its Markdown file; use a separate output directory to keep multiple Markdown versions.

Convert uses short names by default (`--attribute-names short`), keeping
Pandoc's `width` and `height` for images. To write full Markdown attribute
names, run `papper convert existing-paper.docx -o converted --attribute-names full`.
Both modes keep full YAML field names and the same style references.

When a combination of direct formatting repeats often enough to save space,
Convert can place it under `papperSettings.docxStyle` as `Imported 1`,
`Imported 2` and so on. Edit a definition once to update all paragraphs with
the corresponding `custom-style`. Auto-generated `Imported N` styles stay
hidden from Word's Styles Gallery by default so they do not clutter the ribbon.
For a single exception add a local attribute
such as `size="12pt"`. Adjacent paragraphs can share one block. This applies to
recognized cover paragraphs, cover table cells and simple unnumbered body text.
It does not recreate the original custom style hierarchy.

Embedded `Visio.Drawing.15` drawings in the body retain both their VSDX file
and the preview as an [editable Visio image](#editable-visio-drawings-in-docx).
Linked drawings and legacy binary formats can keep only the available preview.

Word headings without automatic numbering are marked `.unnumbered` so a later
build does not add a section number. Heading links still work, and section
numbers typed directly into the heading text are kept as text.

Convert wraps a standalone Word table of contents in a
[`t="toc"` Div](#docx-native-insertions). For example, a directory covering
levels 1 through 3 becomes `::: {t="toc" title="" depth="3"}` with the saved
entries and page numbers inside. A separate heading stays outside the Div.
Rebuilding DOCX creates a new directory field. Update it in Word after
pagination. HTML and LaTeX show the saved entries. Manually typed directories,
caption lists and directories based on custom style selections stay as text.

For the levels covered by the directory, Convert compares the source's named
`TOC 1` through `TOC 9` paragraph styles with the reference used for rebuilding.
It writes only differing Chinese and Western fonts, font sizes, bold settings,
line spacing and paragraph gaps under `papperSettings.docxStyle`. For example,
the following Markdown preserves a change to level 2 line spacing alone.

```yaml
papperSettings:
  docxStyle:
    TOC 2:
      lineSpacing: 1.2
```

Formatting applied manually to a single entry is excluded. Minimum line heights,
automatic paragraph gaps and gaps measured in lines cannot be expressed exactly
in these settings. Use `--export-reference-doc PATH` to keep them in a Word
reference. See [DOCX Text Styles](style-configuration.md#docx-text-styles) for defaults.

To edit imported subfigure layouts with Papper Tools in VS Code, use
`papper convert existing-paper.docx -o converted --svg`. A recognized group such
as `fig:comparison` becomes a Markdown image pointing to `media/subfigure-comparison.svg`,
with its figure ID and overall caption. Keep the SVG and its source images together
in `media/`. Hover over the image and choose **Edit subfigure layout**. Supported
child references point to the main figure, with a panel letter when the Word
panel has one. A table used only to arrange images exports without panel numbers.
New combination SVGs use 4 pt between panels, 6 pt between rows, and 2 pt of
padding. To preview the figure without editing guides, toggle the eye icon in
the Papper Tools editor toolbar.
A Word row with empty columns after its last picture stays left aligned and
uses only the occupied width. You can adjust the row using its right-edge
handle in the SVG editor.
Groups whose subcaptions or source formats cannot be represented retain their
crossref layout.

In imported Word subfigure tables, an English subcaption such as `(a) Baseline`
can follow a Chinese subcaption such as `(a) 基线`. Panel letters can be omitted
when both captions share the image's cell or sit in consecutive rows aligned
with its column. A manual line break (Shift+Enter) can separate the captions
within a cell. Use the same number for both overall captions (`图 2‑3` and `Fig. 2‑3`).
Crossref output keeps the translations in `caption-en`; with `--svg`, each
translated subcaption becomes a second editable line. Existing panel letters are
kept and unnumbered panels stay unnumbered. The English overall caption stays in
the manuscript as `caption-en`.
Text drawn into the source pictures stays part of the pictures.

This also preserves both captions on a standalone picture in a one-column
layout table. If one of two adjacent full-width overall captions lacks its
Word number, import uses the other caption's complete chapter and figure
number when any remaining digits agree. When the pictures and both caption
rows align by column, import can keep one differing English letter per row.
For example, `(d) 突变` and `(c) Mutation` keep their respective letters.
Ambiguous layouts remain tables for review.

When each row of pictures shares a merged panel caption, the default export
creates one SVG per row and keeps the titles in Markdown. A group with nine
such rows becomes nine full-width panels in a `subfigGrid`. Word can break
the group across pages between rows. Use `--svg` to combine the entire group
and its panel captions in one editable SVG. Check that the whole image fits
on one page. TIFF subfigures use PNG copies in the SVG.

In the SVG output, subcaptions in the same row start on a common baseline
below the tallest picture, even if their pictures have different heights.

Two adjacent captions such as `表 4‑2 各事件样本数` and
`Table 4‑2 Sample counts by event` above one Word table become one numbered
table with the Chinese title and `caption-en="Sample counts by event"`.
The English number can fill a missing Chinese chapter number when the table
index agrees. When present, Word caption bookmarks still resolve to that table.

Word's rectangular image crops are retained as editable image attributes by
default (`--image-crop attributes`), preserving the original image files. For
example, a 52.014% right crop becomes `crop-right="52.014"` on the image.
`papper build docx` restores that crop while embedding the complete original.
HTML, LaTeX, and PDF currently show the original image in this mode. This mode
also retains rectangular crop information for vector images that the DOCX image
reader supports. You can select it explicitly with:

```powershell
papper convert existing-paper.docx -o converted --image-crop attributes
```

To apply crops directly to exported image files, use:

```powershell
papper convert existing-paper.docx -o converted --image-crop apply
```

Supported raster sources are PNG, JPEG, GIF, BMP, TIFF,
and WebP; a cropped image is saved as a lossless PNG at source resolution. GIF
and TIFF imports use the first decoded frame/image. SVG and EMF images keep
their vector format and receive a cropped visible canvas. Common placeable WMF
images also keep their format. Vector paths and other drawing content are
preserved, including content hidden outside the new canvas;
this is not irreversible removal of hidden content. Vector crops do not produce
PNG files. Metafile crop edges round to their native coordinate precision; GDI
and GDI+ players can differ by a reference-device pixel at an EMF's lower/right
clip edges. WMFs with certain coordinate transforms or an overriding embedded
EMF are not supported in apply mode. Uncropped images keep their original bytes.
Different crops of the same source image remain independent.
Unsupported or invalid crops produce a warning and retain the original image.

Both modes leave the source DOCX unchanged and cover
supported images in the body, tables, notes, headers, and footers. Legacy VML
picture crops and crop-to-shape masks are not recovered.

Supported Word citation fields are imported as editable Pandoc citations rather
than plain text. Recognition depends on the citation data stored in the DOCX;
plain-text citations and bibliographies still need review.

Convert also extracts available Zotero CSL information from the DOCX and restores
the corresponding citation style when it can be obtained.

Word cross-references to numbered headings become section references such as
`[-@sec:methods]`. The reference displays the current section number on each
build. For example, `See section 2.1` can become `See section [-@sec:methods]`.
Convert preserves surrounding text such as `第` and `章`. In Chinese manuscripts,
`[-@sec:methods]节` can display `5.4.2节` and retain a numeric Word reference
when `docxNativeCrossref: true` is enabled. This applies to Word
fields that display a complete decimal section number. References that show
only a local number or the heading text retain their displayed wording. Typed
section numbers and table-of-contents page numbers retain their original values.

Convert automatically recovers unique numbered figures, tables and standalone
equations identified by a Word sequence field (`SEQ`) or a recognized bookmark.
It reuses the bookmark ID when available. For example, a Word caption
`图 2‑3 桥梁` with a sequence field and no bookmark can become
`![桥梁](media/bridge.png){#fig:2-3 original-number="图 2‑3"}`. The source
caption number remains available for review in `original-number`. Builds
number the figure once, according to its position in the manuscript.

A standalone formula with a numeric label such as `(4‑6)` or `（4‑6）` can
become `$$x=y$$ {#eq:_Ref123}` or `$$x=y$$ {#eq:4-6}`. This keeps unreferenced
equations in the numbering sequence. Descriptive labels stay in the text.
For a reference such as `式(4‑6)`, `式([-@eq:_Ref123])` keeps the existing
prefix and parentheses while the citation supplies the number. Review any
warning about gaps in saved Word numbers. Builds assign consecutive numbers
even when the original sequence skipped a number.

Manually typed labels without a confirming field or bookmark and plain-text
references such as `如式 (4‑8) 所示` stay unchanged by default. The terminal
report marks automatic numbering changes as `recovered`. Review the proposed
edits and rerun with `--fuzzy-crossrefs` to apply them. The report marks
inferred changes made during that run as `applied`.
If an edit looks wrong, rerun on the original DOCX and repeat
`--fuzzy-crossrefs-exclude <key-or-id>` to skip each target and any inferred
references to it:

```powershell
papper convert existing-paper.docx -o converted --fuzzy-crossrefs --fuzzy-crossrefs-exclude eq:4-8
```

Exclusions affect only inferred edits. Confirmed Word numbers and bookmark
links are still converted. An exclusion that matches no candidate stops conversion
before it writes output.
Ordinary inline formulas and formulas embedded in prose keep their original
context. Unrecognized equation previews remain images.

When Convert detects an embedded MathType object or recovers a MathType
formula from a preview, it enables MathType for later DOCX builds in the
generated Markdown.

```yaml
papperSettings:
  mathtype: true
```

This applies to the whole manuscript, including any native Word equations
imported alongside MathType formulas. Documents containing only native Word
equations keep the project's setting. Use `papper build docx --no-mathtype`
to keep native Word equations for a single build.

Thesis-style “式中” tables with a consistent symbol, dash, and description
layout become editable [`.equation-terms` blocks](#thesis-style-equation-terms).
Ordinary paragraphs explaining symbols remain paragraphs.

Convert also imports authored pagination and DOCX page stories:

| Word content | Imported Markdown or configuration |
| --- | --- |
| Manual page break, including one inside a paragraph | `[]{t="pageBreak"}` at the same position |
| Paragraph **Page break before**, including an inherited paragraph-style setting | `[]{t="pageBreak"}` before the paragraph's text |
| Next-page, continuous, odd-page, or even-page section break | A standalone `[]{t="sectionBreak" kind="..."}` before the following section |
| Page-number restart | `pageStart` on the corresponding section directive |
| Section page numbering | `pageFormat` when the format changes, including a return to `decimal` after Roman front matter |
| Current-page field in body text, tables, notes, headers, or footers | Dynamic `[]{t="pageNum"}`; supported Roman, letter, and other explicit formats are retained |
| First section's normal header/footer | `papperSettings.docxHeader` and `papperSettings.docxFooter` in the generated YAML header |
| Section-specific and active first/even-page stories | `headerDefault`/`headerFirst`/`headerEven` and matching footer options on the section directive |
| Body margins and line numbering | `papperSettings.docxPageMargins` and `papperSettings.docxShowLineNumbers` for the first section; later differences use `sectionBreak` |
| Uniformly centered heading level | `papperSettings.docxStyle` sets `alignment: center` for `标题 N` (Chinese) or `Heading N` when every non-empty heading at level `N` is centered |
| Decimal heading outlines, such as `第 1 章`, `1.1`, and `1.1.1` | Heading numbering metadata when the source chapters share a supported format |

Convert preserves dynamic Word heading references in headers when it can
rebuild the target. A custom heading style with a unique matching heading at
that level in its section can become `[]{t="field" instruction="STYLEREF 1" result="Abstract"}`.
After editing a heading, update fields in Word. Ambiguous custom targets keep
the section's text or the saved result. Check inherited fixed even-page headers
after repagination, especially on short final sections.

For leading title sheets separated by section breaks, Convert recognizes
centered large text with several blank lines and simple borderless tables.
It turns empty lines into estimated paragraph spacing and retains fonts, sizes,
alignment, column widths, and active section grids. Edit the generated paragraph
blocks and `cols` (`column_widths`) to fine-tune the result. Floating objects, merged
layout cells, and mixed formatting within a line may require manual adjustment.
For documents with a character grid, Word's character width compatibility
setting becomes `papperSettings.docxBalanceCharacterWidths` when present.

Convert preserves linked even-page footers on title sheets. For example, a
page number in `footerEven` can appear on the inner cover even when the
ordinary footer is empty and the abstract restarts numbering at 1.

Convert saves `docxPageWidth` when the sections share a paper width.
For ordinary body tables it carries the preferred width, saved column widths
and AutoFit mode in the table caption attributes, including on tables without
a visible caption. Incomplete grids may require manual column widths.

Convert also records line spacing from frequently used body and bibliography
styles in `papperSettings.docxStyle`. For example, `Body Text: {lineSpacing: 1.25}`
preserves one-and-a-quarter spacing. Repeated captioned Word tables can supply
single spacing for figures. Convert imports zero gaps for a caption or table
text style only when most sampled paragraphs explicitly set both gaps to zero,
directly or through their styles. Unspecified gaps retain the build defaults.
In a single-column bilingual figure table, a blank paragraph immediately below
the picture can become a local `after` (`paragraphSpacing.after`) on that picture.
These settings affect the converted manuscript. Reflow, rebuilt references,
and regenerated equations can still change pagination.

Line numbering import preserves the switch and restart mode; custom starting
values and intervals are not retained.

Use `--export-reference-doc PATH` to detect matching Word styles and export a
reference for future DOCX builds. The option covers headings, body text, and
other styles shared by the source and Papper, such as headers, footers and
captions. Papper prints the matches and writes `papperSettings.docxReferenceDoc`
to the converted Markdown. The output option's path is relative to the current
working directory. The YAML path is relative to the Markdown when possible.

```powershell
papper convert paper.docx -o converted --export-reference-doc converted/styles/paper.docx
```

The resulting reference uses Papper's template content and imports only styles
used in the source. An unstyled text paragraph counts as using Word's default
paragraph style. When the main text uses a recognized custom body style such as
`正文内容`, Papper can map it to `Body Text`. For matched styles, Papper
preserves inherited formatting, including zero spacing before or after
paragraphs when that is the source default. An unused source definition does
not replace a template style on its own. Local formatting applied to individual
paragraphs or runs is outside the reference export.

For example, a document with a common centered footer and a new section
restarting at page 1 can produce:

```markdown
---
papperSettings:
  docxFooter:
    content: '- []{t="pageNum"} -'
    alignment: center
---

First section text.

[]{t="sectionBreak" kind="nextPage" pageStart="1" headerDefault="Methods"}

Second section text.
```

When needed, a leading continuous section directive carries the first section's
layout options. It configures that section when rebuilt; it adds no empty
section. Later directives preserve inherited stories, explicit empty stories,
different-first-page mode, and header/footer distances. Inactive first/even-page
stories do not enable those modes during import. Empty imported global stories
are written explicitly when layout is imported so build defaults do not add a
header or footer that the source did not contain.

Story content retains supported Markdown formatting, paragraphs, tables, links,
images, and math. A supported bottom border applied directly to an ordinary Word
paragraph, including in a header or footer, becomes a [paragraph border block](#paragraph-borders).
For example, `::: {borders.bottom="3pt thinThickSmallGap auto" borders.space="1pt"}`
keeps a double line attached to the paragraph and preserves its distance from
the text. Other local formatting such as paragraph alignment is not imported
this way. Global stories use their first
paragraph's alignment as the overall setting. Section overrides use one shared
alignment per header/footer kind, preferring the supplied normal variant, then
even, then first. Differences in individual paragraph or variant alignment are
not retained automatically; add local formatting manually when needed.
Pictures share the converted media directory and its existing-file
protection. Other Word fields in stories, such as `NUMPAGES` and `STYLEREF`, use
`[]{t="field" instruction="..." result="..."}` with their cached display text.
Word recalculates dynamic fields when updated; Convert does not compute page
numbers. Convert stores section numbering in `pageFormat`. A plain `PAGE` field
becomes `[]{t="pageNum"}` even on Roman-numbered pages. Only an explicit
number format adds `format`. For example, `PAGE \* ROMAN` becomes
`[]{t="pageNum" format="upperRoman"}` even when the section already uses
uppercase Roman numerals. `MERGEFORMAT` and `CHARFORMAT` alone leave the page
number format inherited.

Automatic pagination positions saved by Word are not manual page breaks and
are ignored. This import covers the section options described above; it does
not reproduce arbitrary Word page geometry, columns, floating/text-box layout,
tab-stop layout, or every paragraph/run style. Unsupported section start modes
use `nextPage` with a conversion warning. Unsupported page-field switches are
retained as generic Word fields; unsupported section numbering formats are not
recreated as section settings. Check the rebuilt document when its original
layout depends on those features.

When Han characters account for at least 60% of the letters and numbers in the
body, footnotes, and endnotes, Convert adds `lang: zh-CN` to the Markdown YAML
header. Whitespace and punctuation do not affect the ratio; empty and picture-only
documents do not receive an automatic language tag.

## Reviewer Replies

Put `reply: manuscript.md` in the reply Markdown YAML header and use
`papper build html` or `papper build docx` to reuse manuscript item numbers
and resolve line references. Style reviewer responses with `Reply to Reviewers`.

```yaml
---
reply: manuscript.md
---
```

The `reply` field must be a non-empty path to an existing manuscript Markdown
file. Relative paths are resolved beside the reply file; absolute paths are
also accepted. For example, `responses/reply.md` can use `reply: ../paper.md`.
Only the top-level YAML header selects reply behavior; ordinary body text and
`style.yml:reply` do not. Without this field, HTML/DOCX builds produce a normal
manuscript. Automatic reply processing applies to HTML and DOCX outputs.

Keep reviewer comments as ordinary text and wrap each response in the
`Reply to Reviewers` paragraph style. Other available reply styles include
`Reply Header` for the opening block. For example:

```markdown
**Reviewer comment:** Please clarify the sampling procedure.

::: {custom-style="Reply to Reviewers"}
We clarified the procedure in @sec:methods
(Line `The sampling procedure selects\s+representative observations`).
:::
```

Both HTML and DOCX reply builds reuse manuscript references in a reviewer reply.
Write `@fig:...`, `@tbl:...`, `@sec:...`, or `@eq:...` to refer to the
manuscript's existing numbered items. When copying a figure, table, or equation
into the reply, keep its manuscript label to reuse its manuscript number.
Unresolved labels remain unchanged so you can identify missing references.

### Manuscript Line References

Resolve ``(Line `regex`)`` against rendered manuscript PDF text; only a unique
match is replaced, while invalid, missing, or ambiguous matches warn.

The regular expression is matched case-insensitively. Exactly one
match replaces the placeholder with its starting line number, such as
`(Line 128)`. Invalid expressions, zero matches, or multiple matches produce
warnings and leave the placeholder unchanged.

Match distinctive visible prose and use `\s+` for flexible whitespace. Avoid
Markdown labels, fixed line numbers, and formula glyphs as anchors. Choose the
manuscript using the YAML `reply` path. To use a different source for line lookup:

```powershell
papper build docx reply.md --manuscript-line-source output/pdf/manuscript.pdf
```

The line source defaults to the manuscript named by `reply`. An explicit
`--manuscript-line-source` path is resolved from the project directory and
applies to both HTML and DOCX reply builds. It accepts Markdown,
DOCX/DOCM, or PDF; Markdown and Word sources require conversion to PDF for
lookup. A PDF should include the line numbers whose locations you want to cite.
Converting Word or Markdown line sources requires Microsoft Word on Windows,
or LibreOffice on other platforms. Providing a PDF avoids that conversion.

### Reply Output

Select the output format with the regular build command:

```powershell
papper build docx reply.md
papper build html reply.md
papper build docx reply.md -o submission/response.docx
papper build html reply.md --start-server
```

Default outputs are `output/docx/reply.docx` and `output/html/reply.html` for
`reply.md`. The usual `--style-file`, `--resource-path`, and DOCX equation
options apply to replies too. HTML replies retain manuscript numbers on copied
figures, tables, and display equations. HTML builds with `--start-server` also
recognize replies, including unsaved editor text.

The hidden compatibility command `papper build-reply` remains available for
existing scripts and `.txt` exports; new HTML/DOCX workflows use `papper build`.

HTML and DOCX replies use the reply paragraph styles and format table text and
figure/table captions in blue italic text. Formula explanations using `Para Where`
are blue too. This formatting applies throughout the reply, including copied
items outside a `Reply to Reviewers` wrapper. Reusable reply overrides belong in `style.yml`
under `reply`; see [`style-configuration.md`](style-configuration.md).
