# Academic Prose & AI-Tone Audit Guide

Papper provides a native `papper audit` workflow to measure both traditional AI writing habits (inflated vocabulary, trailing participial modifiers, decorative em-dashes, empty elevation) and the opposite failure mode ("telegraph/engineering-log" prose that lacks academic cadence and logical cohesion). Use `papper audit` together with your writing agent to diagnose drafts against calibrated human-paper baselines before editing.

## Quick Start & Commands

Run `papper audit` on any Papper Markdown manuscript to get a read-only diagnostic report, optionally export semantic candidates for sentence-level review, and compare before/after revisions.

```bash
# Detect bidirectional baseline deviations and localized hits
papper audit manuscript.md

# Include section-level breakdown and save machine-readable JSON
papper audit manuscript.md --section-breakdown --json -o before.json

# Export 8 semantic-layer candidate groups for closed-label review
papper audit manuscript.md --candidates candidates.json

# Generate a before/after Markdown or HTML comparison report
papper audit report before.md after.md \
  --before before.json --after after.json \
  --semantic candidates_labeled.json --out audit-report.md --format md

# List built-in profiles, calibrate a custom profile, or run unpaired exploratory discovery
papper audit profiles
papper audit calibrate --lang en --input ./human_md --out ./audit-profile.json
papper audit discover --lang en --human ./human_md --ai ./ai_md --min-df 0.4 --top 20
```

## Language & Baseline Profile Resolution

When you run `papper audit` without specifying `--profile`, Papper resolves the active baseline deterministically from highest to lowest priority, and prints the exact resolution reason at the top of the report.

1. **Explicit `--profile <name|path>`**: Select a built-in profile (`civil-zh-phd`, `civil-en-journal`) or pass any custom JSON file path.
2. **Explicit `--lang <zh|en>`**: Map Chinese tags (`zh`, `zh-CN`, `zh-Hans`) to `civil-zh-phd` and English tags to `civil-en-journal`.
3. **Project-local `audit-profile.json`**: Automatically loaded if placed beside the manuscript or in the project root.
4. **Document metadata**: Reads `lang:` from the manuscript YAML header, or falls back to `pandocMetadata.lang` in `style.yml`.
5. **Automatic prose script detection**: When no explicit `lang` is set anywhere, Papper measures the Han-character share of cleaned prose (threshold `>= 15%` selects Chinese `civil-zh-phd`; otherwise English `civil-en-journal`) and reports the detected percentage.

## Bidirectional Metric Tiers

Academic prose fails in two opposite directions: over-decorated AI phrasing (above human `P90`) and flat, fragmented engineering-log prose (below human `P10`). Every finding is graded by modification risk.

### Bidirectional `[P10, P50, P90]` Register & Rhythm

These distributional metrics show whether a draft drifts too short and fragmented or too bloated and uniform relative to pre-2023 published human papers. Do not mechanically force individual sentences to hit a numeric target; treat deviations as section-level revision cues.

- **`mean_sent_words` / `mean_sent_zh`**: Below `P10` indicates choppy telegraph prose; above `P90` indicates overloaded run-on clauses.
- **`sent_len_cv`**: Measures sentence-length variation. Below `P10` indicates flat, monotonous rhythm across all tested LLMs.
- **`long_sent_ge30_ratio` / `long_sent_ge45_ratio`** and **`commas_per_sent`**: Measure multi-clause academic argumentation depth.
- **`connector_per_1k`**: Measures explicit causal, contrastive, and progressive academic cohesion.
- **`passive_sent_ratio`** (English), **`hedge_per_1k`** (English), **`first_person_per_1k`** (English), **`plain_anchor_per_1k`** (Chinese `可以 / 为了 / 一般`), **`en_mtld` / `zh_mtld`** (lexical diversity to catch synonym cycling), and **`disc_cite_per_1k`** (Discussion literature-dialogue citation rate, evaluated only when a dedicated Discussion section exists and the Introduction cites prior work): Track authentic human academic register, natural term reuse, and disciplinary dialogue.

### Localized, Structural Report-Style & Fingerprint Tiers (`A / B / C / F / X`)

Localized hits report line numbers, sections, matched text, and concrete rewrite directions so you can review every edit before changing the manuscript.

- **Tier `A` (Mechanical / High-Confidence)**: Empty grandiosity (`paves the way`, `奠定了坚实基础`, `全面揭示`), framing cliches (`不是……而是……`), interrogative section headings, and colloquial debugging words (`开关`, `手头`, `去掉`).
- **Tier `B` (Structural Rewrite)**: Inflated AI vocabulary (`pivotal`, `underscore`, `notably`, `intricate`, `seamlessly`), trailing participial wrap-ups (`, thereby highlighting...`), and redundant Chinese topic shells (`对于……而言`, `在……方面`).
- **Tier `C` (Technical-Report & Structural Cues)**: Document-level indicators that a draft reads like an engineering test report rather than an academic paper—specifically overloaded numeric density in the Abstract (`abstract_num_per_100`), high density of raw sample/view/specimen IDs in body prose (`case_id_per_1k`), and a high fraction of Results paragraphs opening with figure/table/case IDs rather than claim-first findings (`results_data_first_ratio`), alongside adjacent syntactic isomorphism (`iso2_per_100p`). Treat these as author-reviewed restructuring prompts rather than blind deletions.
- **Tier `F` (Model Fingerprints)**: Features whose direction or density diverges across models (English em-dashes, `specifically` openers, `rather than`, `across / alongside / within` preposition spikes, `workflow` jargon; Chinese semicolons, GPT `因而 / 依据 / 选取 / 考察` and Gemini `涵盖 / 开展 / 依托 / 具备 / 架构` clusters). Review each occurrence in context rather than deleting blindly.
- **Tier `X` (Protected Academic Conventions)**: Verified human-paper norms that must never be stripped to "remove AI tone", including English passive voice, semicolons, `however`, `furthermore`, `robust`, Chinese `当……时` condition clauses, standard Chinese dissertation transitions (`综上所述`, `具有重要意义`, `值得注意的是`), and coherent paragraph-to-paragraph logical progression.

## Semantic Layer

Eight academic writing and technical-report defects cannot be measured by surface regex alone. Run `papper audit <manuscript.md> --candidates candidates.json` and have your writing agent label each candidate independently using only the closed labels below, without relying on whole-document impressions.

### 1. Term Drift (`term_drift`)

Checks whether the same method, specimen, model, or physical quantity is needlessly renamed across synonyms within a single paragraph (for example alternating `framework / paradigm / mechanism / approach` for the same proposed algorithm).

- Closed labels: `consistent` | `minor_drift_1` | `severe_drift_2plus` | `uncertain`
- Edit action: Unify synonym chains back to the canonical technical term with zero information loss.

### 2. Introduction Funnel (`intro_funnel`)

Checks whether the Introduction follows a clear academic funnel: engineering motivation, structured critique of prior work, an explicit research gap, and concise paper contributions.

- Closed labels: `complete_funnel` | `weak_gap_or_critique` | `missing_contributions` | `log_style_opening` | `uncertain`
- Edit action: Add missing synthesis or contribution framing without inventing unsupported claims.

### 3. Literature Synthesis (`lit_synthesis`)

Checks consecutive citation-bearing sentences in the Introduction or Related Work to distinguish analytical grouping from enumerative "Author A did X; Author B did Y" lists.

- Closed labels: `analytical_synthesis` | `mixed` | `enumerative_list` | `uncertain`
- Edit action: Group cited studies by mechanism, assumption, or limitation and state the shared engineering gap.

### 4. Results Mechanism Jump (`result_mechanism`)

Checks quantitative paragraphs in Results and Discussion to distinguish pure table-reading ("A is 1.2%, B is 0.8%") from mechanical or algorithmic explanation of why the trend occurs.

- Closed labels: `has_mechanism` | `numbers_only` | `uncertain`
- Edit action: Ask the author for or surface the physical/mechanical cause already supported by the data; never fabricate physical interpretations.

### 5. Process Log Leakage (`process_leak`)

Checks Method, Results, and Discussion paragraphs for internal development or QA log artifacts (early debugging splits, discarded pilot runs, or implementation scratch notes that belong in supplementary material or should be removed).

- Closed labels: `publication_prose` | `minor_process_detail` | `dev_log_leak` | `uncertain`
- Edit action: Reframe into clean experimental design or move auxiliary diagnostics to supplementary material.

### 6. Paragraph Ending Distortion (`para_ending`)

Checks final sentences of paragraphs and sections for two opposite distortions: empty grandiose elevation versus repetitive defensive self-sabotage.

- Closed labels: `balanced_scientific` | `empty_grandiosity` | `excessive_self_sabotage` | `uncertain`
- Edit action: Keep concrete quantitative scope and balanced limitations; cut empty hype and consolidate scattered disclaimers into a dedicated Limitations subsection.

### 7. Discussion Literature Dialogue (`discussion_dialogue`)

Checks the Discussion section as a whole to distinguish genuine dialogue with prior literature and disciplinary implications from an internal-only QA summary or defensive disclaimer list.

- Closed labels: `literature_dialogue` | `internal_only` | `defensive_disclaimer_heavy` | `uncertain`
- Edit action: Recommend which prior studies or engineering assumptions from the Introduction the author should connect back to, without fabricating citations or unsupported claims.

### 8. Claim-Driven vs Experiment-Log Structure (`claim_vs_log_structure`)

Checks Results and Method sections as a whole to distinguish claim-driven scientific argumentation from a flat engineering-log dump that lists every script, cleaning exception, and secondary ablation with equal weight.

- Closed labels: `claim_driven` | `mixed_claim_and_log` | `experiment_log_dump` | `uncertain`
- Edit action: Propose a restructuring plan (which paragraphs to lead with scientific claims and which auxiliary diagnostics belong in supplementary material) and wait for author approval before cutting or moving experiments.

## Agent Revision Workflow

Follow a strict detect-first, minimal-edit loop so revisions improve academic register without corrupting equations, numbers, citations, or scientific qualifiers.

1. Run `papper audit manuscript.md --section-breakdown --json -o before.json` and `papper audit manuscript.md --candidates candidates.json`.
2. Label each candidate independently using ONLY the closed labels embedded in `candidates.json` (`allowed_labels` / `allowed_confidences`, also documented in `papper guide audit --full`). Invalid labels are rejected by `papper audit report`.
3. Present a concise pre-edit report covering bidirectional deviations, actionable `A/B/F` hits with line numbers, semantic findings, and explicit `X`-protected items, then wait for author confirmation.
4. Apply **minimal edits** with **strict information conservation**: preserve all numbers, units, equations, citations, boundary conditions, and scientific hedges (`may`, `under the assumption`, `可能`, `在……条件下`). Do not alter section hierarchy, tables, figures, or cross-references.
5. Re-run `papper audit manuscript.md --json -o after.json` and generate a reviewable diff via `papper audit report`.
