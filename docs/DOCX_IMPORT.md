# Importing DOCX manuscripts

[Back to the README](../README.md) · [Manuscript guide](manuscript-syntax.md#importing-word-documents)

Use `papper convert` to move an existing Word manuscript into editable Markdown, recovering supported equations, captions, images, and references. Import focuses on recovering content; compare the result with the original before continuing your revisions.

## Start with a separate output directory

```bash
papper convert existing-paper.docx -o converted
```

The result contains:

```text
converted/
├── existing-paper.md
└── media/
```

Only images still needed by the Markdown are saved. MathType recovery does not require a MathType installation.

By default, Convert writes short Markdown attributes such as `align`, `size`,
`cols` and `crop-l`. Native image dimensions keep `width` and `height`.
Use `papper convert existing-paper.docx -o converted --attribute-names full`
to write the long forms. Both modes use the same full YAML keys.

Repeated direct formatting in recognized cover layouts and plain unnumbered
paragraphs can become a reusable `Imported N` paragraph style when this saves
space. Cover cells inherit `Table Text` and ordinary paragraphs inherit
`Body Text`. Edit `papperSettings.docxStyle` to update all uses, or add a local
override such as `::: {custom-style="Imported 1" size="12pt"}`. A single block
can contain several consecutive paragraphs. These generated names describe
shared formatting and do not recover the source document's custom style tree.

For an embedded `Visio.Drawing.15` object in the body, keep both the preview
and the accompanying VSDX. For example, `![](media/layout.emf){visio="media/layout.vsdx"}`
embeds the editable package when building DOCX. Other formats and builds with
an unavailable drawing use the preview. Refresh the preview separately after
changing the VSDX. Linked objects, legacy VSD files, and cropped previews
do not round-trip as editable drawings.

For scaled drawings, keep the imported `visio-w` and `visio-h` together
(`visio-original-width` and `visio-original-height` in full mode). They let Word retain the scale when it
refreshes embedded content on open. Adjust `width` and `height` to change
the displayed dimensions. See [editable Visio drawings](manuscript-syntax.md#editable-visio-drawings-in-docx).

Word headings without automatic numbering get `.unnumbered`, so rebuilding the
Markdown keeps headings such as an abstract unnumbered even when section
numbering is enabled. Convert preserves heading anchors and any numbering typed
as part of the heading text.

For a standalone Word table of contents, Convert keeps the saved entries and
page numbers in a [fenced `t="toc"` Div](manuscript-syntax.md#docx-native-insertions).
The heading remains separate. DOCX rebuilds the directory from the manuscript
headings when you update the field in Word. HTML and LaTeX display the saved
entries. A second, manually translated directory stays as written. Convert
also leaves custom style lists and lists of captions as ordinary content.

For a recovered heading directory, Convert compares the inherited `TOC 1`
through `TOC 9` styles within its depth against the bundled reference and
language defaults. With `--export-reference-doc` the comparison uses the
exported reference instead. Chinese and Western fonts, size, bold, line
spacing and paragraph gaps are compared separately. Only differences appear
in `papperSettings.docxStyle`. Direct edits to cached entries are excluded.

Convert preserves Roman page numbering for front matter with
`pageFormat="upperRoman"` or `pageFormat="lowerRoman"` on the section break.
When the body returns to Arabic numerals, Convert writes `pageFormat="decimal"`.
Word uses this section setting for directory page numbers. A footer's
`pageNum` format affects only the number printed in that footer. Convert
leaves `[]{t="pageNum"}` unformatted unless the Word field itself specifies
a number format. A linked footer can therefore follow the change from
Roman to Arabic numerals without a separate footer override.

Word's rectangular image crops are retained as editable image attributes by
default (`--image-crop attributes`). Original image files are preserved, and
the resulting Markdown uses attributes such as `crop-right="52.014"`. Values
are percentages of the original image, and `papper build docx` restores them as
Word cropping. HTML, LaTeX, and PDF currently show the original image in this
mode. You can select it explicitly with:

```bash
papper convert existing-paper.docx -o converted --image-crop attributes
```

To apply crops to the exported image files instead, use:

```bash
papper convert existing-paper.docx -o converted --image-crop apply
```

For example, a cropped PNG is exported with the hidden pixels removed. PNG, JPEG, GIF, BMP,
TIFF, and WebP sources are supported; cropped raster results are lossless PNG files.
GIF and TIFF use their first decoded frame/image. SVG and EMF crops retain their
vector format; common placeable WMF images are also supported. Vector crops
change the visible canvas and keep the original drawing content, so hidden
paths may still exist inside the exported file. They do not
rasterize vectors or remove hidden content irreversibly. Metafile crop edges
round to their native coordinate precision; GDI and GDI+ players can differ by a
reference-device pixel at an EMF's lower/right clip edges. WMFs with certain
coordinate transforms or an overriding embedded EMF are currently unsupported.
Unsupported or invalid crops retain the original image with a warning; use
attribute mode to keep their crops editable in DOCX.

Both modes leave the source DOCX unchanged and support independent
crops of a shared image. They recover rectangular DrawingML cropping, including
supported pictures in tables, notes, headers, and footers; legacy VML crops,
crop-to-shape masks, effects, and rotations are outside this support. See
[editable image crops](manuscript-syntax.md#editable-image-crops-in-docx) for the
attribute syntax and sizing rules.

Existing media are preserved. Identical images reuse their filenames; different images with a conflicting filename receive a new name and updated Markdown links. User-edited images are preserved too. **Reimporting the same DOCX replaces its generated Markdown file.** Choose a different output directory if you want to keep an earlier Markdown version.

When the DOCX contains supported structured citation data, Convert also creates
`existing-paper.bib` in BibLaTeX format and selects it with
`bibliography: existing-paper.bib` in the Markdown YAML. In-text citations retain
matching keys such as `[@smith2023]`. No empty `.bib` is created for documents
without recovered bibliography data. Reimporting replaces the companion `.bib`
when it is regenerated, so keep manual edits in a separate output directory.
Plain-text references still need review; the final AI prompt asks your AI to
finish those while preserving already converted references and citations.

## Equations and references

Zotero document preferences also identify the source citation style. Convert
preserves that ID as `zotero-style-id`, finds the matching CSL locally or in the
public CSL repository, and writes `existing-paper.csl` beside the Markdown.
The generated YAML selects it with `csl: existing-paper.csl`. Local styles take
priority over downloaded versions; missing parent styles are resolved so the
exported CSL is usable offline. Explicit Zotero citation locales are retained.
Use `--zotero-data-dir 'D:/Zotero'` for a custom data directory or `--offline` to
prevent downloads. Missing styles produce a warning while preserving the style
identity and completing the content import. Reimports replace regenerated `.csl`
files. A public style's current version may differ from the original document's
version or local modifications; use the original local CSL when exact formatting
matters.

Without `--zotero-data-dir`, Convert checks profile-configured data directories
and `~/Zotero`, including hidden parent styles. `--zotero-data-dir` selects the
directory containing `styles/`. `--offline` permits installed styles and the
previously downloaded CSL cache, with no style downloads. Custom style IDs must
be available locally. The optional `zotero-style-locale` records the citation
language; it is applied to the exported CSL without changing manuscript `lang`.
If the style cannot be recovered, obtain the original `.csl` and set manuscript
`csl` before building to preserve its citation formatting.

Supported MathType OLE objects and WMF previews carrying MathType equation data become LaTeX math, including formulas with explicit MathType spacing and multiline subscripts. A supported preview can also recover a formula when its OLE object is missing or damaged. Unrecognized or undecodable equations retain their preview images.

Convert sets `papperSettings.mathtype` to `true` when it finds a MathType
object or recovers a MathType formula. This selects MathType for the whole
manuscript on DOCX rebuild. Native Word equations and ordinary images alone
leave the project setting unchanged.

Recognizable Word bookmark links become figure, table, equation, or section
references. Prefixes outside a reference and parentheses around an equation
number survive import. For example, `式(4‑6)` can become `式([-@eq:_Ref123])`.
In Chinese manuscripts a numbered reference such as `[-@sec:case]节` displays
the dotted section number, including after Word updates native fields.
Links that display a heading title keep the title as link text.

A recognized decimal Word sequence field (`SEQ`) or caption bookmark identifies
a numbered target. Convert moves the original figure or table label into
`original-number`, reuses the bookmark ID where possible, and assigns a unique
ID such as `fig:2-3` otherwise. A standalone numbered equation such as
`$x=y$ (4‑6)` with a sequence field becomes `$$x=y$$ {#eq:4-6}` even without
an inbound reference. This keeps the numbering of later equations in sync.
Review warnings about nonconsecutive saved numbers. Builds assign consecutive
numbers based on position. The [manuscript guide](manuscript-syntax.md#importing-word-documents)
describes supported labels and references.

Import does not require you to decode every formula successfully before inspecting the Markdown. Check warnings and retained images when reviewing a document with many equations.

Thesis symbol tables become editable equation-term lists. The label can be
`式中，`, and repeated hyphens such as `------` also work as the separator.

## Figures, tables, and captions

Ordinary body tables retain their preferred total width and AutoFit mode.
Convert also preserves individual column widths when the Word grid is complete.
For example, `width="100%"` follows
the text area after a margin change, while `width="12cm"` requests a physical
width. With `autofit="content"`, Word may adjust the saved columns for new
content. Remove `width` and keep `cols` (`column_widths`) to lock the saved columns.
The same attributes appear on a separate `: {...}` line for a captionless table.
Figures, equation layouts and title sheets keep their own layout rules.

Cell text alignment comes from Word paragraph formatting and inherited
styles. Convert uses Markdown column alignment markers and adds a local
paragraph format block for exceptions such as a centered heading above a
column of right-aligned values. See [Aligning text inside tables](manuscript-syntax.md#aligning-text-inside-tables).

Import recognizes common manuscript layouts:

- A numbered `Figure`, `Fig.`, or `图` caption immediately after a single bare image.
- A numbered `Table`, `Tbl.`, or `表` caption immediately before a captionless table.
- Adjacent Chinese and English table captions above the same table. When their
  numbers agree, the Chinese title becomes the main caption and the English
  title is saved as `caption-en`. A missing Chinese chapter number can be
  recovered from the English caption if the remaining table number matches.
- One-column image/caption layout tables and supported multi-panel figure tables.
- Sequential images and child captions with a unique numbered overall caption.
- Inline images wider than 2 inches, which are moved after their paragraph as separate figures.

English caption prefixes are case-insensitive and allow a trailing period. Caption text and supported formatting are retained. Figure grid widths become percentages. Original dimensions remain available in `orig-w` and `orig-h` (`original-width` and `original-height` in full mode).

DOCX uses both original dimensions to avoid enlarging imported panels beyond
their source size. A smaller column scales the panel down proportionally.
Remove both attributes to allow enlargement to the full column width.
Multi-row DOCX figures can break between rows while keeping each image
with its panel captions. Check rows that are taller than a printable page.

For a bilingual subfigure table, put the English subcaption after the Chinese
one, for example `(a) 基线` followed by `(a) Baseline`. Panel letters may be omitted
when both captions share the image's cell or appear in consecutive caption rows
aligned with its column. A manual line break (Shift+Enter in Word) can also
separate the two captions within a cell.
Pair the overall titles with the same figure number, such as `图 2‑3` and `Fig. 2‑3`.
Crossref export stores the translations as `caption-en`. SVG export places the
English panel text on a separate editable line with its panel letter, and keeps
the translated overall title in the Markdown.
Text drawn into a source picture stays part of that picture.

A single image with matching Chinese and English captions in a layout table
becomes a normal Markdown figure with `caption-en`. For adjacent full-width
overall captions, import can recover a missing Word number field such as
`图 ‑14` or `Fig. ‑.` from the other language's complete chapter and figure
number when any remaining digits agree. In a grid whose images and two caption
rows align column by column, import can pair the captions despite one differing
English panel letter in the row. The Chinese letter remains the panel label and
the original English letter stays in the editable English text. For example,
`(d) 突变` and `(c) Mutation` each show their own letter once. Figure tables
whose captions cannot be matched unambiguously remain intact.

When every row has a merged title spanning several pictures, default export
combines each row's pictures in a separate editable SVG. The row retains its
panel ID, letter and bilingual captions in Markdown. Word can paginate the
`subfigGrid` between rows. With `--svg`, the entire group becomes one SVG and
each shared title appears centered under its row. This requires enough page
space for the whole group.

Use `papper convert paper.docx -o converted --subfigure-svg` (also `--svg`) to
export all recognized groups as editable combination figures. Without
`--subfigure-svg`, trailing-short grids (such as `2+2+...+1`, where every row
occupies a left-aligned prefix with no more panels than the first row) remain in
Markdown `subfigGrid` so long multi-row figures can still split across Word
pages. Layouts that `subfigGrid` cannot represent directly (such as a later row
wider than the first row like `1+2`, horizontally merged panels, or leading
empty column gaps) automatically fall back to editable SVGs so their original
multi-column layout is preserved instead of being flattened into a single
column. A group with ID
`fig:comparison` produces `converted/media/subfigure-comparison.svg`. The SVG
links to the source pictures in the same directory. Keep `media/` together when moving the manuscript.
New SVG layouts use 4 pt between panels, 6 pt between rows, and 2 pt of padding.
If the pictures occupy only the first columns of a row and the remaining
columns are empty, the SVG keeps that row narrow and left aligned.
Subcaptions in the same row start on a common baseline below the tallest
picture. Longer subcaptions wrap before the next row starts.
TIFF subfigure sources use PNG copies of the first image at its original
pixel dimensions so the panels display and remain editable in the SVG.
In VS Code, use a Papper Tools build that includes the combination figure
editor. Hover over the Markdown image and choose **Edit subfigure layout**, or
open the SVG with **Reopen Editor With… > Papper Combination Figure Editor**. The editor
restores the panels, labels, editable crops and formatted
subcaptions. The overall caption and figure ID stay in the manuscript.
Word tables used only to arrange images export without added panel numbers.
Unnumbered subcaptions stay unnumbered, and references to unnumbered panels
point to the overall figure without a panel letter.
Groups with content outside the editor’s caption or image formats retain their
crossref layout. A changed existing SVG at the same path is preserved and the
import reports the conflict. Choose another output directory to keep both versions.

Ambiguous structures remain unchanged. Examples include multiple independent figure numbers in one layout, conflicting overall captions, row spans, and nested tables. Multiple images in an ordinary paragraph are not automatically paired with a following single-figure caption. Images separated from captions by prose are not paired either.

Relative or invalid image widths, images exactly 2 inches wide, and images already presented as separate figures are not moved by the inline-image rule. Ordinary data tables remain tables.

## Reviewing and recovering typed references

`papper convert` scans for numbered figures, tables and formulas, and for plain
text that may refer to them, such as `如图1-14所示` or `as in Eq. (4-43)`.
It prints the candidates to the terminal. By default, typed labels and prose
references stay unchanged. Confirmed Word targets and links are still converted.

Each `[crossrefs-fuzz] target` line contains one JSON record with a `key` such as
`eq:4-43`, the original text, and any inferred edit. A `reference` line shows the
matched phrase, its paragraph context, and the replacement citation when available.
The report marks automatic numbering changes as `recovered`. The summary
counts only inferred changes. With `--fuzzy-crossrefs`, the same report marks
applied inferences as `applied`. A target already usable as a reference can remain `available` while
new references to it are marked `applied`.
`ambiguous`, `missing-target`, and `id-conflict` entries are left as they are.
Review the candidates or applied changes: even a unique number can refer to another
publication.

Rerun from the original DOCX with `--fuzzy-crossrefs` to apply the proposed edits
or correct an earlier run. Repeat `--fuzzy-crossrefs-exclude` for any target
you want to leave alone:

```bash
papper convert existing-paper.docx -o converted --fuzzy-crossrefs \
  --fuzzy-crossrefs-exclude fig:2 --fuzzy-crossrefs-exclude eq:4-8
```

Use the report's `key` or `id` as the exclusion value. Excluding a target
skips both its inferred edit and any inferred references to it. Confirmed
sequence numbers and Word bookmark links are still recovered. An exclusion that
matches no candidate stops the conversion before it writes output.

Recovered references reuse existing target labels when possible. For example:

```markdown
![图1‑14 Vulnerability](image.png)
```

can become:

```markdown
![Vulnerability](image.png){#fig:fuzz-1-14 original-number="图1‑14"}
```

The caption prefix and source number are kept in `original-number`; subsequent builds assign their own numbers. A standalone formula such as `$x=y$ (4-43)` can become `$$x=y$$ {#eq:fuzz-4-43}`, with typed references linked to that formula.

Duplicate caption numbers, unknown targets, and mentions without a reference cue remain text. Code, existing links and citations, formulas embedded in prose, multiple formulas in one paragraph, and descriptive trailing labels are not rewritten by this recovery rule. Inspect inferred references after import.

## Language, pagination, and page stories

When Han characters account for at least 60% of the letters and numbers in the body and notes, import adds `lang: zh-CN` to the Markdown header. Empty and picture-only documents receive no automatic language tag.

Supported manual page breaks, section breaks, page-number fields, headers, and footers can also be recovered. When every non-empty heading at a given outline level is centered (either via its style or direct paragraph alignment), import records `alignment: center` for that heading style (`标题 N` in Chinese documents, `Heading N` otherwise) under `papperSettings.docxStyle`. See the [manuscript guide](manuscript-syntax.md#importing-word-documents) for supported options and examples. Word recalculates dynamic fields when updated; import does not calculate page numbers.

Navigation links and table-of-contents bookmarks are cleaned up while retaining their visible text and page numbers.

Leading title sheets separated by section breaks can retain large centered
titles, fonts, estimated gaps from blank lines, and fixed widths on simple
borderless tables. Inspect the `sectionBreak` grid settings and the
`docxBalanceCharacterWidths` option if a title wraps differently. Complex
tables and floating objects may still need manual layout.

Title sheets retain the source document's footer inheritance. Restarting page
numbering in a later section does not move or clear an earlier page counter.

Convert records line spacing from recognized body and bibliography styles.
Repeated captioned tables can also supply spacing for figures, captions, and
table text. A majority must explicitly specify both gaps as zero before
Convert writes a compact style. In a bilingual single-picture layout, a blank
line in the picture cell can supply `paragraphSpacing.after` for just that
occurrence. Rebuild and update fields in Word before comparing pagination.
A unique custom heading per section can supply a dynamic `STYLEREF` header.
Ambiguous custom references keep readable text. When a section inherits the
previous title as a fixed even-page header, check `headerEven` after pagination.

## Review before rebuilding

Check equations that remain images, caption pairing, inferred references, and the order of multi-panel figures. Complex floating layouts, text boxes, columns, tab-stop layouts, and arbitrary Word styles are not guaranteed to survive import.

Keep the original DOCX. Import is a content migration step, not an automatic synchronization mechanism between Word and Markdown. If an older export damaged image links or layouts, reconvert the original Word document rather than treating that Markdown as the only source.
