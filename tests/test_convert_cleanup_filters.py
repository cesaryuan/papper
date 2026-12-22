"""Verify Convert caption pairing and TOC cleanup with real Pandoc output.

Markdown fixtures snapshot each filter independently, including nested content
and near misses. A generated Word document exercises the public Convert chain
to protect caption text, bookmark references, extracted images and dimensions.
"""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

import pytest

from native_support import ROOT, native_pandoc_executable
from snapshot_utils import assert_snapshot


def test_convert_preserves_heading_numbering_choices(tmp_path: Path, rust_executable: Path) -> None:
    """Mixed Word headings preserve direct and inherited numbering even without any numbered body list."""
    from docx import Document
    from docx.enum.style import WD_STYLE_TYPE
    from docx.oxml import OxmlElement, parse_xml
    from docx.oxml.ns import nsdecls, qn

    document = Document()
    numbering = document.part.numbering_part.element
    definition = parse_xml(f"""
      <w:abstractNum {nsdecls("w")} w:abstractNumId="50">
        <w:multiLevelType w:val="multilevel"/>
        <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1"/></w:lvl>
        <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/></w:lvl>
        <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="none"/><w:lvlText w:val=""/></w:lvl>
      </w:abstractNum>""")
    numbering.insert(0, definition)
    numbering.append(parse_xml(f'<w:num {nsdecls("w")} w:numId="50"><w:abstractNumId w:val="50"/></w:num>'))
    style = document.styles.add_style("无编号章标题", WD_STYLE_TYPE.PARAGRAPH)
    style.base_style = document.styles["Heading 1"]
    abstract = document.add_paragraph("摘  要", style)
    start, end = OxmlElement("w:bookmarkStart"), OxmlElement("w:bookmarkEnd")
    start.set(qn("w:name"), "_Toc1234")
    for anchor in (start, end):
        anchor.set(qn("w:id"), "5")
    abstract._p.insert(1, start)
    abstract._p.append(end)
    paragraph = document.add_paragraph()
    link = OxmlElement("w:hyperlink")
    link.set(qn("w:anchor"), "_Toc1234")
    link.append(paragraph.add_run("看摘要")._r)
    paragraph._p.append(link)
    document.add_page_break()
    chapter = document.add_heading("正文", level=1)
    explicit = chapter._p.get_or_add_pPr().get_or_add_numPr()
    explicit.get_or_add_numId().val = 50
    explicit.get_or_add_ilvl().val = 0
    numbered_style = document.styles["Heading 2"].element.get_or_add_pPr().get_or_add_numPr()
    numbered_style.get_or_add_numId().val = 50
    numbered_style.get_or_add_ilvl().val = 1
    document.add_heading("沿用样式编号", level=2)
    unnumbered_style = document.styles.add_style("Without numbering", WD_STYLE_TYPE.PARAGRAPH)
    unnumbered_style.base_style = document.styles["Heading 2"]
    unnumbered_style.element.get_or_add_pPr().get_or_add_numPr().get_or_add_numId().val = 0
    document.add_paragraph("样式取消编号", unnumbered_style)
    disabled = document.add_heading("单独取消编号", level=2)
    disabled._p.get_or_add_pPr().get_or_add_numPr().get_or_add_numId().val = 0
    hidden = document.add_heading("空编号格式", level=3)
    hidden_num = hidden._p.get_or_add_pPr().get_or_add_numPr()
    hidden_num.get_or_add_numId().val = 50
    hidden_num.get_or_add_ilvl().val = 2
    document.add_heading("1. 手写章节号", level=1)
    source = tmp_path / "headings.docx"
    document.save(source)
    result = subprocess.run(
        [str(rust_executable), "convert", str(source), "-o", "converted", "--offline"],
        cwd=tmp_path, env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT)},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    markdown = (tmp_path / "converted" / "headings.md").read_text(encoding="utf-8")
    assert "# 摘 要 {#摘-要 .无编号章标题 .unnumbered}" in markdown
    assert "[看摘要](#摘-要)" in markdown
    headings = [line for line in markdown.splitlines() if line.startswith("#")]
    for title in ("正文", "沿用样式编号"):
        line, = [line for line in headings if title in line]
        assert ".unnumbered" not in line
    for title in ("单独取消编号", "样式取消编号", "空编号格式", "1. 手写章节号"):
        line, = [line for line in headings if title in line]
        assert ".unnumbered" in line


def test_remove_toc_anchors_unwraps_nested_heading_toc_links(tmp_path: Path) -> None:
    """Nested heading TOC links [Title [I](#slug)](#slug) unwrap while single links remain."""
    pandoc = native_pandoc_executable()
    assert pandoc is not None
    # Build AST directly via Pandoc JSON since Markdown cannot express nested links.
    ast = {
        "pandoc-api-version": [1, 23, 1],
        "meta": {},
        "blocks": [
            {
                "t": "Para",
                "c": [{
                    "t": "Link",
                    "c": [
                        ["", [], []],
                        [
                            {"t": "Str", "c": "摘"}, {"t": "Space"}, {"t": "Str", "c": "要"}, {"t": "Space"},
                            {"t": "Link", "c": [["", [], []], [{"t": "Str", "c": "I"}], ["#摘-要", ""]]},
                        ],
                        ["#摘-要", ""],
                    ],
                }],
            },
            {
                "t": "Para",
                "c": [{
                    "t": "Link",
                    "c": [["", [], []], [{"t": "Str", "c": "看摘要"}], ["#摘-要", ""]],
                }],
            },
        ],
    }
    result = subprocess.run(
        [str(pandoc), "--from=json", "--to=markdown", "--wrap=none",
         "--lua-filter", str(ROOT / "pandoc/filters/convert/remove_toc_anchors.lua")],
        input=json.dumps(ast), cwd=tmp_path, capture_output=True, text=True, encoding="utf-8", timeout=30,
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.splitlines() == ["摘 要 I", "", "[看摘要](#摘-要)"]


@pytest.mark.parametrize(("case", "filter_name"), [
    ("toc_cleanup", "remove_toc_anchors"),
    ("inline_images", "extract_inline_images"),
    ("detect_figures", "detect_figure"),
    ("table_captions", "detect_table"),
    ("table_prefixes", "detect_table"),
    ("table_crossrefs", "crossrefs"),
    ("image_dimensions", "round_image_dimensions"),
    ("equation_tables", "equation_tables"),
    ("equation_terms", "equation_terms"),
])
def test_convert_cleanup_filter_snapshot(
    case: str, filter_name: str, tmp_path: Path, snapshot_update: bool,
) -> None:
    """Protect actual imported syntax and content preservation for each new filter."""
    pandoc = native_pandoc_executable()
    assert pandoc is not None, "Convert filters require the retained Pandoc engine"
    fixture = ROOT / "tests/snapshot_cases_convert" / case
    result = subprocess.run(
        [str(pandoc), str(fixture / "input.md"), "--from=markdown", "--to=markdown", "--wrap=none",
         "--lua-filter", str(ROOT / "pandoc/filters/convert" / f"{filter_name}.lua")],
        cwd=tmp_path, capture_output=True, text=True, encoding="utf-8", timeout=30,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    assert_snapshot(result.stdout, fixture / "snapshots-content" / f"{case}.md", update=snapshot_update)


def test_inline_image_filter_creates_figure_ast(tmp_path: Path) -> None:
    """Verify the extracted image is a Figure block before Markdown writing flattens it."""
    pandoc = native_pandoc_executable()
    assert pandoc is not None, "Convert filters require the retained Pandoc engine"
    fixture = ROOT / "tests/snapshot_cases_convert/inline_images"
    result = subprocess.run(
        [str(pandoc), str(fixture / "input.md"), "--from=markdown", "--to=json",
         "--lua-filter", str(ROOT / "pandoc/filters/convert/extract_inline_images.lua")],
        cwd=tmp_path, capture_output=True, text=True, encoding="utf-8", timeout=30,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    blocks = json.loads(result.stdout)["blocks"]
    assert blocks[0]["t"] == "Para"
    assert "".join(inline["c"] for inline in blocks[0]["c"]) == "对桥隧基本信息进行预处理，建立区域"
    assert blocks[1]["t"] == "Figure"
    image = blocks[1]["c"][2][0]["c"][0]
    assert image["t"] == "Image"
    assert image["c"][2][0] == "media/image16.png"
    assert dict(image["c"][0][2]) == {"width": "5.78125in", "height": "3.120138888888889in"}


def test_paired_image_crossrefs_snapshot(tmp_path: Path, snapshot_update: bool) -> None:
    """Protect figure references and inline/display equations, including layout tables."""
    pandoc = native_pandoc_executable()
    assert pandoc is not None, "Convert filters require the retained Pandoc engine"
    fixture = ROOT / "tests/snapshot_cases_convert/paired_crossrefs"
    result = subprocess.run(
        [str(pandoc), str(fixture / "input.md"), "--from=markdown", "--to=markdown", "--wrap=none",
         "--lua-filter", str(ROOT / "pandoc/filters/convert/equation_tables.lua"),
         "--lua-filter", str(ROOT / "pandoc/filters/convert/detect_figure.lua"),
         "--lua-filter", str(ROOT / "pandoc/filters/convert/crossrefs.lua")],
        cwd=tmp_path, capture_output=True, text=True, encoding="utf-8", timeout=30,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    assert "[@fig:_Ref202795969]" in result.stdout
    assert "[@fig:_RefSingle]" in result.stdout
    assert "[@eq:_RefEquation]" in result.stdout
    assert "[@eq:_RefMergedFirst]" in result.stdout
    assert "[@eq:_RefMergedSecond]" in result.stdout
    assert '[First bookmark](#_RefFirst)' in result.stdout
    assert '[Inline picture](#_RefInline)' in result.stdout
    assert_snapshot(
        result.stdout, fixture / "snapshots-content/paired_crossrefs.md", update=snapshot_update,
    )


@pytest.mark.parametrize("image_layout", ["standalone", "inline", "table", "captioned-table", "indented"])
def test_convert_pairs_word_captions_and_removes_nested_toc_links(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool, image_layout: str,
) -> None:
    """Pair real Word captions, clean TOC links and resolve inbound figure references."""
    from docx import Document
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn
    from docx.shared import Inches

    document = Document()
    image_path = str(ROOT / "template/examples/images/single-figure-example.png")
    if image_layout == "inline":
        paragraph = document.add_paragraph("对桥隧基本信息进行预")
        paragraph.add_run().add_picture(image_path, width=Inches(3))
        paragraph.add_run("处理，建立区域")
        caption = document.add_paragraph()
    elif image_layout in {"table", "captioned-table"}:
        table = document.add_table(rows=1 if image_layout == "captioned-table" else 2, cols=1)
        table.cell(0, 0).paragraphs[0].add_run().add_picture(image_path, width=Inches(1))
        # Word's Caption style imports into Table.caption, outside its only row.
        caption = (document.add_paragraph(style="Caption") if image_layout == "captioned-table"
                   else table.cell(1, 0).paragraphs[0])
    else:
        document.add_picture(image_path, width=Inches(1))
        if image_layout == "indented":
            # Word left indentation imports as a BlockQuote, outside its caption.
            document.paragraphs[-1].paragraph_format.left_indent = Inches(1)
        caption = document.add_paragraph()
    # Nested Word bookmarks reproduce the user's nested Span pattern in Pandoc.
    for bookmark_id, name in [(1, "_Ref181174213"), (2, "_Toc241697898")]:
        start = OxmlElement("w:bookmarkStart")
        start.set(qn("w:id"), str(bookmark_id))
        start.set(qn("w:name"), name)
        caption._p.append(start)
    for bookmark_id in (2, 1):
        end = OxmlElement("w:bookmarkEnd")
        end.set(qn("w:id"), str(bookmark_id))
        caption._p.append(end)
    caption.add_run("图1‑11 区域桥隧网络脆弱节点识别结果")
    toc = document.add_paragraph()
    # Markdown readers reject nested links; real nested Word links are needed
    # here to verify that removing both wrappers preserves the page number.
    outer = OxmlElement("w:hyperlink")
    outer.set(qn("w:anchor"), "_Toc241697943")
    text_run = document.add_paragraph("图2‑35 各时段核密度估计 ")._p[0]
    document._body._body.remove(text_run.getparent())
    outer.append(text_run)
    inner = OxmlElement("w:hyperlink")
    inner.set(qn("w:anchor"), "_Toc241697943")
    page_run = document.add_paragraph("78")._p[0]
    document._body._body.remove(page_run.getparent())
    inner.append(page_run)
    outer.append(inner)
    toc._p.append(outer)
    reference = document.add_paragraph()
    link = OxmlElement("w:hyperlink")
    link.set(qn("w:anchor"), "_Ref181174213")
    run = document.add_paragraph("Figure reference")._p[0]
    document._body._body.remove(run.getparent())
    link.append(run)
    reference._p.append(link)
    source = tmp_path / "captions.docx"
    document.save(source)
    output = tmp_path / "converted"
    result = subprocess.run(
        [str(rust_executable), "convert", str(source), "-o", str(output)], cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "home")},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    markdown = (output / "captions.md").read_text(encoding="utf-8")
    assert "_Toc" not in markdown
    assert "![区域桥隧网络脆弱节点识别结果](media/" in markdown
    assert 'original-number="图1‑11"' in markdown
    assert "#fig:_Ref181174213" in markdown
    if image_layout == "inline":
        assert "对桥隧基本信息进行预处理，建立区域\n\n![" in markdown
        assert 'width="3in"' in markdown
    else:
        assert 'width="1in"' in markdown
    assert "图2‑35 各时段核密度估计 78" in markdown
    assert "[@fig:_Ref181174213]" in markdown
    assert len(list((output / "media").glob("*.png"))) == 1
    snapshot_name = "word_inline_cleanup.md" if image_layout == "inline" else "word_cleanup.md"
    assert_snapshot(
        markdown, ROOT / "tests/snapshot_cases_convert/word_cleanup/snapshots-content" / snapshot_name,
        update=snapshot_update,
    )


def test_convert_pairs_word_table_caption(
    tmp_path: Path, rust_executable: Path, snapshot_update: bool,
) -> None:
    """Protect table titles, merged cells and resolved references through DOCX import."""
    from docx import Document
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn

    document = Document()
    document.add_paragraph("An introduction that remains outside the caption and table.")
    caption = document.add_paragraph()
    start = OxmlElement("w:bookmarkStart")
    start.set(qn("w:id"), "1")
    start.set(qn("w:name"), "_Ref202795830")
    caption._p.append(start)
    end = OxmlElement("w:bookmarkEnd")
    end.set(qn("w:id"), "1")
    caption._p.append(end)
    caption.add_run("表2‑1 武汉市")
    caption.add_run("车辆类型组成").bold = True
    table = document.add_table(rows=3, cols=3)
    table.cell(0, 0).merge(table.cell(0, 1)).text = "车型组成"
    table.cell(0, 2).text = "平均客货比/%"
    table.cell(1, 0).text = "两轴车"
    table.cell(1, 1).text = "83.51"
    table.cell(1, 2).merge(table.cell(2, 2)).text = "8：1"
    table.cell(2, 0).text = "三轴车"
    table.cell(2, 1).text = "2.17"
    document.add_paragraph("Text following the table remains a separate paragraph.")
    # Pandoc drops unreferenced hidden Word bookmarks; an actual hyperlink
    # keeps the _Ref anchor available so its preservation can be verified.
    reference = document.add_paragraph()
    link = OxmlElement("w:hyperlink")
    link.set(qn("w:anchor"), "_Ref202795830")
    run = OxmlElement("w:r")
    text = OxmlElement("w:t")
    text.text = "Table reference"
    run.append(text)
    link.append(run)
    reference._p.append(link)
    source = tmp_path / "table-captions.docx"
    document.save(source)
    output = tmp_path / "converted"
    result = subprocess.run(
        [str(rust_executable), "convert", str(source), "-o", str(output)], cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "home")},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    markdown = (output / "table-captions.md").read_text(encoding="utf-8")
    assert markdown.count("武汉市**车辆类型组成**") == 1
    assert ': 武汉市**车辆类型组成** {#tbl:_Ref202795830 original-number="表2‑1"}' in markdown
    assert "[@tbl:_Ref202795830]" in markdown
    assert_snapshot(
        markdown, ROOT / "tests/snapshot_cases_convert/table_captions/snapshots-content/word_table_captions.md",
        update=snapshot_update,
    )


@pytest.mark.parametrize(("chinese", "layout", "expected"), [
    ("表 4‑2", "separate", "表 4‑2"),
    ("表 4‑2", "detached-bookmark", "表 4‑2"),
    ("表 ‑2", "native-caption", "表 4-2"),
    ("表 4‑3", "separate", None),
])
def test_convert_pairs_bilingual_word_table_captions(
    tmp_path: Path, rust_executable: Path, chinese: str, layout: str, expected: str | None,
) -> None:
    """Combine matching table titles, without stealing an adjacent title of another number."""
    from docx import Document
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn

    document = Document()
    style = "Caption" if layout == "native-caption" else "Normal"
    detached = document.add_paragraph() if layout == "detached-bookmark" else None
    for index, (prefix, paragraph_style, text) in enumerate((
        (chinese, "Normal", "各事件样本数"),
        ("Table 4‑2.", style, "Sample counts"),
    ), 1):
        caption = document.add_paragraph(style=paragraph_style)
        anchor = f"_Ref12345{index}"
        for tag in ("bookmarkStart", "bookmarkEnd"):
            mark = OxmlElement(f"w:{tag}")
            mark.set(qn("w:id"), str(index))
            if tag == "bookmarkStart":
                mark.set(qn("w:name"), anchor)
            owner = detached if index == 1 and detached is not None else caption
            owner._p.append(mark)
        caption.add_run(f"{prefix} ")
        caption.add_run(text).bold = True
    table = document.add_table(rows=2, cols=2)
    table.cell(0, 0).text, table.cell(0, 1).text = "Event", "Count"
    table.cell(1, 0).text, table.cell(1, 1).text = "A", "185"
    reference = document.add_paragraph("See ")
    for index in (1, 2):
        link = OxmlElement("w:hyperlink")
        link.set(qn("w:anchor"), f"_Ref12345{index}")
        link.append(reference.add_run(f"Reference {index}")._r)
        reference._p.append(link)
        reference.add_run(". ")
    source = tmp_path / "bilingual-table.docx"
    document.save(source)
    result = subprocess.run(
        [str(rust_executable), "convert", str(source), "-o", "out", "--offline"],
        cwd=tmp_path, env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT)},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stderr
    markdown = (tmp_path / "out/bilingual-table.md").read_text(encoding="utf-8")
    assert "185" in markdown
    if expected:
        assert f': **各事件样本数** {{#tbl:_Ref123451 caption-en="**Sample counts**" original-number="{expected}"}}' in markdown
        assert markdown.count("[@tbl:_Ref123451]") == 2
        assert markdown.count("各事件样本数") == 1
    else:
        assert f"{chinese} **各事件样本数**" in markdown
        assert ': **Sample counts** {#tbl:_Ref123452 original-number="Table 4‑2"}' in markdown
        assert 'caption-en=' not in markdown


@pytest.mark.parametrize("field_layout", ["spanning", "nested_mathtype"])
def test_convert_preserves_numbered_paragraphs_inside_word_fields(
    tmp_path: Path, rust_executable: Path, field_layout: str,
) -> None:
    """Keep heading/list text in place instead of leaking field contents into later blocks."""
    from docx import Document
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn

    document = Document()

    def field_run(paragraph, kind: str, instruction: str = "") -> None:
        """Append the Word field delimiters used by spanning and nested MathType fields."""
        run = paragraph.add_run()._r
        if instruction:
            text = OxmlElement("w:instrText")
            text.text = instruction
            run.append(text)
        else:
            marker = OxmlElement("w:fldChar")
            marker.set(qn("w:fldCharType"), kind)
            run.append(marker)

    intro = document.add_paragraph("Before the field. ")
    field_run(intro, "begin")
    field_run(intro, "", " GOTOBUTTON ZEqnNum1 ")
    if field_layout == "nested_mathtype":
        # MathType nests a REF result inside its GOTOBUTTON instruction. Pandoc
        # can retain that field state after its delimiters, as in convert-test.docx.
        field_run(intro, "begin")
        field_run(intro, "", " REF ZEqnNum1 ")
    field_run(intro, "separate")
    intro.add_run("Equation reference")
    if field_layout == "nested_mathtype":
        field_run(intro, "end")
        field_run(intro, "end")

    heading = document.add_heading("Multi-head attention", level=4)
    numbering = heading._p.get_or_add_pPr().get_or_add_numPr()
    numbering.get_or_add_ilvl().val = 0
    numbering.get_or_add_numId().val = 1
    document.add_paragraph("The following steps retain their own paragraphs.")
    steps = ["Draw a sample.", "Compute responses.", "Collect data.", "Update parameters.", "Start the next stage."]
    for text in steps:
        paragraph = document.add_paragraph(text)
        numbering = paragraph._p.get_or_add_pPr().get_or_add_numPr()
        numbering.get_or_add_ilvl().val = 0
        numbering.get_or_add_numId().val = 7
    table = document.add_table(rows=1, cols=1)
    table.cell(0, 0).text = "The table contains only this text."
    tail = document.add_paragraph("After the steps.")
    if field_layout == "spanning":
        field_run(tail, "end")
    source = tmp_path / "numbered-fields.docx"
    document.save(source)
    output = tmp_path / "converted"
    result = subprocess.run(
        [str(rust_executable), "convert", str(source), "-o", str(output)], cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "home")},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    markdown = (output / "numbered-fields.md").read_text(encoding="utf-8")
    assert "#### Multi-head attention\n" in markdown
    for index, text in enumerate(steps, start=1):
        assert f"{index}.  {text}\n" in markdown
        assert markdown.count(text) == 1
    assert markdown.index(steps[-1]) < markdown.index("The table contains only this text.")
    assert "The following steps retain their own paragraphs." in markdown
