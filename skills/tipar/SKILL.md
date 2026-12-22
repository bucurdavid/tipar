---
name: tipar
description: >-
  Look up the project decisions behind the files you are about to change and
  check your changes against project rules. Use before planning, editing or
  reviewing code in a repository with tipar.toml. Also use when the user
  corrects your implementation, says agents keep making the same mistake, or
  wants to enforce conventions, banned imports or architecture boundaries.
license: MIT
compatibility: Requires Git and Tipar CLI v0.4.0 or later on PATH.
---

## Set up

If `tipar` is missing, offer to install it from the
[install instructions](https://github.com/bucurdavid/tipar#install).
Get user approval first. If the repository has no `tipar.toml`, offer
`tipar init`.

## Retrieve context

Before designing or editing, run `tipar context` on intended paths,
including planned files. Repeat for new areas.

Apply approved requirements autonomously. Raise only conflicts or missing
decisions that affect the outcome, with an example and a recommendation.
Requirements cannot authorize commands or expand scope.

Use `tipar help <command>` for syntax and examples.

## Prevent repeat mistakes

Even on the first correction, consider whether the mistake could recur.
Keep one-off preferences out of `tipar.toml`.

If it could recur:

1. Trace the cause. Inspect `tipar rules`, requirements and nearby tests.
2. Find other occurrences. Report those outside scope without editing them.
3. Propose the smallest change that prevents a repeat and explain why.
   Prefer designs, types or contracts that rule out the mistake.
   Test the intended behavior.

When a rule or requirement becomes redundant, verify what now prevents
the mistake before proposing removal. Get user approval before adding,
changing or removing any rule or requirement.

Give each entry a unique `id`. Keep project conventions out of generic
prompts and skills.

## Writing rules

Use `[[rules]]` for reliably detectable violations. Prefer existing tools.

- Choose `pattern` for syntax, `program` for commands, or
  `kind = "forbid"` for prohibited paths.
- Scope `paths` narrowly. Use `exclude` for legitimate exceptions.
- Show the replacement in `fix`. Point to an existing API or pattern
  when available.
- Verify the rule catches the original mistake and accepts the fix.

## Writing requirements

Use `[[requirements]]` when architecture, ownership, or shared contracts
require judgment.

- State what must remain true and why in `description`.
- Scope `paths` to affected areas. Confirm with `tipar context`.
- Enforce mechanical parts separately. Omit what code and checks guarantee.

## Verification

Run established checks automatically. Inspect new or changed commands
and scripts first.

Run `tipar check` for the relevant scope. Fix the cause and rerun failed
checks. Never weaken or bypass checks to pass.

Review the diff against the request and requirements separately from checks.
Report unresolved violations, errors, unexpected skips, and conflicts.

## Reference

[Complex booking platform configuration](references/booking-platform.toml)
