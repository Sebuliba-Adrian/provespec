---
id: dup
title: Duplicate Requirement Id
version: 0.1.0
status: draft

requirements:
  - id: REQ-001
    description: First requirement.
    priority: must
    acceptance_criteria:
      - given: A.
        when: B.
        then: C.
  - id: REQ-001
    description: Same id, deliberately duplicated for this golden case.
    priority: must
    acceptance_criteria:
      - given: A.
        when: B.
        then: C.
---

## Context

Golden case for `provespec eval run`: exercises `ProveSpecError::DuplicateRequirementId`.
