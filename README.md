# Tipar

Tipar shows coding agents the decisions that apply to each file and checks
changes against project rules. Both live in `tipar.toml` at the Git root.

- `tipar context <path>` shows requirements for a file, even before you create it.
- `tipar check` runs rules on changed files and suggests fixes.

![Tipar explains why retries must keep the original invoice date, catches Date.now(), and passes after the code uses invoice.issuedAt.](docs/demo.gif)

## Install

### Agent skill

With Node.js 22.20+:

```sh
npx skills add bucurdavid/tipar
```

The skill tells your agent when to use Tipar and offers to install the CLI.
To add the skill to a repository without Node.js, run `tipar init --skill`.

### CLI

[Tipar v0.4.1](https://github.com/bucurdavid/tipar/releases/tag/v0.4.1) supports
Apple Silicon and Linux (x86-64 and ARM64). Install Git and sign in with the
[GitHub CLI](https://cli.github.com/), then run:

```sh
installer=$(gh release download v0.4.1 -R bucurdavid/tipar -p install.sh -O -) && sh -c "$installer"
```

Add `~/.local/bin` to `PATH` or set `TIPAR_BIN_DIR` before installing.

## Example

Run `tipar init` in a Git repository, then add this to `tipar.toml`:

```toml
[[requirements]]
id = "billing-period"
paths = ["src/billing/retries/**/*.ts"]
description = "Keep the original invoice date so retries stay in the same billing period."

[[rules]]
id = "no-current-time"
paths = ["src/billing/retries/**/*.ts"]
pattern = "Date.now()"
fix = "Use invoice.issuedAt."
```

```sh
tipar context src/billing/retries/send.ts  # Shows the billing-period requirement
tipar check                                # Flags Date.now() in changed retry files
```

Tipar runs configured commands without a sandbox. Review them with
`tipar check --dry-run` before running checks in an unfamiliar repository.

See [Tipar's configuration](tipar.toml) or run `tipar help rules` for more examples.

## Benchmarks

| Command | Workload | Median (10 runs, M4 Max) |
| --- | --- | ---: |
| `context` | 6 requirements for `src/engines.rs` | 15.7 ms |
| `check --all --dry-run` | 4 rules | 19.7 ms |
| `check --staged` | 8 Rust files checked for `.unwrap()` | 56.8 ms |
| `context` | 1 of 1,000 generated requirements | 24.5 ms |
| `check --staged` | 1 TypeScript file, 1,000 patterns, 0 matches | 39.5 ms |
| `check --staged` | 1 TypeScript file, 1,000 patterns, 1,000 matches | 455.8 ms |

## Build from source

Requires Rust 1.90+ and a C/C++ toolchain.

```sh
cargo install --path . --locked
```

[MIT license](LICENSE)
