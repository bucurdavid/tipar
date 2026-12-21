---
name: tipar
description: >-
  Use Tipar to check local changes, review a branch, or prepare a commit in a
  repository with tipar.toml. Propose rules when asked to set up Tipar or
  prevent a recurring mistake.
---

Read the diff, nearby code, and project decisions. Review `tipar.toml`, includes, and commands in the selected snapshot. Run only trusted, read-only commands. Tipar does not sandbox them.

Run `tipar check` for local edits, `tipar check --staged` for the index, or `tipar check --base <ref>` for committed changes since the local merge base. Use `--dry-run` only to preview selection. It runs no checks.

Read every result, including skip reasons. With `--json`, read `results` and `diagnostics`, not just `jobs`. A command that passes may have ignored its arguments.

Fix the cause and rerun the same check. Preserve or restore the intended behavior, unrelated edits, and staging choices. Never weaken, disable, or bypass a rule just to pass. Report remaining failures, errors, and unexpected skips.

When asked to set up Tipar, inspect the project's conventions and existing checks. Propose the smallest useful configuration. Get approval before adding or changing rules.

Prefer tools that consume `{files}` or `{dirs}` as whole arguments. Use the selected snapshot without rescanning Git for changes. Reserve `project = true` for checks that need the whole project. Use `pattern` for syntax and `fix` to show the correct code. Leave judgment calls to reviewers.

Investigate timeouts before proposing a longer `timeout`. List only required ignored directories in `dependencies`. Never include secrets.
