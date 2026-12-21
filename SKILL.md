---
name: tipar
description: >-
  Use Tipar when editing code, reviewing changes, or preparing a commit in
  a repository with tipar.toml. Propose rules when asked to set up Tipar
  or prevent a recurring mistake.
---

Read the diff, nearby code, and project decisions. Ask only if a missing decision would change the fix.

Review `tipar.toml`, includes, and commands in the selected snapshot. For staged checks, review the index. For branch checks, review `HEAD`. Run only trusted, read-only commands. Tipar does not sandbox them.

Run `tipar check` for local edits, `tipar check --staged` for the index, or `tipar check --base <ref>` for committed changes since the local merge base. Use `--dry-run` only to preview selection. It runs no checks.

Read every result, including skip reasons. With `--json`, check `results` and `diagnostics`. A command can exit successfully even if it ignored its arguments.

Fix the cause and rerun the same check. Preserve or restore the intended behavior, unrelated edits, and staging choices. Never weaken, disable, or bypass a rule just to pass. Report remaining failures, errors, and unexpected skips.

For setup or a recurring mistake, inspect the project's conventions and existing checks. Propose the smallest useful change. Get user approval before adding, changing, or removing rules.

Use `pattern` for syntax. Show the correct code in `fix`, for example `fix = "Use businessNow()."`. Leave judgment calls to reviewers.

Use `program` for existing tools. Pass `{files}` or `{dirs}` as whole arguments. Choose a command that uses those paths without rescanning Git. Reserve `project = true` for checks that cover the whole project.

Investigate timeouts before proposing a longer `timeout`. List only required ignored directories in `dependencies`. Never include secrets.
