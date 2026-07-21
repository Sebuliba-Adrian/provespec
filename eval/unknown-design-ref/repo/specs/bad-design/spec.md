---
id: bad-design
title: Unknown Design Ref
version: 0.1.0
status: draft

requirements:
  - id: REQ-001
    description: References a system_design component that doesn't exist.
    priority: must
    acceptance_criteria:
      - given: A.
        when: B.
        then: C.
    design_refs: [COMP-nonexistent]

system_design:
  components:
    - id: COMP-something-else
      description: A different component than the one referenced above.
---

## Context

Golden case for `provespec eval run`: exercises `ProveSpecError::UnknownDesignRef`.
