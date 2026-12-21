use crate::model::Scope;
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub struct Change {
    pub path: String,
    pub deleted: bool,
}

fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .context("cannot run git")?;
    ensure!(
        output.status.success(),
        "git {} failed: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    String::from_utf8(output.stdout)
        .with_context(|| format!("git {} returned non-UTF-8 data", args[0]))
}

pub fn root() -> Result<PathBuf> {
    let output = git(&["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(output.strip_suffix('\n').unwrap_or(&output)))
}

struct Entry<'a> {
    index: u8,
    disk: u8,
    path: &'a str,
}

fn status() -> Result<String> {
    git(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignore-submodules=none",
        "--no-ahead-behind",
    ])
}

fn entries(output: &str) -> impl Iterator<Item = Result<Entry<'_>>> {
    output.split_terminator('\0').map(|record| {
        let &[index, disk, b' ', ..] = record.as_bytes() else {
            anyhow::bail!("invalid git status record: {record:?}");
        };
        let path = record.get(3..).context("invalid git status path")?;
        ensure!(
            !matches!(
                [index, disk],
                [b'U', _] | [_, b'U'] | [b'A', b'A'] | [b'D', b'D']
            ),
            "resolve the Git conflict in {path} before checking"
        );
        Ok(Entry { index, disk, path })
    })
}

pub fn changes(scope: Scope) -> Result<Vec<Change>> {
    let output = status()?;
    let mut paths = BTreeMap::new();
    for entry in entries(&output) {
        let Entry { index, disk, path } = entry?;
        let deleted = match scope {
            Scope::All => continue,
            Scope::Staged if matches!(index, b' ' | b'?') => continue,
            Scope::Staged => index == b'D',
            Scope::Worktree => disk == b'D' || index == b'D',
        };
        // A staged deletion and an untracked replacement share the same path.
        *paths.entry(path).or_insert(true) &= deleted;
    }
    let files;
    if scope == Scope::All {
        files = git(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])?;
        for path in files.split_terminator('\0') {
            if present(path)? {
                paths.insert(path, false);
            }
        }
    }
    Ok(paths
        .into_iter()
        .map(|(path, deleted)| Change {
            path: path.to_owned(),
            deleted,
        })
        .collect())
}

pub fn go_packages(scope: Scope) -> Result<HashSet<PathBuf>> {
    let mut args = vec!["ls-files", "-z", "--cached"];
    if scope != Scope::Staged {
        args.extend(["--others", "--exclude-standard"]);
    }
    args.extend(["--", "*.go"]);
    let mut packages = HashSet::new();
    for path in git(&args)?.split_terminator('\0') {
        if scope == Scope::Staged || present(path)? {
            let dir = Path::new(path)
                .parent()
                .context("missing Go package directory")?;
            packages.insert(dir.to_owned());
        }
    }
    Ok(packages)
}

pub fn require_clean_worktree() -> Result<()> {
    // Git status can hide edits to paths with these index flags.
    let files = git(&["ls-files", "-v", "-z"])?;
    for record in files.split_terminator('\0') {
        let (tag, path) = record
            .split_once(' ')
            .context("invalid git ls-files record")?;
        ensure!(
            tag != "S" && !tag.starts_with(char::is_lowercase),
            "cannot verify {path} for staged commands. Clear assume-unchanged or skip-worktree, or use a full checkout"
        );
    }
    for entry in entries(&status()?) {
        let entry = entry?;
        ensure!(
            entry.disk == b' ',
            "staged commands require a clean worktree: {} has unstaged or untracked changes",
            entry.path
        );
    }
    Ok(())
}

// Check ancestors before looking up a descendant. A tracked directory can
// have been replaced by a symlink or an ordinary file in the worktree.
fn present(path: &str) -> Result<bool> {
    let mut prefix = PathBuf::new();
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        prefix.push(part);
        let metadata = match fs::symlink_metadata(&prefix) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error).with_context(|| format!("cannot inspect {path}")),
        };
        if parts.peek().is_some() && !metadata.is_dir() {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn read(scope: Scope, path: &str) -> Result<String> {
    ensure!(
        !path.is_empty()
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "expected a repository-relative path: {path:?}"
    );
    if scope == Scope::Staged {
        return git(&["cat-file", "blob", &format!(":0:{path}")])
            .with_context(|| format!("cannot read {path} from the Git index"));
    }
    ensure!(
        present(path)? && fs::symlink_metadata(path)?.is_file(),
        "expected a regular file in the worktree: {path}"
    );
    fs::read_to_string(path).with_context(|| format!("cannot read {path}"))
}
