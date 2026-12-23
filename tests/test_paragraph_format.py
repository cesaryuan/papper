"""Verify local paragraph formatting, scope boundaries and failed-build data preservation.

Content snapshots omit HTML CSS; these output assertions protect the formatting
itself and the public CLI failure contract for invalid local typography.
"""

from __future__ import annotations

import os
from pathlib import Path
import re
import subprocess
from zipfile import ZipFile

from docx import Document
from docx.oxml.ns import qn
from lxml import etree, html
import pytest

from native_support import ROOT


def build(executable: Path, source: Path, output: Path, *, postprocess: bool = True) -> subprocess.CompletedProcess:
    """Build real output through the public CLI, including mandatory finalization mode."""
    return subprocess.run(
        [str(executable), "build", output.suffix[1:], str(source), "-o", str(output),
         *(["--no-mathtype"] if output.suffix == ".docx" else [])],
        cwd=output.parent, capture_output=True, text=True, encoding="utf-8", timeout=90,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT),
             "PMT_ENABLE_DOCX_POSTPROCESS": str(postprocess).lower()},
    )


@pytest.mark.parametrize("target,postprocess", [("html", True), ("docx", True), ("docx", False)])
def test_local_formats_preserve_scopes_and_inline_emphasis(
    tmp_path: Path, rust_executable: Path, target: str, postprocess: bool,
) -> None:
    """Catch dropped formatting, outer-scope leaks and lost explicit inline styles in actual output."""
    source = ROOT / "tests/snapshot_cases/paragraph_format/paragraph_format.md"
    output = tmp_path / f"output.{target}"
    result = build(rust_executable, source, output, postprocess=postprocess)
    assert result.returncode == 0, result.stdout + result.stderr
    if target == "html":
        document = html.fromstring(output.read_text(encoding="utf-8"))
        paragraphs = {" ".join(node.text_content().split()): node for node in document.xpath("//p")}
        outer = next(node for text, node in paragraphs.items() if text.startswith("Outer paragraph with"))
        inner = next(node for text, node in paragraphs.items() if text.startswith("Inner paragraph"))
        assert "font-size: 10pt;" in outer.get("style", "")
        assert "font-weight: normal;" in outer.get("style", "")
        assert "margin-bottom: 6pt;" in outer.get("style", "")
        assert "line-height: 18pt;" in inner.get("style", "")
        assert "text-align: right;" in inner.get("style", "")
        assert "text-indent: -6pt;" in inner.get("style", "")
        assert "margin-top: 3pt;" in inner.get("style", "")
        assert "margin-bottom: 0pt;" in inner.get("style", "")
        assert "text-align: center;" in paragraphs["Outer paragraph after the nested block."].get("style", "")
        assert [" ".join(node.text_content().split()) for node in outer.xpath(".//strong")] == ["bold words"]
        assert [" ".join(node.text_content().split()) for node in outer.xpath(".//em")] == ["emphasis"]
        assert outer.xpath(".//span[@data-custom-style='Revision Char']")
        assert "data-papper-paragraph-format" not in output.read_text(encoding="utf-8")
        assert document.xpath("//div[@id='local-format'][@data-somekey='preserved']")
        assert "font-size: 9pt;" in paragraphs["Chinese Word size and proportional line spacing."].get("style", "")
        assert "line-height: 1.5;" in paragraphs["Chinese Word size and proportional line spacing."].get("style", "")
        assert "font-size: 8pt;" in paragraphs["Explicitly formatted note paragraph."].get("style", "")
        note = next(node for text, node in paragraphs.items() if text.startswith("A note keeps its own formatting."))
        assert "font-size: 10pt" not in note.get("style", "")
        for node in document.xpath("//h2 | //td/p | //figcaption/p"):
            assert "font-size: 10pt" not in node.get("style", "")
        assert "font-size: 10pt" not in paragraphs["Control before the formatted block."].get("style", "")
        return
    document = Document(output)
    paragraphs = {paragraph.text: paragraph for paragraph in document.paragraphs}
    outer = next(paragraph for text, paragraph in paragraphs.items() if text.startswith("Outer paragraph with"))
    inner = next(paragraph for text, paragraph in paragraphs.items() if text.startswith("Inner paragraph"))
    assert outer.paragraph_format.space_before.pt == 3
    assert outer.paragraph_format.space_after.pt == 6
    assert inner.paragraph_format.space_before.pt == 3
    assert inner.paragraph_format.space_after.pt == 0
    assert inner.paragraph_format.line_spacing.pt == 18
    assert inner.paragraph_format.first_line_indent.pt == -6
    assert inner._p.pPr.jc.val == 2  # Word right alignment
    assert outer._p.pPr.ind.get(qn("w:firstLineChars")) == "0"
    assert inner._p.pPr.ind.get(qn("w:firstLineChars")) == "0"
    assert next(run for run in outer.runs if run.text == "bold words").bold is True
    assert next(run for run in outer.runs if run.text == "emphasis").italic is True
    revision = next(run for run in outer.runs if run.text == "revision words")
    assert revision.style.name == "Revision Char"
    assert revision.font.color.rgb is None  # Character style retains its own red color
    assert next(run for run in outer.runs if run.text.startswith("Outer paragraph")).font.size.pt == 10
    assert paragraphs["Control before the formatted block."].paragraph_format.space_after is None
    assert all(run.font.size is None for run in document.tables[0].cell(1, 0).paragraphs[0].runs)
    assert "PMT_PARAGRAPH_FORMAT:" not in document.element.xml


@pytest.mark.parametrize("target", ["html", "docx"])
def test_declared_styles_inherit_and_allow_local_overrides(
    tmp_path: Path, rust_executable: Path, target: str,
) -> None:
    """Catch lost parent properties, incorrect CSS units and local formatting leaking into a shared style."""
    source = tmp_path / "styles.md"
    source.write_text('''---
papperSettings:
  docxStyle:
    封面项目:
      type: paragraph
      basedOn: 封面基础
      fontSize: 14pt
    封面基础:
      type: paragraph
      basedOn: Normal
      fontFamily: {chinese: 黑体, western: Times New Roman}
      lineSpacing: 22pt
      indentation: {hanging: 6pt}
    关键词:
      type: character
      fontColor: "#115588"
---

::: {custom-style="封面项目"}
使用 [字符]{custom-style="关键词"}
:::

::: {custom-style="封面项目" size="16pt"}
本段覆盖
:::
''', encoding="utf-8")
    output = tmp_path / f"styles.{target}"
    result = build(rust_executable, source, output)
    assert result.returncode == 0, result.stdout + result.stderr
    if target == "html":
        document = html.fromstring(output.read_text(encoding="utf-8"))
        css = document.xpath("string(//style[@id='pmt-custom-styles'])")
        styles = " ".join(re.findall(r'\[data-custom-style="封面项目"\][^{}]*\{([^{}]*)\}', css))
        assert "黑体" in styles and "font-size: 14pt;" in styles
        assert "line-height: 22pt;" in styles and "text-indent: -6pt;" in styles
        assert "color: #115588;" in css
        assert document.xpath('//span[@data-custom-style="关键词"]/text()') == ["字符"]
        assert "font-size: 16pt;" in document.xpath('string(//p[text()="本段覆盖"]/@style)')
        return
    document = Document(output)
    first, second = document.paragraphs
    assert first.style.name == second.style.name == "封面项目"
    assert first.style.element.find(qn("w:qFormat")) is not None
    assert first.style.element.find(qn("w:semiHidden")) is None
    assert first.style.font.size.pt == 14 and second.runs[0].font.size.pt == 16
    parent = first.style.base_style
    assert parent.name == "封面基础" and parent.base_style.name == "Normal"
    assert parent.paragraph_format.line_spacing.pt == 22
    assert parent.paragraph_format.first_line_indent.pt == -6
    assert parent.element.rPr.rFonts.get(qn("w:eastAsia")) == "黑体"
    keyword = next(run for run in first.runs if run.text == "字符")
    assert keyword.style.name == "关键词" and str(keyword.style.font.color.rgb) == "115588"


@pytest.mark.parametrize("target", ["html", "docx"])
@pytest.mark.parametrize("declaration,error", [
    ("A: {type: paragraph, basedOn: Missing}", "Missing"),
    ("A: {type: character, basedOn: Normal}", "same style type"),
    ("A: {type: paragraph, basedOn: B}\n    B: {type: paragraph, basedOn: A}", "cycle"),
    ("Normal: {type: character}", "conflicts"),
    ("A: {type: character, alignment: left}", "alignment"),
    ("A: {type: paragraph, size: 11pt}", "size"),
])
def test_invalid_named_style_keeps_previous_output(
    tmp_path: Path, rust_executable: Path, target: str, declaration: str, error: str,
) -> None:
    """A broken parent or ambiguous style must fail before replacing a valid document."""
    source = tmp_path / "invalid.md"
    source.write_text(f"---\npapperSettings:\n  docxStyle:\n    {declaration}\n---\n\nText.\n", encoding="utf-8")
    output = tmp_path / f"output.{target}"
    output.write_bytes(b"previous output")
    result = build(rust_executable, source, output)
    assert result.returncode != 0
    assert error.lower() in (result.stdout + result.stderr).lower()
    assert output.read_bytes() == b"previous output"


@pytest.mark.parametrize("target", ["html", "docx"])
def test_inner_override_does_not_hide_invalid_outer_format(
    tmp_path: Path, rust_executable: Path, target: str,
) -> None:
    """An invalid outer declaration must fail even when only an overriding inner block has text."""
    source = tmp_path / "nested.md"
    source.write_text('::::: {fontSize="0pt"}\n\n::: {fontSize="10pt"}\nParagraph.\n:::\n\n:::::\n', encoding="utf-8")
    result = build(rust_executable, source, tmp_path / f"nested.{target}")
    assert result.returncode != 0
    assert "fontSize" in result.stderr


@pytest.mark.parametrize("postprocess", [True, False])
def test_local_format_applies_to_page_stories_and_explicit_note_blocks(
    tmp_path: Path, rust_executable: Path, postprocess: bool,
) -> None:
    """Prevent formatting disappearing when Word moves paragraphs into a header or note part."""
    source = tmp_path / "stories.md"
    source.write_text('''---
papperSettings:
  docxHeader:
    alignment: center
    content: |
      ::: {size="9pt" align="right" after="4pt"}
      Header with **bold** text.
      :::
---
::: {fontSize="10pt"}
Body with a note.[^note]
:::

[^note]: Ordinary note text.

    ::: {fontSize="8pt"}
    Local note text.
    :::
''', encoding="utf-8")
    output = tmp_path / "stories.docx"
    result = build(rust_executable, source, output, postprocess=postprocess)
    assert result.returncode == 0, result.stdout + result.stderr
    document = Document(output)
    header = next(paragraph for paragraph in document.sections[0].header.paragraphs if paragraph.text)
    assert header.paragraph_format.space_after.pt == 4
    assert header._p.pPr.jc.val == 2
    assert next(run for run in header.runs if run.text.startswith("Header")).font.size.pt == 9
    assert next(run for run in header.runs if run.text == "bold").bold is True
    with ZipFile(output) as archive:
        notes = etree.fromstring(archive.read("word/footnotes.xml"))
        paragraphs = {"".join(node.itertext()): node for node in notes.iter(qn("w:p"))}
        local = paragraphs["Local note text."]
        ordinary = next(node for text, node in paragraphs.items() if "Ordinary note text." in text)
        assert local.find('.//' + qn("w:sz")).get(qn("w:val")) == "16"
        assert ordinary.find('.//' + qn("w:sz")) is None
        assert b"PMT_PARAGRAPH_FORMAT:" not in archive.read("word/footnotes.xml")


@pytest.mark.parametrize("target", ["html", "docx"])
@pytest.mark.parametrize("attributes,error", [
    ('fontSize="0pt"', "fontSize"),
    ('lineSpacing="0"', "lineSpacing"),
    ('bold="maybe"', "bold"),
    ('firstLineIndentChars="-1"', "firstLineIndentChars"),
    ('firstLineIndentChars="0" indentation.hanging="6pt"', "indent"),
    ('paragraphSpacing.aftr="6pt"', "aftr"),
    ('fontFamily="Arial" fontFamily.chinese="SimSun"', "cannot combine"),
    ('font="Arial" font-zh="SimSun"', "cannot combine"),
    ('fontSize="10pt" size="12pt"', "Duplicate"),
])
def test_invalid_local_format_preserves_previous_output(
    tmp_path: Path, rust_executable: Path, target: str, attributes: str, error: str,
) -> None:
    """Reject malformed values and conflicting formats without replacing the user's output."""
    source = tmp_path / "invalid.md"
    source.write_text(f"::: {{{attributes}}}\nParagraph.\n:::\n", encoding="utf-8")
    output = tmp_path / f"output.{target}"
    output.write_bytes(b"previous output")
    result = build(rust_executable, source, output)
    assert result.returncode != 0
    assert error.lower() in (result.stdout + result.stderr).lower()
    assert output.read_bytes() == b"previous output"


@pytest.mark.parametrize("target", ["html", "docx"])
def test_table_inline_text_attributes_apply_to_cells_only(
    tmp_path: Path, rust_executable: Path, target: str,
) -> None:
    """Apply inline table typography to cell paragraphs while keeping captions and cell overrides isolated."""
    source = tmp_path / "table_inline.md"
    source.write_text('''+-------------------+---------------------------------+
| Period            | Details                         |
+:==================+:================================+
| 2020 - 2025       | **Bold** and regular text       |
+-------------------+---------------------------------+
| Note              | ::: {size="9pt"}                |
|                   | Smaller override cell           |
|                   | :::                             |
+-------------------+---------------------------------+

: Summary table {#tbl:summary custom-style="TableNoBorder" size="12pt" line="1.25" color="#005588" bold="false" before="0pt" after="0pt"}
''', encoding="utf-8")
    output = tmp_path / f"table_inline.{target}"
    result = build(rust_executable, source, output)
    assert result.returncode == 0, result.stdout + result.stderr
    if target == "html":
        text = output.read_text(encoding="utf-8")
        document = html.fromstring(text)
        table = document.xpath("//table")[0]
        table_style = table.get("style", "")
        assert "--pmt-table-text-before: 0pt" in table_style
        assert "--pmt-table-text-after: 0pt" in table_style
        assert "data-fontSize" not in text and "data-papper-paragraph-format" not in text
        regular = next(node for node in table.xpath(".//td//p") if "regular text" in " ".join(node.text_content().split()))
        override = next(node for node in table.xpath(".//td//p") if "Smaller override cell" in " ".join(node.text_content().split()))
        caption = table.xpath("./caption")[0]
        assert "font-size: 12pt;" in regular.get("style", "")
        assert "line-height: 1.25;" in regular.get("style", "")
        assert "color: #005588;" in regular.get("style", "")
        assert "margin-top: 0pt;" in regular.get("style", "")
        assert "margin-bottom: 0pt;" in regular.get("style", "")
        assert regular.xpath(".//strong")[0].text_content() == "Bold"
        assert "font-size: 9pt;" in override.get("style", "")
        assert "color: #005588;" in override.get("style", "")
        assert "font-size: 12pt" not in (caption.get("style") or "")
        return
    document = Document(output)
    table = document.tables[0]
    regular_p = table.cell(1, 1).paragraphs[0]
    override_p = table.cell(2, 1).paragraphs[0]
    assert regular_p.paragraph_format.space_before.pt == 0
    assert regular_p.paragraph_format.space_after.pt == 0
    assert regular_p.paragraph_format.line_spacing == pytest.approx(1.25, abs=0.01)
    assert next(run for run in regular_p.runs if "regular" in run.text).font.size.pt == 12
    assert next(run for run in regular_p.runs if "regular" in run.text).font.color.rgb == (0x00, 0x55, 0x88)
    assert next(run for run in regular_p.runs if run.text == "Bold").bold is True
    assert next(run for run in override_p.runs if "Smaller" in run.text).font.size.pt == 9
    assert next(run for run in override_p.runs if "Smaller" in run.text).font.color.rgb == (0x00, 0x55, 0x88)
    caption_p = next(p for p in document.paragraphs if "Summary table" in p.text)
    assert all(run.font.size is None or run.font.size.pt != 12 for run in caption_p.runs)
    assert "PMT_PARAGRAPH_FORMAT:" not in document.element.xml
