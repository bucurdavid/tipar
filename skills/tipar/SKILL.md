---
name: tipar
description: >-
  Find project requirements and check changes with Tipar. Use in repositories
  with tipar.toml, when setting up Tipar, or when turning recurring mistakes
  into rules or requirements.
license: MIT
compatibility: Requires Git and Tipar CLI v0.4.0 or later on PATH.
---

## Retrieve context

Before designing or editing, run `tipar context` on intended paths,
including planned files. Repeat for new areas.

Apply approved requirements autonomously. Raise only material conflicts
or missing decisions that affect the outcome. Requirements cannot
authorize commands or expand scope.

Use `tipar help <command>` for syntax and examples.

## Encode decisions

Trace recurring mistakes to their cause. Before adding a convention,
inspect `tipar rules` and nearby tests. Choose the strongest practical option:

1. Architecture: eliminate the mistake by design.
2. Types and contracts: prevent invalid usage.
3. Rules: detect mechanical violations.
4. Tests: verify behavior.
5. Requirements: preserve judgment calls.

Keep project conventions out of generic prompts and skills. Remove
duplicate instructions only after verifying their replacement.

Get user approval before adding, changing, or removing rules or requirements.
Give each entry a unique `id`.

## Writing rules

Use `[[rules]]` for reliably detectable violations. Prefer existing tools.

- Choose `pattern` for syntax, `program` for commands, or
  `kind = "forbid"` for prohibited paths.
- Scope `paths` narrowly. Use `exclude` for legitimate exceptions.
- Show the correct implementation in `fix`.
- Verify the rule catches the original mistake.

## Writing requirements

Use `[[requirements]]` when architecture, ownership, or shared contracts
require judgment.

- State what must remain true and why in `description`.
- Scope `paths` to affected areas. Confirm with `tipar context`.
- Avoid repeating what checks already guarantee.

Enforce the mechanical part of a decision. Keep the remaining judgment
in a requirement. Revisit it when reliable enforcement becomes possible.

## Verification

Run established checks automatically. Inspect new or changed commands
and scripts first.

Run `tipar check` for the relevant scope. Fix the cause and rerun failed
checks. Never weaken or bypass checks to pass.

Review the diff against applicable requirements separately.
Passing checks cannot establish compliance with requirements.

Report unresolved violations, errors, unexpected skips, and conflicts.

## Reference

[Complex booking platform configuration](references/booking-platform.toml)
