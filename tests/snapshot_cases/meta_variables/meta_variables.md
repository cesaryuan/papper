---
modelName: "*FastNet*"
title: '[]{t="meta" key="modelName"}: Adaptive Sampling'
shortTitle: FastNet Report
project:
  code: P-2026
  lead: Dr. Lin
authors:
  - name: Alice Chen
    affiliation: Signal Lab
  - name: Bob Zhang
    affiliation: Data Center
keywords: [sampling, evaluation, reproducibility]
reviewed: true
summary: |
  Single-paragraph block summary for []{t="meta" key="project.code"}.
notes: |
  First note paragraph for []{t="meta" key="modelName"}.

  Second note paragraph led by []{t="meta" key="project.lead"}.
papperSettings:
  mathtype: false
  pandocMetadata:
    venue: Annual Conference
  docxHeader:
    content: '**[]{t="meta" key="shortTitle"}** · []{t="meta" key="project.code"}'
    alignment: right
  docxFooter:
    content: '[]{t="meta" key="venue"} · Page []{t="pageNum"}'
    alignment: center
---

# Overview of []{t="meta" key="modelName"}

The study **[]{t="meta" key="title"}** belongs to project [[]{t="meta" key="project.code"}]{custom-style="Revision Char"}
led by []{t="meta" key="project.lead"} for []{t="meta" key="venue"}.

Authors: []{t="meta" key="authors.0.name"} and []{t="meta" key="authors.1.name"}.
Keywords (default): []{t="meta" key="keywords"}.
Keywords (custom): []{t="meta" key="keywords" sep="、"}.
Reviewed: []{t="meta" key="reviewed"}.
Optional subtitle: []{t="meta" key="subtitle" default="Draft"}.
Silent optional: [before[]{t="meta" key="missingKey" default=""}after].

Inline single-block summary: []{t="meta" key="summary"}

[]{t="meta" key="notes"}

- Lead: []{t="meta" key="project.lead"}
- First keyword: []{t="meta" key="keywords.0"}

| Field | Value |
| --- | --- |
| Code | []{t="meta" key="project.code"} |
| Venue | []{t="meta" key="venue"} |

: Metadata table for []{t="meta" key="shortTitle"} {#tbl:meta-values}

Footnote check.[^meta-note]

[^meta-note]: Prepared for []{t="meta" key="venue"} under []{t="meta" key="project.code"}.

[]{t="sectionBreak" header='Section: []{t="meta" key="title"}' footer='[]{t="meta" key="project.code"} · []{t="pageNum"}'}

# Next Section

Section headers and footers also resolve metadata variables such as []{t="meta" key="authors.0.name"}.
