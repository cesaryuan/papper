//! Command definitions and dispatch for both native executable names.

mod audit;
mod commands;
mod convert_csl;
mod docx_pipeline;
mod docx_preview;
mod guide;
mod images;
mod reply;
mod tools;
mod word_fields;

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// Parse commands natively without loading document engines during help/version.
#[derive(Debug, Parser)]
#[command(
    name = "papper",
    bin_name = "papper",
    version = env!("CARGO_PKG_VERSION"),
    about = "Papper command-line interface.",
    disable_help_subcommand = true,
    after_help = "Use `papper <COMMAND> --help` for argument descriptions and defaults.\nFor example: papper build --help"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<CliCommand>,
}

/// Keep product command names stable while hiding internal service entry points.
#[derive(Debug, Subcommand)]
pub enum CliCommand {
    /// Export configuration definitions for editors and other tools.
    Config(ConfigArgs),
    /// Browse manuscript syntax and style configuration topics.
    Guide(GuideArgs),
    /// Initialize a manuscript project from the packaged template.
    Init(InitArgs),
    /// Validate the native engine or prepare managed tools.
    Setup(SetupArgs),
    /// Build a manuscript or a reviewer reply identified by its YAML reply path.
    Build(BuildArgs),
    /// Convert a DOCX document to Markdown.
    Convert(ConvertArgs),
    /// Build a reply to reviewers.
    #[command(hide = true)]
    BuildReply(ReplyArgs),
    /// Remove generated outputs, work files, and reusable project caches.
    Clean(CleanArgs),
    /// Diagnose available tools and project resources.
    Doctor(VerboseArgs),
    /// Audit academic prose and AI-writing signals against calibrated baselines.
    Audit(AuditArgs),
    #[command(name = "__server", hide = true)]
    NativeServer(ServerArgs),
    #[command(name = "__docx_preview_server", hide = true)]
    NativeDocxPreviewServer {
        /// Authenticate the preview-owned loopback service.
        #[arg(long)]
        token: String,
        /// Keep crash leftovers within the editor's owned temporary directory.
        #[arg(long)]
        work_dir: PathBuf,
    },
    #[command(name = "__decode_docx", hide = true)]
    NativeDecode(DecodeArgs),
    #[command(name = "__pdf_extract", hide = true)]
    NativePdf(PdfArgs),
    #[command(name = "__update", hide = true)]
    NativeUpdate,
}

/// Select a machine-readable configuration operation.
#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

/// Public configuration queries that do not build a document.
#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Export schemas, editor help, the project template, and language defaults.
    Describe {
        /// Output format; JSON is the versioned editor contract.
        #[arg(long, value_enum, default_value = "json")]
        format: ConfigFormat,
    },
}

/// Restrict the export format to machine-readable JSON.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ConfigFormat {
    Json,
}

/// Select the authoring guide content written to standard output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum GuideSection {
    /// Browse Markdown syntax, style configuration, and academic audit guides.
    #[default]
    All,
    /// Browse Markdown manuscript syntax.
    Syntax,
    /// Browse reusable style configuration.
    Style,
    /// Browse academic prose and AI-tone audit workflow and semantic criteria.
    Audit,
}

/// Choose which authoring guide to print.
#[derive(Debug, Args)]
#[command(
    after_help = "Examples:\n  papper guide syntax\n  papper guide syntax equations\n  papper guide syntax advanced-table-formatting/cell-merging\n  papper guide style --full"
)]
pub struct GuideArgs {
    /// Guide whose topics to list; defaults to both guides.
    #[arg(value_enum, default_value = "all")]
    pub section: GuideSection,
    /// Topic slug or nested path from the index, e.g. equations or author-metadata/format-3-keyed-affiliations.
    pub subsection: Option<String>,
    /// Print the complete guide instead of its topic index.
    #[arg(long, conflicts_with = "subsection")]
    pub full: bool,
}

/// Common logging option with no ambient environment-variable input.
#[derive(Debug, Default, Args)]
pub struct VerboseArgs {
    /// Request detailed diagnostic logging.
    #[arg(long)]
    pub verbose: bool,
}

/// Existing manuscript output targets.
#[derive(Clone, Copy, Debug, Default, ValueEnum, PartialEq, Eq)]
pub enum BuildTarget {
    /// Word document (.docx).
    #[default]
    Docx,
    /// LaTeX source (.tex).
    Latex,
    /// HTML document (.html).
    Html,
    /// Pandoc document AST (.json).
    Json,
}

/// Preserve explicit option presence rather than filling project defaults during parsing.
#[derive(Debug, Args)]
#[command(
    after_help = "Examples:\n  papper build docx paper.md\n  papper build html -m paper.md -o output/paper.html --start-server\n  papper build docx reply.md\nFor HTML/DOCX, a YAML header containing `reply: manuscript.md` selects reviewer-reply builds."
)]
pub struct BuildArgs {
    /// Output format to build.
    #[arg(value_enum, default_value = "docx")]
    pub target: BuildTarget,
    /// Input Markdown file; defaults to PMT_MANUSCRIPT_FILE or manuscript.md.
    pub markdown: Option<PathBuf>,
    /// Input Markdown file instead of the positional MARKDOWN argument.
    #[arg(short = 'm', long = "manuscript")]
    pub manuscript: Option<PathBuf>,
    /// Use this style YAML file instead of discovering style.yml; overrides PMT_STYLE_FILE.
    #[arg(long)]
    pub style_file: Option<PathBuf>,
    /// Destination file; otherwise use the target's output directory and manuscript name.
    #[arg(short = 'o', long = "output-file")]
    pub output: Option<PathBuf>,
    /// Replace resource search paths; separate directories with ';' on Windows or ':' elsewhere.
    #[arg(long)]
    pub resource_path: Option<String>,
    /// Override the line-number source for replies; defaults to the YAML reply path.
    #[arg(long)]
    pub manuscript_line_source: Option<PathBuf>,
    /// DOCX equations: true, false, or auto (follow metadata); no value means true.
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    pub mathtype: Option<String>,
    /// Disable MathType conversion and retain native Word equations (DOCX only).
    #[arg(long, conflicts_with = "mathtype")]
    pub no_mathtype: bool,
    /// Override document language, e.g. zh-cn for Chinese defaults (DOCX only).
    #[arg(long)]
    pub lang: Option<String>,
    /// Use this Word reference document; overrides PMT_REFERENCE_DOC (DOCX only).
    #[arg(long)]
    pub reference_doc: Option<PathBuf>,
    /// Export the effective reference and skip building; omit PATH for reference-doc.docx.
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "reference-doc.docx")]
    pub export_reference_doc: Option<PathBuf>,
    /// Update Word directories and fields via local Microsoft Word after building (Windows DOCX only).
    #[arg(long)]
    pub update_fields: bool,
    /// Start or reuse a background conversion server for HTML builds only.
    #[arg(long)]
    pub start_server: bool,
    /// Conversion server host used with --start-server.
    #[arg(long, default_value = "127.0.0.1")]
    pub server_host: String,
    /// Conversion server port used with --start-server.
    #[arg(long, default_value_t = 3030)]
    pub server_port: u16,
    /// Custom server startup command used with --start-server; overrides PMT_PANDOC_SERVER_COMMAND.
    #[arg(long)]
    pub server_command: Option<String>,
    #[command(flatten)]
    pub logging: VerboseArgs,
}

/// Native template initialization options.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// Directory in which to create the manuscript project.
    #[arg(default_value = ".")]
    pub directory: PathBuf,
    /// Overwrite existing template files; cannot be combined with --merge.
    #[arg(long)]
    pub force: bool,
    /// Add missing template files except examples, keeping existing files; incompatible with --force.
    #[arg(long)]
    pub merge: bool,
    /// Also validate the native engine or prepare managed tools after initialization.
    #[arg(long)]
    pub setup: bool,
    /// Template language: zh-cn for Chinese; omit for the English template.
    #[arg(long)]
    pub lang: Option<String>,
    #[command(flatten)]
    pub logging: VerboseArgs,
}

/// Managed tool validation or explicit refresh.
#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Redownload and reinstall managed tools when no native engine is available.
    #[arg(long)]
    pub force: bool,
    #[command(flatten)]
    pub logging: VerboseArgs,
}

/// Keep cleanup confined to a project's generated output directory.
#[derive(Debug, Args)]
pub struct CleanArgs {
    /// Generated output directory to remove; project work and caches are also removed.
    #[arg(short = 'o', long, default_value = "output")]
    pub output_dir: PathBuf,
    #[command(flatten)]
    pub logging: VerboseArgs,
}

/// DOCX conversion input and explicit Markdown destination.
#[derive(Debug, Args)]
pub struct ConvertArgs {
    /// DOCX document to import as Markdown.
    #[arg(default_value = "manuscript.docx")]
    pub input: PathBuf,
    /// Directory for the converted Markdown file and extracted media.
    #[arg(short = 'o', long = "output-dir", default_value = "converted")]
    pub output_dir: PathBuf,
    /// Apply and report inferred cross-references; by default, only report possible changes.
    #[arg(long)]
    pub fuzzy_crossrefs: bool,
    /// Skip a fuzzy target and its references by source key (eq:4-8) or crossref ID; repeatable.
    #[arg(long, value_name = "TARGET")]
    pub fuzzy_crossrefs_exclude: Vec<String>,
    /// Export recognized subfigure groups as SVGs editable with the Papper Tools VS Code extension.
    #[arg(long, visible_alias = "svg")]
    pub subfigure_svg: bool,
    /// Export styles detected in the source to PATH and link it from the converted Markdown.
    #[arg(long, value_name = "PATH")]
    pub export_reference_doc: Option<PathBuf>,
    /// Retain originals with Word crop attributes, or apply crops to exported images.
    #[arg(long, value_enum, default_value = "attributes")]
    pub image_crop: ImageCropMode,
    /// Use compact Markdown attributes or spell out their canonical names.
    #[arg(long, value_enum, default_value = "short")]
    pub attribute_names: AttributeNames,
    /// Zotero data directory containing styles; omit to discover local Zotero directories.
    #[arg(long)]
    pub zotero_data_dir: Option<PathBuf>,
    /// Recover styles from local files only, without downloading missing CSL files.
    #[arg(long)]
    pub offline: bool,
    #[command(flatten)]
    pub logging: VerboseArgs,
}

/// Choose the public spelling of recovered formatting without changing style configuration.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum AttributeNames {
    Short,
    Full,
}

/// Select cropped raster/vector files or editable Word crop attributes during import.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ImageCropMode {
    Apply,
    Attributes,
}

/// Preserve the existing reply command's manuscript, line-source and output options.
#[derive(Debug, Args)]
pub struct ReplyArgs {
    /// Reviewer-reply Markdown file containing response text and placeholders.
    pub markdown: PathBuf,
    /// Manuscript used to resolve section, figure, table, and equation references.
    #[arg(long, default_value = "manuscript.md")]
    pub reply_manuscript: PathBuf,
    /// Source for line-number placeholders: Markdown, DOCX/DOCM, or PDF.
    #[arg(long, default_value = "manuscript.md")]
    pub manuscript_line_source: PathBuf,
    /// Pandoc input format, including any extensions, used to parse Markdown.
    #[arg(long, default_value = "markdown")]
    pub from_format: String,
    /// Override the Word reference document for DOCX output.
    #[arg(long, hide = true)]
    pub reference_doc: Option<PathBuf>,
    /// Destination .docx or .txt file; <reply-name> is the input filename without its extension.
    #[arg(
        short = 'o',
        long = "output-file",
        default_value = "output/docx/<reply-name>.docx"
    )]
    pub output: String,
    #[command(flatten)]
    pub logging: VerboseArgs,
}

/// Audit academic prose against calibrated human baselines, extract semantic candidates, or compare revisions.
#[derive(Debug, Args)]
#[command(
    after_help = "Examples:\n  papper audit manuscript.md\n  papper audit manuscript.md --section-breakdown --json -o before.json\n  papper audit manuscript.md --candidates candidates.json\n  papper audit report before.md after.md --before before.json --after after.json --out audit-report.md\n  papper audit calibrate --lang en --input ./human_md --out ./audit-profile.json"
)]
pub struct AuditArgs {
    #[command(subcommand)]
    pub command: Option<AuditCommand>,
    /// Input Markdown file; defaults to PMT_MANUSCRIPT_FILE or manuscript.md.
    pub markdown: Option<PathBuf>,
    /// Input Markdown file instead of the positional MARKDOWN argument.
    #[arg(short = 'm', long = "manuscript")]
    pub manuscript: Option<PathBuf>,
    /// Built-in baseline profile (civil-zh-phd, civil-en-journal) or custom JSON file path.
    #[arg(long)]
    pub profile: Option<String>,
    /// Override language selection (e.g. zh-CN or en); takes precedence over YAML/style/auto-detection.
    #[arg(long)]
    pub lang: Option<String>,
    /// Include per-section metric breakdown (intro, method, results, discussion, conclusion).
    #[arg(long)]
    pub section_breakdown: bool,
    /// Emit machine-readable JSON instead of human-readable terminal text.
    #[arg(long)]
    pub json: bool,
    /// Export 6 academic semantic-layer candidate groups to JSON for agent closed-label review.
    #[arg(long, value_name = "PATH")]
    pub candidates: Option<PathBuf>,
    /// Maximum example hits printed per rule in text mode (0 = unlimited).
    #[arg(long, default_value_t = 5)]
    pub max_hits: usize,
    /// Write the audit output to a file instead of stdout.
    #[arg(short = 'o', long = "output")]
    pub output: Option<PathBuf>,
}

/// Auxiliary subcommands under `papper audit`.
#[derive(Debug, Subcommand)]
pub enum AuditCommand {
    /// Render a before/after Markdown or HTML comparison report from two audit snapshots.
    Report(AuditReportArgs),
    /// Calibrate a custom baseline profile JSON from a folder of clean human Markdown papers.
    Calibrate(AuditCalibrateArgs),
    /// Discover unmodeled lexical and metric shifts between human and AI Markdown corpora.
    Discover(AuditDiscoverArgs),
    /// List bundled baseline profiles and their calibration metadata.
    Profiles,
}

/// Arguments for `papper audit report`.
#[derive(Debug, Args)]
pub struct AuditReportArgs {
    /// Original Markdown manuscript before edits.
    pub before_md: PathBuf,
    /// Revised Markdown manuscript after edits.
    pub after_md: PathBuf,
    /// Pre-edit JSON emitted by `papper audit --json`.
    #[arg(long = "before")]
    pub before_json: PathBuf,
    /// Post-edit JSON emitted by `papper audit --json`.
    #[arg(long = "after")]
    pub after_json: PathBuf,
    /// Optional labeled semantic candidate JSON.
    #[arg(long)]
    pub semantic: Option<PathBuf>,
    /// Report format (`md` or `html`).
    #[arg(long, value_enum, default_value = "md")]
    pub format: AuditReportFormat,
    /// Output report path; omit to write to stdout.
    #[arg(short = 'o', long = "out")]
    pub out: Option<PathBuf>,
}

/// Output format choices for `papper audit report`.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum AuditReportFormat {
    Md,
    Html,
}

/// Arguments for `papper audit calibrate`.
#[derive(Debug, Args)]
pub struct AuditCalibrateArgs {
    /// Corpus language (`zh` or `en`).
    #[arg(long)]
    pub lang: String,
    /// Directory containing clean human-authored Markdown papers.
    #[arg(long)]
    pub input: PathBuf,
    /// Output JSON path for the calibrated profile.
    #[arg(short = 'o', long = "out")]
    pub out: PathBuf,
    /// Optional identifier written into `profile_id`.
    #[arg(long)]
    pub profile_id: Option<String>,
    /// Optional domain description written into `domain`.
    #[arg(long)]
    pub domain: Option<String>,
}

/// Arguments for `papper audit discover`.
#[derive(Debug, Args)]
pub struct AuditDiscoverArgs {
    /// Directory containing clean human-authored Markdown papers.
    #[arg(long)]
    pub human: PathBuf,
    /// Directory containing AI-generated Markdown drafts.
    #[arg(long)]
    pub ai: PathBuf,
    /// Corpus language (`zh` or `en`).
    #[arg(long)]
    pub lang: String,
    /// Minimum document-frequency share (0.0-1.0) required to report a term.
    #[arg(long, default_value_t = 0.4)]
    pub min_df: f64,
    /// Maximum number of overused and dropped terms to list.
    #[arg(long, default_value_t = 20)]
    pub top: usize,
    /// Emit machine-readable JSON instead of text tables.
    #[arg(long)]
    pub json: bool,
    /// Optional output path; omit to print to stdout.
    #[arg(short = 'o', long = "out")]
    pub out: Option<PathBuf>,
}

/// Private console-free HTTP child configuration.
#[derive(Debug, Args)]
pub struct ServerArgs {
    /// JSON configuration file for the project-bound conversion server.
    #[arg(long)]
    pub config: PathBuf,
    /// Address on which the HTTP server listens.
    #[arg(long, default_value = "127.0.0.1")]
    pub host: String,
    /// Port on which the HTTP server listens.
    #[arg(long, default_value_t = 3030)]
    pub port: u16,
    /// Refresh bundled resources after handing off to an upgraded runtime.
    #[arg(long, hide = true)]
    pub refresh_runtime: bool,
}

/// Decode MathType objects for a standalone retained Lua DOCX import filter.
#[derive(Debug, Args)]
pub struct DecodeArgs {
    /// DOCX documents from which to decode embedded MathType equations.
    #[arg(required = true)]
    pub documents: Vec<PathBuf>,
}

/// Isolate the native PDF engine from malformed-document failures in a child process.
#[derive(Debug, Args)]
pub struct PdfArgs {
    /// PDF document from which to extract text and line positions.
    pub input: PathBuf,
}

/// Parse and dispatch without forwarding any product path to Python.
pub fn run() -> i32 {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            return code;
        }
    };
    let Some(command) = cli.command else {
        println!("Use `papper --help` to see available commands.");
        return 1;
    };
    let public_command = !matches!(
        &command,
        CliCommand::NativeServer(_)
            | CliCommand::NativeDocxPreviewServer { .. }
            | CliCommand::Config(_)
            | CliCommand::NativePdf(_)
            | CliCommand::NativeDecode(_)
            | CliCommand::NativeUpdate
    );
    match commands::dispatch(command) {
        Ok(()) => {
            if public_command {
                tools::notify_and_schedule_update_check(env!("CARGO_PKG_VERSION"));
            }
            0
        }
        Err(error) => {
            eprintln!("[ERROR] {error:#}");
            1
        }
    }
}
