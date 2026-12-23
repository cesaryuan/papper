"""Verify configured page geometry in actual native DOCX builds."""

import os
import subprocess
from pathlib import Path
from zipfile import ZipFile

import pytest
from docx import Document
from docx.oxml.ns import qn
from lxml import etree

from native_support import ROOT, papper_command


@pytest.mark.parametrize("mathtype", [False, True])
def test_docx_page_margins_and_equation_tabs_follow_text_width(tmp_path: Path, mathtype: bool) -> None:
    """Apply page margins while keeping numbered equations inside the resulting text area."""
    source = tmp_path / "paper.md"
    source.write_text("---\ntitle: Geometry\n---\n\n$$ x+y $$ {#eq:sum}\n\nwhere $x$ is a value.\n", encoding="utf-8")
    (tmp_path / "style.yml").write_text(
        "docxPageWidth: 18cm\ndocxPageMargins:\n  top: 2.54cm\n  bottom: 2.54cm\n  left: 3.17cm\n  right: 3.17cm\n",
        encoding="utf-8")
    reference = ROOT / "pandoc/manuscript-template/reference-doc.docx"
    original = reference.read_bytes()
    output = tmp_path / "paper.docx"
    command = [*papper_command(), "build", "docx", str(source), "-o", str(output)]
    if not mathtype:
        command.append("--no-mathtype")
    result = subprocess.run(command, cwd=tmp_path,
                            env={**os.environ, "PAPPER_HOME": str(tmp_path / "state"),
                                 "PAPPER_RESOURCE_ROOT": str(ROOT)},
                            capture_output=True, text=True, encoding="utf-8", timeout=90)
    assert result.returncode == 0, result.stdout + result.stderr
    document = Document(output)
    for section in document.sections:
        assert section.page_width.cm == pytest.approx(18, abs=0.001)
        assert section.top_margin.cm == pytest.approx(2.54, abs=0.001)
        assert section.bottom_margin.cm == pytest.approx(2.54, abs=0.001)
        assert section.left_margin.cm == pytest.approx(3.17, abs=0.001)
        assert section.right_margin.cm == pytest.approx(3.17, abs=0.001)
    if mathtype:
        section = document.sections[0]
        text_width = section.page_width.twips - section.left_margin.twips - section.right_margin.twips
        with ZipFile(output) as archive:
            xml = etree.fromstring(archive.read("word/document.xml"))
        paragraphs = xml.xpath(".//w:p[w:r/w:tab][.//o:OLEObject]", namespaces={
            "w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
            "o": "urn:schemas-microsoft-com:office:office"})
        assert len(paragraphs) == 1
        equation = next(paragraph for paragraph in document.paragraphs if paragraph.style.name == "Para Equation")
        assert equation.style.name == "Para Equation"
        # Multiple pPr blocks can discard the style when Word opens the file.
        assert len(paragraphs[0].findall(qn("w:pPr"))) == 1
        assert paragraphs[0].find(f"{qn('w:pPr')}/{qn('w:tabs')}") is None
        assert len(paragraphs[0].findall(f"{qn('w:r')}/{qn('w:tab')}")) == 2
        tabs = equation.style.element.find(f"{qn('w:pPr')}/{qn('w:tabs')}")
        assert tabs is not None
        positions = {tab.get(qn("w:val")): int(tab.get(qn("w:pos"))) for tab in tabs}
        assert positions["center"] == round(text_width / 2)
        assert positions["right"] == text_width
        assert next(paragraph for paragraph in document.paragraphs if paragraph.text.startswith("where")).style.name == "Para Where"
    assert reference.read_bytes() == original


@pytest.mark.parametrize("mathtype", [False, True])
@pytest.mark.parametrize("override", [False, True])
def test_equation_spacing_follows_body_and_para_equation(
    tmp_path: Path, rust_executable: Path, mathtype: bool, override: bool,
) -> None:
    """Keep live Word style inheritance and allow per-property equation overrides."""
    from docx.oxml import OxmlElement
    from docx.shared import Pt

    (tmp_path / "paper.md").write_text(
        '---\ntitle: Spacing\n---\n\n[]{t="toc"}\n\n# Example\n\nInline $a$.\n\n$$ a+b $$ {#eq:sum}\n',
        encoding="utf-8",
    )
    settings = (
        "docxStyle:\n  Body Text:\n    lineSpacing: 1.25\n"
        "    paragraphSpacing: {before: 3pt, after: 6pt}\n"
    )
    if override:
        # Some journal references request a global field update and lack Papper's equation style.
        reference = Document(ROOT / "pandoc/manuscript-template/reference-doc.docx")
        reference.styles["Para Equation"].delete()
        update = OxmlElement("w:updateFields")
        update.set(qn("w:val"), "true")
        reference.settings.element.append(update)
        reference.save(tmp_path / "journal.docx")
        settings += "  Para Equation:\n    lineSpacing: 1.75\n    paragraphSpacing: {after: 8pt}\n"
        settings += "docxReferenceDoc: journal.docx\n"
    (tmp_path / "style.yml").write_text(settings, encoding="utf-8")
    result = subprocess.run(
        [str(rust_executable), "build", "docx", "paper.md", "-o", "paper.docx",
         "--mathtype" if mathtype else "--no-mathtype"], cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "state")},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    doc = Document(tmp_path / "paper.docx")
    assert not doc.settings.element.xpath('./w:updateFields[not(@w:val="false" or @w:val="0")]')
    assert next(p for p in doc.paragraphs if p.text.startswith("Inline")).style.name != "Para Equation"
    if mathtype:
        equations = [p for p in doc.paragraphs if "\t" in p.text and p._p.xpath(".//w:object")]
        assert len(equations) == 1
    else:
        equations = [cell.paragraphs[0] for cell in doc.tables[0].rows[0].cells]
        assert equations[1]._p.xpath(".//m:oMath")
    for p in equations:
        assert p.style.name == "Para Equation"
        assert not p._p.xpath("./w:pPr/w:spacing")
    style = equations[0].style
    assert style.base_style.name == "Body Text"
    assert style.base_style.paragraph_format.line_spacing == 1.25
    assert style.base_style.paragraph_format.space_before == Pt(3)
    assert style.base_style.paragraph_format.space_after == Pt(6)
    assert style.paragraph_format.line_spacing == (1.75 if override else None)
    assert style.paragraph_format.space_before is None
    assert style.paragraph_format.space_after == (Pt(8) if override else None)


def test_convert_page_and_table_widths(tmp_path: Path, rust_executable: Path, snapshot_update: bool) -> None:
    """Keep saved grids, merged cell spans and AutoFit across a Word/Markdown round trip."""
    from docx.shared import Cm, Twips
    from snapshot_utils import assert_snapshot

    doc = Document()
    doc.sections[0].page_width = Cm(18)
    doc.sections[0].left_margin = doc.sections[0].right_margin = Cm(3)
    # The first grid uses percentage width with a merged heading. A captionless
    # table following it must keep its own physical width and layout.
    for kind, total, widths, auto in [
        ("pct", 5000, [1234, 2010, 3560], True),
        ("dxa", 5100, [1437, 3663], False),
        ("auto", 0, [2300, 2900], True),
        ("dxa", 6000, [1800, 4200], True),
    ]:
        if kind == "pct":
            doc.add_paragraph("Table 1 Measurements")
        table = doc.add_table(rows=2, cols=len(widths))
        table.autofit = auto
        for i, size in enumerate(widths):
            table.columns[i].width = Twips(size)
            for j in range(2):
                cell = table.cell(j, i)
                cell.width = Twips(size)
                cell.text = f"{kind} {i}" if j == 0 else str(i)
        if kind == "pct":
            table.cell(0, 1).merge(table.cell(0, 2)).text = "Readings"
        width = table._tbl.tblPr.find(qn("w:tblW"))
        width.set(qn("w:type"), kind)
        width.set(qn("w:w"), str(total))
    # Word can store a preferred total even if it has not computed the grid yet.
    doc.tables[-1].columns[0].width = Twips(0)
    doc.save(tmp_path / "geometry.docx")
    output = tmp_path / "converted"
    env = {**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "state")}
    for cwd, args in [(tmp_path, ["convert", "geometry.docx", "-o", "converted", "--offline"]),
                      (output, ["build", "docx", "geometry.md", "--no-mathtype", "-o", "rebuilt.docx"])]:
        result = subprocess.run([str(rust_executable), *args], cwd=cwd, env=env, capture_output=True,
                                text=True, encoding="utf-8", timeout=90)
        assert result.returncode == 0, result.stdout + result.stderr
    rebuilt = Document(output / "rebuilt.docx")
    assert rebuilt.sections[0].page_width == doc.sections[0].page_width
    for old, new in zip(doc.tables, rebuilt.tables, strict=True):
        assert old.autofit == new.autofit
        assert old._tbl.tblPr.find(qn("w:tblW")).attrib == new._tbl.tblPr.find(qn("w:tblW")).attrib
        if all(c.width for c in old.columns):
            assert [c.width for c in new.columns] == [c.width for c in old.columns]
            assert [c.width for c in new.rows[0].cells] == [c.width for c in old.rows[0].cells]
    md = (output / "geometry.md").read_text(encoding="utf-8")
    assert_snapshot(md, ROOT / "tests/snapshot_cases_convert/page_layout/snapshots-content/table_widths.md",
                    update=snapshot_update)


def test_display_equation_nonbreaking_hyphen_and_overflow_warning(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Keep chapter-numbered equation hyphens non-breaking and warn when a display equation is too wide."""
    manuscript = tmp_path / "equations.md"
    manuscript.write_text(
        "---\n"
        "lang: zh-CN\n"
        "numberSections: true\n"
        "chapters: true\n"
        "papperSettings:\n"
        "  mathtype: true\n"
        "  docxNativeCrossref: true\n"
        "---\n\n"
        "# 绪论\n\n"
        "$$a + b = c$$ {#eq:short}\n\n"
        "$$\\alpha_{s,c,h,w}^{a}=\\text{LN}(w_k^a z_{s,c,h,w})+\\text{LN}(w_q^a z_{s,c,h,w})+\\text{LN}(w_v^a z_{s,c,h,w})+\\text{LN}(w_o^a z_{s,c,h,w})$$ {#eq:wide}\n",
        encoding="utf-8",
    )
    env = {**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "state")}
    result = subprocess.run(
        [str(rust_executable), "build", "docx", str(manuscript), "-o", str(tmp_path / "equations.docx")],
        cwd=tmp_path, env=env, capture_output=True, text=True, encoding="utf-8", timeout=120,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    assert "[WARN] Display equation (1-2)" in result.stderr
    assert "[WARN] Display equation (1-1)" not in result.stderr

    doc = Document(tmp_path / "equations.docx")
    eq_paras = [p for p in doc.paragraphs if p.style.name == "Para Equation"]
    assert len(eq_paras) == 2
    for para in eq_paras:
        assert para._p.xpath(".//w:noBreakHyphen"), "Equation number hyphen must be non-breaking"
