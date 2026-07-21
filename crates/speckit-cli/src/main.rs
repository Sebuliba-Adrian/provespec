use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use provespec_core::config::Config;
use provespec_core::lockfile::Lockfile;
use provespec_core::spec::{resolve_spec_path, Spec};
use provespec_core::{scaffold, verify};

#[derive(Parser)]
#[command(name = "provespec", version, about = "Spec-driven AI workflow verification CLI")]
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
    Init,

    /// Spec authoring commands.
    Spec {
        #[command(subcommand)]
        action: SpecAction,
    },

    /// Run the mechanical verification loop for a spec.
    Verify {
        /// Spec slug (specs/<slug>/spec.md) or a direct path to a spec.md file.
        spec: String,
    },

    /// Print the most recent verify-report.json for a spec.
    Report {
        spec: String,
    },

    /// Lockfile commands.
    Lock {
        #[command(subcommand)]
        action: LockAction,
    },
}

#[derive(Subcommand)]
enum SpecAction {
    /// Create specs/<slug>/spec.md from the template.
    New { slug: String },
    /// Validate a spec against the schema and semantic checks.
    Validate { path: String },
}

#[derive(Subcommand)]
enum LockAction {
    /// Write/refresh spec.lock after an implement pass.
    Update {
        spec: String,
        /// Generated file paths (relative to repo root) to hash into the
        /// lockfile. If omitted, falls back to every file the traceability
        /// scan found referencing one of this spec's requirement IDs.
        #[arg(long = "file")]
        files: Vec<PathBuf>,
        #[arg(long, default_value = "v1")]
        template_version: String,
        #[arg(long)]
        model: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let repo_root = cli.repo_root.canonicalize().unwrap_or(cli.repo_root.clone());

    match cli.command {
        Command::Init => cmd_init(&repo_root),
        Command::Spec { action } => match action {
            SpecAction::New { slug } => cmd_spec_new(&repo_root, &slug),
            SpecAction::Validate { path } => cmd_spec_validate(&repo_root, &path),
        },
        Command::Verify { spec } => cmd_verify(&repo_root, &spec),
        Command::Report { spec } => cmd_report(&repo_root, &spec),
        Command::Lock { action } => match action {
            LockAction::Update {
                spec,
                files,
                template_version,
                model,
            } => cmd_lock_update(&repo_root, &spec, files, template_version, model),
        },
    }
}

fn cmd_init(repo_root: &Path) -> Result<()> {
    let created = scaffold::init(repo_root)?;
    println!("Initialized ProveSpec in {}", repo_root.display());
    for path in created {
        println!("  created {}", path.display());
    }
    println!("  ensured specs/ exists");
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

fn spec_dir_for(repo_root: &Path, spec_path: &Path) -> PathBuf {
    spec_path.parent().unwrap_or(repo_root).to_path_buf()
}

fn cmd_verify(repo_root: &Path, spec_arg: &str) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec = match Spec::load(&spec_path) {
        Ok(spec) => spec,
        Err(e) => {
            eprintln!("STRUCTURAL FAILURE {}\n{}", spec_path.display(), e);
            std::process::exit(1);
        }
    };

    let config = Config::load(&Config::default_path(repo_root))?;
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let lockfile_path = provespec_core::lockfile::default_lockfile_path(&spec_dir);
    let lockfile = if lockfile_path.exists() {
        Some(Lockfile::load(&lockfile_path)?)
    } else {
        None
    };

    let report = verify::run(&spec, repo_root, &config, lockfile.as_ref())
        .with_context(|| "verification scan failed")?;

    let report_path = spec_dir.join("verify-report.json");
    std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("writing {}", report_path.display()))?;

    print_report_summary(&report);
    println!("\nWrote {}", report_path.display());
    Ok(())
}

fn cmd_report(repo_root: &Path, spec_arg: &str) -> Result<()> {
    let spec_path = resolve_spec_path(repo_root, spec_arg);
    let spec_dir = spec_dir_for(repo_root, &spec_path);
    let report_path = spec_dir.join("verify-report.json");
    if !report_path.exists() {
        eprintln!("No verify-report.json found at {}. Run `provespec verify` first.", report_path.display());
        std::process::exit(1);
    }
    let raw = std::fs::read_to_string(&report_path)?;
    let report: verify::VerifyReport = serde_json::from_str(&raw)?;
    print_report_summary(&report);
    Ok(())
}

fn print_report_summary(report: &verify::VerifyReport) {
    println!("Spec: {}", report.spec_id);
    println!("Structural valid: {}", report.structural_valid);
    println!(
        "Traceability coverage: {:.0}% ({} uncovered)",
        report.requirement_coverage_ratio * 100.0,
        report.traceability.uncovered.len()
    );
    if !report.traceability.uncovered.is_empty() {
        println!("  Uncovered: {}", report.traceability.uncovered.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    match &report.test_result {
        Some(t) => println!("Tests: {} (`{}`)", if t.passed { "PASS" } else { "FAIL" }, t.command),
        None => println!("Tests: not configured (set test_command in .provespec.yml)"),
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
        None => println!("Drift: no spec.lock yet (run `provespec lock update` after implementing)"),
    }
    println!("Score: {:.1}%", report.score * 100.0);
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

    let resolved_files = if !files.is_empty() {
        files.into_iter().map(|f| repo_root.join(f)).collect::<Vec<_>>()
    } else {
        let config = Config::load(&Config::default_path(repo_root))?;
        let scan_root = repo_root.join(&config.scan_root);
        let ids = spec.requirement_ids().into_iter().collect();
        let matrix = provespec_core::traceability::scan(&scan_root, &ids)?;
        matrix
            .covered
            .values()
            .flatten()
            .map(|m| m.file.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    };

    let generated_at = chrono::Utc::now().to_rfc3339();
    let lockfile = Lockfile::new(&spec, template_version, model, generated_at, repo_root, &resolved_files)?;
    let path = provespec_core::lockfile::default_lockfile_path(&spec_dir);
    lockfile.save(&path)?;
    println!("Wrote {} ({} files hashed)", path.display(), lockfile.generated_files.len());
    Ok(())
}
