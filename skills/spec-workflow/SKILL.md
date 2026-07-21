---
name: spec-workflow
description: Spec-driven development workflow backed by the provespec CLI — write a spec, plan against it, implement with traceability markers, then run the mechanical verification loop before calling anything done. Use whenever the user asks to build a feature "from a spec," or asks to use ProveSpec/provespec, or when a repo has a specs/ directory with .provespec.yml.
---

# Spec Workflow

This skill wraps the `provespec` CLI (built in `crates/provespec-cli`, installed as
`provespec` on PATH once released — until then, invoke it via
`cargo run -p provespec-cli --`). The CLI is a deterministic verification spine;
you (the agent) do all the actual spec-writing and code generation. Never
skip straight to `implement` — a spec that hasn't been planned, and code that
hasn't been verified, defeats the entire point of this workflow.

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
3. Run `provespec spec validate <slug>` and fix any reported errors before
   moving on.

### `plan <slug>`

1. Read `specs/<slug>/spec.md`.
2. Write `specs/<slug>/plan.md` from `templates/plan.md.tmpl`, filling in one
   section per requirement: approach, files touched, and how it will be
   verified (a specific test, or "needs judge" if no mechanical test can
   check it).
3. Every requirement in the spec must have a plan section. If a requirement
   can't be planned yet (missing information), say so explicitly instead of
   filling in something vague.

### `implement <slug>`

1. Follow `specs/<slug>/plan.md` requirement by requirement.
2. Every function/module/test that satisfies a requirement must carry an
   `@spec:REQ-NNN` marker (a plain comment — no special syntax needed, any
   language's comment style works) so the traceability scan can find it.
3. Do not mark work done here — that's what `verify` is for.

### `verify <slug>`

1. Run `provespec verify <slug>` (or `provespec spec validate <slug>` first if
   the spec itself changed since the last validate).
2. Read the printed summary and `specs/<slug>/verify-report.json`:
   - Any uncovered requirement means missing `@spec:` markers — go add them.
   - A failing `test_command` means something in the plan wasn't actually
     implemented correctly — go fix it, don't lower expectations to match.
   - `spec_changed=true` drift means the spec was edited after the last
     `provespec lock update` — regenerate the affected code before trusting
     the score.
3. For acceptance criteria with no mechanical test, use
   `templates/judge-prompt.md.tmpl` yourself: fill in the requirement,
   criterion, and evidence, then judge it with the same skepticism the
   template asks for. Report the verdict alongside the mechanical results —
   don't let an ungraded criterion silently count as passing.
4. Once verification is clean, run `provespec lock update <slug>` to record
   what was generated. This is what makes future drift detection meaningful.

### `report <slug>`

Run `provespec report <slug>` and summarize the result for the user in plain
language: what's covered, what's missing, what's failing, and the overall
score. Don't just paste the JSON.

## Ground rules

- Never hand-wave a verification step to make a spec look "done." A score
  that looks good because a check was skipped is worse than a low score
  that's honest — the whole point of this workflow is catching that gap
  mechanically instead of trusting a description of the work.
- If `.provespec.yml` has no `test_command` configured and the target repo
  clearly has a test suite, ask the user before leaving it unconfigured —
  verification without test execution is a materially weaker guarantee.
- Spec files are the source of truth. If an implementation detail conflicts
  with the spec, fix the code or update the spec through the user — don't
  silently drift away from it.
