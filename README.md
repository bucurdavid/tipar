# Tipar v0.1

Tipar checks changed files against project rules and tells you how to fix each finding.

## Quick start

Install Rust 1.90 or later, Git, and a C compiler. From the Tipar source directory, run:

```sh
cargo install --path . --locked
```

Rules can run arbitrary programs. Only run checks or install a hook in a repository you trust.
From your project's Git root, create a config and preview the checks:

```sh
tipar init
tipar rules
tipar check --plan
```

`tipar init` creates `tipar.toml` with a rule that forbids `**/.env`.
It adds checks when it finds an ESLint config, `tsconfig.json`, or `go.mod` at the root.
Review the rules, then run `tipar check`.

`tipar init [--hook] [--skill]` never overwrites existing files.

- `--hook` writes `.git/hooks/pre-commit` to run `tipar check --staged`.
  Git must be able to find `tipar` on `PATH`.
- `--skill` writes `.agents/skills/tipar/SKILL.md`.

## Choose what to check

`tipar rules [--json]` lists the configured rules.

`tipar check [--staged|--all] [--plan] [--json]` checks whole files, not just changed lines.
By default, Tipar selects staged and unstaged changes plus untracked files that Git doesn't ignore.

- `--all` selects all tracked files and nonignored untracked files.
- `--staged` selects staged changes and reads the config and AST inputs from the Git index.
- `--plan` shows which jobs would run without running them.

With `--staged`, external commands run in the working tree, not an isolated copy.
Tipar refuses to run them if you have unstaged changes, nonignored untracked files,
or index flags that hide changes from Git, including sparse checkouts.
Use read-only commands. Tipar checks for changes after each command, but does not undo them.
Commands can still read ignored files such as installed dependencies.

## Write rules in `tipar.toml`

Each `[[rules]]` entry requires `id`, `kind`, `paths`, and `fix`.
Write `fix` as the instruction you want to see when the rule fails.
For the same tool and working directory, combine the paths in one rule.
Custom commands with different arguments count as different checks.

```toml
[[rules]]
id = "no-debug-logs"
kind = "ast"
paths = ["web/**/*.ts", "web/**/*.tsx"]
pattern = "console.log($$$ARGS)"
fix = "Remove the debug log or use the project logger."

[[rules]]
id = "format-web"
kind = "command"
paths = ["web/**/*.ts", "web/**/*.tsx"]
cwd = "web"
program = "./node_modules/.bin/prettier"
args = ["--check", "{files}"]
fix = "Run Prettier with --write on the listed files."
```

Globs in `paths` start at the Git root. `web/*.ts` matches files directly under `web`.
`web/**/*.ts` also matches files in subdirectories.
To share rules, add `include = ["rules/shared.toml"]` before the first `[[rules]]`.
Included files must be local and cannot include other files.

- `forbid` reports matching paths.
- `ast` matches a syntax `pattern` in `.ts`, `.tsx`, or `.go` files.
  The example matches `console.log` calls with any number of arguments.
- `command` runs `program` with optional `args` without a shell.
- `eslint` runs the project's local ESLint once on the matching files.
  ESLint warnings and project exclusions do not block a commit.
- `tsc` runs the project's local `tsc --noEmit` once.
- `go-vet` runs `go vet` once for all affected directories.

External commands use the Git root unless you set `cwd`. Files passed to a command
must be under `cwd`. In a `command` rule, use `"{files}"` as a whole argument.
Tipar replaces it with one argument per file, relative to `cwd` and prefixed with `./`.
For example, `web/src/app.ts` becomes `./src/app.ts` above.
Without `"{files}"`, the command runs once per matching rule, even for deletions.

## Results

`tipar check --json` returns `{scope, jobs, diagnostics}`. Each diagnostic has
`id`, `fix`, `message`, `path`, `line`, and `column`. A tool that fails to run
produces a diagnostic. Errors that stop the entire check return `{error}` instead.

Exit codes are `0` for a pass, nothing to check, or a successful plan,
`1` for findings, and `2` for configuration or runtime errors.
