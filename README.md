# Tipar

Keep project conventions in `tipar.toml` at the Git root.

- `tipar context` shows **requirements** for the files you plan to edit.
- `tipar check` runs **rules** on changed files and suggests fixes for violations.

## Install

Tipar requires Git. [Download the Apple Silicon build](https://github.com/bucurdavid/tipar/releases/latest)
or build from this checkout with Rust 1.90+ and a C/C++ toolchain:

```sh
cargo install --path . --locked
```

### Agent skill (optional)

After installing the CLI, add the [Tipar skill](skills/tipar/SKILL.md) to
all projects with [skills.sh](https://skills.sh/docs/cli). You need Node.js
22.20+ and access to this repository.

```sh
npx skills add bucurdavid/tipar --skill tipar -g
```

For one project, run `tipar init --skill` instead. It installs the CLI's
bundled copy under `.agents/skills/tipar/`.

## Try it

Run `tipar init` in a Git repository. It creates a commented `tipar.toml`
and preserves existing files. Add these entries:

```toml
[[requirements]]
id = "billing-period"
paths = ["src/billing/retries/**/*.ts"]
description = "Keep the original invoice date on retries so the billing period stays the same."

[[rules]]
id = "no-current-time"
paths = ["src/billing/retries/**/*.ts"]
pattern = "Date.now()"
fix = "Use invoice.issuedAt."
```

```sh
tipar context src/billing/retries/send.ts
tipar check
```

`context` shows the billing requirement even before `send.ts` exists.
`check` flags calls to `Date.now()` and prints the fix. Whether the code
uses the original invoice date still needs review.

See the [booking platform example](skills/tipar/references/booking-platform.toml)
for a project with web, mobile, and backend services.

## Git scopes

`tipar context` and `tipar check` default to staged, unstaged, and untracked
changes. Both skip untracked files that Git ignores.

| Option | Selection | Config and files |
| --- | --- | --- |
| `--staged` | Staged changes | Git index |
| `--base main` | Committed changes since the merge base with `main` | `HEAD` |
| `--all` | Every requirement (`context`) or every file (`check`) | Working tree |

`tipar context` also accepts paths relative to your current directory.
For new or empty directories, pass the filenames you plan to create.

Use `tipar check --dry-run` to preview any scope without running checks.
To check each commit, stage `tipar.toml` and run `tipar init --hook`.
The hook runs `tipar check --staged` and needs `tipar` on `PATH`.

## Configure rules

Give each rule or requirement a unique `id` and root-relative `paths`.
`exclude` wins over `paths`. Use `["**/*"]` for the whole repository.
To share entries, put `include = ["rules/shared.toml"]` before the first
table. Includes cannot nest.

- `pattern` matches syntax using embedded ast-grep.
- `kind = "forbid"` flags matching paths.
- `program` runs a tool once per matching rule.

```toml
[[rules]]
id = "lint"
paths = ["web/**/*.{ts,tsx}"]
exclude = ["web/generated/**"]
program = "biome"
args = ["check", "{files}"]
```

`paths` determines when the command runs. Choose what it receives:

- `{files}` passes each matching file as a separate argument.
- `{dirs}` passes each distinct parent directory once.
- `project = true` runs a project-wide check without either placeholder.

Use placeholders as whole arguments. Paths are relative to `cwd`, which
defaults to the Git root. `timeout` defaults to 60 seconds.

For `--staged` and `--base`, Tipar may use a temporary checkout without
`.git`. Use the supplied paths. Asking Git for changes again can silently
skip files. List required ignored directories in `dependencies`, for
example `dependencies = ["node_modules"]`.

Review commands before running them. Tipar does not sandbox commands or
undo their changes.

## Results

`tipar rules` lists and validates the working tree's rules. Add `--json`
to `rules`, `context`, or `check` for machine-readable output.

`tipar check` exits with `0` on success or no matches, `1` on violations,
`2` on configuration or execution errors, and `130` on interruption.

Run `tipar help <command>` for syntax and examples.

## Contributing

Run [Tipar's own checks](tipar.toml) with the local build:

```sh
cargo build --release --locked
target/release/tipar check --all
```
