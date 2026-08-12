# Changelog

All notable changes to this project are documented here. Format loosely
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this
project doesn't have tagged releases yet, so entries are grouped by the
`Cargo.toml` workspace version at the time.

## 0.6.0 — 2026-08-12

### Added

- Cross-platform GitHub Release builds, checksum manifests, and shell and
  PowerShell installers for prebuilt binaries.
- `provespec check [spec]`, a strict CI gate for one or every spec.
- `provespec doctor [--fix]` with repository/test-runner detection.
- Embedded Claude Code and Codex workflow installation through
  `provespec integrations`.
- Shell completion generation, `status`, and automatic single-spec
  selection for `verify` and `report`.

### Changed

- `verify` now exits non-zero until work is verified, reviewed, locked, and
  drift-free; `report` remains the read-only display command.
- `lock update` refuses unverified work, even when a clean review exists.
- Configured JUnit evidence must be fresh and valid and cannot override a
  failing test command.
- Traceability ignores documentation, specs, eval fixtures, and workflow
  metadata by default.

### Security

- Repository paths are constrained to the repository and invalid judge
  consensus settings are rejected.

## 0.5.0: `next`, and closing the documentation gaps

### Added
- `provespec next [slug]`: reads the current verify state and prints the
  single highest-priority next command (fix the spec, write a test, submit
  a judge verdict, get a human decision on an Escalate, record a review, or
  lock it in), instead of requiring the sequence to already be memorized.
  With no argument, shows one status line per spec in the repo.
- Filled in every previously-blank `--help` argument description across
  every subcommand, and added a "typical workflow" quick reference to
  `provespec --help` itself.
- `LICENSE` (MIT, matching `Cargo.toml`'s existing claim), `CHANGELOG.md`
  (this file), `.github/workflows/ci.yml` (test + clippy on push/PR),
  `docs/tutorial.md`, `docs/command-reference.md`.

### Fixed
- The Claude Code skill deployed to `~/.claude/skills` had drifted from
  this repo's checked-in copy (an earlier ad-hoc edit was never synced
  back). Re-synced, and the stale "invoke via `cargo run`" fallback text
  replaced with an accurate, generic install note.

## 0.4.0: Escalate resolution and a GSD-style adversarial rubric

### Added
- Judge consensus is now three-way, not binary: `Resolution::{Pass, Fail,
  Escalate}`. `Fail` requires its own symmetric agreement threshold (not
  just "below the Pass bar"); a genuine split vote or an Uncertain-heavy
  one resolves to `Escalate`, reported separately as
  `needs_human_decision` rather than silently scoring like a confident
  rejection. Borrowed from [GSD Core](https://github.com/open-gsd/gsd-core)'s
  `gsd-verifier` BLOCKER/WARNING split.
- `ReviewStatus::Escalate`: a matching state for code-review findings that
  are a genuine judgment call rather than a clear fix; `lock update` gates
  on it the same way, with distinct remedy wording.
- `templates/judge-prompt.md.tmpl` rewritten around an explicit adversarial
  stance: assume the criterion is NOT met until proven, distrust
  self-reported summaries, and check three levels in order: exists,
  substantive (not a stub), wired (actually reachable, not orphaned).

### Fixed
- `lock update`'s review gate had no explicit `Escalate` branch and fell
  through to a misleading "stale" message. Found and fixed via the
  round's own smoke test before commit.

## 0.3.0: N-of-M judge consensus and a mandatory review gate

### Added
- Judge verdicts require multiple independent submissions (`--judge-id`,
  default 2-of-3 via `.provespec.yml`'s `judge_consensus`) instead of
  resolving off a single opinion.
- `provespec review record` / `review.json`: a structured code-review
  record, fingerprinted to the exact code it covered. `provespec lock update`
  hard-refuses without a clean, fresh one when `require_review_before_lock`
  is set (the default).

## 0.2.0: judge round-trip, system design, eval harness

### Added
- `verification: test | judge` on acceptance criteria: the core TDD
  enforcement mechanism; `test`-mode criteria can only be resolved by a
  real test result.
- JUnit XML parsing (`junit_report_path`) for real per-requirement test
  evidence instead of one whole-suite pass/fail.
- `provespec judge submit`: single-submission judge verdicts for criteria
  marked `verification: judge` (superseded by N-of-M consensus in 0.3.0).
- Optional `system_design` section (`components`, `data_model`,
  `interfaces`, `decisions`) with `design_refs` linking requirements to it.
- `provespec eval run`: a golden-case regression suite for the tool itself
  (`eval/valid-minimal`, `duplicate-requirement-id`, `unknown-design-ref`).

## 0.1.0: initial release

### Added
- Core spec format: YAML frontmatter (`id`, `title`, `version`, `status`,
  `requirements`, `constraints`, `examples`, `out_of_scope`) validated
  against `schema/spec-v1.schema.json`.
- `provespec init`, `spec new`, `spec validate`, `verify`, `report`.
- `@spec:REQ-NNN` traceability marker convention and scanning.
- `spec.lock` / `lock update`: drift detection between a spec and the
  files generated for it.
- The `provespec-workflow` Claude Code skill driving the
  new → plan → implement → verify → report loop.
