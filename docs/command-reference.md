# Command reference

`provespec --help`, and `--help` on any subcommand, is the live source of
truth. This is a browsable mirror so you don't need to build the binary
just to see what's available. Every command accepts a global
`--repo-root <path>` (defaults to the current directory).

## `provespec init`

Scaffolds `specs/` and `.provespec.yml` in the target repo. Idempotent:
leaves existing files alone. Run once per repo.

```sh
provespec init
```

## `provespec spec new <slug>`

Creates `specs/<slug>/spec.md` from the template. `<slug>` is a short,
lowercase-hyphenated name (e.g. `widget-export`), becomes the directory
name under `specs/` and the spec's `id`.

```sh
provespec spec new widget-export
```

## `provespec spec validate <path>`

Validates a spec against the JSON Schema and semantic checks (unique
requirement IDs, `depends_on`/`design_refs` resolve to real ids). `<path>`
is a slug (resolved to `specs/<slug>/spec.md`) or a direct file path.

```sh
provespec spec validate widget-export
```

## `provespec verify <spec>`

Runs the full mechanical verification loop and writes
`specs/<spec>/verify-report.json`. See the README's "What verify checks"
for the full signal breakdown (structural, implementation coverage,
per-criterion verification, design coverage, drift, review).

```sh
provespec verify widget-export
```

`verify` is strict: it exits non-zero until the spec is verified, reviewed,
locked, and drift-free. Use `report` when you only want to display the last
report without enforcing the gate.

## `provespec check [spec]`

CI gate for one spec or every spec. It exits non-zero if anything is not
release-ready.

```sh
provespec check
provespec check widget-export
```

## `provespec doctor [--fix]`

Detects common repository ecosystems, reports verification configuration,
and can safely fill missing test defaults.

## `provespec integrations install <claude|codex>`

Installs the workflow skill embedded in the binary. Use `--directory` for
a custom skills root and `integrations status` to inspect installations.

## `provespec completions <shell>`

Generates completions for bash, elvish, fish, PowerShell, or zsh.

## `provespec report <spec>`

Re-prints the most recent `verify-report.json` without re-running
verification. Errors if one doesn't exist yet; run `verify` first.

```sh
provespec report widget-export
```

## `provespec next [spec]`

Tells you the single highest-priority next command. With no argument,
shows one status line per spec under `specs/`; with a spec, re-runs
verification and prints the exact next step (fix the spec, write a test,
submit a judge verdict, get a human decision on an Escalate, record a
review, or lock it in).

```sh
provespec next                  # every spec, one line each
provespec next widget-export    # detailed guidance for one spec
```

## `provespec lock update <spec>`

Writes/refreshes `spec.lock` after an implement pass: the baseline
`verify`'s drift check compares against. **Refuses to run** without a
clean, fresh review record when `.provespec.yml`'s
`require_review_before_lock` is set (the default; see `review record`
below).

| Flag | Meaning |
|---|---|
| `--file <path>` (repeatable) | Generated file(s) to hash into the lockfile. If omitted, falls back to every file the traceability scan found referencing this spec's requirements. |
| `--template-version <v>` | Free-form label for which prompt/template version generated the code (default `v1`). |
| `--model <m>` | Free-form label for which model/agent did the implementation. |

```sh
provespec lock update widget-export
```

## `provespec judge submit <spec> <requirement_id> <criterion_index> <verdict>`

Records one independent verdict for an acceptance criterion marked
`verification: judge`. Rejected outright for `test`-mode criteria: that
rejection is what enforces TDD.

- `<requirement_id>`: e.g. `REQ-002`.
- `<criterion_index>`: 0-indexed position within that requirement's
  `acceptance_criteria` list.
- `<verdict>`: `pass` | `fail` | `uncertain`.

| Flag | Meaning |
|---|---|
| `--justification <text>` | Why you reached this verdict. |
| `--judge-id <id>` | Distinguishes independent submissions: a fresh id accumulates as a new vote, resubmitting the same id corrects it. Auto-assigned (`judge-1`, `judge-2`, ...) if omitted. |

Resolves once `judge_consensus.of` submissions exist (default 3): `Pass` if
`judge_consensus.required` (default 2) agreed, `Fail` if that many agreed
the other way, otherwise `Escalate`, a genuine split reported separately,
meaning a human should decide.

```sh
provespec judge submit widget-export REQ-002 0 pass --justification "..." --judge-id reviewer-a
```

## `provespec review record <spec>`

Records the outcome of a code-review pass (e.g. via `/code-review`),
fingerprinted to the exact code it covered.

| Flag | Meaning |
|---|---|
| `--status <clean\|open\|escalate>` | `clean` = nothing outstanding. `open`/`escalate` require at least one `--finding`; `clean` rejects any. |
| `--level <level>` | Free-form: e.g. the effort level the review ran at. |
| `--finding <text>` (repeatable) | Required (and only allowed) when `--status` is `open` or `escalate`. |

```sh
provespec review record widget-export --status clean --level high
```

## `provespec eval run`

Runs every golden case under `eval/` (default; override with
`--eval-dir <dir>`) and reports pass/fail per case: regression-tests the
tool itself, not any one spec. Exits non-zero if any case fails.

```sh
provespec eval run
```
