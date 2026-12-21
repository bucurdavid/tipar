---
name: tipar
description: Check changed files against project rules, fix violations, and propose rules for recurring mistakes.
---

Read the diff, nearby code, and relevant project decisions first. Infer the intended behavior. Ask only if a missing decision would change the fix.

1. Run `tipar rules` and `tipar check --plan`. Before running project commands, review `tipar.toml`, the planned tools, and their configuration. Stop if you cannot trust them.
2. Run `tipar check` or `tipar check --json` for structured findings. For a commit, review the staged configuration and use `--staged` for both the plan and the check.
3. Fix the cause without changing the intended behavior or weakening a rule. Preserve unrelated work and the user's staging choices. Repeat the same check and report any remaining failures.

Propose a new rule only when concrete examples show a recurring mistake. Show what should pass and fail. Get approval before changing the rules. Leave judgment calls to human reviewers.
