"""Verify cross-format t="include" expansion, asset resolution, preview invalidation, and errors."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import urllib.request

from docx import Document
from lxml import html
import pytest

from native_support import ROOT
from test_rust_cli_contract import native_project_factory, native_service_factory


def build(executable: Path, target: str, source: Path, output: Path) -> subprocess.CompletedProcess:
    """Invoke the public build CLI in an isolated directory."""
    args = [str(executable), "build", target, str(source), "-o", str(output)]
    if target == "docx":
        args.append("--no-mathtype")
    return subprocess.run(
        args,
        cwd=source.parent,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT)},
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=90,
    )


@pytest.mark.parametrize("target", ["docx", "html", "latex"])
def test_markdown_include_builds_across_all_targets_with_distinct_chapter_images(
    tmp_path: Path, rust_executable: Path, target: str,
) -> None:
    """Expand nested includes, heading-offset, and colliding chapter-local images across all targets."""
    (tmp_path / "chapters/ch1/images").mkdir(parents=True)
    (tmp_path / "chapters/ch2/images").mkdir(parents=True)
    (tmp_path / "shared").mkdir(parents=True)
    svg1 = '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30"><text x="5" y="20">CH1</text></svg>'
    svg2 = '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30"><text x="5" y="20">CH2</text></svg>'
    svg_shared = '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30"><text x="5" y="20">ROOT</text></svg>'
    (tmp_path / "chapters/ch1/images/fig.svg").write_text(svg1, encoding="utf-8")
    (tmp_path / "chapters/ch2/images/fig.svg").write_text(svg2, encoding="utf-8")
    (tmp_path / "shared/logo.svg").write_text(svg_shared, encoding="utf-8")

    (tmp_path / "chapters/ch1/sub.md").write_text(
        "---\ntitle: Ignored Sub Header\n---\n\n# Sub Topic {#sec:sub}\n\nNested body.\n",
        encoding="utf-8",
    )
    (tmp_path / "chapters/ch1/intro.md").write_text(
        "---\ntitle: Ignored Chapter Header\n---\n\n"
        "# Introduction {#sec:intro}\n\n"
        "Code []{t=\"meta\" key=\"code\"} sees @fig:two and @sec:sub.\n\n"
        "![First](images/fig.svg){#fig:one width=\"40%\"}\n\n"
        "![Shared](shared/logo.svg){#fig:shared width=\"30%\"}\n\n"
        "[]{t=\"include\" path=\"sub.md\" heading-offset=\"1\"}\n",
        encoding="utf-8",
    )
    (tmp_path / "chapters/ch2/method.md").write_text(
        "# Method {#sec:method}\n\n"
        "Back to @fig:one.\n\n"
        "![Second](images/fig.svg){#fig:two width=\"40%\"}\n",
        encoding="utf-8",
    )
    main = tmp_path / "manuscript.md"
    main.write_text(
        "---\ntitle: Main Paper\ncode: INC-42\npapperSettings:\n  mathtype: false\n---\n\n"
        "[]{t=\"include\" path=\"chapters/ch1/intro.md\"}\n"
        "[]{t=\"include\" src=\"chapters/ch2/method.md\" heading-offset=\"1\"}\n",
        encoding="utf-8",
    )
    output = tmp_path / f"out.{target}"
    result = build(rust_executable, target, main, output)
    assert result.returncode == 0, result.stdout + result.stderr

    if target == "docx":
        doc = Document(output)
        headings = [(p.style.name, p.text) for p in doc.paragraphs if p.style.name.startswith("Heading")]
        assert headings == [
            ("Heading 1", "1 Introduction"),
            ("Heading 2", "1.1 Sub Topic"),
            ("Heading 2", "1.2 Method"),
        ]
        full = "\n".join(p.text for p in doc.paragraphs)
        assert "Code INC-42" in full and "Nested body." in full
        assert "Ignored Chapter Header" not in full and "Ignored Sub Header" not in full
    elif target == "html":
        doc = html.fromstring(output.read_text(encoding="utf-8"))
        assert [re.sub(r"\s+", " ", s).strip() for s in doc.xpath("//h1[not(@class='title')]/text()")] == [
            "1 Introduction"
        ]
        assert [re.sub(r"\s+", " ", s).strip() for s in doc.xpath("//h2/text()")] == [
            "1.1 Sub Topic",
            "1.2 Method",
        ]
        srcs = doc.xpath("//img/@src")
        assert "chapters/ch1/images/fig.svg" in srcs
        assert "chapters/ch2/images/fig.svg" in srcs
        assert "shared/logo.svg" in srcs
    else:
        tex = output.read_text(encoding="utf-8")
        assert r"\section" in tex and "Introduction" in tex
        assert r"\subsection" in tex and "Sub Topic" in tex and "Method" in tex
        assert "chapters/ch1/images/fig.svg" in tex
        assert "chapters/ch2/images/fig.svg" in tex
        assert "shared/logo.svg" in tex
        assert "Code INC-42" in tex


@pytest.mark.parametrize("kind", ["missing", "cycle", "unknown_attr"])
def test_invalid_include_fails_without_overwriting_existing_output(
    tmp_path: Path, rust_executable: Path, kind: str,
) -> None:
    """Missing targets, circular includes, and bad options must fail before replacing output."""
    if kind == "cycle":
        (tmp_path / "a.md").write_text('[]{t="include" path="b.md"}\n', encoding="utf-8")
        (tmp_path / "b.md").write_text('[]{t="include" path="a.md"}\n', encoding="utf-8")
        body = '[]{t="include" path="a.md"}\n'
    elif kind == "missing":
        body = '[]{t="include" path="chapters/absent.md"}\n'
    else:
        (tmp_path / "a.md").write_text("ok\n", encoding="utf-8")
        body = '[]{t="include" path="a.md" bogus="1"}\n'
    main = tmp_path / "main.md"
    main.write_text(f"---\npapperSettings:\n  mathtype: false\n---\n\n{body}", encoding="utf-8")
    output = tmp_path / "out.docx"
    output.write_bytes(b"existing-docx")
    result = build(rust_executable, "docx", main, output)
    assert result.returncode != 0
    assert output.read_bytes() == b"existing-docx"


def test_preview_server_invalidates_cache_when_included_file_changes(
    native_service_factory,
) -> None:
    """Editing an included chapter must refresh the resident HTML preview cache."""
    service = native_service_factory()
    project = service.project
    (project.directory / "chapters").mkdir()
    chapter = project.directory / "chapters/ch1.md"
    chapter.write_text("# Chapter One\n\nOriginal chapter text.\n", encoding="utf-8")
    project.source.write_text(
        '---\ntitle: Live\n---\n\n[]{t="include" path="chapters/ch1.md"}\n',
        encoding="utf-8",
    )

    def fetch():
        req = urllib.request.Request(
            f"http://127.0.0.1:{service.port}/convert",
            data=json.dumps({"path": str(project.source), "mode": "exact"}).encode("utf-8"),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=30) as resp:
            return json.loads(resp.read().decode("utf-8"))

    first = fetch()
    assert "Original chapter text." in re.sub(r"\s+", " ", first["output"])
    assert first["cache_hit"] is False

    cached = fetch()
    assert cached["cache_hit"] is True

    chapter.write_text("# Chapter One\n\nUpdated chapter text.\n", encoding="utf-8")
    refreshed = fetch()
    assert refreshed["cache_hit"] is False
    assert "Updated chapter text." in re.sub(r"\s+", " ", refreshed["output"])
