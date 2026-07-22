# Tutorial: one feature, start to finish

This walks through `provespec` end to end, from an empty repo to a locked,
fully-verified feature, using a small, realistic example: adding rate
limiting to an API. Every command here is real; run them yourself against a
scratch repo to follow along.

`provespec` never writes code itself. It's a deterministic verification
spine: an agent (you, or an AI coding agent like Claude Code) does the
actual spec-writing and implementation. `provespec` checks the result at
every step and refuses to call it "done" until the checks pass for real.

## 0. One-time setup

```sh
provespec init
```

This scaffolds `specs/` and `.provespec.yml`. Open `.provespec.yml` and
point it at your real test runner:

```yaml
test_command: "pytest --junitxml=junit.xml"
junit_report_path: "junit.xml"
```

(Swap in whatever your stack uses: `npm test` + `jest-junit`, `mvn test` +
Surefire, `cargo test` + `cargo-nextest`, anything that can emit JUnit XML
works, since that's the format `provespec` reads for real per-requirement
test evidence.)

## 1. Write the spec

```sh
provespec spec new rate-limiter
```

Edit the generated `specs/rate-limiter/spec.md`. A realistic pair of
requirements:

```yaml
requirements:
  - id: REQ-001
    description: Reject requests over 100/min per API key.
    priority: must
    acceptance_criteria:
      - given: A key has made 100 requests in the last 60s.
        when: It makes another request.
        then: The API returns 429 with a Retry-After header.
        verification: test          # default; must be proven by a real test

  - id: REQ-002
    description: The 429 error message should be clear to API consumers.
    priority: should
    acceptance_criteria:
      - given: A request is rate-limited.
        when: The consumer reads the error response.
        then: It's immediately obvious why, without reading docs.
        verification: judge          # subjective; opts out of the test-only gate
```

`verification: test` is the default and the important one: a criterion left
at `test` can **only** be resolved by a real, passing test. `provespec
judge submit` refuses it outright. That's the actual TDD enforcement
mechanism, not a suggestion. Only mark something `judge` when it's
genuinely not mechanically checkable.

```sh
provespec spec validate rate-limiter
```

Fix anything it reports before moving on.

## 2. Implement test-first

Write the test **before** the code, and name it with the requirement id
using underscores (most languages don't allow hyphens in identifiers):

```python
# test_rate_limiter.py
def test_REQ_001_rejects_over_limit():
    ...
    assert resp.status_code == 429
    assert "Retry-After" in resp.headers
```

Confirm it fails for the right reason, then implement until it passes.
Tag the implementation with the requirement id:

```python
# rate_limiter.py
# @spec:REQ-001
def check_rate_limit(key): ...
```

Run your test suite so `junit.xml` actually gets produced.

## 3. Let `provespec next` drive the rest

This is the part that means you don't have to memorize the pipeline:

```sh
provespec next rate-limiter
```

It re-runs verification and prints the single highest-priority next step.
Keep running it after each fix:

```
$ provespec next rate-limiter
Spec: rate-limiter  (score 58%)

Next: get an independent judge verdict on REQ-002 [0] (0/3 submitted):
  provespec judge submit rate-limiter REQ-002 0 <pass|fail|uncertain> --justification "..." --judge-id <id>
```

### Judging the subjective criterion, for real, not just once

A single opinion is never enough. `.provespec.yml`'s `judge_consensus`
defaults to requiring 3 independent submissions with 2 agreeing. In Claude
Code, get genuine independence by spawning three separate subagents, each
blind to the others' reasoning, then submit each verdict under a distinct id:

```sh
provespec judge submit rate-limiter REQ-002 0 pass --justification "clear message, tested manually" --judge-id reviewer-a
provespec judge submit rate-limiter REQ-002 0 pass --justification "agree, includes retry time" --judge-id reviewer-b
```

```
Recorded Pass as reviewer-b. Resolved: Pass (2/3 agreed).
```

If the votes had genuinely split instead (say one pass, one fail, one
uncertain), it would resolve to **Escalate**, not a plain fail: reported
separately, meaning "a human needs to decide," not "go fix the code."
Don't submit a fourth vote under a new `--judge-id` to try to force a
resolution if that happens. Stop and ask.

## 4. Review, then lock

```sh
provespec next rate-limiter
```
```
Next: run /code-review on the diff, then:
  provespec review record rate-limiter --status clean --level <level>
```

```sh
# run /code-review on your diff, fix what it finds, then:
provespec review record rate-limiter --status clean --level high
provespec next rate-limiter
```
```
Next: everything's verified and reviewed — lock it in:
  provespec lock update rate-limiter
```

```sh
provespec lock update rate-limiter
provespec next rate-limiter
```
```
Nothing to do — rate-limiter is fully verified, reviewed, and locked at 100%.
```

If you skip the review step, `lock update` refuses outright with the exact
remedy, rather than silently locking something unreviewed:

```
Error: no review record for rate-limiter at specs/rate-limiter/review.json.
Run /code-review, resolve findings, then:
  provespec review record rate-limiter --status clean --level <level>
```

## 5. Anytime after that

```sh
provespec next                # one status line per spec, across the whole repo
provespec report rate-limiter # re-print the last verify result without re-running everything
provespec eval run             # sanity-check the tool itself still works correctly
```

## In Claude Code specifically

With the `provespec-workflow` skill installed, you don't type any of the
above yourself. Just say something like *"use the spec workflow: new
rate-limiter"*, then *"plan rate-limiter"*, *"implement rate-limiter"*,
*"verify rate-limiter"*, and the agent drives the CLI, writes tests first,
spawns independent judges, runs `/code-review`, and only reports it done
once `provespec next` genuinely says there's nothing left to do.
