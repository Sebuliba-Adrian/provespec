---
id: widget-export
title: Widget Export
version: 0.1.0
status: implemented

requirements:
  - id: REQ-001
    description: Export widgets as CSV.
    priority: must
    acceptance_criteria:
      - given: A list of widgets exists.
        when: The user requests CSV export.
        then: A CSV file with one row per widget is produced.
        verification: test
    design_refs: [COMP-export-service]

system_design:
  components:
    - id: COMP-export-service
      description: Serializes a widget list to CSV.
---

## Context

Golden case for `provespec eval run`: a fully wired-up spec that should
validate and score at or above 0.9 — implementation marker, JUnit evidence,
and a system_design component all present and consistent.
