"""Verify user-visible Chinese DOCX builds and style customization."""

from pathlib import Path
import os
import re
import shutil
import subprocess
from native_support import papper_command

import pytest
from docx import Document
from docx.oxml.ns import qn


PNG_PIXEL = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
    "0000000b49444154789c636000020000050001a5f645400000000049454e44ae426082"
)


def run_docx_build(project: Path, cli_args: list[str]) -> tuple[str, Path]:
    """Run the public build command in an isolated manuscript project."""
    output = project / "result.docx"
    environment = os.environ.copy()
    environment["LANG"] = "en-US"
    result = subprocess.run(
        [*papper_command(), "build", "docx", "paper.md", "--no-mathtype", "-o", str(output), *cli_args],
        cwd=project,
        text=True,
        encoding="utf-8",
        errors="replace",
        capture_output=True,
        env=environment,
        timeout=120,
        check=False,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout + result.stderr, output


@pytest.mark.parametrize(
    ("metadata_lang", "style_lang", "cli_args"),
    [
        ("zh-CN", None, []),
        (None, "zh-CN", []),
        ("en-US", None, ["--lang", "zh-cn"]),
        ("en-US", None, ["--lang", "zhcn"]),
    ],
)
def test_chinese_docx_build_numbers_figures_tables_and_formats_headings(
    tmp_path: Path,
    metadata_lang: str | None,
    style_lang: str | None,
    cli_args: list[str],
) -> None:
    """Use manuscript/style metadata or CLI override for the same Chinese DOCX behavior."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    (tmp_path / "figure.png").write_bytes(PNG_PIXEL)
    manuscript = tmp_path / "paper.md"
    original = (
        "---\n"
        + (f"lang: {metadata_lang}\n" if metadata_lang is not None else "")
        + "title: 中文标题\n"
        "references:\n"
        "  - id: csl-sample\n"
        "    type: article-journal\n"
        "    author:\n"
        "      - family: Wang\n"
        "        given: Wei\n"
        "    title: CSL Sample Article\n"
        "    container-title: Journal of Example Research\n"
        "    issued: {date-parts: [[2024]]}\n"
        "    volume: 5\n"
        "    page: 1-10\n"
        "    DOI: 10.1234/pmt-csl-sample\n"
        "---\n\n"
        "# 第一章\n\n# 第二章\n\n# 第三章\n\n## 第一节 {#sec:section}\n\n"
        "参见 [@sec:section] 和 [@csl-sample]。\n\n"
        "![测试图](figure.png){#fig:one}\n\n"
        "| 列一 | 列二 |\n| --- | --- |\n| 值一 | 值二 |\n\n: 测试表 {#tbl:one}\n"
    )
    manuscript.write_text(original, encoding="utf-8")
    if style_lang is not None:
        (tmp_path / "style.yml").write_text(
            f"docxShowLineNumbers: 连续\npandocMetadata:\n  lang: {style_lang}\n",
            encoding="utf-8",
        )

    output_log, output = run_docx_build(tmp_path, cli_args)

    assert "Could not load translations" not in output_log
    assert "has no translation defined" not in output_log
    assert manuscript.read_text(encoding="utf-8") == original
    assert not list(tmp_path.glob(".paper.pmt-no-lang-*.md"))
    doc = Document(output)
    text = "\n".join(paragraph.text for paragraph in doc.paragraphs)
    assert "图 3-1" in text
    assert "表 3-1" in text
    assert any(paragraph.text.startswith(("3.1\t", "3.1 ")) for paragraph in doc.paragraphs)
    assert re.search(r"节\s+3\.1", text)
    assert "CSL Sample Article" in text
    assert "10.1234/pmt-csl-sample" not in text
    assert "参考文献" in text


def test_chinese_section_reference_uses_dots_without_links(tmp_path: Path) -> None:
    """Keep dotted section references when crossref emits plain text instead of links."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    (tmp_path / "paper.md").write_text(
        "---\nlang: zh-CN\n---\n\n# 第一章\n\n## 第一节 {#sec:section}\n\n参见 [@sec:section]。\n",
        encoding="utf-8",
    )
    (tmp_path / "style.yml").write_text(
        "pandocMetadata:\n  linkReferences: false\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, [])
    text = "\n".join(paragraph.text for paragraph in Document(output).paragraphs)
    assert re.search(r"节\s+1\.1", text)


@pytest.mark.parametrize(
    ("font_family", "western", "chinese"),
    [
        ("黑体", "黑体", "黑体"),
        ('{western: "Times New Roman", chinese: "宋体"}', "Times New Roman", "宋体"),
    ],
)
def test_docx_style_font_and_bold_work_without_language_mode(
    tmp_path: Path,
    font_family: str,
    western: str,
    chinese: str,
) -> None:
    """Apply string or script-specific fonts in an ordinary DOCX build."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    (tmp_path / "paper.md").write_text("# Heading\n\nBody.\n", encoding="utf-8")
    (tmp_path / "style.yml").write_text(
        f"docxStyle:\n  标题 1: {{fontFamily: {font_family}, bold: false}}\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, [])

    doc = Document(output)
    style = doc.styles["Heading 1"]
    assert style.font.bold is False
    assert style.element.rPr.rFonts.get(qn("w:ascii")) == western
    assert style.element.rPr.rFonts.get(qn("w:hAnsi")) == western
    assert style.element.rPr.rFonts.get(qn("w:eastAsia")) == chinese
    assert all(section._sectPr.find(qn("w:lnNumType")) is not None for section in doc.sections)


@pytest.mark.parametrize("csl_source", ["manuscript", "style"])
def test_explicit_csl_overrides_chinese_docx_default(tmp_path: Path, csl_source: str) -> None:
    """Keep manuscript and style CSL overrides when Chinese defaults apply."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    csl = Path(__file__).resolve().parents[1] / "pandoc" / "csl" / "elsevier-vancouver.csl"
    if csl_source == "style":
        (tmp_path / "style.yml").write_text(
            f"pandocMetadata:\n  csl: '{csl.as_posix()}'\n",
            encoding="utf-8",
        )
    manuscript_csl = f"csl: '{csl.as_posix()}'\n" if csl_source == "manuscript" else ""
    (tmp_path / "paper.md").write_text(
        "---\n" + manuscript_csl +
        "references:\n"
        "  - id: sample\n"
        "    type: article-journal\n"
        "    title: CSL Override Article\n"
        "    issued: {date-parts: [[2024]]}\n"
        "    DOI: 10.1234/pmt-csl-override\n"
        "---\n\nCite [@sample].\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, ["--lang", "zhcn"])

    text = "\n".join(paragraph.text for paragraph in Document(output).paragraphs)
    assert "10.1234/pmt-csl-override" in text


def test_chinese_build_preserves_explicit_crossref_metadata(tmp_path: Path) -> None:
    """Render manuscript cross-reference choices above Chinese language defaults."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    (tmp_path / "figure.png").write_bytes(PNG_PIXEL)
    (tmp_path / "paper.md").write_text(
        "---\n"
        "lang: zh-CN\n"
        "figureTitle: 'Fig. '\n"
        "figPrefix: Fig.\n"
        "---\n\n"
        "参见 @fig:one。\n\n"
        "![测试图](figure.png){#fig:one}\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, [])

    text = "\n".join(paragraph.text for paragraph in Document(output).paragraphs)
    assert "Fig. 1 测试图" in text


def test_chinese_docx_preserves_explicit_heading_style(tmp_path: Path) -> None:
    """Apply user DOCX style choices after Chinese heading defaults."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    (tmp_path / "paper.md").write_text("# 标题\n\n正文。\n", encoding="utf-8")
    (tmp_path / "style.yml").write_text(
        "pandocMetadata:\n  lang: zh-CN\n"
        "docxStyle:\n  标题 1: {fontSize: 四号, bold: true}\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, [])

    heading = Document(output).styles["Heading 1"]
    assert heading.font.size.pt == 14
    assert heading.font.bold is True


def test_chinese_docx_can_explicitly_enable_line_numbers(tmp_path: Path) -> None:
    """Allow an explicit line-number setting to override the Chinese default."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    (tmp_path / "paper.md").write_text("# 标题\n\n正文。\n", encoding="utf-8")
    (tmp_path / "style.yml").write_text(
        "docxShowLineNumbers: true\npandocMetadata:\n  lang: zh-CN\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, [])

    doc = Document(output)
    assert all(section._sectPr.find(qn("w:lnNumType")) is not None for section in doc.sections)


@pytest.mark.parametrize("target", ["docx", "html"])
@pytest.mark.parametrize(
    ("csl_name", "expected_vol"),
    [
        (None, "Vol. 10"),
        ("GB-T-7714—2025（顺序编码，双语，无URL，无DOI）.csl", "v.10"),
    ],
)
def test_chinese_bilingual_bibliography_localizes_english_entries(
    tmp_path: Path,
    target: str,
    csl_name: str | None,
    expected_vol: str,
) -> None:
    """Keep Chinese terms on Chinese entries while localizing English entries to et al./Vol./ed."""
    (tmp_path / "refs.bib").write_text(
        "@article{zh_multi,\n"
        "  author = {{李惠} and {鲍跃全} and {李顺龙} and {张东昱}},\n"
        "  title = {结构健康监测数据科学与工程},\n"
        "  journal = {工程力学},\n"
        "  year = {2015},\n"
        "  volume = {32},\n"
        "  number = {8},\n"
        "  pages = {1-7},\n"
        "  langid = {zh}\n"
        "}\n"
        "@incollection{en_explicit,\n"
        "  author = {Raffaele, M. and Palomba, G. and Sfravara, F. and Rossi, L.},\n"
        "  title = {Numerical evaluation of ships collisions},\n"
        "  booktitle = {Prog. Mar. Sci. Technol.},\n"
        "  volume = {10},\n"
        "  publisher = {IOS Press},\n"
        "  year = {2025},\n"
        "  pages = {958-968},\n"
        "  langid = {en}\n"
        "}\n"
        "@book{en_inferred,\n"
        "  author = {Aktan, E. and Bartoli, I. and Glisic, B. and Smith, J.},\n"
        "  title = {Data Analysis: A Comprehensive Guide},\n"
        "  edition = {2},\n"
        "  publisher = {Academic Press},\n"
        "  address = {New York},\n"
        "  year = {2022}\n"
        "}\n",
        encoding="utf-8",
    )
    csl_line = ""
    if csl_name is not None:
        csl_path = Path(__file__).resolve().parents[1] / "pandoc" / "csl" / csl_name
        csl_line = f"csl: '{csl_path.as_posix()}'\n"
    (tmp_path / "paper.md").write_text(
        "---\n"
        "lang: zh-CN\n"
        "bibliography: refs.bib\n"
        + csl_line
        + "---\n\n"
        "参见 [@zh_multi; @en_explicit; @en_inferred]。\n",
        encoding="utf-8",
    )
    output = tmp_path / f"result.{target}"
    args = [*papper_command(), "build", target, "paper.md", "-o", str(output)]
    if target == "docx":
        args.append("--no-mathtype")
    result = subprocess.run(
        args, cwd=tmp_path, text=True, encoding="utf-8", errors="replace",
        capture_output=True, timeout=120, check=False,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    if target == "docx":
        text = "\n".join(paragraph.text for paragraph in Document(output).paragraphs)
    else:
        text = re.sub(r"\s+", " ", output.read_text(encoding="utf-8"))
    assert "李惠" in text and "张东昱" not in text and "李顺龙，等." in text
    assert "Raffaele M，Palomba G，Sfravara F，et al." in text
    assert expected_vol in text and "卷 10" not in text and "第10卷" not in text
    assert "Aktan E，Bartoli I，Glisic B，et al." in text
    assert "2nd ed." in text and "2nd 版." not in text
    assert "[1]" in text and "[2]" in text and "[3]" in text


EAST_ASIAN_COMPAT_TAGS = [
    "spaceForUL",
    "balanceSingleByteDoubleByteWidth",
    "doNotLeaveBackslashAlone",
    "ulTrailSpace",
    "doNotExpandShiftReturn",
    "adjustLineHeightInTable",
    "useFELayout",
]


@pytest.mark.parametrize(
    ("lang", "balance", "expected_spacing", "expected_flags"),
    [
        ("zh-CN", None, "compressPunctuation", EAST_ASIAN_COMPAT_TAGS),
        ("en-US", None, "doNotCompress", []),
        (
            "zh-CN",
            False,
            "compressPunctuation",
            [t for t in EAST_ASIAN_COMPAT_TAGS if t != "balanceSingleByteDoubleByteWidth"],
        ),
        ("en-US", True, "doNotCompress", ["balanceSingleByteDoubleByteWidth"]),
    ],
)
def test_docx_word_compat_defaults_follow_language_and_balance_override(
    tmp_path: Path,
    lang: str,
    balance: bool | None,
    expected_spacing: str,
    expected_flags: list[str],
) -> None:
    """Match Word's default East Asian compat flags and punctuation compression by language."""
    if not shutil.which("pandoc") or not shutil.which("pandoc-crossref"):
        pytest.skip("Pandoc and pandoc-crossref are required for the DOCX contract")
    balance_block = (
        f"papperSettings:\n  docxBalanceCharacterWidths: {'true' if balance else 'false'}\n"
        if balance is not None
        else ""
    )
    (tmp_path / "paper.md").write_text(
        f"---\nlang: {lang}\n{balance_block}---\n\n# 标题\n\n正文内容，含 English 示例。\n",
        encoding="utf-8",
    )

    _, output = run_docx_build(tmp_path, [])
    settings = Document(output).settings.element
    spacing = settings.find(qn("w:characterSpacingControl"))
    assert spacing is not None and spacing.get(qn("w:val")) == expected_spacing
    compat = settings.find(qn("w:compat"))
    assert compat is not None
    actual_flags = [
        child.tag.split("}")[-1]
        for child in compat
        if child.tag.split("}")[-1] in EAST_ASIAN_COMPAT_TAGS
    ]
    assert actual_flags == expected_flags

