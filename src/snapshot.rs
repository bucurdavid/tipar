use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, ensure};
use tempfile::TempDir;

use crate::git;
use crate::model::{Invocation, Scope};

pub(crate) struct Workspace {
    root: PathBuf,
    snapshot: Option<Snapshot>,
}

struct Snapshot {
    dir: TempDir,
    git_vars: String,
}

impl Workspace {
    pub(crate) fn prepare(scope: &Scope, commands: &[&Invocation]) -> Result<Self> {
        let repo = env::current_dir()?.canonicalize()?;
        if commands.is_empty() || git::is_clean(scope)? {
            return Ok(Self {
                root: repo,
                snapshot: None,
            });
        }

        let snapshot = Snapshot {
            dir: tempfile::tempdir()?,
            git_vars: git::git(&["rev-parse", "--local-env-vars"])?,
        };
        let root = snapshot.dir.path().canonicalize()?.join("tree");
        fs::create_dir(&root)?;
        match scope {
            Scope::Staged => {
                let index =
                    git::git(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
                fs::copy(
                    index.strip_suffix('\n').unwrap_or(&index),
                    snapshot.dir.path().join("index"),
                )
                .context("copy the Git index for staged checks")?;
            }
            Scope::Base { head, .. } => {
                snapshot.git(&["read-tree", head])?;
            }
            Scope::Worktree | Scope::All => unreachable!("these checks always use the worktree"),
        }
        snapshot.git(&["checkout-index", "-a", "-u"])?;
        check_symlinks(&root, &root)?;

        let links = snapshot.links(&repo, &root, commands)?;
        for path in &links {
            if path
                .ancestors()
                .skip(1)
                .any(|parent| links.contains(parent))
            {
                continue;
            }
            let link = root.join(path);
            fs::create_dir_all(link.parent().context("missing dependency parent")?)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(repo.join(path), &link)
                .with_context(|| format!("link ignored path {}", path.display()))?;
            #[cfg(not(unix))]
            anyhow::bail!("snapshot dependency links require Unix");
        }
        Ok(Self {
            root,
            snapshot: Some(snapshot),
        })
    }

    pub(crate) fn command(&self, invocation: &Invocation) -> Result<Command> {
        let cwd = resolve_cwd(&self.root, &invocation.cwd)?;
        let mut command = Command::new(&invocation.program);
        command.current_dir(&cwd).args(&invocation.args);
        if let Some(snapshot) = &self.snapshot {
            for name in snapshot.git_vars.lines() {
                command.env_remove(name);
            }
            command
                .env(
                    "GIT_CEILING_DIRECTORIES",
                    snapshot.dir.path().canonicalize()?,
                )
                .env("PWD", cwd);
        }
        Ok(command)
    }

    pub(crate) fn verify(&self, scope: &Scope) -> Result<()> {
        let clean = match &self.snapshot {
            Some(snapshot) => {
                snapshot.git(&["diff", "--quiet", "--no-ext-diff", "--no-textconv", "--"])?
            }
            None => git::is_clean(scope)?,
        };
        ensure!(clean, "command changed the files being checked");
        Ok(())
    }
}

impl Snapshot {
    fn git(&self, args: &[&str]) -> Result<bool> {
        let dir = self.dir.path().canonicalize()?;
        let mut command = match args[0] {
            "checkout-index" | "diff" => git::unfiltered_command()?,
            _ => git::command(),
        };
        let output = command
            .env("GIT_INDEX_FILE", dir.join("index"))
            .arg("--work-tree")
            .arg(dir.join("tree"))
            .args([
                "-c",
                "core.sparseCheckout=false",
                "-c",
                "core.splitIndex=false",
            ])
            .args(args)
            .output()
            .context("run Git for snapshot")?;
        ensure!(
            output.status.success()
                || (matches!(args[0], "diff" | "check-ignore") && output.status.code() == Some(1)),
            "git {} failed for snapshot: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr).trim_end()
        );
        Ok(output.status.success())
    }

    // Validate every request against the untouched checkout, even when another
    // command already requested a parent directory.
    fn links(
        &self,
        repo: &Path,
        root: &Path,
        commands: &[&Invocation],
    ) -> Result<BTreeSet<PathBuf>> {
        let mut links = BTreeSet::new();
        for invocation in commands {
            for dependency in &invocation.dependencies {
                let path: PathBuf = dependency.components().collect();
                let source = repo.join(&path);
                ensure!(
                    !source.is_symlink() && source.is_dir(),
                    "expected a dependency directory at {}",
                    path.display()
                );
                links.insert(path);
            }
            let Some(path) = relative_program(root, invocation)? else {
                continue;
            };
            let source = repo.join(&path);
            if root.join(&path).try_exists()? || !source.is_file() {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                ensure!(
                    source.metadata()?.permissions().mode() & 0o111 != 0,
                    "{} is not executable",
                    path.display()
                );
            }
            links.insert(path);
        }
        for path in &links {
            let source = repo.join(path);
            self.check_ignored(repo, root, path)?;
            if source.is_symlink() {
                let resolved = source.canonicalize()?;
                let target = resolved.strip_prefix(repo).with_context(|| {
                    format!("{} resolves outside the repository", path.display())
                })?;
                self.check_ignored(repo, root, target)?;
            }
        }
        Ok(links)
    }

    fn check_ignored(&self, repo: &Path, root: &Path, relative: &Path) -> Result<()> {
        let path = relative.to_str().context("non-UTF-8 dependency path")?;
        let mut prefix = PathBuf::new();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                anyhow::bail!("unsafe snapshot dependency path {path}");
            };
            prefix.push(name);
            ensure!(
                !name.to_string_lossy().eq_ignore_ascii_case(".git")
                    && !root.join(&prefix).is_symlink()
                    && (prefix == relative || !repo.join(&prefix).is_symlink()),
                "unsafe snapshot dependency path {path}"
            );
        }
        ensure!(
            !root.join(relative).try_exists()?
                && git::git(&["--literal-pathspecs", "ls-files", "-z", "--", path])?.is_empty(),
            "cannot link {path} because it contains tracked files"
        );
        let suffix = if repo.join(relative).is_dir() {
            "/"
        } else {
            ""
        };
        let pattern = format!("./{path}{suffix}");
        ensure!(
            self.git(&["check-ignore", "-q", "--no-index", "--", &pattern])?,
            "snapshot dependency {path} is not ignored by Git"
        );
        Ok(())
    }
}

fn relative_program(root: &Path, invocation: &Invocation) -> Result<Option<PathBuf>> {
    let program = &invocation.program;
    if program.is_absolute() || program.components().count() < 2 {
        return Ok(None);
    }
    let cwd = resolve_cwd(root, &invocation.cwd)?;
    let mut base = cwd.strip_prefix(root)?;
    let mut tail = program.strip_prefix(".").unwrap_or(program);
    while let Ok(rest) = tail.strip_prefix("..") {
        base = base.parent().context("program escapes the repository")?;
        tail = rest;
    }
    ensure!(
        tail.components()
            .all(|part| matches!(part, Component::Normal(_))),
        "unsupported program path {}",
        program.display()
    );
    Ok(Some(base.join(tail)))
}

fn resolve_cwd(root: &Path, path: &Path) -> Result<PathBuf> {
    let cwd = root
        .join(path)
        .canonicalize()
        .with_context(|| format!("resolve cwd {}", path.display()))?;
    ensure!(
        cwd.starts_with(root),
        "cwd {} resolves outside the repository",
        path.display()
    );
    Ok(cwd)
}

fn check_symlinks(root: &Path, dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            check_symlinks(root, &entry.path())?;
        } else if kind.is_symlink() {
            let path = entry.path();
            let target = path
                .canonicalize()
                .with_context(|| format!("resolve snapshot symlink {}", path.display()))?;
            ensure!(
                target.starts_with(root),
                "symlink {} escapes the snapshot",
                path.display()
            );
        }
    }
    Ok(())
}
