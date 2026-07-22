---
name: provespec-workflow
description: Spec-driven, TDD-enforced development workflow backed by the provespec CLI — write a spec, plan against it (including system design when architecture matters), implement test-first with traceability markers, then run the mechanical verification loop (real per-requirement test evidence, N-of-M independent judge consensus with an adversarial "assume not met" rubric for genuinely subjective criteria, escalation to a human on a genuine split vote, and a mandatory code-review record) before calling anything done. Use whenever the user asks to build a feature "from a spec," or asks to use ProveSpec/provespec, or when a repo has a specs/ directory with .provespec.yml.
---

# Spec Workflow

This skill wraps the `provespec` CLI (source in `crates/provespec-cli` — see this
repo's README.md for build/install instructions; run `provespec --version` to
confirm it resolves on PATH before using this skill). The CLI is a
deterministic verification spine; you (the agent) do all the actual
spec-writing and code generation. Never skip straight to `implement` — a
spec that hasn't been planned, and code that hasn't been verified, defeats
the entire point of this workflow.

Unsure which phase a spec is actually in, or resuming a session cold? Run
`provespec next <slug>` (or `provespec next` with no argument to see every spec
under `specs/` at once) — it re-runs verification and tells you the single
highest-priority next command instead of you having to reconstruct state
from memory.

## Sub-flows

Invoke with an argument naming the phase, e.g. `new widget-export`, `plan
widget-export`, `implement widget-export`, `verify widget-export`, `report
widget-export`. If no phase is given, ask which one before doing anything.

### `new <slug>`

1. Run `provespec spec new <slug>`.
2. Open the generated `specs/<slug>/spec.md` and replace every placeholder
   with real requirements, acceptance criteria (Given/When/Then), priorities,
   constraints, and examples — ask the user clarifying questions for
   anything ambiguous rather than inventing requirements.
3. For each acceptance criterion, leave `verification: test` (the default)
   unless it's genuinely not mechanically testable (subjective UX, "feels
   fast", etc.) — only then mark it `verification: judge`. Be honest here:
   marking something `judge` just to avoid writing a test defeats the whole
   point of this workflow. If more than a couple of criteria in a spec want
   `judge`, that's a signal to push back and ask whether they can be made
   testable instead.
4. If the feature has real architectural surface (new components, a data
   model, an API contract, a consequential design decision), fill in
   `system_design` and point requirements at it via `design_refs`. Skip it
   entirely for specs where architecture is trivial — an absent
   `system_design` section just isn't scored, it isn't penalized.
5. Run `provespec spec validate <slug>` and fix any reported errors before
   moving on.

### `plan <slug>`

1. Read `specs/<slug>/spec.md`.
2. Write `specs/<slug>/plan.md` from `templates/plan.md.tmpl`, filling in one
   section per requirement: approach, files touched, and which test(s) will
   satisfy each `test`-mode criterion (name them — you'll write these first
   in `implement`). For `judge`-mode criteria, note that a judge verdict
   will be submitted after implementation instead.
3. Every requirement in the spec must have a plan section. If a requirement
   can't be planned yet (missing information), say so explicitly instead of
   filling in something vague.
4. If the repo doesn't yet configure `junit_report_path` in `.provespec.yml`
   and its test framework can emit JUnit XML (pytest `--junitxml`,
   `jest-junit`, `karma-junit-reporter`, Maven Surefire/Gradle test reports,
   `cargo-nextest`, ...), set it up now. Without it, `verify` falls back to a
   much weaker whole-suite pass/fail signal.

### `implement <slug>` — test-first, enforced

1. For each requirement, **write the test(s) named in the plan before the
   implementation**, and confirm they fail for the right reason first. This
   is the actual discipline, not just a suggestion — `verify` structurally
   can't pass a `test`-mode criterion without a real test result, so
   skipping this step just means a lower score later, not a shortcut now.
2. Name each test so it contains its requirement id (`REQ_001`, not
   `REQ-001` — most languages don't allow hyphens in identifiers). That's
   the convention `verify`'s JUnit matching relies on.
3. Implement until the test(s) pass. Every function/module/test that
   satisfies a requirement must also carry an `@spec:REQ-NNN` marker (a
   plain comment — any language's comment style works) so the traceability
   scan can find it.
4. Do not mark work done here — that's what `verify` is for.

### `verify <slug>`

1. Run `provespec verify <slug>` (or `provespec spec validate <slug>` first if
   the spec itself changed since the last validate).
2. Read the printed summary and `specs/<slug>/verify-report.json`. The score
   is a composite of structural validity, implementation coverage (any
   `@spec:` marker at all), verification (the real signal — see below),
   design coverage (only if `system_design` is used), and drift.
3. Work through `needs_test` first: every criterion listed there is
   `verification: test` with no test evidence at all yet. Go write the test
   — a judge verdict is not an option for these, `provespec judge submit` will
   refuse them.
4. Work through `needs_judge`: every entry there is `verification: judge`
   and not yet resolved, showing progress (e.g. "1/3 submitted"). A single
   opinion is never enough — `.provespec.yml`'s `judge_consensus` defaults to
   requiring 3 independent submissions with 2 agreeing. Get genuine
   independence by spawning separate subagents with the `Agent` tool, one
   per submission, each given only the requirement, the criterion, and the
   evidence — **not** each other's reasoning or verdict. Each judges using
   `templates/judge-prompt.md.tmpl` as a rubric — it opens by telling the
   judge to **assume the criterion is NOT met until the evidence clearly
   proves otherwise**, and to check three levels in order: does the
   behavior *exist*, is it *substantive* (not a stub or hardcoded
   placeholder), is it actually *wired* to a real caller (not orphaned
   code). Then you submit each result with a distinct id:
   ```
   provespec judge submit <slug> <requirement_id> <criterion_index> <pass|fail|uncertain> --justification "..." --judge-id <id>
   ```
   `uncertain` scores the same as `fail` — no partial credit for an
   inconclusive judgment. Submitting three verdicts yourself under three
   made-up `--judge-id`s is not independence and defeats the entire point —
   see the ground rules below.
5. If a judge round resolves to **Escalate** (`needs_human_decision` in the
   report) — the votes genuinely split, or came back Uncertain-heavy — do
   not treat this as a fail and do not resubmit under new judge-ids to try
   to force a resolution. Stop and ask the user for a decision. That's what
   the state means: the judges couldn't agree, so a human should.
6. If the whole-suite test run failed, or drift shows `spec_changed=true`,
   fix the underlying issue (or regenerate) rather than reporting the score
   as-is.
7. Re-run `provespec verify <slug>` after any of the above until `needs_test`,
   `needs_judge`, and `needs_human_decision` are all empty and the
   whole-suite run passes.
8. Run `/code-review` on the diff for this spec (pick an effort level that
   fits the change) and resolve what it finds. Then record the outcome:
   ```
   provespec review record <slug> --status clean --level <level used>
   ```
   If findings genuinely don't need fixing, record
   `--status open --finding "..."` for each instead — but know `lock update`
   will keep refusing until it's actually `clean`. If a finding is a
   genuine judgment call you can't make alone (a real tradeoff, not
   something to just fix), record `--status escalate --finding "..."`
   instead of `open` and stop to ask the user — same rule as an escalated
   judge round: don't try to resolve it yourself and don't call it `clean`
   to get past the gate.
9. Once verification is clean and the review is recorded, run
   `provespec lock update <slug>`. If `require_review_before_lock` is on (the
   default) and it refuses, follow the exact remedy it prints — usually one
   of: run `/code-review` and record it, resolve open findings and
   re-record, or re-review because the code changed since the last record.

### `report <slug>`

Run `provespec report <slug>` and summarize the result for the user in plain
language: what's covered, what's verified vs. still ungraded, what's
failing, and the overall score. Don't just paste the JSON.

## Ground rules

- Never hand-wave a verification step to make a spec look "done." A score
  that looks good because a check was skipped is worse than a low score
  that's honest — the whole point of this workflow is catching that gap
  mechanically instead of trusting a description of the work.
- Don't mark a criterion `verification: judge` to route around writing a
  test for it. That field is an honesty check on the spec author (you) —
  abusing it defeats the TDD enforcement entirely.
- Don't fake judge independence. Three verdicts submitted by you, in one
  pass, under three invented `--judge-id`s is indistinguishable to
  `provespec` from three genuinely independent opinions — which means the
  mechanism only works if you actually spawn separate subagents for each
  one. Skipping that isn't a shortcut, it's just lying to the tool.
- Don't route around an Escalate. Neither a split judge vote nor an
  escalated review is a fail waiting for you to retry your way past it —
  it's a signal that a human needs to make the call. Resubmitting under new
  judge-ids, or reframing an escalated finding as `clean`, defeats the
  entire point of the state existing.
- Don't record `provespec review record --status clean` without actually
  running `/code-review` and resolving what it found. Same category of
  honesty gate as the two above — nothing mechanically stops you, but it
  defeats the reason this step exists.
- If `.provespec.yml` has no `test_command`/`junit_report_path` configured and
  the target repo clearly has a test suite, ask the user before leaving it
  unconfigured — verification without real test evidence is a materially
  weaker guarantee.
- Spec files are the source of truth. If an implementation detail conflicts
  with the spec, fix the code or update the spec through the user — don't
  silently drift away from it.
