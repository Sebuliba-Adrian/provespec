# ProveSpec

A spec-driven development workflow where reliability is enforced
mechanically — schema validation, requirement traceability, per-criterion
verification, drift detection, and TDD — instead of just requested of an AI
agent through a prompt.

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
provespec judge submit widget-export REQ-002 0 pass --justification "..."  # only for verification: judge criteria
provespec lock update widget-export
provespec eval run                # regression-test the tool itself against eval/
```

## How it fits together

| Piece | Role |
|---|---|
| `schema/spec-v1.schema.json` | JSON Schema for the compiled spec — the language-agnostic contract |
| `crates/provespec-core` | Spec parsing/validation, traceability scan, JUnit parsing, judge verdicts, lockfile/drift, scoring, eval harness |
| `crates/provespec-cli` | `provespec` binary: `init`, `spec new/validate`, `verify`, `report`, `lock update`, `judge submit`, `eval run` |
| `templates/` | `spec.md.tmpl`, `plan.md.tmpl`, `judge-prompt.md.tmpl` used by the CLI and the skill |
| `skills/spec-workflow/` | Claude Code skill driving new → plan → implement (test-first) → verify → report |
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
subjective/non-mechanical ones) may be resolved by a judge verdict instead.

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
   2. **A judge verdict** (`provespec judge submit`) — only for criteria
      marked `verification: judge`.
   3. **A legacy fallback** for repos without JUnit configured: a
      traceability marker in a test-looking path, combined with the
      whole-suite `test_command` result. Weaker signal, kept only so those
      repos aren't left with nothing.
   4. **Ungraded** — scores 0 and is listed in `needs_test` (for `test`-mode
      criteria — go write a test) or `needs_judge` (for `judge`-mode
      criteria — go submit a verdict).
4. **Design coverage** — fraction of requirements with a `design_refs`
   entry, only scored when the spec has a `system_design` section at all.
5. **Drift** — `spec.lock` (written by `provespec lock update`) records a hash
   of the spec and of the files generated for it; `verify` flags when the
   spec changed since the last lock, or when a generated file was hand-edited
   or deleted afterward.

Each available signal is weighted into a single score in
`verify-report.json`; signals that aren't configured (no `system_design`, no
lockfile yet) are excluded rather than penalized.

## Honest limitations

- Judge verdicts are single-shot — one agent's opinion, recorded once, not
  an N-of-M consensus. A dishonest or careless verdict isn't caught
  mechanically.
- JUnit test-name matching is substring-based, at requirement granularity —
  it can't tell two acceptance criteria on the same requirement apart if
  they're covered by different tests; both get whichever verdict the
  matched test cases produce.
- `verification: judge` is an honesty check on the spec author, not an
  enforced one — nothing stops someone from marking a testable criterion
  `judge` to dodge writing a test for it. `skills/spec-workflow/SKILL.md`
  tells the agent not to, but that's a policy, not a mechanical gate.
- The legacy (no-JUnit) fallback still applies one whole-suite pass/fail to
  every requirement with a test-path marker — configure `junit_report_path`
  to get real per-requirement results instead.
