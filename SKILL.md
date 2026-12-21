---
name: tipar
description: Check changed files against project rules, fix violations, and propose rules for recurring mistakes.
---

Read the diff, nearby code, and relevant project decisions first. Infer the intended behavior. Ask only if a missing decision would change the fix.

Review `tipar.toml` and the tools it invokes. For a commit, review the staged configuration. Stop if you cannot trust the project commands.

Run `tipar check` for local changes or `tipar check --staged` before committing. Add `--json` for structured findings. Use `--dry-run` only when you need to see which files or commands Tipar would select.

Fix the cause without changing the intended behavior or weakening a rule. Preserve unrelated work and the user's staging choices. Repeat the same check and report any remaining failures.

Propose a new rule only when concrete examples show a recurring mistake. Show what should pass and fail. Get approval before changing the rules. Leave judgment calls to human reviewers.
