use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;
use provespec_core::config::Config;
use provespec_core::judge::{self, Consensus, Resolution, Verdict, VerdictStore};
use provespec_core::lockfile::{self, Lockfile};
use provespec_core::review::{self, ReviewRecord, ReviewStatus};
use provespec_core::spec::{resolve_spec_path, Spec};
use provespec_core::traceability;
use provespec_core::{eval, scaffold, verify};

#[derive(Parser)]
#[command(
    name = "provespec",
    version,
    about = "Spec-driven AI workflow verification CLI",
    after_help = "\
TYPICAL WORKFLOW (in order):
  provespec init                     scaffold specs/ and .provespec.yml, once per repo
  provespec spec new <slug>          create specs/<slug>/spec.md, then edit it
  provespec spec validate <slug>     check it parses before writing any code
  ...write tests, then the implementation, tagging code with @spec:REQ-NNN...
  provespec verify <slug>            see what's proven and what isn't
  provespec judge submit <slug> ...  only for `verification: judge` criteria
  provespec review record <slug> ... after running /code-review
  provespec lock update <slug>       records what shipped; refuses without a clean review

Lost track of where you are? Run `provespec next` (all specs) or
`provespec next <slug>` (one spec) — it tells you the next command to run."
)]
struct Cli {
    /// Repo root to operate in. Defaults to the current directory.
    #[arg(long, global = true, default_value = ".")]
    repo_root: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Scaffold specs/ and .provespec.yml in the target repo.
    Init {
        /// Detect the repository's test runner and write useful defaults.
        #[arg(long, default_value_t = true)]
        detect: bool,
    },

    /// Spec authoring commands.
    Spec {
        #[command(subcommand)]
        action: SpecAction,
    },

    /// Run the mechanical verification loop for a spec.
    Verify {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        spec: Option<String>,
    },

    /// Strict CI gate: succeeds only when specs are verified, reviewed, locked, and drift-free.
    Check {
        /// Spec slug. Omit to check every spec.
        spec: Option<String>,
    },

    /// Print the most recent verify-report.json for a spec (run `verify`
    /// first if one doesn't exist yet).
    Report {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        spec: Option<String>,
    },

    /// Tell me what to do next.
    ///
    /// With no spec given, shows one status line per spec under specs/;
    /// with a spec, shows the single highest-priority next step (fix the
    /// spec, write a test, submit a judge verdict, get a human decision,
    /// record a review, or lock it in).
    Next {
        /// Spec slug to focus on. Omit to see every spec under specs/ at once.
        spec: Option<String>,
    },

    /// Show concise status for every spec (alias for `next` with no slug).
    Status,

    /// Diagnose repository configuration and optionally apply safe defaults.
    Doctor {
        /// Write detected test configuration when it is currently absent.
        #[arg(long)]
        fix: bool,
    },

    /// Install embedded agent workflow integrations.
    Integrations {
        #[command(subcommand)]
        action: IntegrationAction,
    },

    /// Generate shell completion scripts.
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },

    /// Lockfile commands.
    Lock {
        #[command(subcommand)]
        action: LockAction,
    },

    /// Judge round-trip commands.
    Judge {
        #[command(subcommand)]
        action: JudgeAction,
    },

    /// Eval harness commands.
    Eval {
        #[command(subcommand)]
        action: EvalAction,
    },

    /// Code review record commands.
    Review {
        #[command(subcommand)]
        action: ReviewAction,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CompletionShell {
    Bash,
    Elvish,
    Fish,
    PowerShell,
    Zsh,
}

impl From<CompletionShell> for Shell {
    fn from(value: CompletionShell) -> Self {
        match value {
            CompletionShell::Bash => Shell::Bash,
            CompletionShell::Elvish => Shell::Elvish,
            CompletionShell::Fish => Shell::Fish,
            CompletionShell::PowerShell => Shell::PowerShell,
            CompletionShell::Zsh => Shell::Zsh,
        }
    }
}

#[derive(Subcommand)]
enum IntegrationAction {
    /// Install the bundled workflow skill for an agent.
    Install {
        #[arg(value_enum)]
        agent: AgentIntegration,
        /// Override the destination skills directory.
        #[arg(long)]
        directory: Option<PathBuf>,
    },
    /// Show whether supported integrations are installed.
    Status,
}

#[derive(Clone, Copy, ValueEnum)]
enum AgentIntegration {
    Claude,
    Codex,
}

#[derive(Subcommand)]
enum SpecAction {
    /// Create specs/<slug>/spec.md from the template.
    New {
        /// Short, lowercase-hyphenated name for the spec, e.g. "widget-export".
        /// Becomes the directory name under specs/ and the spec's `id`.
        slug: String,
    },
    /// Validate a spec against the schema and semantic checks.
    Validate {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        path: String,
    },
}

#[derive(Subcommand)]
enum LockAction {
    /// Write/refresh spec.lock after an implement pass.
    ///
    /// Refuses to run without a clean, fresh code-review record when
    /// require_review_before_lock is set (the default) — see `review record`.
    Update {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        spec: String,
        /// Generated file paths (relative to repo root) to hash into the
        /// lockfile. If omitted, falls back to every file the traceability
        /// scan found referencing one of this spec's requirement IDs.
        #[arg(long = "file")]
        files: Vec<PathBuf>,
        /// Free-form label for which prompt/template version generated the
        /// code, so future audits know what produced it.
        #[arg(long, default_value = "v1")]
        template_version: String,
        /// Free-form label for which model/agent did the implementation.
        #[arg(long)]
        model: Option<String>,
    },
}

#[derive(Subcommand)]
enum JudgeAction {
    /// Record a verdict for an acceptance criterion marked `verification: judge`.
    ///
    /// Rejected outright for `test`-mode criteria — that rejection is what
    /// enforces TDD: the only way to make a `test`-mode criterion pass is a
    /// real test, not an argued judgment.
    Submit {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        spec: String,
        /// The requirement this verdict is for, e.g. "REQ-002".
        requirement_id: String,
        /// Which acceptance criterion under that requirement, 0-indexed in
        /// the order it appears in the spec's acceptance_criteria list.
        criterion_index: usize,
        /// pass | fail | uncertain
        verdict: String,
        /// Why you reached this verdict — required in practice even though
        /// the flag itself defaults to empty; a verdict with no reasoning
        /// isn't worth much to whoever reads this back later.
        #[arg(long, default_value = "")]
        justification: String,
        /// Distinguishes independent submissions — a fresh id accumulates
        /// as a new vote, resubmitting the same id overwrites/corrects it.
        /// Auto-assigned (judge-1, judge-2, ...) if omitted.
        #[arg(long)]
        judge_id: Option<String>,
    },
}

#[derive(Subcommand)]
enum EvalAction {
    /// Run every golden case under eval/ and report pass/fail per case —
    /// regression-tests the tool itself, not any one spec.
    Run {
        /// Directory of golden cases, relative to repo root.
        #[arg(long, default_value = "eval")]
        eval_dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum ReviewAction {
    /// Record the outcome of a code-review pass (e.g. via /code-review) for a spec.
    ///
    /// `provespec lock update` refuses to run without a clean, fresh record
    /// when `require_review_before_lock` is set (the default).
    Record {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        spec: String,
        /// clean | open | escalate
        #[arg(long)]
        status: String,
        /// Free-form — e.g. the effort level the review ran at.
        #[arg(long)]
        level: String,
        /// Repeatable. Required (and only allowed) when --status is open or escalate.
        #[arg(long = "finding")]
        findings: Vec<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let repo_root = cli
        .repo_root
        .canonicalize()
        .unwrap_or(cli.repo_root.clone());

    match cli.command {
        Command::Init { detect } => cmd_init(&repo_root, detect),
        Command::Spec { action } => match action {
            SpecAction::New { slug } => cmd_spec_new(&repo_root, &slug),
            SpecAction::Validate { path } => cmd_spec_validate(&repo_root, &path),
        },
        Command::Verify { spec } => {
            let spec = resolve_optional_slug(&repo_root, spec.as_deref())?;
            cmd_verify(&repo_root, &spec)
        }
        Command::Check { spec } => cmd_check(&repo_root, spec.as_deref()),
        Command::Report { spec } => {
            let spec = resolve_optional_slug(&repo_root, spec.as_deref())?;
            cmd_report(&repo_root, &spec)
        }
        Command::Lock { action } => match action {
            LockAction::Update {
                spec,
                files,
                template_version,
                model,
            } => cmd_lock_update(&repo_root, &spec, files, template_version, model),
        },
        Command::Judge { action } => match action {
            JudgeAction::Submit {
                spec,
                requirement_id,
                criterion_index,
                verdict,
                justification,
                judge_id,
            } => cmd_judge_submit(
                &repo_root,
                &spec,
                &requirement_id,
                criterion_index,
                &verdict,
                justification,
                judge_id,
            ),
        },
        Command::Eval { action } => match action {
            EvalAction::Run { eval_dir } => cmd_eval_run(&repo_root, &eval_dir),
        },
        Command::Review { action } => match action {
            ReviewAction::Record {
                spec,
                status,
                level,
                findings,
            } => cmd_review_record(&repo_root, &spec, &status, level, findings),
        },
        Command::Next { spec } => cmd_next(&repo_root, spec.as_deref()),
        Command::Status => cmd_next_all(&repo_root),
        Command::Doctor { fix } => cmd_doctor(&repo_root, fix),
        Command::Integrations { action } => cmd_integrations(action),
        Command::Completions { shell } => {
            clap_complete::generate(
                Shell::from(shell),
                &mut Cli::command(),
                "provespec",
                &mut io::stdout(),
            );
            Ok(())
        }
    }
}

fn cmd_init(repo_root: &Path, detect: bool) -> Result<()> {
    let created = scaffold::init(repo_root)?;
    println!("Initialized ProveSpec in {}", repo_root.display());
    for path in created {
        println!("  created {}", path.display());
    }
    println!("  ensured specs/ exists");
    if detect {
        let _ = cmd_doctor(repo_root, true);
    }
    println!("\nNext: provespec spec new <name>");
    Ok(())
}

fn cmd_spec_new(repo_root: &Path, slug: &str) -> Result<()> {
    let path = scaffold::new_spec(repo_root, slug)?;
    println!("Created {}", path.display());
    Ok(())
}

fn cmd_spec_validate(repo_root: &Path, spec_arg: &str) -> Result<()> {
    let path = resolve_spec_path(repo_root, spec_arg);
    match Spec::load(&path) {
        Ok(spec) => {
            println!("OK  {} ({} requirements)", spec.id, spec.requirements.len());
            Ok(())
        }
        Err(e) => {
            eprintln!("INVALID {}\n{}", path.display(), e);
            std::process::exit(1);
        }
    }
}

fn discover_slugs(repo_root: &Path) -> Result<Vec<String>> {
    let specs_dir = repo_root.join("specs");
    if !specs_dir.exists() {
        return Ok(Vec::new());
    }
    let mut slugs = std::fs::read_dir(&specs_dir)
        .with_context(|| format!("reading {}", specs_dir.display()))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir() && entry.path().join("spec.md").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect::<Vec<_>>();
    slugs.sort();
    Ok(slugs)
}

fn resolve_optional_slug(repo_root: &Path, spec: Option<&str>) -> Result<String> {
    if let Some(spec) = spec {
        return Ok(spec.to_string());
    }
    let slugs = discover_slugs(repo_root)?;
    match slugs.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(anyhow::anyhow!(
            "no specs found; run `provespec spec new <name>` first"
        )),
        _ => Err(anyhow::anyhow!(
            "more than one spec exists; choose one: {}",
            slugs.join(", ")
        )),
    }
}

fn spec_dir_for(repo_root: &Path, spec_path: &Path) -> PathBuf {
    spec_path.parent().unwrap_or(repo_root).to_path_buf()
}

/// The file set "this spec covers": every file the traceability scan found
/// a `@spec:REQ-NNN` marker in for one of this spec's requirements. Shared
/// by `lock update`'s `--file` fallback and `review record`'s source_hash,
/// so both agree on the same files.
fn resolve_covered_files(
    repo_root: &Path,
    spec: &Spec,
    config: &Config,
) -> std::io::Result<Vec<PathBuf>> {
    let scan_root = repo_root.join(&config.scan_root);
    let ids = spec.requirement_ids().into_iter().collect();
    let matrix = traceability::scan(&scan_root, &ids)?;
    Ok(traceability::covered_files(&matrix))
}

/// Loads a spec and runs the full verification pipeline against it — the
/// shared core of `verify`, `next`, and anything else that needs a fresh
/// report. Returns the spec-load error as-is (via `?`) rather than exiting,
/// so callers that need to keep going after a structural failure (like
/// `next` scanning every spec) can decide that for themselves.
fn run_verification(
    repo_root: &Path,
    spec_arg: &str,
) -> Result<(Spec, PathBuf, verify::VerifyReport)> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec = Spec::load(&spec_path)?;

    let config = Config::load(&Config::default_path(repo_root))?;
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let lockfile_path = provespec_core::lockfile::default_lockfile_path(&spec_dir);
    let lockfile = if lockfile_path.exists() {
        Some(Lockfile::load(&lockfile_path)?)
    } else {
        None
    };
    let verdicts = VerdictStore::load(&judge::default_verdict_store_path(&spec_dir))?;
    let review_record = ReviewRecord::load(&review::default_review_path(&spec_dir))?;

    let report = verify::run(
        &spec,
        repo_root,
        &config,
        lockfile.as_ref(),
        &verdicts,
        review_record.as_ref(),
    )
    .with_context(|| "verification scan failed")?;

    let report_path = spec_dir.join("verify-report.json");
    std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("writing {}", report_path.display()))?;

    Ok((spec, report_path, report))
}

fn cmd_verify(repo_root: &Path, spec_arg: &str) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    if let Err(e) = Spec::load(&spec_path) {
        eprintln!("STRUCTURAL FAILURE {}\n{}", spec_path.display(), e);
        std::process::exit(1);
    }

    let (_spec, report_path, report) = run_verification(repo_root, spec_arg)?;

    print_report_summary(&report);
    println!("\nWrote {}", report_path.display());
    if report.release_ready() {
        println!("READY: verified, reviewed, locked, and drift-free");
        Ok(())
    } else {
        let reasons = report.blocking_reasons();
        if reasons.is_empty() {
            Err(anyhow::anyhow!("verification is complete but release gates remain; run `provespec next {spec_arg}`"))
        } else {
            Err(anyhow::anyhow!(
                "verification blocked: {}",
                reasons.join("; ")
            ))
        }
    }
}

fn cmd_check(repo_root: &Path, spec_arg: Option<&str>) -> Result<()> {
    let slugs = match spec_arg {
        Some(spec) => vec![spec.to_string()],
        None => discover_slugs(repo_root)?,
    };
    if slugs.is_empty() {
        return Err(anyhow::anyhow!(
            "no specs found; run `provespec spec new <name>` first"
        ));
    }

    let mut failures = Vec::new();
    for slug in &slugs {
        match run_verification(repo_root, slug) {
            Ok((_, _, report)) if report.release_ready() => println!("PASS  {slug}: release-ready"),
            Ok((_, _, report)) => {
                let reasons = report.blocking_reasons();
                let detail = if reasons.is_empty() {
                    one_line_status(&report)
                } else {
                    reasons.join("; ")
                };
                println!("FAIL  {slug}: {detail}");
                failures.push(slug.clone());
            }
            Err(error) => {
                println!("FAIL  {slug}: {error}");
                failures.push(slug.clone());
            }
        }
    }
    if failures.is_empty() {
        println!("\n{}/{} specs release-ready", slugs.len(), slugs.len());
        Ok(())
    } else {
        Err(anyhow::anyhow!(
            "{}/{} specs are not release-ready",
            failures.len(),
            slugs.len()
        ))
    }
}

fn cmd_report(repo_root: &Path, spec_arg: &str) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let report_path = spec_dir.join("verify-report.json");
    if !report_path.exists() {
        eprintln!(
            "No verify-report.json found at {}. Run `provespec verify` first.",
            report_path.display()
        );
        std::process::exit(1);
    }
    let raw = std::fs::read_to_string(&report_path)?;
    let report: verify::VerifyReport = serde_json::from_str(&raw)?;
    print_report_summary(&report);
    Ok(())
}

fn cmd_next(repo_root: &Path, spec_arg: Option<&str>) -> Result<()> {
    match spec_arg {
        Some(slug) => cmd_next_one(repo_root, slug),
        None => cmd_next_all(repo_root),
    }
}

fn cmd_next_all(repo_root: &Path) -> Result<()> {
    let specs_dir = repo_root.join("specs");
    if !specs_dir.exists() {
        println!(
            "No specs/ directory yet. Run `provespec init`, then `provespec spec new <name>`."
        );
        return Ok(());
    }

    let slugs = discover_slugs(repo_root)?;

    if slugs.is_empty() {
        println!("No specs yet under specs/. Run `provespec spec new <name>` to create one.");
        return Ok(());
    }

    let width = slugs.iter().map(String::len).max().unwrap_or(10).max(10);
    for slug in &slugs {
        let status = match run_verification(repo_root, slug) {
            Ok((_, _, report)) => one_line_status(&report),
            Err(e) => format!("fix your spec — {e}"),
        };
        println!("{slug:width$}  {status}");
    }
    println!("\nRun `provespec next <slug>` for the exact command to run on one of these.");
    Ok(())
}

fn cmd_next_one(repo_root: &Path, slug: &str) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, slug);
    if let Err(e) = Spec::load(&spec_path) {
        println!("Next: fix your spec — it doesn't parse yet:\n\n{e}\n\nThen run: provespec spec validate {slug}");
        return Ok(());
    }

    let (_spec, _report_path, report) = run_verification(repo_root, slug)?;
    for line in next_steps(slug, &report) {
        println!("{line}");
    }
    Ok(())
}

/// A single condensed status word/phrase per spec, for `next` with no
/// argument — the same priority order as `next_steps`, just terse.
fn one_line_status(report: &verify::VerifyReport) -> String {
    if !report.needs_test.is_empty() {
        format!(
            "needs {} test(s) — provespec next <slug> for details",
            report.needs_test.len()
        )
    } else if !report.needs_human_decision.is_empty() {
        format!(
            "needs a human decision ({}) — see provespec next <slug>",
            report.needs_human_decision.len()
        )
    } else if !report.needs_judge.is_empty() {
        format!("needs judge consensus ({})", report.needs_judge.len())
    } else if report.test_result.as_ref().is_some_and(|t| !t.passed) {
        "whole-suite test run is failing".to_string()
    } else {
        match report.review_state {
            verify::ReviewState::Missing => "needs a code review".to_string(),
            verify::ReviewState::Open => "review has open findings".to_string(),
            verify::ReviewState::Stale => "review is stale, re-review".to_string(),
            verify::ReviewState::Escalated => {
                "review escalated — needs a human decision".to_string()
            }
            verify::ReviewState::Fresh => match &report.drift {
                Some(d) if !d.is_clean() => "drift detected — re-lock".to_string(),
                Some(_) => format!("done ({:.0}%)", report.score * 100.0),
                None => "ready to lock".to_string(),
            },
        }
    }
}

/// The single highest-priority next action for one spec, as ready-to-run
/// command lines — the same signals `verify` reports, boiled down to one
/// step instead of a full dump, in the order they actually need doing.
fn next_steps(slug: &str, report: &verify::VerifyReport) -> Vec<String> {
    let mut lines = vec![format!(
        "Spec: {slug}  (score {:.0}%)",
        report.score * 100.0
    )];

    if !report.needs_test.is_empty() {
        lines.push(format!(
            "\nNext: write a test — {} criterion/criteria have none yet:",
            report.needs_test.len()
        ));
        for c in &report.needs_test {
            lines.push(format!(
                "  {} [{}]: given {} when {} then {}",
                c.requirement_id, c.criterion_index, c.given, c.when, c.then
            ));
        }
        lines.push("Name it with the requirement id (e.g. test_REQ_001_...) so JUnit evidence picks it up.".to_string());
        return lines;
    }

    if !report.needs_human_decision.is_empty() {
        lines.push(format!(
            "\nNext: STOP — {} criterion/criteria need a human decision (judges split or couldn't agree):",
            report.needs_human_decision.len()
        ));
        for c in &report.needs_human_decision {
            lines.push(format!(
                "  {} [{}]: given {} when {} then {}",
                c.requirement_id, c.criterion_index, c.given, c.when, c.then
            ));
        }
        lines.push("Don't resubmit under a new --judge-id to force it — ask the user.".to_string());
        return lines;
    }

    if !report.needs_judge.is_empty() {
        let e = &report.needs_judge[0];
        lines.push(format!(
            "\nNext: get an independent judge verdict on {} [{}] ({}/{} submitted):",
            e.criterion.requirement_id,
            e.criterion.criterion_index,
            e.submissions_received,
            e.submissions_needed
        ));
        lines.push(format!(
            "  provespec judge submit {slug} {} {} <pass|fail|uncertain> --justification \"...\" --judge-id <id>",
            e.criterion.requirement_id, e.criterion.criterion_index
        ));
        if report.needs_judge.len() > 1 {
            lines.push(format!(
                "  ({} more also need this — run `provespec report {slug}` for the full list)",
                report.needs_judge.len() - 1
            ));
        }
        return lines;
    }

    if let Some(t) = &report.test_result {
        if !t.passed {
            lines.push(format!(
                "\nNext: your test suite is failing (`{}`). Fix it before anything else.",
                t.command
            ));
            return lines;
        }
    }

    match report.review_state {
        verify::ReviewState::Missing => {
            lines.push("\nNext: run /code-review on the diff, then:".to_string());
            lines.push(format!(
                "  provespec review record {slug} --status clean --level <level>"
            ));
            return lines;
        }
        verify::ReviewState::Open => {
            lines.push("\nNext: resolve the open review findings, then:".to_string());
            lines.push(format!(
                "  provespec review record {slug} --status clean --level <level>"
            ));
            return lines;
        }
        verify::ReviewState::Stale => {
            lines.push(
                "\nNext: code changed since the last clean review — re-review, then:".to_string(),
            );
            lines.push(format!(
                "  provespec review record {slug} --status clean --level <level>"
            ));
            return lines;
        }
        verify::ReviewState::Escalated => {
            lines.push(
                "\nNext: STOP — the review was escalated, a human needs to decide. Once resolved:"
                    .to_string(),
            );
            lines.push(format!(
                "  provespec review record {slug} --status clean --level <level>"
            ));
            return lines;
        }
        verify::ReviewState::Fresh => {}
    }

    if let Some(d) = &report.drift {
        if !d.is_clean() {
            lines.push(
                "\nNext: drift detected since the last lock — investigate, then:".to_string(),
            );
            lines.push(format!("  provespec lock update {slug}"));
            return lines;
        }
    } else {
        lines.push("\nNext: everything's verified and reviewed — lock it in:".to_string());
        lines.push(format!("  provespec lock update {slug}"));
        return lines;
    }

    lines.push(format!(
        "\nNothing to do — {slug} is fully verified, reviewed, and locked at {:.0}%.",
        report.score * 100.0
    ));
    lines
}

fn print_report_summary(report: &verify::VerifyReport) {
    println!("Spec: {}", report.spec_id);
    println!("Structural valid: {}", report.structural_valid);
    println!(
        "Implementation coverage: {:.0}% ({} requirements with no marker at all)",
        report.implementation_coverage_ratio * 100.0,
        report.traceability.uncovered.len()
    );
    if !report.traceability.uncovered.is_empty() {
        println!(
            "  No marker: {}",
            report
                .traceability
                .uncovered
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    println!(
        "Verification: {:.0}% of acceptance criteria resolved by real test or judge verdict",
        report.verification_ratio * 100.0
    );
    if let Some(design) = report.design_coverage_ratio {
        println!(
            "Design coverage: {:.0}% of requirements linked to system_design",
            design * 100.0
        );
    }
    match &report.test_result {
        Some(t) => println!(
            "Whole-suite test run: {} (`{}`)",
            if t.passed { "PASS" } else { "FAIL" },
            t.command
        ),
        None => {
            println!("Whole-suite test run: not configured (set test_command in .provespec.yml)")
        }
    }
    match &report.drift {
        Some(d) => println!(
            "Drift: {}",
            if d.is_clean() {
                "clean".to_string()
            } else {
                format!(
                    "spec_changed={} changed_files={} missing_files={}",
                    d.spec_changed,
                    d.changed_files.len(),
                    d.missing_files.len()
                )
            }
        ),
        None => {
            println!("Drift: no spec.lock yet (run `provespec lock update` after implementing)")
        }
    }
    match report.review_state {
        verify::ReviewState::Missing => println!(
            "Review: no review.json yet (run `provespec review record` after /code-review)"
        ),
        verify::ReviewState::Open => {
            println!("Review: open findings recorded — resolve them and re-record as clean")
        }
        verify::ReviewState::Stale => println!(
            "Review: stale — code changed since the last clean review, re-review and re-record"
        ),
        verify::ReviewState::Fresh => println!("Review: clean and up to date"),
        verify::ReviewState::Escalated => {
            println!("Review: escalated — a human needs to decide, not just 'go fix findings'")
        }
    }
    println!("Score: {:.1}%", report.score * 100.0);

    if !report.needs_test.is_empty() {
        println!("\nNeeds a real test ({}):", report.needs_test.len());
        for c in &report.needs_test {
            println!(
                "  {} [{}]: given {} when {} then {}",
                c.requirement_id, c.criterion_index, c.given, c.when, c.then
            );
        }
    }
    if !report.needs_judge.is_empty() {
        println!("\nNeeds judge consensus ({}):", report.needs_judge.len());
        for e in &report.needs_judge {
            let c = &e.criterion;
            println!(
                "  {} [{}]: given {} when {} then {} -- {}/{} submitted -- run: provespec judge submit {} {} {} <pass|fail|uncertain> --justification \"...\" --judge-id <id>",
                c.requirement_id, c.criterion_index, c.given, c.when, c.then,
                e.submissions_received, e.submissions_needed,
                report.spec_id, c.requirement_id, c.criterion_index
            );
        }
    }
    if !report.needs_human_decision.is_empty() {
        println!(
            "\nNeeds a human decision ({}) — judges split or couldn't agree, this is not a plain fail:",
            report.needs_human_decision.len()
        );
        for c in &report.needs_human_decision {
            println!(
                "  {} [{}]: given {} when {} then {}",
                c.requirement_id, c.criterion_index, c.given, c.when, c.then
            );
        }
    }
}

fn cmd_lock_update(
    repo_root: &Path,
    spec_arg: &str,
    files: Vec<PathBuf>,
    template_version: String,
    model: Option<String>,
) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec = Spec::load(&spec_path)?;
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let config = Config::load(&Config::default_path(repo_root))?;

    let (_, _, verification) = run_verification(repo_root, spec_arg)?;
    if !verification.verification_ready() {
        let reasons = verification.blocking_reasons();
        return Err(anyhow::anyhow!(
            "refusing to lock unverified work: {}\nRun `provespec next {}` and resolve every verification blocker first.",
            reasons.join("; "),
            spec.id
        ));
    }

    let resolved_files = if !files.is_empty() {
        files
            .into_iter()
            .map(|file| resolve_repo_file(repo_root, &file))
            .collect::<Result<Vec<_>>>()?
    } else {
        resolve_covered_files(repo_root, &spec, &config)?
    };

    if config.require_review_before_lock {
        check_review_gate(repo_root, &spec, &spec_dir, &resolved_files)?;
    }

    let generated_at = chrono::Utc::now().to_rfc3339();
    let lockfile = Lockfile::new(
        &spec,
        template_version,
        model,
        generated_at,
        repo_root,
        &resolved_files,
    )?;
    let path = provespec_core::lockfile::default_lockfile_path(&spec_dir);
    lockfile.save(&path)?;
    println!(
        "Wrote {} ({} files hashed)",
        path.display(),
        lockfile.generated_files.len()
    );
    Ok(())
}

fn resolve_repo_file(repo_root: &Path, file: &Path) -> Result<PathBuf> {
    let joined = if file.is_absolute() {
        file.to_path_buf()
    } else {
        repo_root.join(file)
    };
    let canonical = joined
        .canonicalize()
        .with_context(|| format!("resolving {}", joined.display()))?;
    if !canonical.starts_with(repo_root) {
        return Err(anyhow::anyhow!(
            "{} is outside repository root {}; refusing to hash external files",
            canonical.display(),
            repo_root.display()
        ));
    }
    Ok(canonical)
}

/// Hard-refuses `lock update` without a clean, fresh `review.json`. Named
/// remedies in each error are deliberate — the point of a mechanical gate
/// is that the agent knows exactly what to run next, not just that it's
/// blocked.
fn check_review_gate(
    repo_root: &Path,
    spec: &Spec,
    spec_dir: &Path,
    covered_files: &[PathBuf],
) -> Result<()> {
    let review_path = review::default_review_path(spec_dir);
    let record = ReviewRecord::load(&review_path)?;

    let record = record.ok_or_else(|| {
        anyhow::anyhow!(
            "no review record for {} at {}.\nRun /code-review, resolve findings, then:\n  provespec review record {} --status clean --level <level>",
            spec.id, review_path.display(), spec.id
        )
    })?;

    if record.status == ReviewStatus::Open {
        return Err(anyhow::anyhow!(
            "last review for {} recorded open findings: {:?}\nResolve them, then re-record:\n  provespec review record {} --status clean --level <level>",
            spec.id, record.findings, spec.id
        ));
    }

    if record.status == ReviewStatus::Escalate {
        return Err(anyhow::anyhow!(
            "review for {} was escalated: {:?}\nThis needs a human decision, not a fix — once one's made, re-record:\n  provespec review record {} --status clean --level <level>",
            spec.id, record.findings, spec.id
        ));
    }

    let current_hash = lockfile::combined_hash(repo_root, covered_files)
        .with_context(|| "hashing covered files for review freshness check")?;
    if !record.is_fresh(&current_hash) {
        return Err(anyhow::anyhow!(
            "review for {} is stale — code changed since the last clean review.\nRe-review, then re-record:\n  provespec review record {} --status clean --level <level>",
            spec.id, spec.id
        ));
    }

    Ok(())
}

fn cmd_judge_submit(
    repo_root: &Path,
    spec_arg: &str,
    requirement_id: &str,
    criterion_index: usize,
    verdict: &str,
    justification: String,
    judge_id: Option<String>,
) -> Result<()> {
    if justification.trim().is_empty() {
        return Err(anyhow::anyhow!(
            "--justification must explain the evidence for this verdict"
        ));
    }
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec = Spec::load(&spec_path)?;
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let config = Config::load(&Config::default_path(repo_root))?;

    let verdict = Verdict::parse(verdict).ok_or_else(|| {
        anyhow::anyhow!("invalid verdict '{verdict}', expected pass | fail | uncertain")
    })?;

    let store_path = judge::default_verdict_store_path(&spec_dir);
    let mut store = VerdictStore::load(&store_path)?;
    let judge_id =
        judge_id.unwrap_or_else(|| judge::next_judge_id(&store, requirement_id, criterion_index));
    let now = chrono::Utc::now().to_rfc3339();
    store.submit(
        &spec,
        requirement_id,
        criterion_index,
        judge_id.clone(),
        verdict,
        justification,
        now,
    )?;
    store.save(&store_path)?;

    match store.consensus(requirement_id, criterion_index, &config.judge_consensus) {
        Some(Consensus::Resolved {
            resolution: Resolution::Pass,
            pass_count,
            of,
            ..
        }) => {
            println!(
                "Recorded {verdict:?} as {judge_id}. Resolved: Pass ({pass_count}/{of} agreed)."
            );
        }
        Some(Consensus::Resolved {
            resolution: Resolution::Fail,
            fail_count,
            of,
            ..
        }) => {
            println!(
                "Recorded {verdict:?} as {judge_id}. Resolved: Fail ({fail_count}/{of} agreed)."
            );
        }
        Some(Consensus::Resolved {
            resolution: Resolution::Escalate,
            pass_count,
            fail_count,
            of,
        }) => {
            println!(
                "Recorded {verdict:?} as {judge_id}. Escalated: no side reached agreement ({pass_count} pass / {fail_count} fail of {of}) — this needs a human decision, not another submission trying to force it."
            );
        }
        Some(Consensus::NotEnough { received, of }) => {
            println!("Recorded {verdict:?} as {judge_id}. {received}/{of} submitted — not resolved yet, submit more with a different --judge-id.");
        }
        None => unreachable!("just submitted one, so at least one exists"),
    }
    println!("Re-run `provespec verify {spec_arg}` to fold it into the score.");
    Ok(())
}

fn cmd_review_record(
    repo_root: &Path,
    spec_arg: &str,
    status: &str,
    level: String,
    findings: Vec<String>,
) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec = Spec::load(&spec_path)?;
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let config = Config::load(&Config::default_path(repo_root))?;

    let status = match status.to_ascii_lowercase().as_str() {
        "clean" => ReviewStatus::Clean,
        "open" => ReviewStatus::Open,
        "escalate" => ReviewStatus::Escalate,
        other => {
            return Err(anyhow::anyhow!(
                "invalid status '{other}', expected clean | open | escalate"
            ))
        }
    };
    if status == ReviewStatus::Clean && !findings.is_empty() {
        return Err(anyhow::anyhow!("--status clean can't be combined with --finding — clean means nothing open, not findings dismissed"));
    }
    if status != ReviewStatus::Clean && findings.is_empty() {
        return Err(anyhow::anyhow!(
            "--status {status:?} requires at least one --finding"
        ));
    }

    let covered_files = resolve_covered_files(repo_root, &spec, &config)?;
    let source_hash = lockfile::combined_hash(repo_root, &covered_files)?;

    let record = ReviewRecord {
        status,
        level,
        reviewed_at: chrono::Utc::now().to_rfc3339(),
        findings,
        source_hash,
    };
    let path = review::default_review_path(&spec_dir);
    record.save(&path)?;
    println!(
        "Wrote {} (status: {status:?}, {} files covered)",
        path.display(),
        covered_files.len()
    );
    Ok(())
}

fn cmd_eval_run(repo_root: &Path, eval_dir: &Path) -> Result<()> {
    let eval_root = repo_root.join(eval_dir);
    let results =
        eval::run(&eval_root).with_context(|| format!("reading {}", eval_root.display()))?;

    if results.is_empty() {
        println!("No eval cases found under {}", eval_root.display());
        return Ok(());
    }

    let mut failed = 0;
    for r in &results {
        let status = if r.passed {
            "PASS"
        } else {
            failed += 1;
            "FAIL"
        };
        println!("{status}  {}: {}", r.case, r.detail);
    }
    println!(
        "\n{}/{} cases passed",
        results.len() - failed,
        results.len()
    );

    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

#[derive(Debug)]
struct Detection {
    ecosystem: &'static str,
    test_command: Option<String>,
    junit_report_path: Option<String>,
}

fn detect_repository(repo_root: &Path) -> Detection {
    if repo_root.join("Cargo.toml").is_file() {
        return Detection {
            ecosystem: "Rust/Cargo",
            test_command: Some("cargo test --workspace".to_string()),
            junit_report_path: None,
        };
    }
    if repo_root.join("pyproject.toml").is_file()
        || repo_root.join("pytest.ini").is_file()
        || repo_root.join("requirements.txt").is_file()
    {
        return Detection {
            ecosystem: "Python/pytest",
            test_command: Some("pytest --junitxml=.provespec/junit.xml".to_string()),
            junit_report_path: Some(".provespec/junit.xml".to_string()),
        };
    }
    if repo_root.join("package.json").is_file() {
        return Detection {
            ecosystem: "JavaScript/Node.js",
            test_command: Some("npm test".to_string()),
            junit_report_path: None,
        };
    }
    if repo_root.join("go.mod").is_file() {
        return Detection {
            ecosystem: "Go",
            test_command: Some("go test ./...".to_string()),
            junit_report_path: None,
        };
    }
    if repo_root.join("pom.xml").is_file() {
        return Detection {
            ecosystem: "Java/Maven",
            test_command: Some("mvn test".to_string()),
            junit_report_path: None,
        };
    }
    if repo_root.join("gradlew").is_file() || repo_root.join("build.gradle").is_file() {
        return Detection {
            ecosystem: "Java/Gradle",
            test_command: Some("./gradlew test".to_string()),
            junit_report_path: None,
        };
    }
    Detection {
        ecosystem: "unknown",
        test_command: None,
        junit_report_path: None,
    }
}

fn cmd_doctor(repo_root: &Path, fix: bool) -> Result<()> {
    println!("ProveSpec doctor\n");
    println!("✓ Repository: {}", repo_root.display());
    let detection = detect_repository(repo_root);
    if detection.ecosystem == "unknown" {
        println!("! Ecosystem: not detected");
    } else {
        println!("✓ Ecosystem: {}", detection.ecosystem);
    }

    let config_path = Config::default_path(repo_root);
    let mut config = Config::load(&config_path)?;
    println!(
        "{} Configuration: {}",
        if config_path.exists() { "✓" } else { "!" },
        config_path.display()
    );

    let mut changed = false;
    if config.test_command.is_none() {
        if let Some(command) = &detection.test_command {
            println!("! Test command not configured; detected `{command}`");
            if fix {
                config.test_command = Some(command.clone());
                config.junit_report_path = detection.junit_report_path.clone();
                changed = true;
            }
        } else {
            println!("! Test command not configured and could not be detected");
        }
    } else {
        println!(
            "✓ Test command: {}",
            config.test_command.as_deref().unwrap_or_default()
        );
    }

    if let Some(path) = &config.junit_report_path {
        println!("✓ Per-requirement JUnit evidence: {path}");
    } else {
        println!(
            "! JUnit evidence is not configured; verification uses the weaker legacy fallback"
        );
    }

    if changed {
        let yaml = serde_yaml::to_string(&config).context("serializing detected configuration")?;
        std::fs::write(&config_path, yaml)
            .with_context(|| format!("writing {}", config_path.display()))?;
        if config
            .junit_report_path
            .as_deref()
            .is_some_and(|path| path.starts_with(".provespec/"))
        {
            std::fs::create_dir_all(repo_root.join(".provespec"))?;
        }
        println!("\n✓ Applied detected configuration");
    } else if !fix && config.test_command.is_none() && detection.test_command.is_some() {
        println!("\nRun `provespec doctor --fix` to apply the detected configuration.");
    }
    Ok(())
}

const WORKFLOW_SKILL: &str = include_str!("../../../skills/provespec-workflow/SKILL.md");

fn integration_root(agent: AgentIntegration) -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("HOME is not set; pass --directory explicitly"))?;
    Ok(match agent {
        AgentIntegration::Claude => home.join(".claude/skills"),
        AgentIntegration::Codex => home.join(".codex/skills"),
    })
}

fn integration_name(agent: AgentIntegration) -> &'static str {
    match agent {
        AgentIntegration::Claude => "Claude Code",
        AgentIntegration::Codex => "Codex",
    }
}

fn cmd_integrations(action: IntegrationAction) -> Result<()> {
    match action {
        IntegrationAction::Install { agent, directory } => {
            let root = match directory {
                Some(directory) => directory,
                None => integration_root(agent)?,
            };
            let destination = root.join("provespec-workflow");
            std::fs::create_dir_all(&destination)
                .with_context(|| format!("creating {}", destination.display()))?;
            let skill_path = destination.join("SKILL.md");
            std::fs::write(&skill_path, WORKFLOW_SKILL)
                .with_context(|| format!("writing {}", skill_path.display()))?;
            println!(
                "Installed ProveSpec workflow for {} at {}",
                integration_name(agent),
                skill_path.display()
            );
            Ok(())
        }
        IntegrationAction::Status => {
            for agent in [AgentIntegration::Claude, AgentIntegration::Codex] {
                let path = integration_root(agent)?.join("provespec-workflow/SKILL.md");
                println!(
                    "{}  {}  {}",
                    if path.is_file() { "✓" } else { "-" },
                    integration_name(agent),
                    path.display()
                );
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod next_tests {
    use super::*;
    use provespec_core::lockfile::DriftReport;
    use provespec_core::traceability::TraceabilityMatrix;
    use provespec_core::verify::{
        CriterionRef, NeedsJudgeEntry, ReviewState, ScoreBreakdown, TestRunResult, VerifyReport,
    };
    use std::collections::{BTreeMap, BTreeSet};

    fn criterion_ref(req: &str) -> CriterionRef {
        CriterionRef {
            requirement_id: req.to_string(),
            criterion_index: 0,
            given: "given".to_string(),
            when: "when".to_string(),
            then: "then".to_string(),
        }
    }

    /// Everything clean/empty — individual tests override just the fields
    /// that matter for the branch they're checking, so each test reads as
    /// "given this one signal, what does next recommend."
    fn base_report() -> VerifyReport {
        VerifyReport {
            spec_id: "widget-export".to_string(),
            structural_valid: true,
            traceability: TraceabilityMatrix {
                covered: BTreeMap::new(),
                uncovered: BTreeSet::new(),
            },
            implementation_coverage_ratio: 1.0,
            criteria: vec![],
            verification_ratio: 1.0,
            design_coverage_ratio: None,
            needs_test: vec![],
            needs_judge: vec![],
            needs_human_decision: vec![],
            test_result: None,
            drift: None,
            review_state: ReviewState::Fresh,
            score: 1.0,
            score_breakdown: ScoreBreakdown {
                structural_weight: 1.0,
                implementation_coverage_weight: 1.0,
                verification_weight: 1.0,
                design_coverage_weight: 0.0,
                drift_weight: 0.0,
                review_weight: 0.0,
                structural_score: 1.0,
                implementation_coverage_score: 1.0,
                verification_score: 1.0,
                design_coverage_score: None,
                drift_score: None,
                review_score: None,
            },
        }
    }

    #[test]
    fn needs_test_takes_priority_over_everything() {
        let mut report = base_report();
        report.needs_test = vec![criterion_ref("REQ-001")];
        report.needs_human_decision = vec![criterion_ref("REQ-002")]; // should be masked by needs_test
        assert!(one_line_status(&report).contains("needs 1 test"));
        assert!(next_steps("widget-export", &report)
            .iter()
            .any(|l| l.contains("write a test")));
    }

    #[test]
    fn needs_human_decision_outranks_needs_judge() {
        let mut report = base_report();
        report.needs_human_decision = vec![criterion_ref("REQ-002")];
        report.needs_judge = vec![NeedsJudgeEntry {
            criterion: criterion_ref("REQ-003"),
            submissions_received: 1,
            submissions_needed: 3,
        }];
        assert!(one_line_status(&report).contains("human decision"));
        assert!(next_steps("widget-export", &report)
            .iter()
            .any(|l| l.contains("STOP")));
    }

    #[test]
    fn needs_judge_shows_the_exact_submit_command() {
        let mut report = base_report();
        report.needs_judge = vec![NeedsJudgeEntry {
            criterion: criterion_ref("REQ-003"),
            submissions_received: 1,
            submissions_needed: 3,
        }];
        let steps = next_steps("widget-export", &report);
        assert!(steps
            .iter()
            .any(|l| l.contains("provespec judge submit widget-export REQ-003 0")));
    }

    #[test]
    fn failing_whole_suite_test_run_is_reported() {
        let mut report = base_report();
        report.test_result = Some(TestRunResult {
            command: "pytest".to_string(),
            passed: false,
            exit_code: Some(1),
            stdout: String::new(),
            stderr: String::new(),
        });
        assert!(one_line_status(&report).contains("failing"));
    }

    #[test]
    fn missing_review_is_reported_before_locking() {
        let mut report = base_report();
        report.review_state = ReviewState::Missing;
        assert_eq!(one_line_status(&report), "needs a code review");
        assert!(next_steps("widget-export", &report)
            .iter()
            .any(|l| l.contains("/code-review")));
    }

    #[test]
    fn escalated_review_is_distinct_from_open() {
        let mut report = base_report();
        report.review_state = ReviewState::Escalated;
        assert!(one_line_status(&report).contains("human decision"));
        assert!(next_steps("widget-export", &report)
            .iter()
            .any(|l| l.contains("STOP")));
    }

    #[test]
    fn no_lockfile_yet_recommends_locking() {
        let mut report = base_report();
        report.drift = None;
        assert_eq!(one_line_status(&report), "ready to lock");
        assert!(next_steps("widget-export", &report)
            .iter()
            .any(|l| l.contains("provespec lock update widget-export")));
    }

    #[test]
    fn dirty_drift_recommends_relocking_over_declaring_done() {
        let mut report = base_report();
        report.drift = Some(DriftReport {
            spec_changed: true,
            changed_files: vec![],
            missing_files: vec![],
        });
        assert!(one_line_status(&report).contains("drift detected"));
    }

    #[test]
    fn fully_clean_reports_done_with_score() {
        let mut report = base_report();
        report.drift = Some(DriftReport {
            spec_changed: false,
            changed_files: vec![],
            missing_files: vec![],
        });
        report.score = 1.0;
        assert_eq!(one_line_status(&report), "done (100%)");
        assert!(next_steps("widget-export", &report)
            .iter()
            .any(|l| l.contains("Nothing to do")));
    }
}

#[cfg(test)]
mod usability_tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn detects_supported_repository_types() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname='example'\n",
        )
        .unwrap();
        let detection = detect_repository(dir.path());
        assert_eq!(detection.ecosystem, "Python/pytest");
        assert!(detection.test_command.unwrap().contains("--junitxml"));
    }

    #[test]
    fn doctor_fix_writes_detected_configuration() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("go.mod"), "module example\n").unwrap();
        scaffold::init(dir.path()).unwrap();
        cmd_doctor(dir.path(), true).unwrap();
        let config = Config::load(&Config::default_path(dir.path())).unwrap();
        assert_eq!(config.test_command.as_deref(), Some("go test ./..."));
    }

    #[test]
    fn embedded_integration_installs_skill() {
        let dir = tempdir().unwrap();
        cmd_integrations(IntegrationAction::Install {
            agent: AgentIntegration::Codex,
            directory: Some(dir.path().to_path_buf()),
        })
        .unwrap();
        let installed = fs::read_to_string(dir.path().join("provespec-workflow/SKILL.md")).unwrap();
        assert_eq!(installed, WORKFLOW_SKILL);
    }

    #[test]
    fn omitted_slug_resolves_only_spec() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("specs/only")).unwrap();
        fs::write(dir.path().join("specs/only/spec.md"), "x").unwrap();
        assert_eq!(resolve_optional_slug(dir.path(), None).unwrap(), "only");
    }

    #[test]
    fn external_lock_file_is_rejected() {
        let repo = tempdir().unwrap();
        let external = tempdir().unwrap();
        let file = external.path().join("outside.txt");
        fs::write(&file, "outside").unwrap();
        assert!(resolve_repo_file(repo.path(), &file).is_err());
    }
}
