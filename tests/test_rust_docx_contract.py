"""Verify DOCX data preservation, authored styles, and conversion/cache recovery.

Ordinary manuscript output and layout belong to test_build_snapshots.py and
the visual suites; these contracts exercise inputs and state changes that
those fixed fixtures cannot cover.
"""

from __future__ import annotations

import os
import json
import shutil
import subprocess
from pathlib import Path

import pytest

from native_support import ROOT


@pytest.fixture(scope="module")
def rust_postprocessor() -> Path:
    """Build the native standalone package editor for crafted-document contracts."""
    result = subprocess.run(["cargo", "build", "--offline", "-p", "papper-document", "--example", "postprocess_docx"],
                            cwd=ROOT, capture_output=True, text=True, encoding="utf-8", timeout=180)
    assert result.returncode == 0, result.stdout + result.stderr
    return ROOT / "target/debug/examples" / ("postprocess_docx.exe" if os.name == "nt" else "postprocess_docx")


@pytest.fixture(scope="module")
def rust_mathtype_converter() -> Path:
    """Build the package converter for native OLE, layout, and cache behavior checks."""
    result = subprocess.run(["cargo", "build", "--offline", "-p", "papper-document", "--example", "convert_mathtype_docx"],
                            cwd=ROOT, capture_output=True, text=True, encoding="utf-8", timeout=180)
    assert result.returncode == 0, result.stdout + result.stderr
    return ROOT / "target/debug/examples" / ("convert_mathtype_docx.exe" if os.name == "nt" else "convert_mathtype_docx")


@pytest.mark.parametrize("postprocess", [True, False])
def test_docx_custom_properties_avoid_case_collisions_without_losing_values(
    tmp_path: Path, rust_executable: Path, postprocess: bool,
) -> None:
    """Keep Word-readable metadata when manuscript and style keys differ only in case."""
    from docx import Document
    from lxml import etree
    from zipfile import ZipFile

    # The real report failed in Word with both numberSections and numbersections.
    # Differing custom values and an occupied suffix also catch lossy deduplication
    # and a rename that creates a second collision; fixed snapshots miss this input.
    source = tmp_path / "manuscript.md"
    source.write_text("""---
numbersections: true
projectcode: manuscript-code
projectcode_2: reserved-code
---

# Report

Preserved manuscript content.
""", encoding="utf-8")
    (tmp_path / "style.yml").write_text("""pandocMetadata:
  numberSections: true
  projectCode: style-code
""", encoding="utf-8")
    output = tmp_path / "report.docx"
    result = subprocess.run(
        [str(rust_executable), "build", "docx", "-m", str(source), "-o", str(output), "--no-mathtype"],
        cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT),
             "PMT_ENABLE_DOCX_POSTPROCESS": str(postprocess).lower()},
        capture_output=True, text=True, encoding="utf-8", timeout=45,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    with ZipFile(output) as archive:
        properties = etree.fromstring(archive.read("docProps/custom.xml"))
    names = [prop.get("name") for prop in properties]
    assert len(names) == len({name.casefold() for name in names}), names
    project_properties = {
        prop.get("name"): "".join(prop.itertext())
        for prop in properties if prop.get("name").casefold().startswith("projectcode")
    }
    assert sorted(project_properties.values()) == ["manuscript-code", "reserved-code", "style-code"]
    assert project_properties["projectcode_2"] == "reserved-code"
    assert sum(name.casefold().startswith("numbersections") for name in names) == 2
    assert "Preserved manuscript content." in [paragraph.text for paragraph in Document(output).paragraphs]


@pytest.mark.parametrize("has_table_text", [True, False])
@pytest.mark.parametrize("source_style", ["Compact", "First Paragraph", "Body Text"])
def test_native_table_text_preserves_authored_style_or_keeps_source_style(
    tmp_path: Path, rust_postprocessor: Path, has_table_text: bool, source_style: str,
) -> None:
    """Honor reference style inheritance without creating missing table paragraph styles."""
    from docx import Document
    from docx.enum.style import WD_STYLE_TYPE
    from docx.shared import Pt

    document = Document()
    if has_table_text:
        base = document.styles.add_style("Authored Table Base", WD_STYLE_TYPE.PARAGRAPH)
        base.font.size = Pt(13)
        style = document.styles.add_style("Table Text", WD_STYLE_TYPE.PARAGRAPH)
        style.base_style = base
    if source_style not in document.styles:
        document.styles.add_style(source_style, WD_STYLE_TYPE.PARAGRAPH)
    document.add_paragraph("Body contents", style=source_style)
    paragraph = document.add_table(rows=1, cols=1).cell(0, 0).paragraphs[0]
    paragraph.text = "Table contents"
    paragraph.style = source_style
    # Authored cell styles must survive normalization of Pandoc's default styles.
    document.tables[0].cell(0, 0).add_paragraph("Authored cell contents", style="Caption")
    source = tmp_path / "source.docx"
    document.save(source)
    metadata = tmp_path / "metadata.json"
    metadata.write_text(json.dumps({"pmt_settings": {"values": {}, "provided": [], "pandoc_metadata": {}, "reply": None},
                                   "pandoc_metadata": {}, "has_yaml_header": False}), encoding="utf-8")
    output = tmp_path / "output.docx"
    result = subprocess.run([str(rust_postprocessor), str(source), str(output), str(metadata)],
                            capture_output=True, text=True, encoding="utf-8", timeout=30)
    assert result.returncode == 0, result.stdout + result.stderr
    reopened = Document(output)
    paragraph = reopened.tables[0].cell(0, 0).paragraphs[0]
    assert paragraph.text == "Table contents"
    assert paragraph.style.name == ("Table Text" if has_table_text else source_style)
    assert reopened.paragraphs[0].style.name == source_style
    assert reopened.tables[0].cell(0, 0).paragraphs[1].style.name == "Caption"
    if has_table_text:
        assert paragraph.style.base_style.name == "Authored Table Base"
        assert paragraph.style.base_style.font.size.pt == 13
    else:
        assert "Table Text" not in reopened.styles


def test_docx_consecutive_grid_tables_keep_table_text_in_multi_paragraph_cells(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Keep both tables uniformly styled without losing paragraphs inside grid cells."""
    from docx import Document

    source = tmp_path / "grid-tables.md"
    # A blank cell line makes Pandoc use First Paragraph/Body Text throughout
    # the second table; crafted single-cell DOCX tests cannot cover this reader path.
    source.write_text("""Paragraph before the tables.

+-------+-------+
| A     | B     |
+=======+=======+
| 1     | 2     |
+-------+-------+

: First table

+-------+-------+
| C     | D     |
+=======+=======+
| 3     | 4     |
+-------+-------+
| 5     | 6     |
|       |       |
|       | 7     |
+-------+-------+

: Second table

Paragraph after the tables.
""", encoding="utf-8")
    output = tmp_path / "grid-tables.docx"
    result = subprocess.run(
        [str(rust_executable), "build", "docx", "-m", str(source), "-o", str(output), "--no-mathtype"],
        cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PMT_ENABLE_DOCX_POSTPROCESS": "true"},
        capture_output=True, text=True, encoding="utf-8", timeout=45,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    document = Document(output)
    assert len(document.tables) == 2
    expected = [
        [[["A"], ["B"]], [["1"], ["2"]]],
        [[["C"], ["D"]], [["3"], ["4"]], [["5"], ["6", "7"]]],
    ]
    for table, expected_rows in zip(document.tables, expected):
        assert [
            [[paragraph.text for paragraph in cell.paragraphs] for cell in row.cells]
            for row in table.rows
        ] == expected_rows
        for row in table.rows:
            for cell in row.cells:
                for paragraph in cell.paragraphs:
                    assert paragraph.style.name == "Table Text", paragraph.text
    for text in ["Paragraph before the tables.", "Paragraph after the tables."]:
        paragraph = next(paragraph for paragraph in document.paragraphs if paragraph.text == text)
        assert paragraph.style.name != "Table Text"


def test_native_package_editor_preserves_unknown_parts_and_cancels_inherited_equation_tabs(
    tmp_path: Path, rust_postprocessor: Path,
) -> None:
    """Preserve embedded data and style precedence in a document with custom equation tabs."""
    from docx import Document
    from docx.enum.text import WD_TAB_ALIGNMENT
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn
    from docx.shared import Inches, Pt
    from lxml import etree
    from zipfile import ZipFile, ZIP_DEFLATED

    document = Document()
    document.sections[0].page_width = Inches(8.5)
    document.sections[0].left_margin = Inches(1)
    document.sections[0].right_margin = Inches(1.5)
    document.styles["Body Text"].paragraph_format.tab_stops.add_tab_stop(Inches(1))
    equation = document.add_paragraph()
    equation.add_run("\t")
    math = OxmlElement("m:oMath")
    math_run = OxmlElement("m:r")
    math_text = OxmlElement("m:t")
    math_text.text = "x=1"
    math_run.append(math_text)
    math.append(math_run)
    equation._p.append(math)
    equation.add_run("\t(1)")
    equation.paragraph_format.tab_stops.add_tab_stop(Inches(2), WD_TAB_ALIGNMENT.CENTER)
    equation.paragraph_format.space_before = Pt(3)
    equation.paragraph_format.space_after = Pt(18)
    equation.paragraph_format.line_spacing = 2
    source = tmp_path / "source.docx"
    document.save(source)
    payload = bytes(range(256)) * 3
    with ZipFile(source, "a", ZIP_DEFLATED) as archive:
        archive.writestr("customXml/preserved-user-data.bin", payload)
    metadata = tmp_path / "metadata.json"
    metadata.write_text(json.dumps({"pmt_settings": {"values": {}, "provided": [], "pandoc_metadata": {}, "reply": None},
                                   "pandoc_metadata": {}, "has_yaml_header": False}), encoding="utf-8")
    target = tmp_path / "target.docx"
    result = subprocess.run([str(rust_postprocessor), str(source), str(target), str(metadata)],
                            capture_output=True, text=True, encoding="utf-8", timeout=30)
    assert result.returncode == 0, result.stdout + result.stderr
    with ZipFile(target) as archive:
        assert archive.read("customXml/preserved-user-data.bin") == payload
    reopened = Document(target)
    paragraph = reopened.paragraphs[0]
    assert paragraph.style.name == "Para Equation"
    assert paragraph.style.base_style.name == "Body Text"
    assert paragraph.paragraph_format.space_before.pt == 3
    assert paragraph._p.pPr.find(qn("w:tabs")) is None
    assert dict(paragraph._p.pPr.find(qn("w:spacing")).attrib) == {qn("w:before"): "60"}
    assert [(tab.position.inches, tab.alignment) for tab in paragraph.style.paragraph_format.tab_stops] == [
        (1, WD_TAB_ALIGNMENT.CLEAR), (3, WD_TAB_ALIGNMENT.CENTER), (6, WD_TAB_ALIGNMENT.RIGHT),
    ]
    assert reopened.styles["Body Text"].paragraph_format.tab_stops[0].position.inches == 1
    # Canonical XML compares the formula itself without depending on inherited
    # namespace declaration order chosen by the package serializer.
    assert etree.tostring(paragraph._p.find(qn("m:oMath")), method="c14n", exclusive=True) == etree.tostring(
        math, method="c14n", exclusive=True,
    )


def test_native_mathtype_preserves_failed_formulas_layout_and_invalidates_corrupt_cache(
    tmp_path: Path, rust_mathtype_converter: Path, monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Keep unsupported OMML and attachments while matching real OLE/WMF and recovering bad caches."""
    from docx import Document
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn
    from docx.shared import Pt
    from lxml import etree
    from zipfile import ZipFile, ZIP_DEFLATED

    document = Document()
    # A failed editable translation falls back to OMML. A rejected preview is fatal.
    unsupported = r"\cfrac[l]{a}{b}"
    formulas = [("inline", "x_1"), ("display", unsupported), ("display", "y+2"), ("inline", "x_1")]
    for style, latex in formulas:
        paragraph = document.add_paragraph()
        marker = paragraph.add_run(f"MTLATEX:{style}:{latex}")
        marker.font.hidden = True
        marker.font.size = Pt(10.5)
        math = OxmlElement("m:oMath")
        math_run = OxmlElement("m:r")
        text = OxmlElement("m:t")
        text.text = latex
        math_run.append(text)
        math.append(math_run)
        paragraph._p.append(math)
    source = tmp_path / "marked.docx"
    document.save(source)
    payload = b"Unrelated custom data must survive native equation conversion\x00\xff"
    with ZipFile(source, "a", ZIP_DEFLATED) as archive:
        archive.writestr("customXml/attachment.bin", payload)
    metadata = tmp_path / "metadata.json"
    metadata.write_text(json.dumps({"pmt_settings": {"values": {"mathtypeConversionMethod": "rust", "mathtypeSvgBackend": "typst", "mathtypeTypstMathFont": "XITS Math"},
                                                   "provided": [], "pandoc_metadata": {}, "reply": None},
                                    "pandoc_metadata": {}, "has_yaml_header": False}), encoding="utf-8")
    target = tmp_path / "native.docx"
    # An authored resource tree without converter DLLs must still produce real
    # equations: both Rust equation libraries are linked into the executable.
    native_resources = tmp_path / "native-resources"
    (native_resources / "pandoc").mkdir(parents=True)
    (native_resources / "mathtype").mkdir()
    shutil.copy2(ROOT / "pandoc/pandoc-html.yml", native_resources / "pandoc/pandoc-html.yml")
    shutil.copy2(ROOT / "src/pandoc_manuscript/mathtype/Times+Symbol 12.eqp",
                 native_resources / "mathtype/Times+Symbol 12.eqp")
    environment = {**os.environ, "PAPPER_RESOURCE_ROOT": str(native_resources), "PAPPER_HOME": str(tmp_path / "home")}

    def run_converter() -> subprocess.CompletedProcess[str]:
        """Run the native converter against the current source and existing output."""
        return subprocess.run(
            [str(rust_mathtype_converter), str(source), str(target), str(metadata), str(tmp_path)],
            env=environment, capture_output=True, text=True, encoding="utf-8", timeout=90,
        )

    def convert() -> dict:
        """Read the conversion report for a successful publication."""
        result = run_converter()
        assert result.returncode == 0, result.stdout + result.stderr
        return json.loads(result.stdout.strip())

    first = convert()
    assert first == {"total": 4, "converted": 3, "failures": 1, "cache_hits": 1}
    original_parts = {}
    with ZipFile(target) as archive:
        assert archive.read("customXml/attachment.bin") == payload
        xml = etree.fromstring(archive.read("word/document.xml"))
        assert b"MTLATEX:" not in archive.read("word/document.xml")
        ns = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
              "m": "http://schemas.openxmlformats.org/officeDocument/2006/math",
              "o": "urn:schemas-microsoft-com:office:office"}
        assert xml.xpath("count(.//o:OLEObject)", namespaces=ns) == 3
        assert xml.xpath(".//m:oMath//m:t/text()", namespaces=ns) == [unsupported]
        for index in (0, 2, 3):
            ole = archive.read(f"word/embeddings/mathtype_formula_{index + 1}.bin")
            wmf = archive.read(f"word/media/mathtype_formula_{index + 1}.wmf")
            assert ole.startswith(bytes.fromhex("d0cf11e0a1b11ae1"))
            assert wmf.startswith(bytes.fromhex("d7cdc69a"))
            original_parts[index] = (ole, wmf)
        assert original_parts[0] == original_parts[3]
        # A display formula must not inherit inline baseline positioning.
        display = xml.xpath(".//w:r[o:OLEObject or w:object/o:OLEObject[@ShapeID='_x0000_i3003']]", namespaces=ns)
        assert display and not display[0].xpath("w:rPr/w:position", namespaces=ns)
        inline = xml.xpath(".//w:r[w:object/o:OLEObject[@ShapeID='_x0000_i3001']]/w:rPr/w:position/@w:val", namespaces=ns)
        metadata_path = next(preview.parent / "metadata.json" for preview in (tmp_path / "home").rglob("preview.wmf")
                             if preview.read_bytes() == original_parts[0][1])
        baseline = json.loads(metadata_path.read_bytes())["mathtype"]["baseline_from_bottom_pt"]
        assert inline == [str(-round(baseline * 2))]
    assert convert()["cache_hits"] == 3
    caches = list((tmp_path / "home").rglob("equation.ole.bin"))
    assert len(caches) == 2
    for cached in caches:
        cached.write_bytes(b"broken cache must never enter a document")
    recovered = convert()
    assert recovered == first
    with ZipFile(target) as archive:
        assert archive.read("word/embeddings/mathtype_formula_1.bin") == original_parts[0][0]
        assert archive.read("word/media/mathtype_formula_1.wmf") == original_parts[0][1]
    previous = target.read_bytes()
    document.paragraphs[1].runs[0].text = r"MTLATEX:display:\frac{"
    document.save(source)
    error = run_converter()
    assert error.returncode != 0
    assert "typst preview failed for equation 2" in error.stderr and r"\frac{" in error.stderr
    assert target.read_bytes() == previous


def test_markdown_mathtype_build_preserves_control_space_and_supports_mspace(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Convert the reported equation shapes through Lua markers, native OLE, and Typst previews."""
    from lxml import etree
    from zipfile import ZipFile
    import io
    import olefile
    import re

    source = tmp_path / "spacing.md"
    source.write_text(r"""---
mathtypeConversionMethod: rust
mathtypeSvgBackend: typst
---

$$\left\{ \begin{aligned}
 & U_n(\omega) = H_n(\omega) F_e(\omega) \\
 & U_m(\omega) = H_m(\omega) F_e(\omega)
\end{aligned} \right.\ $$ {#eq:control-space}

$$\mathcal{L}_{adv} = \sum_{i=1}^{n_s}\mspace{2mu}\gamma(y_i) + \sum_{j=1}^{n_t}\mspace{2mu}\eta(x_j)$$ {#eq:adversarial}

$$\mathcal{L}_{total} = \lambda_d\sum_{m=1}^{N_m}\mspace{2mu}\left(L_{adv}+L_{cov}\right) + \lambda_e\sum_{m=1}^{N_m}\mspace{2mu}L_{ent}$$ {#eq:total}

$$xy$$

$$x\mspace{1mu}y$$

$$x\mspace{2mu}y$$
""", encoding="utf-8")
    target = tmp_path / "spacing.docx"
    result = subprocess.run(
        [str(rust_executable), "build", "docx", "-m", str(source), "-o", str(target)],
        cwd=tmp_path,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT), "PAPPER_HOME": str(tmp_path / "home")},
        capture_output=True, text=True, encoding="utf-8", timeout=90,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    with ZipFile(target) as archive:
        document = archive.read("word/document.xml")
        root = etree.fromstring(document)
        ns = {"m": "http://schemas.openxmlformats.org/officeDocument/2006/math",
              "o": "urn:schemas-microsoft-com:office:office"}
        assert root.xpath("count(.//o:OLEObject)", namespaces=ns) == 6
        assert not root.xpath(".//m:oMath", namespaces=ns)
        assert b"MTLATEX:" not in document
        # A dropped or fixed-width space may render successfully but change the equation.
        shapes = root.xpath("//*[local-name()='shape']/@style")
        plain, small, thin = [float(re.search(r"width:([\d.]+)pt", style)[1]) for style in shapes[-3:]]
        assert plain < small < thin
        for index in range(1, 7):
            wmf = archive.read(f"word/media/mathtype_formula_{index}.wmf")
            assert wmf.startswith(bytes.fromhex("d7cdc69a"))
            with olefile.OleFileIO(io.BytesIO(archive.read(f"word/embeddings/mathtype_formula_{index}.bin"))) as ole:
                native = ole.openstream("Equation Native").read()
                # Preview compatibility must preserve the recoverable equation source.
                if index == 1:
                    assert b"\\right.\\ " in native
                elif index == 5:
                    assert b"\\mspace{1mu}" in native
                elif index != 4:
                    assert b"\\mspace{2mu}" in native


@pytest.mark.parametrize("part", ["body", "header", "footer"])
def test_native_docx_preserves_angle_bracket_notation(
    tmp_path: Path, rust_postprocessor: Path, part: str,
) -> None:
    """Preserve literal scientific notation without rejecting it as unrendered HTML."""
    from docx import Document

    document = Document()
    paragraph = (
        document.add_paragraph()
        if part == "body"
        else getattr(document.sections[0], part).paragraphs[0]
    )
    # Word can split the reported <k> notation across runs; validation must
    # accept the joined text and preserve every character in the saved result.
    for text in ["式中，<", "k", ">为网络的平均度；<degree>、<K> 和 <k:avg> 为其他记号"]:
        paragraph.add_run(text)
    expected = paragraph.text
    source = tmp_path / "notation.docx"
    document.save(source)
    metadata = tmp_path / "metadata.json"
    metadata.write_text(json.dumps({"pmt_settings": {"values": {}, "provided": [], "pandoc_metadata": {}, "reply": None},
                                   "pandoc_metadata": {}, "has_yaml_header": False}), encoding="utf-8")
    output = tmp_path / "output.docx"
    result = subprocess.run([str(rust_postprocessor), str(source), str(output), str(metadata)],
                            capture_output=True, text=True, encoding="utf-8", timeout=30)
    assert result.returncode == 0, result.stdout + result.stderr
    reopened = Document(output)
    actual = (
        reopened.paragraphs[0]
        if part == "body"
        else getattr(reopened.sections[0], part).paragraphs[0]
    )
    assert actual.text == expected


def test_native_docx_preserves_unrendered_syntax_with_review_comments(
    tmp_path: Path, rust_postprocessor: Path,
) -> None:
    """Retain suspect text and anchor each review comment in the body, including footer warnings."""
    from docx import Document
    from docx.oxml.ns import qn
    from lxml import etree
    from zipfile import ZipFile

    metadata = tmp_path / "metadata.json"
    metadata.write_text(json.dumps({"pmt_settings": {"values": {}, "provided": [], "pandoc_metadata": {}, "reply": None},
                                   "pandoc_metadata": {}, "has_yaml_header": False}), encoding="utf-8")
    output = tmp_path / "previous.docx"
    source = tmp_path / "broken.docx"

    def postprocess() -> str:
        """Postprocess the source DOCX and return the warnings a user sees."""
        result = subprocess.run([str(rust_postprocessor), str(source), str(output), str(metadata)],
                                capture_output=True, text=True, encoding="utf-8", timeout=30)
        assert result.returncode == 0, result.stdout + result.stderr
        return result.stderr

    for text in [
        "Equation (Equation 6)", "Table 3 Table 3", "[@citation]", "::: {.note}", "Figure 2.1 Figure 2.1",
        "<div>", "</span>", '<img src="figure.png">', "<BR/>", "<!-- unrendered comment -->",
        "式中，<k>为网络的平均度 <span>残留标签</span>",
    ]:
        document = Document()
        footer = text.startswith("Figure")
        if footer:
            document.add_paragraph("A valid body")
            document.sections[0].footer.paragraphs[0].text = text
        else:
            document.add_paragraph(text)
        document.save(source)
        assert "DOCX syntax check" in postprocess(), text
        # Reprocessing an annotated document must not duplicate its warning.
        shutil.copyfile(output, source)
        postprocess()
        reopened = Document(output)
        anchor = reopened.paragraphs[0]
        assert (reopened.sections[0].footer.paragraphs[0] if footer else anchor).text == text
        with ZipFile(output) as archive:
            comment, = etree.fromstring(archive.read("word/comments.xml"))
        assert comment.get(qn("w:author")) == "Papper"
        assert anchor._p.xpath(".//w:commentReference/@w:id") == [comment.get(qn("w:id"))]
        message = "".join(comment.itertext())
        assert text in message and ("Source: Footer" if footer else "Source: Body") in message
    # Formula TeX is an intermediate hidden marker, not final visible text; it
    # can legally contain strings that resemble broken prose references.
    document = Document()
    paragraph = document.add_paragraph("A valid formula follows")
    hidden = paragraph.add_run(r"MTLATEX:inline:\text{Figure Figure}")
    hidden.font.hidden = True
    source = tmp_path / "marker.docx"
    document.save(source)
    assert "DOCX syntax check" not in postprocess()
    with ZipFile(output) as archive:
        assert "word/comments.xml" not in archive.namelist()
    assert Document(output).paragraphs[0].text.startswith("A valid formula follows")

    # A genuinely invalid package must still leave the previous successful build intact.
    previous = output.read_bytes()
    source.write_bytes(b"incomplete DOCX")
    failed = subprocess.run([str(rust_postprocessor), str(source), str(output), str(metadata)],
                            capture_output=True, text=True, encoding="utf-8", timeout=30)
    assert failed.returncode != 0
    assert output.read_bytes() == previous
