# ProveSpec

A spec-driven development workflow where reliability is enforced
mechanically — schema validation, requirement traceability, drift detection,
and test execution — instead of just requested of an AI agent through a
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

# ... an agent implements against the spec, tagging code with @spec:REQ-NNN ...

provespec verify widget-export    # writes specs/widget-export/verify-report.json
provespec lock update widget-export
```

## How it fits together

| Piece | Role |
|---|---|
| `schema/spec-v1.schema.json` | JSON Schema for the compiled spec — the language-agnostic contract |
| `crates/provespec-core` | Spec parsing/validation, traceability scan, lockfile/drift, scoring |
| `crates/provespec-cli` | `provespec` binary: `init`, `spec new/validate`, `verify`, `report`, `lock update` |
| `templates/` | `spec.md.tmpl`, `plan.md.tmpl`, `judge-prompt.md.tmpl` used by the CLI and the skill |
| `skills/spec-workflow/` | Claude Code skill driving new → plan → implement → verify → report |
| `eval/` | Reserved for golden-spec regression testing of the workflow itself (v2) |

## Spec format

A spec is `specs/<slug>/spec.md`: YAML frontmatter holding every structured
field (`id`, `title`, `version`, `status`, `requirements`, `constraints`,
`examples`, `out_of_scope`), followed by free-form Markdown prose that is
never structurally parsed. Keeping the machine-checked data in frontmatter
(rather than parsing prose headings) is what keeps `provespec spec validate`
fully deterministic.

Traceability links requirements to implementation via a plain
`@spec:REQ-NNN` comment marker — no AST parsing, so it works the same in any
source language.

## What "verify" checks

1. **Structural** — spec parses and passes `schema/spec-v1.schema.json`,
   requirement IDs are unique, dependencies resolve.
2. **Traceability** — every requirement has at least one `@spec:` marker
   somewhere in the scanned tree.
3. **Tests** — an optional `test_command` in `.provespec.yml` runs and its
   pass/fail applies to every requirement with traceability coverage. This
   is deliberately coarse (see `crates/provespec-core/src/verify.rs` doc
   comment) rather than parsing framework-specific test output.
4. **Drift** — `spec.lock` (written by `provespec lock update`) records a hash
   of the spec and of the files generated for it; `verify` flags when the
   spec changed since the last lock, or when a generated file was hand-edited
   or deleted afterward.

Each available signal is weighted into a single score in
`verify-report.json`; signals that aren't configured (no test command, no
lockfile yet) are excluded rather than penalized.

## Deferred to v2

- `provespec judge submit` — a round-trip command for recording LLM-judge
  verdicts on acceptance criteria with no mechanical test (the prompt
  template exists at `templates/judge-prompt.md.tmpl`; the skill uses it
  manually for now).
- `provespec eval run` — running the pipeline across `eval/`'s golden specs to
  regression-test the workflow itself.
- Per-requirement test result parsing (JUnit XML, `cargo test --format
  json`, etc.) instead of one coarse pass/fail per test run.
