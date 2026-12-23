"""End-to-end tests for ::: {.manual-toc}, []{t="pageRef"}, and convert recovery."""

from __future__ import annotations

import subprocess
from pathlib import Path
from zipfile import ZipFile

from docx import Document
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from lxml import etree

from native_support import papper_command

W_NS = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
W = f"{{{W_NS}}}"


def run_papper(args: list[str], cwd: Path) -> subprocess.CompletedProcess[str]:
    """Run the compiled Papper CLI in an isolated working directory."""
    return subprocess.run(
        [*papper_command(), *args],
        cwd=cwd,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )


def build_static_english_toc_docx(tmp_path: Path, path: Path) -> None:
    """Create a numbered DOCX with a hand-edited static TOC 1..3 block mimicking a Chinese thesis."""
    seed = tmp_path / "seed.md"
    seed.write_text(
        """---
title: Seed
papperSettings:
  mathtype: false
  docxNativeCrossref: true
  pandocMetadata:
    numberSections: true
---

# Contents {.unnumbered}

TOC_PLACEHOLDER

# 绪论

## 研究背景

### 研究动机
""",
        encoding="utf-8",
    )
    res = run_papper(["build", "docx", "-m", str(seed), "-o", str(path), "--no-mathtype"], tmp_path)
    assert res.returncode == 0, res.stdout + res.stderr

    doc = Document(path)
    placeholder = next(p for p in doc.paragraphs if p.text.strip() == "TOC_PLACEHOLDER")

    def insert_toc_line(level: int, label: str, page: str) -> None:
        p = placeholder.insert_paragraph_before()
        p.style = doc.styles[f"toc {level}"]
        p.add_run(label)
        tab_run = OxmlElement("w:r")
        tab_run.append(OxmlElement("w:tab"))
        p._p.append(tab_run)
        p.add_run(page)

    insert_toc_line(1, "Abstract (in Chinese)", "I")
    insert_toc_line(1, "Chapter 1 Introduction", "1")
    insert_toc_line(2, "1.1 Background", "1")
    insert_toc_line(3, "1.1.1 Motivation", "2")
    insert_toc_line(1, "References", "10")
    placeholder._element.getparent().remove(placeholder._element)
    doc.save(path)


def test_manual_toc_and_pageref_docx_html_latex(tmp_path: Path) -> None:
    """Verify DOCX bookmarks/PAGEREF/tab stops, HTML links, and LaTeX pagerefs."""
    md = tmp_path / "doc.md"
    md.write_text(
        """---
title: Manual TOC verification
papperSettings:
  mathtype: false
  docxPageMargins:
    left: 3cm
    right: 3cm
---

# Abstract {.unnumbered}

See methods on page []{t="pageRef" target="sec:methods" result="5"}.

# Contents {.unnumbered}

::: {.manual-toc font-west="Times New Roman"}
- [Abstract](#abstract){page="I"}
- [Chapter 1 Introduction](#sec:intro){page="1"}
  - [1.1 *Background*](#background)
- [Chapter 2 Methods](#sec:methods){link="false"}
- [Appendix A]{page="12"}
- Part I Divider
:::

# Introduction {#sec:intro}

## Background

# Methods {#sec:methods}
""",
        encoding="utf-8",
    )

    docx_out = tmp_path / "doc.docx"
    result = run_papper(["build", "docx", "-m", str(md), "-o", str(docx_out), "--no-mathtype"], tmp_path)
    assert result.returncode == 0, result.stdout + result.stderr

    with ZipFile(docx_out) as archive:
        xml = etree.fromstring(archive.read("word/document.xml"))

    # Collect all bookmark names present in the document.
    bookmarks = {
        el.get(f"{W}name")
        for el in xml.iter(f"{W}bookmarkStart")
        if el.get(f"{W}name")
    }
    page_bookmarks = {name for name in bookmarks if name.lstrip("_").startswith("PapperPage_")}
    assert len(page_bookmarks) == 4  # abstract, sec:intro, background, sec:methods

    # Verify PAGEREF instructions all point to real PapperPage_ bookmarks and are marked dirty.
    pagerefs: list[tuple[str, bool]] = []
    for p in xml.iter(f"{W}p"):
        dirty = False
        for el in p.iter():
            if el.tag == f"{W}fldChar" and el.get(f"{W}fldCharType") == "begin":
                dirty = el.get(f"{W}dirty") == "true"
            elif el.tag == f"{W}instrText" and el.text and "PAGEREF " in el.text:
                pagerefs.append((el.text.strip(), dirty))
    # 1 inline pageRef + 4 manual-toc linked entries.
    assert len(pagerefs) == 5
    for instr, is_dirty in pagerefs:
        assert is_dirty, f"PAGEREF not marked dirty: {instr}"
        target_name = instr.split()[1]
        assert target_name in page_bookmarks, f"PAGEREF target {target_name} missing from bookmarks"
    # link="false" on Chapter 2 Methods must omit \h on its PAGEREF.
    assert any("\\h" not in instr for instr, _ in pagerefs)

    # Verify TOC 1/2 paragraphs have exact section text width (A4 11906 - 2*1701 = 8504 twips)
    # and dot leader, and clear any stale inherited tab positions.
    toc_paragraphs = [
        p for p in xml.iter(f"{W}p")
        if (ppr := p.find(f"{W}pPr")) is not None
        and (st := ppr.find(f"{W}pStyle")) is not None
        and (st.get(f"{W}val") or "").upper().startswith("TOC")
    ]
    assert len(toc_paragraphs) == 6
    # First 5 entries have a tab + page number; the 6th ("Part I Divider") does not.
    for p in toc_paragraphs[:5]:
        tabs = p.findall(f"{W}pPr/{W}tabs/{W}tab")
        right_tabs = [t for t in tabs if t.get(f"{W}val") == "right"]
        assert len(right_tabs) == 1
        pos = int(right_tabs[0].get(f"{W}pos") or "0")
        assert 8490 <= pos <= 8520, f"Unexpected section tab stop pos: {pos}"
        assert right_tabs[0].get(f"{W}leader") == "dot"
    assert toc_paragraphs[5].find(f"{W}pPr/{W}tabs") is None

    # Linked entries (first 3) are wrapped in w:hyperlink without Hyperlink character style.
    for p in toc_paragraphs[:3]:
        hl = p.find(f"{W}hyperlink")
        assert hl is not None and hl.get(f"{W}anchor") in page_bookmarks
    # Chapter 2 Methods had link="false", so no w:hyperlink wrapper.
    assert toc_paragraphs[3].find(f"{W}hyperlink") is None

    # HTML output resolves bare #background to post-crossref #sec:background and drops inline pageRef.
    html_out = tmp_path / "doc.html"
    html_res = run_papper(["build", "html", "-m", str(md), "-o", str(html_out)], tmp_path)
    assert html_res.returncode == 0, html_res.stdout + html_res.stderr
    html_text = html_out.read_text(encoding="utf-8")
    assert 'class="manual-toc"' in html_text
    assert 'href="#sec:background"' in html_text
    assert 'href="#sec:intro"' in html_text
    assert "pageRef" not in html_text
    assert "See methods on page ." in " ".join(html_text.split())

    # LaTeX output renders \dotfill\pageref{...} and static \dotfill 12.
    tex_out = tmp_path / "doc.tex"
    tex_res = run_papper(["build", "latex", "-m", str(md), "-o", str(tex_out)], tmp_path)
    assert tex_res.returncode == 0, tex_res.stdout + tex_res.stderr
    tex_text = tex_out.read_text(encoding="utf-8")
    assert r"\dotfill\pageref{sec:intro}" in tex_text
    assert r"\dotfill 12" in tex_text


def test_manual_toc_missing_target_warns_and_comments(tmp_path: Path) -> None:
    """Missing pageRef targets warn and attach a Papper Word review comment without failing."""
    md = tmp_path / "missing.md"
    md.write_text(
        """---
title: Missing target
papperSettings:
  mathtype: false
---

::: {.manual-toc}
- [Ghost Section](#sec:does-not-exist){page="99"}
:::

See page []{t="pageRef" target="sec:also-missing" result="?"}.
""",
        encoding="utf-8",
    )
    docx_out = tmp_path / "missing.docx"
    result = run_papper(["build", "docx", "-m", str(md), "-o", str(docx_out), "--no-mathtype"], tmp_path)
    assert result.returncode == 0, result.stdout + result.stderr
    assert "Unresolved" in result.stderr
    with ZipFile(docx_out) as archive:
        doc_xml = archive.read("word/document.xml").decode("utf-8")
        assert "PMT_PAPPER_WARNING" not in doc_xml
        assert "word/comments.xml" in archive.namelist()
        comments_xml = archive.read("word/comments.xml").decode("utf-8")
        assert "sec:does-not-exist" in comments_xml
        assert "sec:also-missing" in comments_xml


def test_convert_recovers_static_and_roundtrip_manual_toc(tmp_path: Path) -> None:
    """Convert restores static TOC 1..3 blocks and round-trips Papper manual TOC cleanly."""
    # 1. Static hand-edited English TOC DOCX.
    static_docx = tmp_path / "static_toc.docx"
    build_static_english_toc_docx(tmp_path, static_docx)
    converted_dir = tmp_path / "converted_static"
    res = run_papper(["convert", str(static_docx), "-o", str(converted_dir)], tmp_path)
    assert res.returncode == 0, res.stdout + res.stderr
    converted_md = (converted_dir / "static_toc.md").read_text(encoding="utf-8")
    assert "manual-toc" in converted_md
    assert '[Abstract (in Chinese)]{page="I"}' in converted_md
    assert '[Chapter 1 Introduction](#绪论){page="1"}' in converted_md
    assert '[1.1 Background](#研究背景){page="1"}' in converted_md
    assert '[1.1.1 Motivation](#研究动机){page="2"}' in converted_md
    assert '[References]{page="10"}' in converted_md

    # 2. Round-trip a Papper-built manual TOC DOCX (with real PAGEREF + hyperlink + bookmarks).
    src_md = tmp_path / "roundtrip.md"
    src_md.write_text(
        """---
title: Roundtrip TOC
papperSettings:
  mathtype: false
---

# Abstract {.unnumbered}

Body.

# Contents {.unnumbered}

::: {.manual-toc}
- [Abstract](#abstract){page="I"}
- [Chapter 1 Intro](#sec:intro){page="1"}
  - [1.1 Details](#sec:details){page="2"}
:::

# Intro {#sec:intro}

## Details {#sec:details}
""",
        encoding="utf-8",
    )
    built_docx = tmp_path / "roundtrip.docx"
    build_res = run_papper(["build", "docx", "-m", str(src_md), "-o", str(built_docx), "--no-mathtype"], tmp_path)
    assert build_res.returncode == 0, build_res.stdout + build_res.stderr

    rt_dir = tmp_path / "roundtrip_out"
    rt_res = run_papper(["convert", str(built_docx), "-o", str(rt_dir)], tmp_path)
    assert rt_res.returncode == 0, rt_res.stdout + rt_res.stderr
    rt_md = (rt_dir / "roundtrip.md").read_text(encoding="utf-8")
    assert "manual-toc" in rt_md
    assert "PapperPage_" not in rt_md
    assert '[Abstract](#abstract){page="I"}' in rt_md
    assert '[Chapter 1 Intro](#intro){page="1"}' in rt_md
    assert '[1.1 Details](#details){page="2"}' in rt_md


def test_update_fields_validation_and_word_refresh(tmp_path: Path) -> None:
    """Validate --update-fields target checks and verify real Word pagination refresh on Windows."""
    import sys

    md = tmp_path / "doc.md"
    md.write_text(
        """---
title: Update fields test
papperSettings:
  mathtype: false
---

[]{t="sectionBreak" kind="continuous" pageFormat="upperRoman" pageStart="1" footer='[]{t="pageNum"}'}

# Abstract {.unnumbered}

See methods on page []{t="pageRef" target="sec:methods" result="99"}.

# Contents {.unnumbered}

::: {.manual-toc}
- [Abstract](#abstract){page="X"}
- [Chapter 1 Intro](#sec:intro){page="99"}
- [Chapter 2 Methods](#sec:methods){page="99"}
:::

[]{t="sectionBreak" kind="nextPage" pageFormat="decimal" pageStart="1"}

# Intro {#sec:intro}

First body page.

[]{t="pageBreak"}

# Methods {#sec:methods}

Second body page.
""",
        encoding="utf-8",
    )

    # Non-DOCX target and --export-reference-doc must reject --update-fields cleanly.
    bad_html = run_papper(["build", "html", "-m", str(md), "-o", str(tmp_path / "doc.html"), "--update-fields"], tmp_path)
    assert bad_html.returncode != 0
    assert "--update-fields" in (bad_html.stdout + bad_html.stderr)

    bad_export = run_papper(
        ["build", "docx", "-m", str(md), "--export-reference-doc", str(tmp_path / "ref.docx"), "--update-fields"],
        tmp_path,
    )
    assert bad_export.returncode != 0
    assert "--update-fields" in (bad_export.stdout + bad_export.stderr)

    if sys.platform != "win32":
        return

    out_docx = tmp_path / "updated.docx"
    res = run_papper(
        ["build", "docx", "-m", str(md), "-o", str(out_docx), "--no-mathtype", "--update-fields"],
        tmp_path,
    )
    assert res.returncode == 0, res.stdout + res.stderr

    with ZipFile(out_docx) as archive:
        xml = etree.fromstring(archive.read("word/document.xml"))

    # Collect cached PAGEREF results written back by Microsoft Word.
    pageref_results: list[str] = []
    for p in xml.iter(f"{W}p"):
        in_pageref = False
        separated = False
        buf: list[str] = []
        for el in p.iter():
            if el.tag == f"{W}fldChar":
                kind = el.get(f"{W}fldCharType")
                if kind == "begin":
                    in_pageref, separated, buf = False, False, []
                elif kind == "separate" and in_pageref:
                    separated = True
                elif kind == "end" and in_pageref:
                    pageref_results.append("".join(buf).strip())
                    in_pageref, separated, buf = False, False, []
            elif el.tag == f"{W}instrText" and el.text and "PAGEREF " in el.text:
                in_pageref = True
            elif el.tag == f"{W}t" and in_pageref and separated and el.text:
                buf.append(el.text)
    # Body pageRef (2) + manual TOC entries (I, 1, 2).
    assert pageref_results == ["2", "I", "1", "2"], pageref_results
    # Dirty flags must be cleared so Word does not overwrite them prematurely on open.
    dirty_count = sum(
        1 for el in xml.iter(f"{W}fldChar") if el.get(f"{W}dirty") == "true"
    )
    assert dirty_count == 0
