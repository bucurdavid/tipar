# Tipar

Tipar shows project requirements for the paths you plan to edit.
It checks code patterns and runs project commands on changed paths.
By default, `tipar check` selects staged and unstaged changes plus untracked
files that Git doesn't ignore.

## Set up a project

You need Git, Rust 1.90 or later, and a C/C++ toolchain to build Tipar.
Run `cargo install --path . --locked` from the Tipar source directory.
In your project, run `tipar init`. It creates a commented `tipar.toml` at the Git root with no active rules.

Rules can run arbitrary programs. Review the config, included files, and
commands before you run checks or install a hook.

Add rules to `tipar.toml`, then run `tipar check`:

```toml
[[rules]]
id = "business-clock"
paths = ["src/**/*.ts"]
pattern = "Date.now()"
fix = "Use businessNow() instead."

[[rules]]
id = "vet"
paths = ["backend/**/*.go"]
cwd = "backend"
program = "go"
args = ["vet", "{dirs}"]

[[rules]]
id = "lint"
paths = ["web/**/*.{js,ts}"]
exclude = ["web/generated/**"]
program = "biome"
args = ["check", "{files}"]
timeout = 30
fix = "Correct the reported lint and formatting errors."

[[rules]]
id = "types"
paths = ["web/**/*.ts", "web/tsconfig.json"]
cwd = "web"
program = "tsc"
args = ["--noEmit"]
project = true
```

`tipar init --hook` installs a local pre-commit hook that runs `tipar check --staged`.
Stage the config and make sure Git can find `tipar` on `PATH`.

`tipar init --skill` installs the [agent skill](SKILL.md) and its
[booking platform example](references/booking-platform.toml) under
`.agents/skills/tipar/`. The example shows how to combine rules and requirements
across clients and services. Installing it leaves your project's rules and
requirements unchanged.

Neither option replaces existing files. To update an installed skill, move
the skill directory aside, run `tipar init --skill`, then reapply local changes.
Run `tipar help <command>` for syntax and examples.

## Find applicable requirements

Use `[[requirements]]` for decisions that need judgment. Give each entry an
`id`, `paths`, and a nonblank `description`. The description can span lines.

```toml
[[requirements]]
id = "billing-time"
paths = ["src/billing/**/*.ts"]
exclude = ["src/billing/generated/**"]
description = """
Use the customer's time zone for billing dates.
A UTC date can put a charge in the wrong billing period.
"""
```

`paths` and optional `exclude` use the same root-relative globs as rules.
Exclusions win. Use `paths = ["**/*"]` for project-wide guidance.

Before you edit, pass the paths you plan to change:

```sh
tipar context src/billing/invoice.ts
```

Tipar prints the `id` and full description of each matching requirement.
Paths start at the directory where you run Tipar, and Tipar reads them literally:

- A file matches as itself, even if Git ignores it.
- A missing path counts as a planned file. If it ends in a slash, Tipar
  reports an error. Pass the planned file paths instead.
- A directory, including `.`, stands for its tracked and nonignored untracked files.
  If it has none, or is a submodule, Tipar reports an error. Pass file paths instead.

Tipar rejects empty and absolute paths, `..` and `.git` components, and paths
through or to symlinks.

Without paths or a scope option, Tipar uses current changes, including deletions
and both sides of renames. Instead of paths, you can choose one scope:

- `--staged` reads changed paths, config, and includes from the Git index.
- `--base <ref>` selects committed changes since the merge base with `<ref>`
  and reads the config and includes from `HEAD`.
- `--all` lists every requirement, even if no files match.

`tipar context --json` returns `{scope, requirements}`, or `{error}` on failure.
The exit code is `0` whether or not a requirement matches, and `2` on error.

`tipar context` runs no project commands and doesn't validate rules.
`tipar check` and `tipar rules` ignore requirements, even malformed ones.
All three commands reject invalid TOML, invalid includes, and unknown
top-level names.

## Configure rules

Give each rule a unique `id` and a list of `paths`. Globs start at the Git root.
`*` matches within a directory. `**` spans directories. An optional `fix` gives
advice on failure. Tipar never applies it.

Every rule can set `exclude` with the same root-relative globs as `paths`.
In every scope, `exclude` takes precedence over `paths`.

Use `pattern` to match syntax in existing files. The example catches calls to
`Date.now()`, not comments or strings. Tipar embeds ast-grep, so you need no
separate install. The library selects a grammar by file extension. Unsupported
files and invalid patterns fail the check. Findings include the file, line, and column.

Use `program` instead of `pattern` to run a command once per matching rule.
Set `cwd` relative to the root or omit it to run at the root.
Have scripts use the paths Tipar passes in `args`. Don't ask Git for changes
again. A temporary checkout has no `.git`, so a script can silently skip files.
Combine paths if two rules use the same command, arguments, and working directory.

Only command rules accept `timeout`. Set it to a positive integer in seconds.
The default is 60 seconds. Commands require Unix process groups. On timeout,
Tipar stops the group, reports the rule, and exits with code `2`.
Ctrl-C stops the running command's process group and cleans up the temporary checkout.

Tipar passes arguments literally without a shell. Two whole arguments have special meanings:

- `{files}` passes each matching file as a separate argument, such as `./src/a b.ts`.
- `{dirs}` passes each distinct direct parent directory, such as `.` or `./src`.

Both lists are sorted and relative to `cwd`. Matched paths must be under `cwd`
when you use either argument. `{files}` skips deletions, even alongside `{dirs}`.
With `{dirs}` alone, a deletion counts only if another matching file remains
directly in that directory in the selected snapshot. Excluded files don't count.
If only deletions match, Tipar skips `pattern`, `kind = "forbid"`, and `{files}` rules.
A rename counts as a deletion and an addition.

Set `project = true` only if the command should check the whole project.
Omit both path arguments. Any matching change, including a deletion, triggers one run.
Tipar passes only the arguments you specify. You can omit `args` in this mode.

Use `kind = "forbid"` to report matching paths without a command.

To share rules or requirements, put `include = ["rules/shared.toml"]` at
the top of `tipar.toml`. Tipar reads the main file first, then local files
in the order listed. Included files cannot include other files.

### Migrate existing rules

Existing v0.3 configurations work unchanged in v0.4.

When upgrading from v0.2, update commands that lack a whole `{files}` or `{dirs}`
argument. Add one or both if the tool accepts paths. Otherwise, set
`project = true` if the command should run project-wide. Pass a flag and
its input separately, as in `args = ["--input", "{files}"]`. Tipar rejects
`{files}` or `{dirs}` anywhere inside a larger argument, even with `project = true`.
It also rejects commands that declare both modes or neither, even when no paths match.
Run `tipar rules` to validate the rules.

Both `kind = "ast"` and `kind = "command"` still work. Replace the removed
`eslint`, `tsc`, and `go-vet` kinds with commands for installed tools.

If you already use `sgconfig.yml` and have `ast-grep` installed, run your
existing YAML rules with a command:

```toml
[[rules]]
id = "syntax"
paths = ["src/**/*.ts"]
program = "ast-grep"
args = ["scan", "{files}"]
```

To block a commit, set the severity in the ast-grep YAML rule:

```yaml
severity: error
```

Warnings alone do not block a commit.

## Run checks

`tipar rules [--json]` lists the configured rules. To change the scope of
`tipar check`, choose at most one option:

- `--all` selects all present tracked files and nonignored untracked files.
- `--staged` selects staged changes and reads the config, includes, and inputs
  from the Git index. Staged commands reject `assume-unchanged` and `skip-worktree` entries.
- `--base <ref>` selects changes committed on `HEAD` since its merge base
  with `<ref>`. It reads the config, includes, and inputs from `HEAD` only.
  The ref and history must exist locally. Tipar never fetches.

In any scope, `--dry-run` lists every rule in configuration order, including
skips, selected paths, commands, and working directories. It doesn't prepare
a checkout or run checks.

### Read results

Tipar prints failures and errors as they occur, with fixes when available.
It groups passes and routine skips into counts and explains other skips
individually. If Tipar can't use a rule's `cwd` or prepare its dependencies,
it reports an error for that rule and continues with independent checks.

`tipar check --json` returns `{scope, dry_run, jobs, results, diagnostics}`.
Configuration and other global errors return `{error}`. Each rule has one
entry in `results`, in configuration order, with `id`, `selected`, and `status`:

- `passed`: the built-in check found nothing or the command exited with zero.
- `failed`: a path or pattern matched, or a command exited unsuccessfully.
- `error`: setup, execution, or workspace verification failed.
- `skipped`: the rule did not run. Read `reason` for why.
- `planned`: the preview selected the rule without running it.

`selected` counts triggering paths. A command can ignore its arguments and
still exit with zero. `jobs` lists selected rules even if execution stopped.
Project-wide jobs have `invocation.project = true`. Match diagnostics to
results by `id` for messages, locations, and `fix` guidance.

### Commands with `--staged` or `--base`

If the working tree is clean and matches the selected snapshot, Tipar runs
commands there. Otherwise, it creates one temporary checkout of the index
or `HEAD` for all commands. Tipar never stashes or edits your working tree.
The checkout has no `.git`. Tipar disables Git filters, so large-file pointers
stay pointers. Dangling symlinks and links outside the checkout stop the check.

Tipar omits untracked files. If `program` names an ignored executable like
`./node_modules/.bin/eslint`, Tipar links just that executable. If the config
also imports packages, add `dependencies = ["node_modules"]` to the command
rule. List only ignored directories relative to the repository root. These
links expose live files to all commands in the temporary checkout.

Run only trusted, read-only commands. Tipar checks tracked inputs after each
command but does not sandbox commands or undo their changes.

### Exit codes

Tipar reports failed commands' stdout and stderr without parsing them.
Tipar exits with `130` when interrupted during a command.
Exit code `2` means a global error or any rule with status `error`.
Otherwise, any `failed` result gives `1`. All other outcomes give `0`,
including successful previews, no matches, and no configured rules.

## Contribute to Tipar

Run this repository's [checks](tipar.toml) without installing Tipar. Version 0.3.0
rejects this config because it contains `[[requirements]]`:

```sh
cargo build --release --locked
target/release/tipar context src/main.rs
target/release/tipar check
target/release/tipar check --all
```
