#!/usr/bin/env python3
"""Measure the release CLI in fresh processes. No external rule commands run."""

import json
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys
import tempfile
from time import perf_counter

ROOT = Path(__file__).resolve().parents[1]
TIPAR = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/release/tipar"
RUNS = 10
COUNT = 1_000
ENV = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
ENV.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")


def measure(label, repo, args, *, requirements=0, jobs=0, findings=0):
    times = []
    expected = (int(findings > 0), requirements, jobs, findings)
    for _ in range(RUNS + 1):
        start = perf_counter()
        result = subprocess.run(
            [TIPAR, *args, "--json"], cwd=repo, env=ENV, capture_output=True, timeout=60
        )
        times.append((perf_counter() - start) * 1000)
        data = json.loads(result.stdout)
        observed = (
            result.returncode,
            len(data.get("requirements", [])),
            len(data.get("jobs", [])),
            len(data.get("diagnostics", [])),
        )
        if observed != expected:
            raise RuntimeError(
                f"{label}: expected {expected}, got {observed}: {data.get('error', '')}"
            )
    times = times[1:]  # Discard one warm-up per case.
    print(f"{label}: {median(times):.1f} ms ({min(times):.1f}–{max(times):.1f})")


def git(repo, *args):
    subprocess.run(["git", *args], cwd=repo, check=True, env=ENV)


def check_sources(repo):
    # Copy only the native rule into a disposable index so Cargo time stays separate.
    rules = json.loads(subprocess.check_output([TIPAR, "rules", "--json"], cwd=ROOT, env=ENV))
    rule = next(r for r in rules if r["id"] == "no-unwrap")
    settings = "\n".join(
        f"{key} = {json.dumps(rule[key])}" for key in ("id", "paths", "pattern")
    )
    (repo / "tipar.toml").write_text(f"[[rules]]\n{settings}\n")
    sources = sorted((ROOT / "src").rglob("*.rs"))
    for path in sources:
        dest = repo / path.relative_to(ROOT)
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, dest)
    git(repo, "add", "src", "tipar.toml")
    measure(f"Tipar: no-unwrap on {len(sources)} files", repo, ["check", "--staged"], jobs=1)


def main():
    if not TIPAR.is_file():
        sys.exit("Run cargo build --release --locked first.")
    print(f"Median and range of {RUNS} runs, including startup, Git and JSON output")
    measure("Tipar: context", ROOT, ["context", "src/engines.rs"], requirements=6)
    measure("Tipar: preview", ROOT, ["check", "--all", "--dry-run"], jobs=4)

    with tempfile.TemporaryDirectory() as name:
        repo = Path(name)
        git(repo, "init", "-q", "--template=")
        check_sources(repo)

    with tempfile.TemporaryDirectory() as name:
        repo = Path(name)
        git(repo, "init", "-q", "--template=")
        config = repo / "tipar.toml"
        requirements = "".join(
            f'[[requirements]]\nid = "area-{i}"\npaths = ["src/{i}/**"]\n'
            f'description = "Use the public interface of module {i}."\n'
            for i in range(COUNT)
        )
        config.write_text(requirements)
        measure("1 of 1,000 requirements", repo, ["context", "src/37/new.ts"], requirements=1)

        rules = "".join(
            f'[[rules]]\nid = "old-{i}"\npaths = ["*.ts"]\npattern = "old{i}()"\n'
            for i in range(COUNT)
        )
        config.write_text(rules)
        for prefix, hits in [("new", 0), ("old", COUNT)]:
            calls = "".join(f"{prefix}{i}();\n" for i in range(COUNT))
            (repo / "calls.ts").write_text(calls)
            git(repo, "add", "tipar.toml", "calls.ts")
            measure(
                f"1,000 rules, {hits:,} findings",
                repo,
                ["check", "--staged"],
                jobs=COUNT,
                findings=hits,
            )


if __name__ == "__main__":
    main()
