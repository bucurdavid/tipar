# Tipar benchmarks

From a source checkout with Git, Python 3, Rust and a C/C++ toolchain:

```sh
cargo build --release --locked
python3 benchmarks/run.py
```

The [runner](run.py) starts a new Tipar process for each sample. It discards
one warm-up per case and measures 10 runs. Time includes process startup,
Git, configuration, matching and JSON output. Fixture setup and validation
happen outside the timer. The runner checks exit codes and result counts.

## Measurements

Apple M4 Max, macOS 27.0.1, Rust 1.94.0, Git 2.50.1. Times are wall-clock
milliseconds on this machine. The CLI reports `0.4.0`.

| This repository | Median | Min–max |
| --- | ---: | ---: |
| `context src/engines.rs` (6 requirements) | 15.7 | 14.8–23.6 |
| `check --all --dry-run` (4 rules) | 19.7 | 19.5–20.2 |
| `check --staged` (8 Rust files, `no-unwrap`) | 56.8 | 56.5–67.6 |

The staged case copies the Rust sources and the `no-unwrap` pattern from
[tipar.toml](../tipar.toml) into a temporary Git repository. It leaves the
original index alone. The preview measures selection only.

| Generated inputs | Median | Min–max |
| --- | ---: | ---: |
| `context` for one planned path among 1,000 requirements | 24.5 | 24.2–24.9 |
| `check --staged` with 1,000 distinct patterns, no matches | 39.5 | 39.3–39.8 |
| `check --staged` with 1,000 distinct patterns, 1,000 matches | 455.8 | 451.1–468.8 |

Each pattern targets a different function call in one staged TypeScript
file with 1,000 calls. The two files have the same size. In the first case,
Tipar can skip patterns whose function names never occur. In the second,
every rule reports a separate diagnostic.

## Including external tools

`target/release/tipar check --all --json` took **15.34 seconds** in one
separate run with a populated Cargo cache. That included formatting,
strict Clippy, 45 integration tests, and the structural check. The runner
above leaves out project commands so their cost stays separate.
