//! Long help that clap prints after each command's usage and options.

pub(crate) const ROOT: &str = r#"Workflow:
  1. Before you edit, read the requirements for the paths you plan to change:
       tipar context src/billing/invoice.ts
  2. After you edit, review the configured commands, then check your changes:
       tipar check

Requirements and rules live in tipar.toml at the Git root. To create a
commented starter file, run `tipar init`.

Run `tipar help <command>` for examples, config syntax, and exit codes."#;

pub(crate) const INIT: &str = r#"Examples:
  tipar init
  tipar init --hook
  tipar init --skill

Every form creates a commented tipar.toml at the Git root if none exists.

--hook also writes .git/hooks/pre-commit, which runs `tipar check --staged`.
Stage tipar.toml and make sure Git can find tipar on PATH before you commit.
Tipar refuses to install the hook if core.hooksPath is set or if the Git
directory is linked or shared. In that case, add the command to your own hook.

--skill installs SKILL.md and a worked example, references/booking-platform.toml,
under .agents/skills/tipar/. The example stays separate from your configuration.

Tipar never replaces an existing file. To update the skill, move the skill
directory aside, run `tipar init --skill`, then reapply any local changes."#;

pub(crate) const RULES: &str = r#"Lists and validates working-tree rules.
It runs no checks and ignores requirements.

Examples:
  tipar rules
  tipar rules --json

Each rule needs a unique `id` and a list of `paths`. Globs start at the Git
root. `*` stays within one directory and `**` spans directories. `exclude`
takes the same globs and wins over `paths`.

Use `pattern` to find syntax. Show the correct code in `fix`. Tipar prints the
fix on failure but never applies it:

[[rules]]
id = "business-clock"
paths = ["src/**/*.ts"]
exclude = ["src/clock.ts"]
pattern = "Date.now()"
fix = "Use the business clock: const now = businessNow();"

Use `program` to run a command on the matching files:

[[rules]]
id = "lint"
paths = ["web/**/*.{js,ts}"]
program = "biome"
args = ["check", "{files}"]
timeout = 30
fix = "Correct the reported lint errors."

Use `project = true` for a command that must check the whole project:

[[rules]]
id = "types"
paths = ["web/**/*.ts", "web/tsconfig.json"]
cwd = "web"
program = "tsc"
args = ["--noEmit"]
project = true

Choose what a command receives:
  {files}         each matching file, for linters and formatters
  {dirs}          each matching file's directory, for tools such as `go vet`
  project = true  no paths. Any matching change triggers one run.

Pass {files} or {dirs} as a whole argument, never inside a longer one. A
command needs at least one of them or `project = true`, but not both.

Use `kind = "forbid"` without a command to report every matching path.

To share config, put `include` at the top of tipar.toml, before any table:

include = ["rules/shared.toml"]

Included files can hold rules and requirements but cannot include other files.

Exit codes:
  0  the rules are valid. Syntax patterns are tested only by `tipar check`.
  2  error"#;

pub(crate) const CONTEXT: &str = r#"Examples:
  tipar context src/billing/invoice.ts    a file, even one you plan to create
  tipar context src/billing               a directory
  tipar context 'app/[id]/page.tsx'       a name with special characters
  tipar context                           current changes
  tipar context --staged                  changes in the Git index
  tipar context --base main               commits since the merge base with main
  tipar context --all --json              every requirement, as JSON

Paths:
  Paths start at the directory where you run Tipar. They are names, not globs.
  A file or a missing path matches as itself, even if Git ignores it.
  A directory stands for its tracked files and untracked files that Git does
  not ignore. A directory without such files is an error, and so is a missing
  path with a trailing slash. Pass the files you plan to edit instead.
  Tipar rejects empty and absolute paths, `..` and `.git` components, and
  symlinks anywhere in a path.

Config:
  Paths, --all, and the default scope read tipar.toml from the working tree.
  --staged reads it from the index. --base reads it from HEAD.

Use a requirement for a decision that needs judgment. State the decision and
the reason for it:

[[requirements]]
id = "billing-time"
paths = ["src/billing/**/*.ts"]
exclude = ["src/billing/generated/**"]
description = """
Use the customer's time zone for billing dates.
A UTC date can put a charge in the wrong billing period.
"""

`id`, `paths`, and `description` are required. The globs in `paths` and
`exclude` start at the Git root, and `exclude` wins.

`tipar context` runs no project commands and does not validate rules.
`tipar check` ignores requirements, so they never fail a check.

Exit codes:
  0  success, even if no requirement matches
  2  error"#;

pub(crate) const CHECK: &str = r#"Examples:
  tipar check                  staged, unstaged, and untracked changes
  tipar check --staged         changes in the Git index
  tipar check --base main      commits since the merge base with main
  tipar check --all            all tracked files and untracked files
  tipar check --dry-run        preview the default scope
  tipar check --all --dry-run  preview another scope

No scope includes untracked files that Git ignores. --staged reads the config
and files from the index. --base reads them from HEAD and never fetches.

Safety:
  Rules can run any program, and Tipar does not sandbox them. Review
  tipar.toml, its includes, and the commands before you run a check. Use
  trusted, read-only commands.
  --dry-run shows the selected paths and commands without running them.
  With --staged or --base, commands run in a temporary checkout unless the
  working tree is clean and matches the selected snapshot. The checkout has no
  .git directory. It omits untracked files, except ignored programs and
  `dependencies` that a rule names.

`tipar check` ignores requirements. Read them with `tipar context`.

Exit codes:
  0    no failures, including when no rule matches
  1    at least one rule failed
  2    a rule could not run, or the config or arguments are invalid
  130  interrupted"#;
