"""Verify t="meta" metadata variable expansion across targets, precedence, and error cases."""

from __future__ import annotations

import os
from pathlib import Path
import subprocess

from docx import Document
import pytest

from native_support import ROOT


def run_build(
    executable: Path,
    source: Path,
    output: Path,
    *,
    target: str = "docx",
    style_file: Path | None = None,
) -> subprocess.CompletedProcess:
    """Build a temporary manuscript through the public Papper CLI."""
    command = [str(executable), "build", target, str(source), "-o", str(output)]
    if target == "docx":
        command.append("--no-mathtype")
    if style_file is not None:
        command.extend(["--style-file", str(style_file)])
    return subprocess.run(
        command,
        cwd=output.parent,
        env={**os.environ, "PAPPER_RESOURCE_ROOT": str(ROOT)},
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=60,
    )


def test_meta_variables_render_in_latex_and_honor_style_precedence(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Verify LaTeX expansion and style.yml pandocMetadata inheritance vs manuscript override."""
    style = tmp_path / "style.yml"
    style.write_text(
        "pandocMetadata:\n"
        "  project:\n"
        "    code: STYLE-01\n"
        "    lab: Shared Lab\n",
        encoding="utf-8",
    )
    source = tmp_path / "paper.md"
    source.write_text(
        "---\n"
        "title: LaTeX Meta Test\n"
        "project:\n"
        "  code: MANUSCRIPT-02\n"
        "tags: [alpha, beta]\n"
        "blocks: |\n"
        "  First block.\n\n"
        "  Second block.\n"
        "---\n\n"
        "Code: []{t=\"meta\" key=\"project.code\"}; Lab: []{t=\"meta\" key=\"project.lab\"}.\n\n"
        "Tags: []{t=\"meta\" key=\"tags\" sep=\"; \"}; Slashed: []{t=\"meta\" key=\"tags\" sep=\"&#32;/&#32;\"}; Fallback: []{t=\"meta\" key=\"tags.5\" default=\"none\"}.\n\n"
        "[]{t=\"meta\" key=\"blocks\"}\n",
        encoding="utf-8",
    )
    output = tmp_path / "paper.tex"
    result = run_build(rust_executable, source, output, target="latex", style_file=style)
    assert result.returncode == 0, result.stdout + result.stderr
    rendered = output.read_text(encoding="utf-8")
    assert "MANUSCRIPT-02" in rendered
    assert "Shared Lab" in rendered
    assert "alpha; beta" in rendered
    assert "alpha / beta" in rendered
    assert "Fallback: none" in rendered
    assert "First block." in rendered and "Second block." in rendered


def test_meta_variables_expand_in_docx_headers_and_section_stories(
    tmp_path: Path, rust_executable: Path,
) -> None:
    """Verify global and section DOCX headers/footers expand manuscript and style metadata."""
    source = tmp_path / "stories.md"
    source.write_text(
        "---\n"
        "title: Story Title\n"
        "docId: DOC-99\n"
        "papperSettings:\n"
        "  mathtype: false\n"
        "  docxHeader:\n"
        "    content: '[]{t=\"meta\" key=\"title\"} ([]{t=\"meta\" key=\"docId\"})'\n"
        "  docxFooter:\n"
        "    content: '[]{t=\"meta\" key=\"missing\" default=\"Internal\"} · []{t=\"pageNum\"}'\n"
        "---\n\n"
        "Body []{t=\"meta\" key=\"docId\"}.\n\n"
        "[]{t=\"sectionBreak\" header='Sec []{t=\"meta\" key=\"docId\"}' footer='[]{t=\"meta\" key=\"title\"} · []{t=\"pageNum\"}'}\n\n"
        "Second section.\n",
        encoding="utf-8",
    )
    output = tmp_path / "stories.docx"
    result = run_build(rust_executable, source, output, target="docx")
    assert result.returncode == 0, result.stdout + result.stderr
    document = Document(output)
    first, second = document.sections
    assert first.header.paragraphs[0].text == "Story Title (DOC-99)"
    assert first.footer.paragraphs[0].text == "Internal · 1"
    assert second.header.paragraphs[0].text == "Sec DOC-99"
    assert second.footer.paragraphs[0].text == "Story Title · 1"


@pytest.mark.parametrize(
    ("markdown", "expected_error"),
    [
        (
            "---\ntitle: Missing\n---\n\n[]{t=\"meta\" key=\"noSuchKey\"}\n",
            'Metadata key "noSuchKey" was not found',
        ),
        (
            "---\na: '[]{t=\"meta\" key=\"b\"}'\nb: '[]{t=\"meta\" key=\"a\"}'\n---\n\n[]{t=\"meta\" key=\"a\"}\n",
            "Circular metadata reference: a -> b -> a",
        ),
        (
            "---\nproject:\n  code: P-1\n---\n\n[]{t=\"meta\" key=\"project\"}\n",
            'Metadata key "project" resolves to a mapping',
        ),
        (
            "---\nauthors:\n  - name: Alice\n---\n\n[]{t=\"meta\" key=\"authors\"}\n",
            'Metadata list "authors" contains mappings',
        ),
        (
            "---\nauthors:\n  - name: Alice\n---\n\n[]{t=\"meta\" key=\"authors.first.name\"}\n",
            'non-integer segment "first"',
        ),
        (
            "---\nnotes: |\n  First.\n\n  Second.\n---\n\nInline []{t=\"meta\" key=\"notes\"} text.\n",
            "must occupy its own paragraph",
        ),
        (
            "---\ntitle: Bad\n---\n\n[nonempty]{t=\"meta\" key=\"title\"}\n",
            "Metadata directive spans must be empty",
        ),
        (
            "---\ntitle: Bad\n---\n\n[]{t=\"meta\" key=\"title\" unknown=\"1\"}\n",
            "Unknown meta directive attribute: unknown",
        ),
        (
            "---\ntitle: Bad\n---\n\n::: {t=\"meta\" key=\"title\"}\nfallback\n:::\n",
            "not a fenced Div",
        ),
        (
            "---\npapperSettings:\n  mathtype: false\n---\n\n[]{t=\"meta\" key=\"papperSettings.mathtype\"}\n",
            "cannot reference papperSettings",
        ),
        (
            "---\nheaderNote: 'Text^[Footnote.]'\npapperSettings:\n  mathtype: false\n  docxHeader:\n    content: '[]{t=\"meta\" key=\"headerNote\"}'\n---\n\nBody.\n",
            "does not support footnotes or endnotes",
        ),
    ],
)
def test_invalid_meta_directives_fail_clearly_and_preserve_existing_output(
    tmp_path: Path, rust_executable: Path, markdown: str, expected_error: str,
) -> None:
    """Reject broken metadata references explicitly without overwriting prior build outputs."""
    source = tmp_path / "invalid.md"
    source.write_text(markdown, encoding="utf-8")
    output = tmp_path / "existing.docx"
    output.write_bytes(b"preserved-docx")
    result = run_build(rust_executable, source, output, target="docx")
    assert result.returncode != 0
    assert expected_error in (result.stdout + result.stderr)
    assert output.read_bytes() == b"preserved-docx"
