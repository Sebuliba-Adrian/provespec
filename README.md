# ProveSpec

A spec-driven development workflow where reliability is enforced
mechanically — schema validation, requirement traceability, per-criterion
verification, N-of-M judge consensus, a mandatory code-review gate, drift
detection, and TDD — instead of just requested of an AI agent through a
prompt.

`provespec` is a deterministic Rust CLI. It does not call an LLM itself: an
agent (Claude Code, or any other coding agent) writes specs and code, and
calls `provespec` at each step to validate and verify the result. See
`skills/spec-workflow/SKILL.md` for the Claude Code integration.

## Quickstart

```sh
cargo build --release
alias provespec=./target/release/provespec   # or add target/release to PATH

provespec init                    # scaffold specs/ and .provespec.yml
provespec spec new widget-export  # create specs/widget-export/spec.md
$EDITOR specs/widget-export/spec.md   # fill in real requirements
provespec spec validate widget-export

# ... an agent writes the test(s) first, then implements against the spec,
# tagging code with @spec:REQ-NNN ...

provespec verify widget-export    # writes specs/widget-export/verify-report.json

# only for verification: judge criteria — needs multiple independent
# submissions (2-of-3 by default) before it resolves:
provespec judge submit widget-export REQ-002 0 pass --justification "..." --judge-id reviewer-a
provespec judge submit widget-export REQ-002 0 pass --justification "..." --judge-id reviewer-b

# /code-review on the diff, then record the outcome:
provespec review record widget-export --status clean --level high

provespec lock update widget-export   # refuses without a clean, fresh review record
provespec eval run                    # regression-test the tool itself against eval/
```

## How it fits together

| Piece | Role |
|---|---|
| `schema/spec-v1.schema.json` | JSON Schema for the compiled spec — the language-agnostic contract |
| `crates/provespec-core` | Spec parsing/validation, traceability scan, JUnit parsing, judge consensus, review records, lockfile/drift, scoring, eval harness |
| `crates/provespec-cli` | `provespec` binary: `init`, `spec new/validate`, `verify`, `report`, `lock update`, `judge submit`, `review record`, `eval run` |
| `templates/` | `spec.md.tmpl`, `plan.md.tmpl`, `judge-prompt.md.tmpl` used by the CLI and the skill |
| `skills/spec-workflow/` | Claude Code skill driving new → plan → implement (test-first) → verify → review → report |
| `eval/` | Golden-spec regression suite for the workflow itself — `valid-minimal`, `duplicate-requirement-id`, `unknown-design-ref` |

## Spec format

A spec is `specs/<slug>/spec.md`: YAML frontmatter holding every structured
field (`id`, `title`, `version`, `status`, `requirements`, `constraints`,
`examples`, `out_of_scope`, optionally `system_design`), followed by
free-form Markdown prose that is never structurally parsed. Keeping the
machine-checked data in frontmatter (rather than parsing prose headings) is
what keeps `provespec spec validate` fully deterministic.

Traceability links requirements to implementation via a plain
`@spec:REQ-NNN` comment marker — no AST parsing, so it works the same in any
source language.

Each acceptance criterion has a `verification: test | judge` field
(`test` by default). This is the TDD enforcement mechanism: `test`-mode
criteria can only be resolved by a real test result — `provespec judge submit`
refuses them outright. Only criteria explicitly marked `judge` (genuinely
subjective/non-mechanical ones) may be resolved by judge consensus instead.

An optional `system_design` section (`components`, `data_model`,
`interfaces`, `decisions`) lets requirements point at architecture elements
via `design_refs`; a `design_refs` entry that doesn't resolve to a real
`system_design` id fails validation the same way an unresolved `depends_on`
does. Specs that don't use `system_design` simply aren't scored on it.

## What "verify" checks

1. **Structural** — spec parses and passes `schema/spec-v1.schema.json`,
   requirement IDs are unique, dependencies and `design_refs` resolve.
2. **Implementation coverage** — every requirement has at least one
   `@spec:` marker somewhere in the scanned tree (evidence that *some* code
   was written, not that it's correct).
3. **Verification** (the dominant score signal) — every acceptance
   criterion gets its own verdict, in priority order:
   1. **JUnit evidence**, if `junit_report_path` is configured — matched to
      a requirement by substring on test name/classname
      (hyphen/underscore- and case-insensitive, so `REQ-001` matches a test
      named `test_REQ_001_...`). Real, per-requirement, framework-agnostic.
   2. **Judge consensus** (`provespec judge submit`) — only for criteria
      marked `verification: judge`. Resolves once `judge_consensus.of`
      independent submissions exist (default 3), passing iff at least
      `judge_consensus.required` (default 2) agreed — see
      `crate::judge::Consensus`.
   3. **A legacy fallback** for repos without JUnit configured: a
      traceability marker in a test-looking path, combined with the
      whole-suite `test_command` result. Weaker signal, kept only so those
      repos aren't left with nothing.
   4. **Ungraded** — scores 0 and is listed in `needs_test` (for `test`-mode
      criteria — go write a test) or `needs_judge` (for `judge`-mode
      criteria — shows submission progress, e.g. "1/3 submitted").
4. **Design coverage** — fraction of requirements with a `design_refs`
   entry, only scored when the spec has a `system_design` section at all.
5. **Drift** — `spec.lock` (written by `provespec lock update`) records a hash
   of the spec and of the files generated for it; `verify` flags when the
   spec changed since the last lock, or when a generated file was hand-edited
   or deleted afterward.
6. **Review** — `review.json` (written by `provespec review record`) records a
   code-review outcome plus a hash of the code it covered; `verify` reports
   `Missing` / `Open` / `Stale` / `Fresh`, only scoring it once a record
   exists at all.

Each available signal is weighted into a single score in
`verify-report.json`; signals that aren't configured (no `system_design`, no
lockfile yet, no review yet) are excluded rather than penalized.

## The review gate

`provespec lock update` hard-refuses to run when `.provespec.yml`'s
`require_review_before_lock` is true (the default) unless `review.json`:
exists, has `status: clean`, and its `source_hash` matches the current
covered-file set exactly. Each failure mode prints the exact remedy:

- No record at all → run `/code-review`, then `provespec review record ... --status clean`.
- `status: open` → resolve the findings, then re-record as clean.
- Stale (code changed since) → re-review, then re-record.

## Honest limitations

- Judge consensus only helps if the submissions are genuinely independent.
  `provespec` can't tell three verdicts from three separate subagents apart
  from three verdicts one agent submitted under three made-up `--judge-id`s
  — the mechanism only works if the caller (see
  `skills/spec-workflow/SKILL.md`) actually does the former.
- `provespec review record --status clean` is the same category of honesty
  gate — nothing mechanically verifies a review actually happened before
  the record was written.
- JUnit test-name matching is substring-based, at requirement granularity —
  it can't tell two acceptance criteria on the same requirement apart if
  they're covered by different tests; both get whichever verdict the
  matched test cases produce.
- `verification: judge` is an honesty check on the spec author, not an
  enforced one — nothing stops someone from marking a testable criterion
  `judge` to dodge writing a test for it.
- The legacy (no-JUnit) fallback still applies one whole-suite pass/fail to
  every requirement with a test-path marker — configure `junit_report_path`
  to get real per-requirement results instead.
- None of this is a full "red-green-refactor-commit-repeat" loop: `provespec`
  can't verify a test was written *before* its implementation (only that a
  passing test exists now), doesn't touch git/commits, and doesn't run the
  fix-and-reverify loop itself — that's the calling agent's job, driven by
  `skills/spec-workflow/SKILL.md`.
