# ProveSpec

[![CI](https://github.com/Sebuliba-Adrian/provespec/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Sebuliba-Adrian/provespec/actions/workflows/ci.yml)
[![Release](https://github.com/Sebuliba-Adrian/provespec/actions/workflows/release.yml/badge.svg)](https://github.com/Sebuliba-Adrian/provespec/actions/workflows/release.yml)
[![Coverage](https://codecov.io/gh/Sebuliba-Adrian/provespec/branch/main/graph/badge.svg)](https://codecov.io/gh/Sebuliba-Adrian/provespec)
[![Latest release](https://img.shields.io/github/v/release/Sebuliba-Adrian/provespec?sort=semver)](https://github.com/Sebuliba-Adrian/provespec/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust 1.82+](https://img.shields.io/badge/rust-1.82%2B-orange.svg)](https://www.rust-lang.org/)
[![Clippy](https://img.shields.io/badge/clippy-deny%20warnings-success.svg)](.github/workflows/ci.yml)
[![rustfmt](https://img.shields.io/badge/rustfmt-checked-success.svg)](.github/workflows/ci.yml)

ProveSpec is a deterministic verification CLI for spec-driven development.
It makes coding agents prove their work with structured requirements, test
evidence, traceability, independent judgment for subjective criteria,
fresh code review, and drift-resistant release locks.

ProveSpec never calls an LLM. Claude Code, Codex, another agent, or a human
writes the specification and implementation; ProveSpec evaluates the
result mechanically and returns a CI-safe release decision.

## Why ProveSpec

- **Deterministic:** the same repository state produces the same result.
- **Test-first:** test-mode criteria cannot be passed by an LLM opinion.
- **Evidence-oriented:** requirements connect to implementation and every
  acceptance criterion needs test or judge evidence.
- **Release-safe:** unverified work cannot be locked, while stale review or
  implementation drift blocks release readiness.
- **Language-independent:** plain markers and JUnit XML work across common
  programming ecosystems.
- **Agent-friendly:** `provespec next` gives the exact next action.

## Install

macOS and Linux (prebuilt binary, no Rust toolchain required):

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/Sebuliba-Adrian/provespec/main/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://raw.githubusercontent.com/Sebuliba-Adrian/provespec/main/install.ps1 | iex
```

Or install from source:

```sh
cargo install --git https://github.com/Sebuliba-Adrian/provespec provespec-cli
```

Agent integrations are bundled into the binary:

```sh
provespec integrations install claude
provespec integrations install codex
```

Confirm the installation with `provespec --version` and use
`provespec doctor` inside a project to inspect its configuration.

## Get started

```sh
cd your-project
provespec init              # detects common test runners
provespec doctor            # explains configuration and evidence strength
provespec next
```

`init` creates `.provespec.yml` and `specs/`, detects common test runners,
and writes useful defaults when possible. From here, talk to an integrated
agent without memorizing the underlying command sequence:

> "Use the spec workflow: new rate-limiter"
>
> "plan rate-limiter"
>
> "implement rate-limiter"
>
> "verify rate-limiter"

The agent handles the rest: it runs `provespec init` the first time, writes
the spec with you, writes tests before code, and runs code review. For the
rare subjective requirement, it gets independent judges to agree. It only
calls the work done once `provespec next` says there's nothing left. You
never type a `provespec` command yourself.

Want to see what's happening under the hood, or run it by hand instead?
`docs/tutorial.md` walks through the same example command by command, and
`docs/command-reference.md` lists every subcommand. `provespec next <slug>`
always tells you the exact next command to run, so you're never stuck
guessing.

## Complete example: a verified Python feature

Suppose an API needs a greeting function that rejects empty names. Start
inside the Python repository:

```sh
provespec init
provespec doctor --fix
provespec spec new greeting
```

Replace the generated requirement in `specs/greeting/spec.md` with:

```yaml
requirements:
  - id: REQ-001
    description: Return a personalized greeting for a non-empty name.
    priority: must
    acceptance_criteria:
      - given: The name "Ada".
        when: A greeting is requested.
        then: The result is exactly "Hello, Ada!".
        verification: test
    depends_on: []
    design_refs: []
```

Validate the contract before implementing anything:

```sh
provespec spec validate greeting
# OK  greeting (1 requirements)
```

Write the test first. Its name includes `REQ_001`, allowing the configured
JUnit report to connect the result to the requirement:

```python
# tests/test_greeting.py
from greeting import greet


def test_REQ_001_returns_personalized_greeting():
    assert greet("Ada") == "Hello, Ada!"
```

Then implement it with the matching traceability marker:

```python
# greeting.py
# @spec:REQ-001
def greet(name: str) -> str:
    if not name.strip():
        raise ValueError("name cannot be empty")
    return f"Hello, {name}!"
```

Run ProveSpec. `next` executes the configured tests and tells you exactly
which gate remains:

```sh
provespec next greeting

# Next: run /code-review on the diff, then:
#   provespec review record greeting --status clean --level <level>
```

After a real code review and any resulting fixes:

```sh
provespec review record greeting --status clean --level high
provespec lock update greeting
provespec check greeting
```

The final command is suitable for CI and exits `0` only when the current
code remains fully verified, reviewed, locked, and drift-free:

```text
PASS  greeting: release-ready

1/1 specs release-ready
```

Now modify `greeting.py` and rerun `provespec check greeting`: the changed
file invalidates the review/lock evidence and the command exits non-zero.
That is the central guarantee—later edits cannot silently inherit an old
“verified” result. See the [full rate-limiter tutorial](docs/tutorial.md)
for multiple requirements, JUnit configuration, subjective judge consensus,
and human escalation.

## The workflow

```text
specification → tests → implementation → verification → review → lock → CI check
```

```sh
provespec spec new rate-limiter
provespec spec validate rate-limiter
# Write tests, then implementation carrying @spec:REQ-NNN markers.
provespec next rate-limiter
provespec review record rate-limiter --status clean --level high
provespec lock update rate-limiter
provespec check rate-limiter
```

`provespec check` is the strict automation interface. It exits successfully
only when one spec—or every spec when no slug is supplied—is verified,
cleanly reviewed, locked, and drift-free.

## Quality and platform support

Every pull request runs Rust formatting, Clippy with warnings denied, the
full unit and end-to-end suite, golden workflow evals, crate packaging, and
LLVM source coverage with a 70% minimum line-coverage gate. Releases repeat
the full gate before building and smoke-testing these native binaries:

| Platform | Architectures | Artifact |
|---|---|---|
| Ubuntu/Linux | x86_64, ARM64 | `.tar.gz` |
| macOS | Intel, Apple Silicon | `.tar.gz` |
| Windows | x86_64 | `.zip` |

Each GitHub Release includes a `SHA256SUMS` manifest. The shell and
PowerShell installers select the matching asset automatically.

## How it fits together

| Piece | Role |
|---|---|
| `schema/spec-v1.schema.json` | JSON Schema for the compiled spec: the language-agnostic contract |
| `crates/provespec-core` | Spec parsing/validation, traceability scan, JUnit parsing, judge consensus, review records, lockfile/drift, scoring, eval harness |
| `crates/provespec-cli` | CLI setup, diagnostics, verification, CI gates, integrations, completions, review, and release locking |
| `templates/` | `spec.md.tmpl`, `plan.md.tmpl`, `judge-prompt.md.tmpl` used by the CLI and the skill |
| `skills/provespec-workflow/` | Bundled agent workflow driving new → plan → implement → verify → review → lock |
| `eval/` | Golden-spec regression suite for the workflow itself: `valid-minimal`, `duplicate-requirement-id`, `unknown-design-ref` |

## Spec format

A spec lives at `specs/<slug>/spec.md` and has two parts:

- YAML frontmatter with every structured field: `id`, `title`, `version`,
  `status`, `requirements`, `constraints`, `examples`, `out_of_scope`, and
  optionally `system_design`.
- Free-form Markdown prose below it, which is never parsed.

Keeping the checked data in frontmatter, instead of parsing prose headings,
is what keeps `provespec spec validate` fully deterministic.

Traceability links a requirement to its implementation with a plain
`@spec:REQ-NNN` comment. There's no AST parsing, so it works the same in
any source language.

Every acceptance criterion has a `verification: test | judge` field,
`test` by default. This is what enforces TDD: a `test`-mode criterion can
only be resolved by a real test result, and `provespec judge submit`
refuses it outright. Only criteria marked `judge` (genuinely subjective,
non-mechanical ones) can be resolved by judge consensus instead.

An optional `system_design` section (`components`, `data_model`,
`interfaces`, `decisions`) lets requirements point at architecture elements
through `design_refs`. A `design_refs` entry that doesn't resolve to a real
`system_design` id fails validation, the same as an unresolved `depends_on`.
Specs that skip `system_design` just aren't scored on it.

## What "verify" checks

1. **Structural**: the spec parses and passes `schema/spec-v1.schema.json`,
   requirement IDs are unique, and dependencies and `design_refs` resolve.
2. **Implementation coverage**: every requirement has at least one
   `@spec:` marker somewhere in the scanned tree. That's evidence *some*
   code was written, not that it's correct.
3. **Verification** (the main score signal): every acceptance criterion
   gets its own verdict, checked in this order:
   1. **JUnit evidence**, if `junit_report_path` is configured. Matched to
      a requirement by substring on test name or classname
      (hyphen/underscore- and case-insensitive, so `REQ-001` matches a test
      named `test_REQ_001_...`). Real, per-requirement, and works with any
      test framework.
   2. **Judge consensus** (`provespec judge submit`), only for criteria
      marked `verification: judge`. Once `judge_consensus.of` independent
      submissions come in (3 by default), it resolves to one of three
      outcomes: `Pass` if `judge_consensus.required` (2 by default) agreed,
      `Fail` if that many agreed the other way, or `Escalate` if neither
      side reached agreement (a genuine split vote, or an Uncertain-heavy
      one). Escalate scores 0 like Fail, but is reported separately as
      `needs_human_decision`, because it means something different: the
      judges couldn't agree, so a person should, not "go fix the code."
      See `crate::judge::{Consensus, Resolution}`.
   3. **A legacy fallback** for repos without JUnit configured: a
      traceability marker in a test-looking path, combined with the
      whole-suite `test_command` result. A weaker signal, kept only so
      those repos aren't left with nothing.
   4. **Ungraded**: scores 0 and is listed in `needs_test` (write a test)
      or `needs_judge` (shows submission progress, e.g. "1/3 submitted").
4. **Design coverage**: the fraction of requirements with a `design_refs`
   entry. Only scored when the spec has a `system_design` section at all.
5. **Drift**: `spec.lock` (written by `provespec lock update`) records a
   hash of the spec and of the files generated for it. `verify` flags it
   when the spec changed since the last lock, or when a generated file was
   hand-edited or deleted afterward.
6. **Review**: `review.json` (written by `provespec review record`)
   records a review outcome plus a hash of the code it covered. `verify`
   reports `Missing` / `Open` / `Stale` / `Fresh` / `Escalated`, and only
   scores it once a record exists. `Escalated` (`--status escalate`) is for
   a genuine judgment call, not a clear fix, the same idea as a split judge
   vote. It's gated the same way too: `lock update` refuses either way, but
   names the remedy as "a human decides" instead of "resolve the findings."

Each available signal is weighted into a single score in
`verify-report.json`. Signals that aren't configured yet (no
`system_design`, no lockfile, no review) are left out of the score instead
of counted against you.

## The review gate

`provespec lock update` refuses to run when `.provespec.yml`'s
`require_review_before_lock` is true (the default), unless `review.json`
exists, has `status: clean`, and its `source_hash` matches the current
code exactly. Each failure mode prints the exact remedy:

- No record at all → run `/code-review`, then `provespec review record ... --status clean`.
- `status: open` → resolve the findings, then re-record as clean.
- `status: escalate` → a human needs to decide. Don't try to resolve it
  yourself and re-record as clean; that's the same problem as gaming a
  split judge vote.
- Stale (code changed since) → re-review, then re-record.

## Compared to other approaches

ProveSpec borrows one idea from [GSD Core](https://github.com/open-gsd/gsd-core)'s
`gsd-verifier`: splitting a confident rejection from a genuinely ambiguous
one (its BLOCKER vs WARNING split), instead of lumping every non-pass into
one bucket. That's where `Resolution::Escalate` and `ReviewStatus::Escalate`
come from. The judge-prompt template's adversarial rubric ("assume not met
until proven, check exists/substantive/wired") is adapted from the same
project too.

The key difference: GSD Core's verifier uses LLM judgment, even
adversarially postured, as its main way of checking work; it reads the code
and decides pass or fail itself. ProveSpec only uses judgment, escalation
path included, for criteria explicitly marked `verification: judge`.
Anything markable as `test` must be proven by a real, mechanically-run
test, and `provespec judge submit` refuses anything else outright. The
escalation idea is borrowed. The refusal to let judgment be the final word
on anything testable is not.

## Honest limitations

- GitHub Releases are the primary binary distribution channel. Publishing
  the optional crates.io packages is a separate, ordered operation because
  `provespec-core` must be indexed before `provespec-cli` can be published.
- Judge consensus only works if the submissions are genuinely independent.
  `provespec` can't tell three verdicts from three separate subagents apart
  from three verdicts one agent made up under three fake `--judge-id`s. It
  only works if the caller (see `skills/provespec-workflow/SKILL.md`)
  actually does the former.
- `provespec review record --status clean` is the same kind of honesty
  gate. Nothing mechanically checks that a review actually happened before
  the record was written.
- `Escalate` (judge or review) only helps if the agent actually stops and
  asks a human, instead of quietly resubmitting under new judge-ids or
  re-recording as `clean` to get around it. `skills/provespec-workflow/SKILL.md`
  says not to do that, but nothing mechanically stops it, same as every
  other honesty gate here.
- JUnit test-name matching works at the requirement level, by substring.
  It can't tell two acceptance criteria on the same requirement apart if
  different tests cover them; both get whatever verdict the matched tests
  produce.
- `verification: judge` relies on the spec author's honesty. Nothing stops
  someone from marking a testable criterion `judge` just to avoid writing a
  test for it.
- The legacy fallback (no JUnit configured) applies one whole-suite
  pass/fail result to every requirement with a test-path marker. Configure
  `junit_report_path` to get real per-requirement results instead.
- None of this is a full red-green-refactor-commit-repeat loop.
  `provespec` can only verify that a passing test exists now, not that it
  was written before the implementation. It doesn't touch git or commits,
  and it doesn't run the fix-and-reverify loop itself; that's the calling
  agent's job, driven by `skills/provespec-workflow/SKILL.md`.
