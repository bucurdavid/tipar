# Tipar

<!-- [![skills.sh](https://skills.sh/b/bucurdavid/tipar)](https://skills.sh/bucurdavid/tipar) -->

Turn recurring code review comments into checks your team and coding agents can run.

- `tipar context` shows **requirements** for the files you plan to edit.
- `tipar check` runs **rules** on changed files and suggests fixes for violations.

![Tipar explains why retries must keep the original invoice date, catches Date.now(), and passes after the code uses invoice.issuedAt.](docs/demo.gif)

## Install

Install [Tipar v0.4.0](https://github.com/bucurdavid/tipar/releases/tag/v0.4.0)
on Apple Silicon, Linux x86-64, or Linux ARM64. You need Git and the
[GitHub CLI](https://cli.github.com/) signed in with access to this repository.
Run from any directory:

```sh
installer=$(gh release download v0.4.0 -R bucurdavid/tipar -p install.sh -O -) && sh -c "$installer"
```

The installer downloads your platform's binary, verifies its SHA-256 digest,
and installs `tipar` in `~/.local/bin`. Add that directory to `PATH` or set
`TIPAR_BIN_DIR` before installing.

For offline installation, download `install.sh`, `SHA256SUMS`, and your
archive into one directory. Run `sh install.sh .` from there.

### Agent skill (optional)

After installing the CLI, add the [Tipar skill](skills/tipar/SKILL.md) to
all projects with [skills.sh](https://skills.sh/docs/cli). You need Node.js
22.20+ and access to this repository.

```sh
npx skills add bucurdavid/tipar --skill tipar -g
```

For one project, run `tipar init --skill` instead. It installs the CLI's
bundled copy under `.agents/skills/tipar/`.

## Set up a project

Run `tipar init` at the Git root. It creates a commented `tipar.toml`
and preserves existing files. Add the [billing example](examples/billing.toml),
then try:

```sh
tipar context src/billing/retries/send.ts
tipar check
```

`context` works before the file exists. `check` catches a direct clock
read. A reviewer still needs to confirm that retries use the original date.

See the [booking platform configuration](skills/tipar/references/booking-platform.toml)
for web, mobile, and backend services, or [Tipar's own configuration](tipar.toml)
for a Rust CLI.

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

## Benchmarks

Release build on an Apple M4 Max. Median of 10 runs, including Git and JSON
output. External tools are excluded.

| Workload | Median |
| --- | ---: |
| Check Tipar's eight staged Rust files for `.unwrap()` | 56.8 ms |
| Select one of 1,000 generated requirements | 24.5 ms |
| Check one staged file against 1,000 patterns, no matches | 39.5 ms |
| Same workload, 1,000 matches and diagnostics | 455.8 ms |

[Reproduce the measurements and see the full ranges](benchmarks/README.md).

## Contributing

From a checkout with Rust 1.90+ and a C/C++ toolchain:

```sh
cargo build --release --locked
target/release/tipar check --all
```

Use `cargo install --path . --locked` to install your build, or run
`./examples/demo.sh` with `tipar` on `PATH` to replay the billing example.

## License

[MIT](LICENSE)
