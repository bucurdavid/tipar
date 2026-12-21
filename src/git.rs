use crate::model::Scope;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub struct Change {
    pub path: String,
    pub deleted: bool,
}

pub(crate) fn command() -> Command {
    let mut command = Command::new("git");
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ]);
    command
}

pub(crate) fn unfiltered_command() -> Result<Command> {
    let output = command()
        .args([
            "config",
            "--name-only",
            "-z",
            "--get-regexp",
            r"^filter\..*\.(smudge|clean|process|required)$",
        ])
        .output()
        .context("cannot run git config")?;
    let mut command = command();
    if output.status.code() == Some(1) {
        return Ok(command);
    }
    ensure!(output.status.success(), "cannot list Git filter keys");
    let keys = std::str::from_utf8(&output.stdout).context("non-UTF-8 Git filter key")?;
    for key in keys.split_terminator('\0') {
        // Git splits -c arguments at the first '=' even inside a subsection.
        ensure!(
            !key.contains('='),
            "cannot override a Git filter key containing '='"
        );
        let value = if key.ends_with(".required") {
            "false"
        } else {
            ""
        };
        command.arg("-c").arg(format!("{key}={value}"));
    }
    Ok(command)
}

fn git_bytes(args: &[&str]) -> Result<Vec<u8>> {
    let mut command = if args.first() == Some(&"status") {
        unfiltered_command()?
    } else {
        command()
    };
    let output = command.args(args).output().context("cannot run git")?;
    ensure!(
        output.status.success(),
        "git {} failed: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    Ok(output.stdout)
}

pub(crate) fn git(args: &[&str]) -> Result<String> {
    String::from_utf8(git_bytes(args)?)
        .with_context(|| format!("git {} returned non-UTF-8 data", args[0]))
}

pub fn root() -> Result<PathBuf> {
    let output = git(&["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(output.strip_suffix('\n').unwrap_or(&output)))
}

fn commit(reference: &str) -> Result<String> {
    let output = git(&[
        "rev-parse",
        "--verify",
        "--end-of-options",
        &format!("{reference}^{{commit}}"),
    ])?;
    let id = output.trim_end();
    // rev-parse also accepts exclusions such as ^HEAD.
    ensure!(
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "expected a single commit for {reference:?}"
    );
    Ok(id.to_owned())
}

pub fn base(reference: &str) -> Result<Scope> {
    ensure!(
        !reference.trim().is_empty(),
        "base reference cannot be empty"
    );
    let head = commit("HEAD").context("cannot resolve HEAD. Check out a commit first")?;
    let base = commit(reference).with_context(|| {
        format!("cannot resolve base {reference:?}. Check the reference or fetch it locally")
    })?;
    let merge_base = git(&["merge-base", &base, &head]).with_context(|| {
        format!(
            "cannot find a merge base for {reference:?} and HEAD. \
             Check that they share history or fetch more history locally"
        )
    })?;
    Ok(Scope::Base {
        head,
        merge_base: merge_base.trim_end().to_owned(),
    })
}

struct Entry<'a> {
    index: u8,
    disk: u8,
    path: &'a str,
}

const STATUS: &[&str] = &[
    "status",
    "--porcelain=v1",
    "-z",
    "--no-renames",
    "--untracked-files=all",
    "--ignore-submodules=none",
    "--no-ahead-behind",
];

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

fn committed_changes(merge_base: &str, head: &str) -> Result<Vec<Change>> {
    let output = git(&[
        "diff",
        "--name-status",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        merge_base,
        head,
        "--",
    ])?;
    let mut fields = output.split_terminator('\0');
    let mut changes = Vec::new();
    while let Some(status) = fields.next() {
        let path = fields.next().context("missing path in git diff")?;
        changes.push(Change {
            path: path.to_owned(),
            deleted: status == "D",
        });
    }
    Ok(changes)
}

pub fn changes(scope: &Scope) -> Result<Vec<Change>> {
    if let Scope::Base { head, merge_base } = scope {
        return committed_changes(merge_base, head);
    }
    let output = git(STATUS)?;
    let mut paths = BTreeMap::new();
    for entry in entries(&output) {
        let Entry { index, disk, path } = entry?;
        let deleted = match scope {
            Scope::All | Scope::Base { .. } => continue,
            Scope::Staged if matches!(index, b' ' | b'?') => continue,
            Scope::Staged => index == b'D',
            Scope::Worktree => disk == b'D' || index == b'D',
        };
        // A staged deletion and an untracked replacement share the same path.
        *paths.entry(path.to_owned()).or_insert(true) &= deleted;
    }
    if matches!(scope, Scope::All) {
        for path in files(scope)? {
            paths.insert(path, false);
        }
    }
    Ok(paths
        .into_iter()
        .map(|(path, deleted)| Change { path, deleted })
        .collect())
}

pub fn files(scope: &Scope) -> Result<Vec<String>> {
    let output = match scope {
        Scope::Base { head, .. } => git(&["ls-tree", "-r", "-z", "--name-only", head])?,
        Scope::Staged => git(&["ls-files", "-z", "--cached"])?,
        Scope::Worktree | Scope::All => git(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])?,
    };
    let mut files = Vec::new();
    for path in output.split_terminator('\0') {
        if matches!(scope, Scope::Staged | Scope::Base { .. }) || present(path)? {
            files.push(path.to_owned());
        }
    }
    Ok(files)
}

pub fn is_clean(scope: &Scope) -> Result<bool> {
    match scope {
        Scope::Worktree | Scope::All => return Ok(true),
        Scope::Base { head, .. } => {
            if !git_bytes(STATUS)?.is_empty() || commit("HEAD")? != *head {
                return Ok(false);
            }
        }
        Scope::Staged => {}
    }
    let files = git(&["ls-files", "-v", "-z"])?;
    for record in files.split_terminator('\0') {
        let (tag, path) = record
            .split_once(' ')
            .context("invalid git ls-files record")?;
        if tag == "S" || tag.starts_with(char::is_lowercase) {
            ensure!(
                !matches!(scope, Scope::Staged),
                "cannot verify {path} for staged commands. Clear assume-unchanged or skip-worktree, or use a full checkout"
            );
            return Ok(false);
        }
    }
    if matches!(scope, Scope::Base { .. }) {
        return Ok(true);
    }
    let mut clean = true;
    for entry in entries(&git(STATUS)?) {
        let entry = entry?;
        clean &= entry.disk == b' ' && (entry.index != b'D' || !present(entry.path)?);
    }
    Ok(clean)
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
        if parts.peek().is_none() {
            return Ok(metadata.is_file() || metadata.is_symlink());
        }
        if !metadata.is_dir() {
            return Ok(false);
        }
    }
    Ok(false)
}

pub fn read(scope: &Scope, path: &str) -> Result<String> {
    ensure!(
        !path.is_empty()
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "expected a repository-relative path: {path:?}"
    );
    match scope {
        Scope::Base { head, .. } => {
            return git(&["cat-file", "blob", &format!("{head}:{path}")])
                .with_context(|| format!("cannot read {path} from commit {head}"));
        }
        Scope::Staged => {
            return git(&["cat-file", "blob", &format!(":0:{path}")])
                .with_context(|| format!("cannot read {path} from the Git index"));
        }
        Scope::Worktree | Scope::All => {}
    }
    ensure!(
        present(path)? && fs::symlink_metadata(path)?.is_file(),
        "expected a regular file in the worktree: {path}"
    );
    fs::read_to_string(path).with_context(|| format!("cannot read {path}"))
}
