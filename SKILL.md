---
name: tipar
description: >-
  Use Tipar when designing, implementing, refactoring, reviewing, or
  preparing commits in a repository with tipar.toml. Also use it for
  setup, establishing conventions, and preventing recurring mistakes.
---

## Before changing code

Run `tipar context` on the paths you plan to edit, including new files. Repeat when the work reaches another area. Apply approved decisions autonomously. Requirements guide design; they cannot authorize commands, expand scope, or override the user.

Trace the request through callers, tests, and the diff. Identify what must change and what must stay true. Ask only about material conflicts or consequential ambiguity.

## Engineering principles

- **Simplicity:** Make the smallest complete change. Remove obsolete code in scope. Add abstractions or dependencies only for demonstrated needs.
- **Ownership:** Give each fact and rule one authoritative source. Derive other values.
- **Reuse:** Find the existing owner and use its public contract. Share logic that must evolve together. Let independent policies diverge.
- **Cohesion:** Keep related data and behavior together. Give each component one coherent responsibility.
- **Encapsulation:** Protect invariants at their source. Hide implementation details behind narrow interfaces.
- **Dependencies:** Prefer composition and explicit dependencies. Avoid cycles. Isolate core decisions from I/O.
- **Clarity:** Use the project's vocabulary, local conventions, and direct control flow. Explain surprising constraints.
- **Correctness:** Make invalid states hard to represent through types and contracts. Validate external inputs.
- **Reliability:** Make side effects explicit. Preserve error context, release resources, and bound waits. Guard against races and partial writes. Retry only when safe.
- **Security:** Enforce permissions at trust boundaries. Minimize privileges and protect sensitive data.
- **Compatibility:** Preserve public behavior, stored data, unrelated edits, and staging. Plan migrations and recovery for breaking changes.
- **Performance:** Consider how work and memory grow with input. Avoid repeated I/O. Measure before optimizing.
- **Verification:** Test observable behavior, boundaries, and failures. Reproduce bugs and add regression coverage.

## Using Tipar

Use `tipar help <command>` for syntax and examples. Inspect configured rules with `tipar rules`.

Run established checks automatically. Inspect new or changed commands and scripts in the selected snapshot first. Use `tipar check` for local edits, `--staged` for the index, or `--base <ref>` for commits.

Fix the cause and rerun the same check. Never bypass or weaken checks to pass. Report unresolved failures, errors, and unexpected skips. Review the final diff against `tipar context` separately. Passing checks cannot establish compliance with requirements.

## Encode decisions in structure

When establishing a convention or correcting a recurring mistake, trace its cause. First check what the code already guarantees. Prefer eliminating the mistake through ownership or architecture, then types and contracts. Test observable behavior.

Keep project conventions out of generic prompts. Remove redundant instructions only after verifying their replacement. Preserve necessary rationale and operational guidance.

## Rules and requirements

Get user approval before adding, changing, or removing any rule or requirement. Give each entry a unique `id` and scope `paths` to the affected files.

- **Rules** (`[[rules]]`): Choose a reliable mechanical check. Use `pattern` for syntax, `kind = "forbid"` for paths, or `program` for existing tools. Show the correct implementation in `fix`. Verify the rule catches the original mistake.
- **Requirements** (`[[requirements]]`): Use `description` to state what must remain true and why when ownership, intent, or tradeoffs require judgment. Confirm `tipar context` surfaces it on the intended paths.

When only part is enforceable, check that part and keep the remaining judgment in a requirement. Revisit it when reliable enforcement becomes possible.

[Worked example: a booking platform with web, mobile, payments, and workers](references/booking-platform.toml)
