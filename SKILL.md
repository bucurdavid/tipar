---
name: tipar
description: >-
  Use Tipar when editing code, reviewing local changes, or preparing a commit
  in a repository with tipar.toml. Tipar matches code patterns and runs
  project commands on changed paths. When asked to set up Tipar or prevent
  a recurring mistake, propose tested rules for approval.
---

Review `tipar.toml`, its includes, and the commands before running them. For commits, review the staged config. Stop if you cannot trust the commands.

Read the diff, nearby code, and relevant project decisions. Ask only if a missing decision would change the fix.

Run `tipar check` for local changes or `tipar check --staged` before a commit. Use `--dry-run` only if you need to preview the selection. Add `--json` for structured results.

Preserve the intended behavior, unrelated edits, and staging choices. Fix the cause without weakening a rule. Repeat the check and report remaining failures.

When asked to set up Tipar, inspect project conventions, tools, and existing checks. Propose a minimal `tipar.toml`. Use `pattern` for a specific code structure without installing anything. Use `program` for existing tools or checks that need project context. Get approval before adding or changing rules.

For recurring mistakes, show concrete examples and propose a rule tested against both passing and failing cases. Leave judgment calls to reviewers.
