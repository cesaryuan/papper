"""Exercise Word layout import through public Convert and DOCX rebuilds.

Existing Convert snapshots contain no page stories or explicit pagination. These
cases use a checked-in layout DOCX and targeted generated inputs to protect
layout boundaries, dynamic fields, story resources, and inheritance
by inspecting actual Markdown and reopened DOCX output.
"""

from __future__ import annotations

import os
import shutil
import subprocess
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile

import pytest
import yaml
from docx import Document
from docx.enum.style import WD_STYLE_TYPE
from docx.enum.section import WD_SECTION_START
from docx.enum.text import WD_ALIGN_PARAGRAPH, WD_BREAK
from docx.opc.constants import RELATIONSHIP_TYPE as RT
from docx.opc.packuri import PackURI
from docx.opc.part import Part
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Pt
from lxml import etree

from native_support import ROOT, native_pandoc_executable
from snapshot_utils import assert_snapshot


def add_field(paragraph, instruction: str, result: str, *, simple: bool = False) -> None:
    """Author real Word fields, including instructions split across separate runs."""
    if simple:
        field = OxmlElement("w:fldSimple")
        field.set(qn("w:instr"), instruction)
        run = OxmlElement("w:r")
        text = OxmlElement("w:t")
        text.text = result
        run.append(text)
        field.append(run)
        paragraph._p.append(field)
        return
    for kind in ("begin", "instruction", "separate", "result", "end"):
        run = paragraph.add_run()
        run.bold = True
        if kind == "instruction":
            for chunk in (instruction[:3], instruction[3:]):
                text = OxmlElement("w:instrText")
                text.set(qn("xml:space"), "preserve")
                text.text = chunk
                paragraph.add_run()._r.append(text)
        elif kind == "result":
            run.text = result
        else:
            field = OxmlElement("w:fldChar")
            field.set(qn("w:fldCharType"), kind)
            run._r.append(field)


def run_papper(executable: Path, directory: Path, *arguments: str) -> subprocess.CompletedProcess[str]:
    """Run the real CLI with isolated tool state and surface conversion/build failures."""
    if arguments and arguments[0] == "convert":
        arguments = (*arguments, "--offline", "--zotero-data-dir", str(directory / "zotero"))
    result = subprocess.run(
        [str(executable), *arguments], cwd=directory,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(directory / "home")},
        capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    return result


def test_convert_reuses_direct_formatting_without_changing_style_boundaries(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool,
) -> None:
    """Keep reusable cover and prose styles separate, preserving isolated exceptions and paragraph breaks."""
    document = Document()
    document.styles.add_style("Imported 1", WD_STYLE_TYPE.PARAGRAPH)
    for _ in range(3):
        document.add_paragraph()
    title = document.add_paragraph("Report")
    title.alignment = WD_ALIGN_PARAGRAPH.CENTER
    title.runs[0].font.size = Pt(23)
    table = document.add_table(rows=3, cols=2)
    cells = [cell.paragraphs[0] for row in table.rows for cell in row.cells]
    for index, paragraph in enumerate(cells):
        paragraph.add_run(f"Cell {index}")
    document.add_section(WD_SECTION_START.NEW_PAGE)
    document.add_heading("Chapter", level=1)
    prose = [document.add_paragraph(f"Paragraph {index}") for index in range(8)]
    prose[2].insert_paragraph_before("Unformatted break 1")
    prose[4].insert_paragraph_before("Unformatted break 2")
    prose[6].insert_paragraph_before("Unformatted break 3")
    for paragraph in cells + prose:
        paragraph.alignment = WD_ALIGN_PARAGRAPH.LEFT
        paragraph.paragraph_format.line_spacing = Pt(22)
        paragraph.paragraph_format.space_before = Pt(0)
        paragraph.paragraph_format.space_after = Pt(0)
        run = paragraph.runs[0]
        run.font.name = "Times New Roman"
        run._r.rPr.rFonts.set(qn("w:eastAsia"), "黑体")
        run.font.size = Pt(14)
    document.save(tmp_path / "styles.docx")
    for mode, arguments in [("short", ()), ("full", ("--attribute-names", "full"))]:
        run_papper(rust_executable, tmp_path, "convert", "styles.docx", "-o", mode, *arguments)
        directory = tmp_path / mode
        markdown = (directory / "styles.md").read_text(encoding="utf-8")
        if mode == "short":
            assert_snapshot(
                markdown, ROOT / "tests/snapshot_cases_convert/page_layout/snapshots-content/reused-styles.md",
                update=snapshot_update,
            )
        else:
            assert 'fontSize="23pt"' in markdown and 'column_widths="' in markdown
        run_papper(rust_executable, directory, "build", "docx", "styles.md", "--no-mathtype", "-o", "roundtrip.docx")
        result = Document(directory / "roundtrip.docx")
        restored = [cell.paragraphs[0] for row in result.tables[0].rows for cell in row.cells]
        assert [p.text for p in restored] == [p.text for p in cells]
        assert all(p.runs[0].font.size == Pt(14) and p.paragraph_format.line_spacing == Pt(22) for p in restored)
        assert restored[0].runs[0]._r.rPr.rFonts.get(qn("w:eastAsia")) == "黑体"
        body = [p for p in result.paragraphs if p.text.startswith("Paragraph ")]
        assert [p.text for p in body] == [p.text for p in prose]
        assert {p.style.name for p in body} == {"Imported 2"}
        for i in (1, 2, 3):
            assert not next(p for p in result.paragraphs if p.text == f"Unformatted break {i}").style.name.startswith("Imported ")
        style = body[0].style
        assert style.base_style.name == "Body Text"
        assert style.font.size == Pt(14) and style.paragraph_format.line_spacing == Pt(22)
        assert style.element.rPr.rFonts.get(qn("w:eastAsia")) == "黑体"
        # Auto-generated Imported N styles stay hidden from Word's Styles Gallery by default.
        assert style.element.find(qn("w:qFormat")) is None
        assert style.element.find(qn("w:semiHidden")) is not None
        assert style.element.find(qn("w:unhideWhenUsed")) is None
        assert result.paragraphs[0].runs[0].font.size == Pt(23)

    # When multiple uniform tables share the same cell typography, convert extracts a single
    # Table Text-based style and assigns it via table text-style instead of per-cell Divs.
    multi = Document()
    for _ in range(3):
        multi.add_paragraph()
    heading = multi.add_paragraph("Multi-table Cover")
    heading.alignment = WD_ALIGN_PARAGRAPH.CENTER
    heading.runs[0].font.size = Pt(22)
    for t_index in range(5):
        tbl = multi.add_table(rows=2, cols=2)
        for row_i in range(2):
            for col_i in range(2):
                p = tbl.cell(row_i, col_i).paragraphs[0]
                p.alignment = WD_ALIGN_PARAGRAPH.LEFT
                p.paragraph_format.line_spacing = Pt(22)
                p.paragraph_format.space_before = Pt(0)
                p.paragraph_format.space_after = Pt(0)
                r = p.add_run(f"T{t_index}-{row_i}-{col_i}")
                r.font.name = "Times New Roman"
                r._r.rPr.rFonts.set(qn("w:eastAsia"), "黑体")
                r.font.size = Pt(14)
    multi.add_section(WD_SECTION_START.NEW_PAGE)
    multi.add_heading("Chapter", level=1)
    multi.save(tmp_path / "multi.docx")
    multi_out = tmp_path / "multi_out"
    run_papper(rust_executable, tmp_path, "convert", "multi.docx", "-o", str(multi_out))
    multi_md = (multi_out / "multi.md").read_text(encoding="utf-8")
    assert multi_md.count('text-style="Imported 1"') == 5
    assert 'custom-style="Imported 1"' not in multi_md
    run_papper(rust_executable, multi_out, "build", "docx", "multi.md", "--no-mathtype", "-o", "multi_rebuilt.docx")
    multi_rebuilt = Document(multi_out / "multi_rebuilt.docx")
    cell_style = multi_rebuilt.tables[0].cell(0, 0).paragraphs[0].style
    assert cell_style.name == "Imported 1" and cell_style.base_style.name == "Table Text"
    assert cell_style.font.size == Pt(14) and cell_style.paragraph_format.line_spacing == Pt(22)


def test_convert_cell_alignment_across_merged_rows(tmp_path: Path, rust_executable: Path) -> None:
    """Keep inherited alignments and local exceptions through an editable Markdown round trip."""
    document = Document()
    align = WD_ALIGN_PARAGRAPH
    document.styles["Normal"].paragraph_format.alignment = align.CENTER
    number = document.styles.add_style("Amount", WD_STYLE_TYPE.PARAGRAPH)
    number.paragraph_format.alignment = align.RIGHT
    amount = document.styles.add_style("Revenue", WD_STYLE_TYPE.PARAGRAPH)
    amount.base_style = number
    table = document.add_table(rows=4, cols=3)
    table.cell(0, 0).text = "Group"
    table.cell(0, 1).merge(table.cell(0, 2)).text = "Measurements"
    table.cell(1, 0).merge(table.cell(2, 0)).text = "First"
    table.cell(3, 0).text = "Second"
    for row in range(1, 4):
        table.cell(row, 1).text = f"Item {row}"
        table.cell(row, 1).paragraphs[0].alignment = align.LEFT
        table.cell(row, 2).text = str(row * 10)
        table.cell(row, 2).paragraphs[0].style = amount
    # An exception after a vertical merge must stay in the third column.
    table.cell(2, 2).paragraphs[0].alignment = align.CENTER
    table.cell(3, 1).add_paragraph("Note").alignment = align.RIGHT
    document.save(tmp_path / "cells.docx")
    run_papper(rust_executable, tmp_path, "convert", "cells.docx", "-o", "out")
    run_papper(rust_executable, tmp_path / "out", "build", "docx", "cells.md",
               "--no-mathtype", "-o", "rebuilt.docx")
    rebuilt = Document(tmp_path / "out/rebuilt.docx").tables[0]
    actual = {p.text: p.alignment for row in rebuilt.rows for cell in row.cells for p in cell.paragraphs}
    assert actual == {
        "Group": align.CENTER, "Measurements": align.CENTER,
        "First": align.CENTER, "Second": align.CENTER,
        "Item 1": align.LEFT, "Item 2": align.LEFT, "Item 3": align.LEFT, "Note": align.RIGHT,
        "10": align.RIGHT, "20": align.CENTER, "30": align.RIGHT,
    }


@pytest.mark.parametrize("mode", ["chinese", "english", "export"])
def test_convert_toc_style_differences(tmp_path: Path, rust_executable: Path, mode: str) -> None:
    """Retain inherited directory typography without duplicating matching or exported values."""
    document = Document(ROOT / "pandoc/manuscript-template/reference-doc.docx")
    document._element.body.clear_content()
    document.styles["Heading 1"].font.bold = False
    document.styles["Heading 1"].paragraph_format.alignment = WD_ALIGN_PARAGRAPH.CENTER
    document.styles["toc 1"].font.bold = False
    # The same font can be inherited in Word and explicit in Papper's template.
    second = document.styles["toc 2"]
    second.base_style = document.styles["Normal"]
    second.element.rPr.remove(second.element.rPr.rFonts)
    base = document.styles.add_style("Directory base", WD_STYLE_TYPE.PARAGRAPH)
    base.base_style = document.styles["Normal"]
    base.font.name = "Arial"
    base.element.rPr.rFonts.set(qn("w:eastAsia"), "楷体")
    base.font.size = Pt(10.5)
    base.font.bold = True
    base.paragraph_format.space_before = Pt(3)
    base.paragraph_format.line_spacing = Pt(18)
    third = document.styles["toc 3"]
    third.name = "目录 3"
    third.base_style = base
    third.element.remove(third.element.rPr)
    third.paragraph_format.space_before = None
    third.paragraph_format.space_after = Pt(1.5)
    document.styles["toc 9"].paragraph_format.line_spacing = 1.25
    first = document.add_paragraph(style="toc 1")
    add_field(first, r' TOC \o "1-9" \h ', "第一章")
    end = first.runs[-1]._r
    document.add_paragraph("二级条目", style=second)
    document.add_paragraph("三级条目", style=third)
    document.add_paragraph("九级条目", style="toc 9")._p.append(end)
    document.add_heading("第一章", 1)
    document.add_heading("二级条目", 2)
    document.add_heading("三级条目", 3)
    document.add_heading("九级条目", 9)
    text = "Prose for the directory test. " if mode == "english" else "用于测试目录样式的中文正文。"
    document.add_paragraph(text * 5)
    # Convert can be launched from a project unrelated to the destination.
    (tmp_path / "style.yml").write_text("docxStyle:\n  TOC 2: {fontSize: 17pt}\n", encoding="utf-8")
    options = ("--export-reference-doc", "out.docx") if mode == "export" else ()
    markdown = convert_heading_fixture(document, tmp_path, rust_executable, *options)
    settings = yaml.safe_load(markdown[4:].split("\n---\n", 1)[0])["papperSettings"]
    entries = {k: v for k, v in settings.get("docxStyle", {}).items() if k.startswith("TOC ")}
    if mode == "export":
        assert not entries
    else:
        if mode == "english":
            # English TOC 1 is bold in the bundled reference; Chinese defaults clear bold on 目录 1.
            assert entries.pop("TOC 1") == {"bold": False}
        assert set(entries) == {"TOC 3", "TOC 9"}
        assert entries["TOC 9"] == {"lineSpacing": 1.25}
        assert "    TOC 9: {lineSpacing: 1.25}\n" in markdown
    output = tmp_path / "converted"
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", "rebuilt.docx")
    result = Document(output / "rebuilt.docx")
    if mode != "export":
        for level in (1, 2, 3):
            assert result.styles[f"toc {level}"].base_style.name == "Normal"
    assert result.styles["toc 1"].paragraph_format.alignment != WD_ALIGN_PARAGRAPH.CENTER
    third = result.styles["toc 3"]
    assert third.font.name == "Arial" and third.element.rPr.rFonts.get(qn("w:eastAsia")) == "楷体"
    assert third.font.size == Pt(10.5) and third.font.bold
    assert third.paragraph_format.line_spacing == Pt(18)
    assert third.paragraph_format.space_before == Pt(3)
    assert third.paragraph_format.space_after == Pt(1.5)
    assert result.styles["toc 9"].paragraph_format.line_spacing == 1.25


def test_convert_toc_preserves_cached_entries_only_for_non_word_outputs(tmp_path: Path, rust_executable: Path) -> None:
    """Recover split TOC instructions across paragraphs without stopping at nested page references."""
    document = Document()
    document.add_paragraph("Original contents")
    first = document.add_paragraph()
    add_field(first, r' TOC \o "1-4" \h \z \u ', "First entry ")
    # Move the outer end past the second entry, as in a Word-generated directory.
    end = first.runs[-1]._r
    first._p.remove(end)
    add_field(first, r" PAGEREF _Toc123 \h ", "12")
    last = document.add_paragraph("Last entry 25")
    last._p.append(end)
    # Word often places both the heading and the field inside a content control.
    control = OxmlElement("w:sdt")
    content = OxmlElement("w:sdtContent")
    control.append(content)
    paragraphs = document.paragraphs
    paragraphs[0]._p.addprevious(control)
    for paragraph in paragraphs:
        content.append(paragraph._p)
    document.add_paragraph("Translated contents 30")
    add_field(document.add_paragraph(), r' TOC \c "Custom label" ', "Custom list 35")
    add_field(document.add_paragraph("Inline "), " TOC ", "keep this", simple=True)
    add_field(document.add_paragraph(), " TOC ", "Short list", simple=True)
    document.save(tmp_path / "paper.docx")
    run_papper(rust_executable, tmp_path, "convert", "paper.docx", "-o", ".")
    markdown = (tmp_path / "paper.md").read_text(encoding="utf-8")
    assert 't="toc"' in markdown and 'depth="4"' in markdown and 'title=""' in markdown
    run_papper(rust_executable, tmp_path, "build", "docx", "paper.md", "--no-mathtype", "-o", "out.docx")
    rebuilt = Document(tmp_path / "out.docx")
    fields = [node.text.strip() for node in rebuilt.element.iter(qn("w:instrText"))]
    assert [field for field in fields if field.startswith("TOC")] == [r'TOC \o "1-4" \h \z', r'TOC \o "1-3" \h \z']
    text = "\n".join(p.text for p in rebuilt.paragraphs)
    assert "First entry" not in text and "Last entry" not in text
    assert "Original contents" in text and "Translated contents 30" in text and "Custom list 35" in text
    assert "Inline keep this" in text and "Short list" not in text
    run_papper(rust_executable, tmp_path, "build", "html", "paper.md", "-o", "out.html")
    html = etree.HTML((tmp_path / "out.html").read_bytes(), parser=etree.HTMLParser(encoding="utf-8"))
    body = " ".join(" ".join(html.xpath("//body//text()")).split())
    assert "First entry 12 Last entry 25" in body
    assert "Short list" in body
    assert html.xpath("//strong[contains(normalize-space(.), 'First entry')]")
    assert not html.xpath('//div[@data-t="toc" or @t="toc"]')


def add_outline_numbering(document, chapter_format: str = "%1") -> int:
    """Create a three-level decimal outline for headings in the Word fixture."""
    numbering = document.part.numbering_part.element
    definition = OxmlElement("w:abstractNum")
    definition.set(qn("w:abstractNumId"), "42")
    for index in range(3):
        level = OxmlElement("w:lvl")
        level.set(qn("w:ilvl"), str(index))
        outline_label = chapter_format if index == 0 else ".".join(f"%{i + 1}" for i in range(index + 1))
        for name, value in [("start", "1"), ("numFmt", "decimal"), ("lvlText", outline_label)]:
            prop = OxmlElement(f"w:{name}")
            prop.set(qn("w:val"), value)
            level.append(prop)
        definition.append(level)
    numbering.insert(0, definition)
    return numbering.add_num(42).numId


def test_convert_exports_reference_styles_for_build(tmp_path: Path, rust_executable: Path) -> None:
    """Opt in to an editable reference, then build from its relative YAML path."""
    document = Document()
    # Match Word sources that omit default spacing, even though Papper's
    # reference has a nonzero default after paragraphs.
    default_spacing = document.styles.element.find(
        f"{qn('w:docDefaults')}/{qn('w:pPrDefault')}/{qn('w:pPr')}/{qn('w:spacing')}"
    )
    default_spacing.getparent().remove(default_spacing)
    for level in range(1, 5):
        heading = document.styles[f"Heading {level}"]
        heading.font.size = Pt(24 - level)
        heading.paragraph_format.space_after = Pt(8)
        document.add_heading(f"Level {level}", level)
    body = document.styles.add_style("正文内容", WD_STYLE_TYPE.PARAGRAPH)
    body.base_style = document.styles["Body Text"]
    body.base_style.font.size = Pt(16)
    body.base_style.paragraph_format.space_after = None
    document.styles["Normal"].font.size = Pt(38)
    document.styles["Heading 5"].font.size = Pt(39)
    body.paragraph_format.line_spacing = 1.75
    body.paragraph_format.first_line_indent = Pt(13)
    document.add_paragraph("Manuscript text only", style=body)
    document.add_paragraph("Second body paragraph", style=body)
    document.styles["Header"].paragraph_format.line_spacing = 1.4
    document.sections[0].header.paragraphs[0].text = "Imported header"
    document.styles["Footer"].font.size = Pt(40)
    document.sections[0].even_page_footer.paragraphs[0].text = "Disabled even footer"
    source = tmp_path / "paper.docx"
    document.save(source)

    output = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = output / "paper.md"
    assert "docxReferenceDoc" not in markdown.read_text(encoding="utf-8")
    assert not list(output.rglob("*.docx"))
    result = run_papper(
        rust_executable, tmp_path, "convert", str(source), "-o", str(output),
        "--export-reference-doc", "styles/论文 [字体].docx",
    )
    assert "Body Text <- 正文内容" in result.stdout
    metadata = yaml.safe_load(markdown.read_text(encoding="utf-8")[4:].split("\n---\n", 1)[0])
    assert metadata["papperSettings"]["docxReferenceDoc"] == "../styles/论文 [字体].docx"
    reference = tmp_path / "styles/论文 [字体].docx"
    reference_document = Document(reference)
    bundled = Document(ROOT / "pandoc/manuscript-template/reference-doc.docx")
    for name in ("Normal", "Heading 5", "Footer"):
        assert reference_document.styles[name].font.size == bundled.styles[name].font.size
    assert all("Manuscript text only" not in paragraph.text for paragraph in reference_document.paragraphs)
    assert abs(reference_document.styles["Header"].paragraph_format.line_spacing - 1.4) < 0.01

    # Build outside the Markdown directory. A project stylesheet can add its
    # own override without restoring the bundled font sizes.
    (tmp_path / "style.yml").write_text("docxStyle:\n  Body Text: {fontSize: 17pt}\n", encoding="utf-8")
    rebuilt = tmp_path / "rebuilt.docx"
    run_papper(rust_executable, tmp_path, "build", "docx", str(markdown), "--no-mathtype", "-o", str(rebuilt))
    reopened = Document(rebuilt)
    for level in range(1, 5):
        paragraph = next(p for p in reopened.paragraphs if p.text.endswith(f"Level {level}"))
        assert paragraph.style.font.size.pt == 24 - level
        assert paragraph.style.paragraph_format.space_after.pt == 8
    imported_body = reopened.styles["Body Text"]
    assert reference_document.styles["Body Text"].font.size.pt == 16
    assert imported_body.font.size.pt == 17
    assert imported_body.paragraph_format.first_line_indent.pt == 13
    assert imported_body.paragraph_format.line_spacing == 1.75
    assert imported_body.paragraph_format.space_before == Pt(0)
    assert imported_body.paragraph_format.space_after == Pt(0)
    body_paragraph = next(p for p in reopened.paragraphs if p.text == "Second body paragraph")
    assert body_paragraph.style.name == "Body Text"
    assert reopened.sections[0].header.paragraphs[0].text == "Imported header"

    # The same relative setting also works in style.yml with no Markdown override.
    (tmp_path / "style.yml").write_text('docxReferenceDoc: "styles/论文 [字体].docx"\n', encoding="utf-8")
    style_only = tmp_path / "style-only.docx"
    run_papper(rust_executable, tmp_path, "build", "docx", "--export-reference-doc", str(style_only))
    assert Document(style_only).styles["Heading 1"].font.size.pt == 23


def test_convert_exports_implicitly_used_default_body_style(tmp_path: Path, rust_executable: Path) -> None:
    """A real paragraph with no explicit style still uses Word's default paragraph style."""
    document = Document()
    normal = document.styles["Normal"]
    normal.font.size = Pt(15)
    normal.paragraph_format.line_spacing = 1.8
    document.styles["Body Text"].font.size = Pt(30)
    document.add_paragraph("Plain prose uses the default paragraph style.")
    source = tmp_path / "plain.docx"
    document.save(source)
    reference = tmp_path / "ref.docx"
    run_papper(rust_executable, tmp_path, "convert", str(source), "--export-reference-doc", str(reference))
    reopened = Document(reference)
    assert reopened.styles["Normal"].font.size.pt == 15
    assert reopened.styles["Body Text"].font.size.pt == 15
    assert abs(reopened.styles["Body Text"].paragraph_format.line_spacing - 1.8) < 0.01


def test_convert_page_settings_and_chapter_header(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool,
) -> None:
    """Rebuild section layout, real chapter numbering, and a chapter-linked page header."""
    document = Document()
    document.settings.odd_and_even_pages_header_footer = True
    first = document.sections[0]
    first.top_margin, first.left_margin = 2098 * 635, 1701 * 635
    first.header_distance = 1531 * 635
    chapter = add_outline_numbering(document, "第 %1 章")
    add_numbered_heading(document, "绪论", 1, chapter)
    add_numbered_heading(document, "背景", 2, chapter)
    document.add_paragraph("First section")
    second = document.add_section(WD_SECTION_START.NEW_PAGE)
    second.top_margin = 2155 * 635
    lines = OxmlElement("w:lnNumType")
    lines.set(qn("w:countBy"), "1")
    lines.set(qn("w:restart"), "newSection")
    second._sectPr.append(lines)
    second.even_page_header.is_linked_to_previous = False
    header = second.even_page_header.paragraphs[0]
    add_field(header, r'STYLEREF "Heading 1" \n \* MERGEFORMAT', "第 2 章")
    header.add_run(" ")
    add_field(header, r'STYLEREF "自定义样式" \* MERGEFORMAT', "自定义标题")
    add_numbered_heading(document, "方法", 1, chapter)
    third = document.add_section(WD_SECTION_START.NEW_PAGE)
    third.top_margin = 2098 * 635
    third._sectPr.remove(third._sectPr.find(qn("w:lnNumType")))
    document.add_paragraph("Third section")

    markdown = convert_heading_fixture(document, tmp_path, rust_executable)
    metadata = yaml.safe_load(markdown[4:].split("\n---\n", 1)[0])
    assert metadata["papperSettings"]["docxShowLineNumbers"] is False
    assert metadata["papperSettings"]["docxPageMargins"]["top"] == "104.9pt"
    section_directives = [line for line in markdown.splitlines() if line.startswith('[]{t="sectionBreak"')]
    assert_snapshot(
        "\n".join(section_directives) + "\n",
        ROOT / "tests/snapshot_cases_convert/page_layout/snapshots-content/chapter-sections.md",
        update=snapshot_update,
    )
    output = tmp_path / "converted"
    rebuilt = output / "rebuilt.docx"
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", str(rebuilt))
    reopened = Document(rebuilt)
    assert [section.top_margin.twips for section in reopened.sections] == [2098, 2155, 2098]
    assert all(section.left_margin.twips == 1701 and section.header_distance.twips == 1531
               for section in reopened.sections)
    assert [None if (lines := s._sectPr.find(qn("w:lnNumType"))) is None else lines.get(qn("w:restart"))
            for s in reopened.sections] == [None, "newSection", None]
    header = reopened.sections[1].even_page_header
    assert header.paragraphs[0].text == "第 2 章 自定义标题"
    assert [field.text for field in header._element.iter(qn("w:instrText"))] == [r"STYLEREF 1 \n \* MERGEFORMAT"]
    numbering = reopened.part.numbering_part.element
    number_id = reopened.paragraphs[0]._p.pPr.numPr.numId.val
    instance = next(num for num in numbering.findall(qn("w:num")) if num.get(qn("w:numId")) == str(number_id))
    abstract_id = instance.find(qn("w:abstractNumId")).get(qn("w:val"))
    outline = next(num for num in numbering.findall(qn("w:abstractNum")) if num.get(qn("w:abstractNumId")) == abstract_id)
    assert [level.find(qn("w:lvlText")).get(qn("w:val")) for level in outline.findall(qn("w:lvl"))[:2]] == [
        "第 %1 章", "%1.%2",
    ]


def add_numbered_heading(document, title: str, level: int, number_id: int):
    """Attach an outline level to an actual Word heading paragraph."""
    heading = document.add_heading(title, level)
    properties = heading._p.get_or_add_pPr().get_or_add_numPr()
    properties.get_or_add_numId().val = number_id
    properties.get_or_add_ilvl().val = level - 1
    return heading


def add_bookmark(paragraph, name: str, bookmark_id: int) -> None:
    """Bookmark the text run so REF fields can point to this Word paragraph."""
    start, end = OxmlElement("w:bookmarkStart"), OxmlElement("w:bookmarkEnd")
    start.set(qn("w:name"), name)
    start.set(qn("w:id"), str(bookmark_id))
    end.set(qn("w:id"), str(bookmark_id))
    run = paragraph.runs[0]._r
    run.addprevious(start)
    run.addnext(end)


def convert_heading_fixture(document, tmp_path: Path, executable: Path, *options: str) -> str:
    """Import a generated Word document through the public Convert command."""
    source = tmp_path / "headings.docx"
    document.save(source)
    output = tmp_path / "converted"
    run_papper(executable, tmp_path, "convert", str(source), "-o", str(output), *options)
    return (output / "headings.md").read_text(encoding="utf-8")


def test_convert_title_sheet_and_prose_spacing(tmp_path: Path, rust_executable: Path) -> None:
    """A title sheet keeps its blank space and narrow columns without reformatting later prose."""
    document = Document()
    grid = document.sections[0]._sectPr.find(qn("w:docGrid"))
    grid.set(qn("w:type"), "linesAndChars")
    grid.set(qn("w:linePitch"), "380")
    grid.set(qn("w:charSpace"), "-2048")
    compat = document.settings.element.find(qn("w:compat"))
    compat.append(OxmlElement("w:balanceSingleByteDoubleByteWidth"))
    title = document.styles.add_style("Large title", WD_STYLE_TYPE.PARAGRAPH)
    title.font.size = Pt(22)
    title.paragraph_format.alignment = WD_ALIGN_PARAGRAPH.CENTER
    for _ in range(3):
        document.add_paragraph()
    document.add_paragraph("Research report", style=title)
    table = document.add_table(rows=1, cols=2)
    table.columns[0].width = Pt(92)
    table.columns[1].width = Pt(161)
    table.cell(0, 0).text = "Candidate"
    table.cell(0, 1).text = "Example"
    section = document.add_section(WD_SECTION_START.NEW_PAGE)
    section._sectPr.remove(section._sectPr.find(qn("w:docGrid")))
    document.add_heading("Introduction", level=1)
    prose = document.styles.add_style("正文内容", WD_STYLE_TYPE.PARAGRAPH)
    prose.base_style = document.styles["Body Text"]
    prose.base_style.paragraph_format.line_spacing = 1.25
    document.add_paragraph("Prose after the title sheet.", style=prose)
    document.add_paragraph("Second paragraph.", style=prose)
    bib = document.styles.add_style("Bibliography", WD_STYLE_TYPE.PARAGRAPH)
    bib.paragraph_format.line_spacing = 1.2
    document.add_paragraph("A reference", style=bib)
    convert_heading_fixture(document, tmp_path, rust_executable)
    output = tmp_path / "converted"
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", "rebuilt.docx")
    rebuilt = Document(output / "rebuilt.docx")
    title_p = next(p for p in rebuilt.paragraphs if p.text == "Research report")
    assert title_p.runs[0].font.size == Pt(22)
    assert title_p.alignment == WD_ALIGN_PARAGRAPH.CENTER
    assert title_p.paragraph_format.space_before >= Pt(57)
    assert [c.width for c in rebuilt.tables[0].columns] == [Pt(92), Pt(161)]
    assert rebuilt.tables[0].cell(0, 1).text == "Example"
    assert rebuilt.tables[0].style.name == "TableNoBorder"
    first, second = (s._sectPr.find(qn("w:docGrid")) for s in rebuilt.sections)
    assert first.get(qn("w:charSpace")) == "-2048" and first.get(qn("w:linePitch")) == "380"
    assert second.get(qn("w:type")) == "default"
    assert rebuilt.settings.element.find(f"{qn('w:compat')}/{qn('w:balanceSingleByteDoubleByteWidth')}") is not None
    assert rebuilt.styles["Body Text"].paragraph_format.line_spacing == 1.25
    assert rebuilt.styles["Bibliography"].paragraph_format.line_spacing == 1.2


@pytest.mark.parametrize("explicit_zero", [False, True])
def test_convert_figure_and_table_gaps(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool, explicit_zero: bool,
) -> None:
    """Only explicit zero spacing compacts tables. A blank line belongs to one image occurrence."""
    document = Document()
    defaults = document.styles.element.find(
        f"{qn('w:docDefaults')}/{qn('w:pPrDefault')}/{qn('w:pPr')}/{qn('w:spacing')}"
    )
    defaults.getparent().remove(defaults)
    if explicit_zero:
        normal = document.styles["Normal"].paragraph_format
        normal.space_before = normal.space_after = Pt(0)
    for number in (1, 2):
        table = document.add_table(rows=3, cols=1)
        cell = table.cell(0, 0)
        cell.paragraphs[0].add_run().add_picture(
            str(ROOT / "tests/snapshot_cases/image_crops/colors.png"), width=Pt(90),
        )
        if number == 1:
            cell.add_paragraph().paragraph_format.line_spacing = Pt(12)
        table.cell(1, 0).text = f"图 {number} 对照"
        table.cell(2, 0).text = f"Fig. {number} Comparison"
        document.add_paragraph(f"表 {number} 结果")
        document.add_table(rows=1, cols=1).cell(0, 0).text = "Results"
    markdown = convert_heading_fixture(document, tmp_path, rust_executable)
    output = tmp_path / "converted"
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", "rebuilt.docx")
    rebuilt = Document(output / "rebuilt.docx")
    reference = Document(ROOT / "pandoc/manuscript-template/reference-doc.docx")
    for name in ("Image Caption", "Table Caption", "Table Text"):
        fmt = rebuilt.styles[name].paragraph_format
        original = reference.styles[name].paragraph_format
        expected = (0, 0) if explicit_zero else (original.space_before or 0, original.space_after or 0)
        assert (fmt.space_before or 0, fmt.space_after or 0) == expected
    first, second = [p for p in rebuilt.paragraphs if p._p.xpath(".//w:drawing")]
    assert first.paragraph_format.space_after == Pt(12)
    assert second.paragraph_format.space_after is None
    if not explicit_zero:
        images = "\n".join(line for line in markdown.splitlines() if "](media/" in line)
        assert_snapshot(
            images + "\n", ROOT / "tests/snapshot_cases_convert/page_layout/snapshots-content/figure_spacing.md",
            update=snapshot_update,
        )


@pytest.mark.parametrize("label", ["", "Archive "])
def test_convert_inherited_even_footer_on_title_sheets(
    tmp_path: Path, rust_executable: Path, label: str,
) -> None:
    """Retain the original even-page footer across title sheets and a numbering restart."""
    document = Document()
    document.settings.odd_and_even_pages_header_footer = True
    first = document.sections[0]
    first.footer.paragraphs[0].text = ""
    even = first.even_page_footer.paragraphs[0]
    even.add_run(label + "- ")
    add_field(even, r" PAGE \* MERGEFORMAT ", "118")
    even.add_run(" -")
    for i in range(2):
        if i:
            document.add_section(WD_SECTION_START.NEW_PAGE)
        for _ in range(3):
            document.add_paragraph()
        title = document.add_paragraph()
        title.alignment = WD_ALIGN_PARAGRAPH.CENTER
        title.add_run(f"Cover {i + 1}").font.size = Pt(24)
    front = document.add_section(WD_SECTION_START.NEW_PAGE)
    numbering = OxmlElement("w:pgNumType")
    numbering.set(qn("w:start"), "1")
    numbering.set(qn("w:fmt"), "upperRoman")
    front._sectPr.append(numbering)
    front.footer.is_linked_to_previous = False
    footer = front.footer.paragraphs[0]
    footer.add_run("- ")
    add_field(footer, " PAGE ", "I")
    footer.add_run(" -")
    document.add_heading("Abstract", 1)
    convert_heading_fixture(document, tmp_path, rust_executable)
    output = tmp_path / "converted"
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", "rebuilt.docx")
    rebuilt = Document(output / "rebuilt.docx")
    cover, inner, abstract = rebuilt.sections
    assert rebuilt.settings.odd_and_even_pages_header_footer
    for section in (inner, abstract):
        assert section.even_page_footer.is_linked_to_previous
    for footer, prefix in [(cover.even_page_footer, label), (abstract.footer, "")]:
        assert footer.paragraphs[0].text == prefix + "- 1 -"
        assert [f.text.strip() for f in footer._element.iter(qn("w:instrText"))] == ["PAGE"]


def test_convert_visio_with_shared_preview(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool,
) -> None:
    """Keep the editable package only on its owning picture, including after a media collision."""
    document = Document()
    preview = str(ROOT / "template/examples/images/single-figure-example.png")
    picture = document.add_picture(preview, width=Pt(90))
    rid = picture._inline.xpath(".//a:blip")[0].get(qn("r:embed"))
    data = BytesIO()
    with ZipFile(data, "w") as package:
        package.writestr("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                         '<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/></Types>')
        package.writestr("visio/document.xml", '<VisioDocument xmlns="http://schemas.microsoft.com/office/visio/2012/main"/>')
        package.writestr("visio/pages/pages.xml", """
            <Pages xmlns="http://schemas.microsoft.com/office/visio/2012/main">
              <Page ID="0"><PageSheet>
                <Cell N="PageWidth" V="10"/><Cell N="PageHeight" V="5"/>
                <Cell N="PageScale" V="1"/><Cell N="DrawingScale" V="2"/>
              </PageSheet></Page>
            </Pages>""")
    drawing = Part(PackURI("/word/embeddings/sketch.vsdx"), "application/vnd.ms-visio.drawing", data.getvalue())
    oid = document.part.relate_to(drawing, RT.PACKAGE)
    run = document.add_paragraph().add_run()
    run._r.append(etree.fromstring(f"""
        <w:object xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                  xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"
                  xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                  w:dxaOrig="7201" w:dyaOrig="3600">
          <v:shape id="diagram" style="width:90pt;height:45pt"><v:imagedata r:id="{rid}"/></v:shape>
          <o:OLEObject Type="Embed" ProgID="Visio.Drawing.15" ShapeID="diagram" r:id="{oid}"/>
        </w:object>"""))
    output = tmp_path / "converted"
    existing = output / "media/image1.vsdx"
    existing.parent.mkdir(parents=True)
    existing.write_bytes(b"previously edited drawing")
    markdown = convert_heading_fixture(document, tmp_path, rust_executable)
    assert existing.read_bytes() == b"previously edited drawing"
    source, = existing.parent.glob("image1-*.vsdx")
    assert source.read_bytes() == data.getvalue()
    # The ZIP timestamps vary. Keep the actual Markdown syntax visible in the snapshot.
    images = "\n".join(line for line in markdown.splitlines() if "](media/" in line)
    assert_snapshot(
        images.replace(source.name, "drawing.vsdx") + "\n",
        ROOT / "tests/snapshot_cases_convert/page_layout/snapshots-content/visio.md",
        update=snapshot_update,
    )
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", "out.docx")
    result = Document(output / "out.docx")
    assert len(result.inline_shapes) == 1
    obj, = result.element.iter(qn("w:object"))
    # Word recalculates scale from both sizes when it refreshes the embedded drawing.
    assert (obj.get(qn("w:dxaOrig")), obj.get(qn("w:dyaOrig"))) == ("7201", "3600")
    assert obj.find("{urn:schemas-microsoft-com:vml}shape").get("style") == "width:90pt;height:45pt"
    ole = obj.find("{urn:schemas-microsoft-com:office:office}OLEObject")
    assert ole.get("ProgID") == "Visio.Drawing.15"
    relation = result.part.rels[ole.get(qn("r:id"))]
    assert relation.reltype == RT.PACKAGE and relation.target_part.blob == data.getvalue()
    # Reuse the same package at a smaller size and in the older, display-only syntax.
    resized = images.splitlines()[-1].replace('width="90pt"', 'width="72pt"').replace('height="45pt"', 'height="36pt"')
    legacy = f'![](media/image1.png "Layout: A"){{visio="media/{source.name}" width="90pt" height="45pt"}}'
    (output / "edited.md").write_text(f"{resized}\n\n{legacy}\n", encoding="utf-8")
    run_papper(rust_executable, output, "build", "docx", "edited.md", "--no-mathtype", "-o", "edited.docx")
    edited, estimated = Document(output / "edited.docx").element.iter(qn("w:object"))
    assert (edited.get(qn("w:dxaOrig")), edited.get(qn("w:dyaOrig"))) == ("7201", "3600")
    assert edited.find("{urn:schemas-microsoft-com:vml}shape").get("style") == "width:72pt;height:36pt"
    assert int(estimated.get(qn("w:dxaOrig"))) / 20 == pytest.approx(360, abs=3)
    assert int(estimated.get(qn("w:dyaOrig"))) / 20 == pytest.approx(180, abs=3)
    assert estimated.find(".//{urn:schemas-microsoft-com:vml}imagedata").get(
        "{urn:schemas-microsoft-com:office:office}title"
    ) == "Layout: A"
    source.unlink()
    run_papper(rust_executable, output, "build", "docx", "headings.md", "--no-mathtype", "-o", "fallback.docx")
    assert len(Document(output / "fallback.docx").inline_shapes) == 2


def render_heading_references(markdown: str):
    """Resolve the converted Markdown and expose the rendered link text and targets."""
    pandoc = native_pandoc_executable()
    assert pandoc is not None
    resolved = subprocess.run(
        [str(pandoc), "--from=markdown", "--to=html", "--filter=pandoc-crossref",
         "-M", "numberSections=true", "-M", "linkReferences=true"],
        input=markdown, capture_output=True, text=True, encoding="utf-8", timeout=30,
    )
    assert resolved.returncode == 0, resolved.stderr
    return etree.HTML(resolved.stdout)


def test_convert_numbered_heading_references(tmp_path: Path, rust_executable: Path) -> None:
    """Recover forward REF fields and keep their destinations and displayed wrappers after renumbering."""
    document = Document()
    reference = document.add_paragraph("参见")
    add_field(reference, r"REF _RefMethods \r \h", "5.4.2")
    reference.add_run("节。")
    chapter_ref = document.add_paragraph("另见 ")
    add_field(chapter_ref, r'REF "_RefChapter" \n \h \* MERGEFORMAT', "第 5 章", simple=True)
    heading_text = document.add_paragraph("标题 ")
    add_field(heading_text, r"REF _RefMethods \h", "实桥算例")
    local_number = document.add_paragraph("末级编号 ")
    add_field(local_number, r"REF _RefMethods \n \h", "2")
    page = document.add_paragraph("页码 ")
    add_field(page, r"PAGEREF _RefMethods \h", "104")
    document.add_paragraph("旧稿第5章的原文。")
    number_id = add_outline_numbering(document)
    add_bookmark(add_numbered_heading(document, "案例", 1, number_id), "_RefChapter", 1)
    add_numbered_heading(document, "实验", 2, number_id)
    add_bookmark(add_numbered_heading(document, "实桥算例", 3, number_id), "_RefMethods", 2)
    markdown = convert_heading_fixture(document, tmp_path, rust_executable)
    assert "[-@sec:实桥算例]" in markdown
    assert "第 [-@sec:案例] 章" in markdown
    assert "[**实桥算例**](#sec:实桥算例)" in markdown
    assert "[**2**](#sec:实桥算例)" in markdown
    assert "[**104**](#sec:实桥算例)" in markdown
    assert "旧稿第5章的原文。" in markdown

    renumbered = markdown.replace("# 案例", "# 新增章节\n\n# 案例", 1)
    html = render_heading_references(renumbered)
    assert ["".join(a.itertext()) for a in html.xpath('//a[@href="#sec:实桥算例"]')] == ["2.1.1", "实桥算例", "2", "104"]
    assert ["".join(a.itertext()) for a in html.xpath('//a[@href="#sec:案例"]')] == ["2"]


@pytest.mark.parametrize("native", [True, False])
def test_convert_word_numbering_round_trip(tmp_path: Path, rust_executable: Path, native: bool) -> None:
    """Keep Word numbers in sequence when only one equation has a REF bookmark."""
    document = Document()
    numbering = add_outline_numbering(document)
    add_numbered_heading(document, "第一章的研究内容", 1, numbering)
    add_numbered_heading(document, "测试方法", 2, numbering)
    add_bookmark(add_numbered_heading(document, "案例分析", 3, numbering), "_RefCase", 1)
    reference = document.add_paragraph("根据式")
    add_field(reference, r"REF _RefLoss \h", "(1‑2)")
    reference.add_run("计算，参见")
    add_field(reference, r"REF _RefCase \r \h", "1.1.1")
    reference.add_run("节。")
    reference = document.add_paragraph("见式（")
    add_field(reference, r"REF _RefLoss \h", "1‑2")
    reference.add_run("），亦见 Eq. ")
    add_field(reference, r"REF _RefLoss \h", "(1‑2)")
    reference.add_run("。")
    for ordinal in (1, 2):
        paragraph = document.add_paragraph()
        math = OxmlElement("m:oMath")
        run = OxmlElement("m:r")
        text = OxmlElement("m:t")
        text.text = f"x={ordinal}"
        run.append(text)
        math.append(run)
        paragraph._p.append(math)
        paragraph.add_run(" (1‑")
        add_field(paragraph, r"SEQ Equation \* ARABIC \s 1", str(ordinal), simple=ordinal == 1)
        paragraph.add_run(")")
        if ordinal == 2:
            add_bookmark(paragraph, "_RefLoss", 2)
    document.add_picture(str(ROOT / "template/examples/images/single-figure-example.png"))
    caption = document.add_paragraph("图 1‑")
    add_field(caption, r"SEQ 图 \* ARABIC \s 1", "1")
    caption.add_run(" 测试插图")
    caption = document.add_paragraph("表 1‑")
    add_field(caption, r"SEQ 表 \* ARABIC \s 1", "1", simple=True)
    caption.add_run(" 测试数据")
    document.add_table(rows=2, cols=2).cell(0, 0).text = "样本"
    document.add_paragraph("手写文字如图1-1所示，保留原文。")
    markdown = convert_heading_fixture(document, tmp_path, rust_executable)
    output = tmp_path / "converted"
    assert "手写文字如图1-1所示" in markdown
    assert 'original-number="图 1‑1"' in markdown and 'original-number="表 1‑1"' in markdown
    (output / "style.yml").write_text(f"docxNativeCrossref: {str(native).lower()}\n", encoding="utf-8")
    run_papper(rust_executable, output, "build", "docx", "headings.md", "-o", "rebuilt.docx")
    result = Document(output / "rebuilt.docx")
    paragraphs = ["".join(t.text or "" for t in p.iter(qn("w:t"))) for p in result._element.iter(qn("w:p"))]
    assert "根据式(1-2)计算，参见1.1.1节。" in paragraphs
    assert "见式（1-2），亦见 Eq. (1-2)。" in paragraphs
    assert "图 1-1 测试插图" in paragraphs and "表 1-1 测试数据" in paragraphs
    codes = [t.text.strip() for t in result._element.iter(qn("w:instrText"))]
    assert sum(code.startswith("SEQ Equation ") for code in codes) == (2 if native else 0)
    assert sum(code.startswith("REF ") for code in codes) == (4 if native else 0)


def test_convert_refs_distinguish_duplicate_heading_titles(tmp_path: Path, rust_executable: Path) -> None:
    """Resolve same-named headings by bookmark and group aliases under one destination."""
    document = Document()
    number_id = add_outline_numbering(document)
    forward = document.add_paragraph("Forward ")
    add_field(forward, r"REF _RefSecond \w \h \t", "7.1.", simple=True)
    add_numbered_heading(document, "First chapter", 1, number_id)
    first = add_numbered_heading(document, "Methods", 2, number_id)
    add_bookmark(first, "_RefFirst", 1)
    add_bookmark(first, "_RefFirstAlias", 2)
    add_numbered_heading(document, "Second chapter", 1, number_id)
    second = add_numbered_heading(document, "Methods", 2, number_id)
    add_bookmark(second, "_RefSecond", 3)
    backward = document.add_paragraph("Backward ")
    add_field(backward, r"REF _RefFirst \r \h", "6.1")
    backward.add_run(" and ")
    add_field(backward, r"REF _RefFirstAlias \w \h", "6.1")
    backward.add_run(" or ")
    add_field(backward, r"REF _RefFirstAlias \h", "Methods")

    html = render_heading_references(convert_heading_fixture(document, tmp_path, rust_executable))
    first_id, second_id = html.xpath('//h2[contains(., "Methods")]/@id')
    assert first_id != second_id
    forward_paragraph = html.xpath('//p[starts-with(., "Forward")]')[0]
    assert "".join(forward_paragraph.itertext()) == "Forward 2.1."
    assert forward_paragraph.xpath('./a/@href') == [f"#{second_id}"]
    backward_links = html.xpath('//p[starts-with(., "Backward")]//a')
    assert [(a.get("href"), "".join(a.itertext())) for a in backward_links] == [
        (f"#{first_id}", "1.1"), (f"#{first_id}", "1.1"), (f"#{first_id}", "Methods"),
    ]


def test_convert_heading_refs_keep_unsupported_word_results(tmp_path: Path, rust_executable: Path) -> None:
    """Keep cached text for unsupported fields even alongside a recovered heading reference."""
    document = Document()
    number_id = add_outline_numbering(document)
    add_bookmark(add_numbered_heading(document, "Methods", 1, number_id), "_RefMethods", 1)
    add_bookmark(document.add_heading("Preface", 1), "_RefPreface", 2)
    add_bookmark(document.add_paragraph("Ordinary paragraph"), "_RefOrdinary", 3)
    cases = [
        ("Numbered", r"REF _RefMethods \w \h", "9", "1"),
        ("Relative", r"REF _RefMethods \r \p \h", "9 above", "9 above"),
        ("Unnumbered", r"REF _RefPreface \r \h", "8", "8"),
        ("Nonheading", r"REF _RefOrdinary \r \h", "7", "7"),
        ("Roman", r"REF _RefMethods \n \h", "IX", "IX"),
    ]
    for label, instruction, cached, _ in cases:
        add_field(document.add_paragraph(label + " "), instruction, cached)

    markdown = convert_heading_fixture(document, tmp_path, rust_executable, "--fuzzy-crossrefs")
    html = render_heading_references(markdown)
    for label, _, _, expected in cases:
        paragraph = html.xpath('//p[starts-with(., $label)]', label=label + " ")[0]
        assert "".join(paragraph.itertext()) == f"{label} {expected}"
    methods_id = html.xpath('//h1[contains(., "Methods")]/@id')[0]
    preface_id = html.xpath('//h1[.="Preface"]/@id')[0]
    ordinary_id = html.xpath('//p[.="Ordinary paragraph"]/span/@id')[0]
    for label, target_id in [
        ("Numbered", methods_id), ("Relative", methods_id), ("Unnumbered", preface_id),
        ("Nonheading", ordinary_id), ("Roman", methods_id),
    ]:
        assert html.xpath('//p[starts-with(., $label)]//a/@href', label=label + " ") == [f"#{target_id}"]


def test_convert_paragraph_bottom_borders(tmp_path: Path, rust_executable: Path) -> None:
    """Keep Word borders on body and even-header paragraphs through a Convert/Build round trip."""
    document = Document()
    document.settings.odd_and_even_pages_header_footer = True
    body = document.add_paragraph("Bordered body paragraph")
    header = document.sections[0].even_page_header.paragraphs[0]
    header.add_run("Even-page heading: ")
    add_field(header, " STYLEREF 1 ", "Sample section", simple=True)
    cases = [
        (body, "dashed", "6", "305F80", "4"),
        (header, "thinThickSmallGap", "24", "auto", "1"),
    ]
    for paragraph, style, size, color, space in cases:
        group, bottom = OxmlElement("w:pBdr"), OxmlElement("w:bottom")
        for name, value in [("val", style), ("sz", size), ("color", color), ("space", space)]:
            bottom.set(qn(f"w:{name}"), value)
        group.append(bottom)
        paragraph._p.get_or_add_pPr().append(group)
    document.add_paragraph("Unbordered body paragraph")
    source = tmp_path / "borders.docx"
    document.save(source)
    output = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = (output / "borders.md").read_text(encoding="utf-8")
    assert markdown.count("border-bottom=") == 2
    assert "------------------------------------------------------------------------" not in markdown

    rebuilt = output / "rebuilt.docx"
    run_papper(rust_executable, output, "build", "docx", "borders.md", "--no-mathtype", "-o", str(rebuilt))
    reopened = Document(rebuilt)
    even_header = reopened.sections[0].even_page_header
    for paragraphs, (original, style, size, color, space) in zip(
        [reopened.paragraphs, even_header.paragraphs], cases, strict=True,
    ):
        paragraph = next(p for p in paragraphs if p.text.startswith(original.runs[0].text))
        bottom = paragraph._p.find(f".//{qn('w:bottom')}")
        assert bottom is not None
        assert tuple(bottom.get(qn(f"w:{key}")) for key in ("val", "sz", "color", "space")) == (style, size, color, space)
    assert [field.text for field in even_header._element.iter(qn("w:instrText"))] == ["STYLEREF 1"]
    control = next(p for p in reopened.paragraphs if p.text == "Unbordered body paragraph")
    assert control._p.find(f".//{qn('w:bottom')}") is None


def test_convert_layout_snapshot_and_rebuild(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool,
) -> None:
    """Protect section order, first/even inheritance, dynamic fields, and story media on rebuild."""
    source = ROOT / "tests/snapshot_cases_convert/page_layout/layout.docx"
    original = source.read_bytes()
    with ZipFile(source) as archive:
        source_logo = archive.read("word/media/image1.png")
    output = tmp_path / "converted"
    (output / "media").mkdir(parents=True)
    existing = output / "media/image1.png"
    existing.write_bytes(b"previous imported image")
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = (output / "layout.md").read_text(encoding="utf-8")
    assert source.read_bytes() == original
    assert existing.read_bytes() == b"previous imported image"
    assert "PAPPERLAYOUT" not in markdown and "papper-convert-layout" not in markdown
    assert markdown.count("Layout specimen") == 1
    assert_snapshot(
        markdown, ROOT / "tests/snapshot_cases_convert/page_layout/snapshots-content/layout.md",
        update=snapshot_update,
    )
    rebuilt = output / "rebuilt.docx"
    run_papper(rust_executable, output, "build", "docx", "layout.md", "--no-mathtype", "-o", str(rebuilt))
    reopened = Document(rebuilt)
    assert len(reopened.sections) == 5, "Initial settings must not create an extra empty section"
    assert [section.start_type for section in reopened.sections[1:]] == [
        WD_SECTION_START.CONTINUOUS, WD_SECTION_START.ODD_PAGE,
        WD_SECTION_START.EVEN_PAGE, WD_SECTION_START.NEW_PAGE,
    ]
    assert [section.different_first_page_header_footer for section in reopened.sections] == [True, False, True, False, False]
    assert reopened.settings.odd_and_even_pages_header_footer
    first, second, third, fourth, fifth = reopened.sections
    assert first.header.paragraphs[0].text == 'Header "quoted" & italic Project'
    assert first.header.paragraphs[0].alignment == WD_ALIGN_PARAGRAPH.RIGHT
    assert first.header.tables[0].cell(1, 1).text == "Draft"
    assert any(paragraph.text == "Chapter: Chapter 4" for paragraph in first.header.paragraphs)
    assert [node.text for node in first.header._element.iter(qn("w:instrText"))] == ["STYLEREF 1"]
    assert list(first.header._element.iter(qn("m:oMath")))
    assert first.footer.paragraphs[0].text == "Page I of 12"
    assert first.first_page_header.paragraphs[0].text == third.first_page_header.paragraphs[0].text == "Opening header"
    assert first.first_page_footer.paragraphs[0].text == ""
    assert second.footer.paragraphs[0].text == third.footer.paragraphs[0].text == ""
    assert second.even_page_footer.paragraphs[0].text == "Even footer"
    assert third.header.paragraphs[0].text == "New normal header"
    assert fourth.header.paragraphs[0].text == fourth.even_page_header.paragraphs[0].text == ""
    assert fifth.footer.paragraphs[0].text == "Final - a"
    assert second._sectPr.find(qn("w:pgNumType")).get(qn("w:start")) == "3"
    assert third._sectPr.find(qn("w:pgNumType")).get(qn("w:start")) is None
    assert third.header_distance.pt == 40 and third.footer_distance.pt == 24
    assert sum(node.get(qn("w:type")) == "page" for node in reopened.element.iter(qn("w:br"))) == 2
    assert [field.text for field in first.footer._element.iter(qn("w:instrText"))] == [
        r" PAGE \* ROMAN ", "NUMPAGES",
    ]
    assert [field.text for field in reopened.element.iter(qn("w:instrText"))] == [
        " PAGE ", " PAGE ",
    ]
    with ZipFile(rebuilt) as archive:
        assert any(archive.read(name) == source_logo
                   for name in archive.namelist() if name.startswith("word/media/"))
        assert "Opening header" not in reopened.element.xml
        assert any(b"https://example.org/paper?draft=1&amp;view=full" in archive.read(name)
                   for name in archive.namelist() if name.startswith("word/_rels/header"))


@pytest.mark.parametrize("format_name", ["upperRoman", "decimal"])
def test_convert_inherited_page_field_format(
    tmp_path: Path, rust_executable: Path, format_name: str,
) -> None:
    """Preserve both inherited footer fields and the section numbering used by the TOC."""
    document = Document()
    first = document.sections[0]
    first.footer.paragraphs[0].alignment = WD_ALIGN_PARAGRAPH.CENTER
    add_field(first.footer.paragraphs[0], " PAGE ", "1", simple=True)
    # Inactive first/even stories must not enable layout modes during import.
    first.first_page_header.paragraphs[0].text = "Dormant first"
    first.even_page_header.paragraphs[0].text = "Dormant even"
    document.add_paragraph("Initial")
    second = document.add_section(WD_SECTION_START.NEW_PAGE)
    number = OxmlElement("w:pgNumType")
    number.set(qn("w:fmt"), format_name)
    second._sectPr.append(number)
    document.add_paragraph("Following")
    # Keep a field override even when it matches the section's current numbering.
    add_field(document.add_paragraph("Explicit "), r" PAGE \* ROMAN ", "I")
    add_field(document.add_paragraph("Inherited "), r" PAGE \* MERGEFORMAT ", "1")
    # A section with only a restart returns to decimal, even after Roman front matter.
    third = document.add_section(WD_SECTION_START.NEW_PAGE)
    restart = third._sectPr.find(qn("w:pgNumType"))
    del restart.attrib[qn("w:fmt")]
    restart.set(qn("w:start"), "1")
    document.add_paragraph("Main text")
    source = tmp_path / "inherited.docx"
    document.save(source)
    output = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = (output / "inherited.md").read_text(encoding="utf-8")
    assert "Dormant" not in markdown
    assert 'Explicit **[]{t="pageNum" format="upperRoman"}**' in markdown
    assert 'Inherited **[]{t="pageNum"}**' in markdown
    rebuilt = output / "rebuilt.docx"
    run_papper(rust_executable, output, "build", "docx", "inherited.md", "--no-mathtype", "-o", str(rebuilt))
    reopened = Document(rebuilt)
    assert len(reopened.sections) == 3
    assert not reopened.settings.odd_and_even_pages_header_footer
    assert not any(section.different_first_page_header_footer for section in reopened.sections)
    assert reopened.sections[0].footer.paragraphs[0].text == "1"
    assert all(section.footer.is_linked_to_previous for section in reopened.sections[1:])
    assert [node.text.strip() for node in reopened.element.iter(qn("w:instrText"))] == [r"PAGE \* ROMAN", "PAGE"]
    numbering = [section._sectPr.find(qn("w:pgNumType")) for section in reopened.sections]
    assert [node.get(qn("w:fmt"), "decimal") if node is not None else "decimal" for node in numbering] == [
        "decimal", format_name, "decimal",
    ]
    assert numbering[2].get(qn("w:start")) == "1"
    assert reopened.sections[2].footer.paragraphs[0].text == "1"
    assert all(section.footer.paragraphs[0].alignment == WD_ALIGN_PARAGRAPH.CENTER
               for section in reopened.sections)


@pytest.mark.parametrize("note_kind", ["footnote", "endnote"])
def test_convert_layout_in_tables_and_notes_with_pretty_xml(
    tmp_path: Path, rust_executable: Path, note_kind: str,
) -> None:
    """Retain nested fields/breaks and authored marker-like text in pretty-printed OOXML."""
    document = Document()
    document.add_paragraph("Literal PAPPERLAYOUT1END")
    if note_kind == "endnote":
        number = OxmlElement("w:pgNumType")
        number.set(qn("w:fmt"), "lowerRoman")
        document.sections[0]._sectPr.append(number)
    paragraph = document.add_table(rows=1, cols=1).cell(0, 0).paragraphs[0]
    paragraph.add_run("Cell before")
    paragraph.add_run().add_break(WD_BREAK.PAGE)
    paragraph.add_run("Cell after ")
    add_field(paragraph, " PAGE ", "9", simple=True)
    note_reference = OxmlElement(f"w:{note_kind}Reference")
    note_reference.set(qn("w:id"), "1")
    document.add_paragraph("Note").add_run()._r.append(note_reference)
    source = tmp_path / "nested.docx"
    document.save(source)
    with ZipFile(source) as archive:
        parts = {entry.filename: archive.read(entry) for entry in archive.infolist()}
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    footnotes = etree.fromstring(f'<w:{note_kind}s xmlns:w="{w}"><w:{note_kind} w:id="1"><w:p/></w:{note_kind}></w:{note_kind}s>')
    note_paragraph = footnotes[0][0]
    for field_type in ("begin", "separate", "end"):
        run = etree.SubElement(note_paragraph, qn("w:r"))
        etree.SubElement(run, qn("w:fldChar"), {qn("w:fldCharType"): field_type})
        if field_type == "begin":
            etree.SubElement(run, qn("w:instrText")).text = " PAGE "
        if field_type == "separate":
            etree.SubElement(run, qn("w:t")).text = "9"
    parts[f"word/{note_kind}s.xml"] = etree.tostring(footnotes)
    rels = etree.fromstring(parts["word/_rels/document.xml.rels"])
    etree.SubElement(rels, f"{{{rels.nsmap[None]}}}Relationship", {
        "Id": "rIdLayoutNote", "Target": f"{note_kind}s.xml",
        "Type": f"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{note_kind}s",
    })
    parts["word/_rels/document.xml.rels"] = etree.tostring(rels)
    types = etree.fromstring(parts["[Content_Types].xml"])
    etree.SubElement(types, f"{{{types.nsmap[None]}}}Override", {
        "PartName": f"/word/{note_kind}s.xml",
        "ContentType": f"application/vnd.openxmlformats-officedocument.wordprocessingml.{note_kind}s+xml",
    })
    parts["[Content_Types].xml"] = etree.tostring(types)
    parts["word/document.xml"] = etree.tostring(etree.fromstring(parts["word/document.xml"]), pretty_print=True)
    with ZipFile(source, "w") as archive:
        for name, data in parts.items():
            archive.writestr(name, data)
    original = source.read_bytes()
    output = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = (output / "nested.md").read_text(encoding="utf-8")
    assert "Literal PAPPERLAYOUT1END" in markdown
    assert markdown.count('t="pageNum"') == 2
    assert markdown.count('t="pageBreak"') == 1
    assert "Cell before" in markdown and "Cell after" in markdown and "[^1]:" in markdown
    assert source.read_bytes() == original
    rebuilt = output / "rebuilt.docx"
    run_papper(rust_executable, output, "build", "docx", "nested.md", "--no-mathtype", "-o", str(rebuilt))
    reopened = Document(rebuilt)
    assert len(reopened.sections) == 1
    assert reopened.sections[0].footer.paragraphs[0].text == ""
    if note_kind == "endnote":
        assert reopened.sections[0]._sectPr.find(qn("w:pgNumType")).get(qn("w:fmt")) == "lowerRoman"
    assert [node.text for node in reopened.element.iter(qn("w:instrText"))] == [" PAGE "]
    with ZipFile(rebuilt) as archive:
        assert [node.text for node in etree.fromstring(archive.read("word/footnotes.xml")).iter(qn("w:instrText"))] == [" PAGE "]


def test_convert_layout_retains_comprehensive_import_contract(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Protect equation recovery, captions, crossrefs, notes, and media when layout forces a reread."""
    case = ROOT / "tests/snapshot_cases_convert/comprehensive"
    shutil.copytree(case / "styles", tmp_path / "zotero/styles")
    with ZipFile(case / "comprehensive.docx") as archive:
        parts = {entry.filename: archive.read(entry) for entry in archive.infolist()}
    root = etree.fromstring(parts["word/document.xml"])
    body = root.find(qn("w:body"))
    paragraph = OxmlElement("w:p")
    run = OxmlElement("w:r")
    page_break = OxmlElement("w:br")
    page_break.set(qn("w:type"), "page")
    run.append(page_break)
    paragraph.append(run)
    body.insert(len(body) - 1, paragraph)
    parts["word/document.xml"] = etree.tostring(root)
    source = tmp_path / "comprehensive.docx"
    with ZipFile(source, "w") as archive:
        for name, data in parts.items():
            archive.writestr(name, data)
    output = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = (output / "comprehensive.md").read_text(encoding="utf-8")
    expected = (case / "snapshots-content/comprehensive.md").read_text(encoding="utf-8")
    header, content = markdown[4:].split("\n---\n", 1)
    original_metadata, original_content = {}, expected
    if expected.startswith("---\n"):
        original_header, original_content = expected[4:].split("\n---\n", 1)
        original_metadata = yaml.safe_load(original_header)
    metadata = yaml.safe_load(header)
    imported_settings = metadata.pop("papperSettings")
    assert imported_settings.pop("docxFooter")["content"] == ""
    imported_settings.pop("docxHeader")
    assert imported_settings == original_metadata.pop("papperSettings")
    assert metadata == original_metadata
    assert (output / metadata["csl"]).read_bytes() == (
        case / "snapshots-content" / metadata["csl"]
    ).read_bytes()
    # Empty page stories serialize the YAML header early; the bibliography link
    # and its reference data must survive that path together.
    assert (output / metadata["bibliography"]).read_bytes() == (
        case / "snapshots-content" / metadata["bibliography"]
    ).read_bytes()
    assert content.count('[]{t="pageBreak"}') == 1
    assert content.replace('\n\n[]{t="pageBreak"}\n\n', "\n\n").lstrip("\n") == original_content.lstrip("\n")
    expected_media = {path.relative_to(case / "snapshots-content").as_posix()
                      for path in (case / "snapshots-content/media").rglob("*") if path.is_file()}
    assert {path.relative_to(output).as_posix() for path in (output / "media").rglob("*")
            if path.is_file()} == expected_media


def test_convert_resolves_custom_styleref_per_section_and_keeps_fldsimple(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Keep shared heading-derived STYLEREFs dynamic and preserve the other cached fields."""
    document = Document()
    style = document.styles.add_style("无编号章标题", WD_STYLE_TYPE.PARAGRAPH)
    style.base_style = document.styles["Heading 1"]
    document.add_paragraph("摘 要", style)
    first_header = document.sections[0].header.paragraphs[0]
    add_field(first_header, ' STYLEREF 无编号章标题 \\* MERGEFORMAT ', "目 录")
    eq_line = document.add_paragraph("(")
    add_field(eq_line, " STYLEREF 1 \\s ", "3", simple=True)
    eq_line.add_run("-")
    add_field(eq_line, " SEQ Equation \\* ARABIC \\s 1 ", "1", simple=True)
    eq_line.add_run(")")

    second = document.add_section(WD_SECTION_START.NEW_PAGE)
    second.header.is_linked_to_previous = True
    document.add_paragraph("Abstract", style)

    third = document.add_section(WD_SECTION_START.NEW_PAGE)
    third.header.is_linked_to_previous = True
    document.add_paragraph("目 录", style)
    document.add_section(WD_SECTION_START.NEW_PAGE)
    document.add_heading("Outside the custom style", level=1)
    document.add_paragraph("Appendix", style)

    source = tmp_path / "custom-headers.docx"
    document.save(source)
    output = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(output))
    markdown = (output / "custom-headers.md").read_text(encoding="utf-8")
    assert "(3-1)" in markdown
    header_yaml = yaml.safe_load(markdown[4:].split("\n---\n", 1)[0])
    assert "STYLEREF 1" in header_yaml["papperSettings"]["docxHeader"]["content"]
    run_papper(rust_executable, output, "build", "docx", "custom-headers.md", "-o", "rebuilt.docx")
    result = Document(output / "rebuilt.docx")
    for section, title in zip(result.sections[:3], ("摘 要", "Abstract", "目 录"), strict=True):
        header = section.header
        assert header.paragraphs[0].text == title
        assert [node.text for node in header._element.iter(qn("w:instrText"))] == [r"STYLEREF 1 \* MERGEFORMAT"]
    # A numeric level would select the wrong heading when a second style shares that level.
    ambiguous = result.sections[-1].header
    assert ambiguous.paragraphs[0].text == "Appendix"
    assert not list(ambiguous._element.iter(qn("w:instrText")))


def test_convert_detects_uniformly_centered_heading_levels_and_rebuilds(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Emit centered heading styles under papperSettings.docxStyle only when every heading at a level is centered."""
    # Chinese document: all level-1 headings centered (one via style, one via direct alignment;
    # plus a blank Heading 1 paragraph that should be ignored), level-2 mixed, level-3 all centered.
    zh_doc = Document()
    zh_doc.styles["Heading 1"].paragraph_format.alignment = WD_ALIGN_PARAGRAPH.CENTER
    zh_doc.add_paragraph("摘 要", style="Heading 1")
    zh_doc.add_paragraph("", style="Heading 1")
    h1_custom = zh_doc.styles.add_style("无编号章标题", WD_STYLE_TYPE.PARAGRAPH)
    h1_custom.base_style = zh_doc.styles["Heading 1"]
    zh_doc.add_paragraph("结 论", style=h1_custom)
    h2_a = zh_doc.add_paragraph("第一节 居中子标题", style="Heading 2")
    h2_a.alignment = WD_ALIGN_PARAGRAPH.CENTER
    zh_doc.add_paragraph("第二节 左对齐子标题", style="Heading 2")
    h3 = zh_doc.add_paragraph("三级居中标题", style="Heading 3")
    h3.alignment = WD_ALIGN_PARAGRAPH.CENTER
    zh_doc.add_paragraph("这是一段中文正文内容，用于确保文档被识别为中文稿件并应用中文默认样式。")
    zh_source = tmp_path / "centered-zh.docx"
    zh_doc.save(zh_source)

    zh_out = tmp_path / "out-zh"
    run_papper(rust_executable, tmp_path, "convert", str(zh_source), "-o", str(zh_out))
    zh_md = (zh_out / "centered-zh.md").read_text(encoding="utf-8")
    zh_meta = yaml.safe_load(zh_md[4:].split("\n---\n", 1)[0])
    zh_styles = zh_meta["papperSettings"]["docxStyle"]
    assert zh_styles["标题 1"]["alignment"] == "center"
    assert "alignment" not in zh_styles.get("标题 2", {})
    assert zh_styles["标题 3"]["alignment"] == "center"

    zh_rebuilt = tmp_path / "rebuilt-zh.docx"
    run_papper(rust_executable, zh_out, "build", "docx", "centered-zh.md", "-o", str(zh_rebuilt), "--no-mathtype")
    rebuilt_doc = Document(zh_rebuilt)
    assert rebuilt_doc.styles["Heading 1"].paragraph_format.alignment == WD_ALIGN_PARAGRAPH.CENTER
    assert rebuilt_doc.styles["Heading 2"].paragraph_format.alignment != WD_ALIGN_PARAGRAPH.CENTER
    assert rebuilt_doc.styles["Heading 3"].paragraph_format.alignment == WD_ALIGN_PARAGRAPH.CENTER

    # English document: uses Heading N keys and merges cleanly with bundled defaults on rebuild.
    en_doc = Document()
    h1 = en_doc.add_paragraph("Introduction", style="Heading 1")
    h1.alignment = WD_ALIGN_PARAGRAPH.CENTER
    en_doc.add_paragraph("Background", style="Heading 2")
    en_doc.add_paragraph("This is English body text for verifying Heading 1 alignment detection.")
    en_source = tmp_path / "centered-en.docx"
    en_doc.save(en_source)

    en_out = tmp_path / "out-en"
    run_papper(rust_executable, tmp_path, "convert", str(en_source), "-o", str(en_out))
    en_md = (en_out / "centered-en.md").read_text(encoding="utf-8")
    en_meta = yaml.safe_load(en_md[4:].split("\n---\n", 1)[0])
    en_styles = en_meta["papperSettings"]["docxStyle"]
    assert en_styles["Heading 1"]["alignment"] == "center"
    assert "alignment" not in en_styles.get("Heading 2", {})
    assert "Heading 3" not in en_styles

    en_rebuilt = tmp_path / "rebuilt-en.docx"
    run_papper(rust_executable, en_out, "build", "docx", "centered-en.md", "-o", str(en_rebuilt), "--no-mathtype")
    rebuilt_en = Document(en_rebuilt)
    assert rebuilt_en.styles["Heading 1"].paragraph_format.alignment == WD_ALIGN_PARAGRAPH.CENTER
    assert rebuilt_en.styles["Heading 2"].paragraph_format.alignment != WD_ALIGN_PARAGRAPH.CENTER


def test_convert_heading_style_differences_and_line_cm_units_roundtrip(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Recover Heading 1-3 font/size/bold/spacing diffs (including native lines) and rebuild DOCX/HTML."""
    doc = Document(ROOT / "pandoc/manuscript-template/reference-doc.docx")
    doc._element.body.clear_content()

    # Customize Heading 1 (18pt, bold=True vs zh default false, 0.8 lines before/after, KaiTi)
    # and Heading 2 (15pt, 0.5 lines before, 0.3cm after), leave Heading 3 unused.
    h1 = doc.styles["Heading 1"]
    h1.font.size = Pt(18)
    h1.font.bold = True
    h1.element.rPr.rFonts.set(qn("w:eastAsia"), "楷体")
    h1_sp = h1.element.get_or_add_pPr().get_or_add_spacing()
    h1_sp.set(qn("w:beforeLines"), "80")
    h1_sp.set(qn("w:afterLines"), "80")
    h1_sp.set(qn("w:line"), "300")
    h1_sp.set(qn("w:lineRule"), "auto")

    h2 = doc.styles["Heading 2"]
    h2.font.size = Pt(15)
    h2.font.bold = False
    h2_sp = h2.element.get_or_add_pPr().get_or_add_spacing()
    h2_sp.set(qn("w:beforeLines"), "50")
    h2_sp.set(qn("w:after"), "170")  # 8.5pt
    if h2_sp.get(qn("w:afterLines")) is not None:
        del h2_sp.attrib[qn("w:afterLines")]

    doc.add_heading("绪论", 1)
    doc.add_heading("研究背景", 2)
    doc.add_paragraph("这是一段中文正文，用于验证标题样式差异与行单位段前段后间距的转换与回编。" * 5)
    src = tmp_path / "heading-styles.docx"
    doc.save(src)

    out_dir = tmp_path / "converted"
    run_papper(rust_executable, tmp_path, "convert", str(src), "-o", str(out_dir))
    md_text = (out_dir / "heading-styles.md").read_text(encoding="utf-8")
    styles_cfg = yaml.safe_load(md_text[4:].split("\n---\n", 1)[0])["papperSettings"]["docxStyle"]
    assert styles_cfg["标题 1"] == {
        "bold": True,
        "fontFamily": {"chinese": "楷体"},
        "fontSize": "18pt",
        "lineSpacing": 1.25,
        "paragraphSpacing": {"after": "0.8 lines", "before": "0.8 lines"},
    }
    assert styles_cfg["标题 2"] == {
        "fontSize": "15pt",
        "paragraphSpacing": {"after": "8.5pt", "before": "0.5 lines"},
    }
    assert "标题 3" not in styles_cfg

    # Rebuild DOCX and verify Word XML preserves w:beforeLines="80" / "50", line="300", and exact sizes/fonts.
    rebuilt_docx = tmp_path / "rebuilt.docx"
    run_papper(rust_executable, out_dir, "build", "docx", "heading-styles.md", "-o", str(rebuilt_docx), "--no-mathtype")
    rebuilt = Document(rebuilt_docx)
    rh1_sp = rebuilt.styles["Heading 1"].element.pPr.spacing
    assert rh1_sp.get(qn("w:beforeLines")) == "80"
    assert rh1_sp.get(qn("w:afterLines")) == "80"
    assert rh1_sp.get(qn("w:line")) == "300" and rh1_sp.get(qn("w:lineRule")) == "auto"
    assert rebuilt.styles["Heading 1"].font.size == Pt(18)
    assert rebuilt.styles["Heading 1"].font.bold is True
    assert rebuilt.styles["Heading 1"].element.rPr.rFonts.get(qn("w:eastAsia")) == "楷体"
    rh2_sp = rebuilt.styles["Heading 2"].element.pPr.spacing
    assert rh2_sp.get(qn("w:beforeLines")) == "50"
    assert rh2_sp.get(qn("w:after")) == "170"

    # Also verify HTML build + cm/ch/lines units in local paragraph formatting.
    unit_md = tmp_path / "units.md"
    unit_md.write_text(
        '---\npapperSettings:\n  mathtype: false\n---\n\n'
        '::: {before="0.5 lines" after="0.5cm" line="0.8cm" indent-left="2ch"}\nUnit test.\n:::\n',
        encoding="utf-8",
    )
    unit_docx = tmp_path / "units.docx"
    unit_html = tmp_path / "units.html"
    run_papper(rust_executable, tmp_path, "build", "docx", str(unit_md), "-o", str(unit_docx), "--no-mathtype")
    run_papper(rust_executable, tmp_path, "build", "html", str(unit_md), "-o", str(unit_html))
    unit_doc = Document(unit_docx)
    p = next(par for par in unit_doc.paragraphs if par.text.strip() == "Unit test.")
    sp = p._p.pPr.spacing
    assert sp.get(qn("w:beforeLines")) == "50"
    assert int(sp.get(qn("w:after"))) in (283, 284)  # 0.5cm
    assert sp.get(qn("w:lineRule")) == "exact"
    assert int(sp.get(qn("w:line"))) in (453, 454)  # 0.8cm
    assert p._p.pPr.ind.get(qn("w:leftChars")) == "200"
    html_text = unit_html.read_text(encoding="utf-8")
    assert "margin-top: 0.5lh;" in html_text
    assert "margin-left: 2em;" in html_text


def test_convert_preserves_chinese_quotes_borderless_tables_and_declaration_sheet(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Keep CJK curly quotes paired, borderless back-matter grids borderless, and declaration sheets formatted."""
    doc = Document()
    doc.styles["Normal"].paragraph_format.alignment = WD_ALIGN_PARAGRAPH.CENTER
    doc.add_heading("绪 论", level=1)
    body_p = doc.add_paragraph("本文提出使用“扰乱单位阵”和“三好学生”等中文引号示例，用于验证弯引号配对。")
    body_p.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
    # Direct formatting that duplicates effective Chinese Body Text (12pt, justify, 2ch, 1.5)
    # must not generate a redundant Imported N style in main prose.
    for i in range(6):
        dup = doc.add_paragraph(f"重复直接格式的正文段落 {i}，用于验证相对基线去重逻辑。")
        dup.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
        dup.paragraph_format.line_spacing = 1.5
        ind = dup._p.get_or_add_pPr().get_or_add_ind()
        ind.set(qn("w:firstLineChars"), "200")
        dup.runs[0].font.size = Pt(12)
    bordered = doc.add_table(rows=1, cols=2)
    bordered.style = "Table Grid"
    bordered.cell(0, 0).text = "项目"
    bordered.cell(0, 1).text = "数值"

    # Back-matter hanging-indent publication list.
    doc.add_section(WD_SECTION_START.NEW_PAGE)
    doc.add_heading("攻读博士期间发表的论文", level=1)
    for i in range(1, 5):
        item = doc.add_paragraph(f"[{i}] Author A. Paper title {i}. Journal, 2025.")
        item.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
        ind = item._p.get_or_add_pPr().get_or_add_ind()
        ind.set(qn("w:left"), "630")
        ind.set(qn("w:hanging"), "630")

    # Standalone declaration sheet with blank-line spacing, centered subheading, and right-aligned signature line.
    doc.add_section(WD_SECTION_START.NEW_PAGE)
    doc.add_heading("学位论文原创性声明和使用权限", level=1)
    doc.add_paragraph()
    sub = doc.add_paragraph()
    sub_run = sub.add_run("学位论文原创性声明")
    sub_run.font.size = Pt(15)
    doc.add_paragraph()
    decl_body = doc.add_paragraph("本人郑重声明：此处所提交的学位论文为独立研究工作所取得的成果。")
    decl_body.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
    doc.add_paragraph()
    sig = doc.add_paragraph("作者签名：        日期：    年  月  日")
    sig.alignment = WD_ALIGN_PARAGRAPH.RIGHT
    sig.paragraph_format.left_indent = Pt(105)
    doc.add_paragraph()

    # Back-matter section with a captionless borderless layout table (e.g. resume education table).
    doc.add_section(WD_SECTION_START.NEW_PAGE)
    doc.add_heading("个人简历", level=1)
    intro = doc.add_paragraph("个人基本信息顶格段落。")
    intro.alignment = WD_ALIGN_PARAGRAPH.LEFT
    intro._p.get_or_add_pPr().get_or_add_ind().set(qn("w:firstLineChars"), "0")
    resume_tbl = doc.add_table(rows=1, cols=2)
    for cell, text in zip(resume_tbl.rows[0].cells, ("2019.09 - 2026.03", "哈尔滨工业大学"), strict=True):
        run = cell.paragraphs[0].add_run(text)
        run.font.size = Pt(12)

    source = tmp_path / "thesis_snippet.docx"
    doc.save(source)
    out = tmp_path / "out"
    run_papper(rust_executable, tmp_path, "convert", str(source), "-o", str(out))
    md = (out / "thesis_snippet.md").read_text(encoding="utf-8")
    assert "“扰乱单位阵”" in md and "“三好学生”" in md
    assert "> 作者签名" not in md
    # Main prose paragraphs duplicating Body Text must not be wrapped in custom-style.
    intro_section = md.split("# 攻读博士期间发表的论文", 1)[0]
    assert "custom-style=" not in intro_section
    # Consecutive inline-formatted hanging-indent items share a single fenced Div.
    pub_section = md.split("# 攻读博士期间发表的论文", 1)[1].split("# 学位论文原创性声明", 1)[0]
    assert pub_section.count('hanging="31.5pt"') == 1
    assert "Paper title 1" in pub_section and "Paper title 4" in pub_section
    resume_section = md.split("# 个人简历", 1)[1]
    assert 'size="12pt"' in resume_section and "text-style=" not in resume_section

    rebuilt_path = out / "rebuilt.docx"
    run_papper(rust_executable, out, "build", "docx", "thesis_snippet.md", "--no-mathtype", "-o", str(rebuilt_path))
    rebuilt = Document(rebuilt_path)

    quote_para = next(p for p in rebuilt.paragraphs if "扰乱单位阵" in p.text)
    assert quote_para.text.count("“") == 2 and quote_para.text.count("”") == 2

    pub_p = next(p for p in rebuilt.paragraphs if "Paper title 1" in p.text)
    pub_ind = pub_p._p.find(qn("w:pPr") + "/" + qn("w:ind"))
    if pub_ind is None and pub_p.style is not None:
        pub_ind = pub_p.style.element.find(qn("w:pPr") + "/" + qn("w:ind"))
    assert pub_ind is not None and pub_ind.get(qn("w:hanging")) == "630"

    sub_p = next(p for p in rebuilt.paragraphs if p.text == "学位论文原创性声明")
    assert sub_p.alignment == WD_ALIGN_PARAGRAPH.CENTER
    assert sub_p.runs[0].font.size == Pt(15)
    assert sub_p.paragraph_format.space_before is not None and sub_p.paragraph_format.space_before > Pt(0)

    sig_p = next(p for p in rebuilt.paragraphs if p.text.startswith("作者签名："))
    assert sig_p.alignment == WD_ALIGN_PARAGRAPH.RIGHT
    assert "\u3000\u3000" in sig_p.text and "\u00a0" not in sig_p.text

    resume_p = next(p for p in rebuilt.paragraphs if p.text == "个人基本信息顶格段落。")
    assert resume_p.alignment == WD_ALIGN_PARAGRAPH.LEFT
    resume_ind = resume_p._p.find(qn("w:pPr") + "/" + qn("w:ind"))
    assert resume_ind is not None and resume_ind.get(qn("w:firstLineChars")) == "0"

    assert rebuilt.tables[0].style.name != "TableNoBorder"
    assert rebuilt.tables[1].style.name == "TableNoBorder"
    resume_cell_para = rebuilt.tables[1].cell(0, 0).paragraphs[0]
    assert resume_cell_para.runs[0].font.size == Pt(12)
