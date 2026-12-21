use std::collections::{BTreeMap, BTreeSet};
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
    pub(crate) fn prepare(scope: &Scope, jobs: &mut [crate::plan::Job<'_>]) -> Result<Self> {
        let repo = env::current_dir()?.canonicalize()?;
        let workspace = if git::is_clean(scope)? {
            Self {
                root: repo.clone(),
                snapshot: None,
            }
        } else {
            Self::checkout(scope)?
        };

        let mut requests = BTreeMap::<PathBuf, Vec<usize>>::new();
        for (index, job) in jobs.iter_mut().enumerate() {
            let (Some(invocation), None) = (&job.invocation, &job.error) else {
                continue;
            };
            match workspace.links(&repo, invocation).with_context(|| {
                format!(
                    "prepare {} in {}",
                    invocation.program.display(),
                    invocation.cwd.display()
                )
            }) {
                Ok(paths) => {
                    for path in paths {
                        requests.entry(path).or_default().push(index);
                    }
                }
                Err(error) => job.error = Some(format!("{error:#}")),
            }
        }
        let mut mounted = BTreeSet::new();
        for (path, owners) in requests {
            if path
                .ancestors()
                .skip(1)
                .any(|parent| mounted.contains(parent))
            {
                continue;
            }
            if let Err(error) = workspace.mount(&repo, &path) {
                for owner in owners {
                    jobs[owner].error = Some(format!("link {}: {error:#}", path.display()));
                }
            } else {
                mounted.insert(path);
            }
        }
        Ok(workspace)
    }

    fn mount(&self, repo: &Path, path: &Path) -> Result<()> {
        // A case-insensitive filesystem can alias an earlier mount.
        ensure!(
            !path
                .ancestors()
                .skip(1)
                .any(|parent| self.root.join(parent).is_symlink()),
            "unsafe snapshot dependency path"
        );
        let link = self.root.join(path);
        fs::create_dir_all(link.parent().context("missing dependency parent")?)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(repo.join(path), &link)?;
        #[cfg(not(unix))]
        anyhow::bail!("snapshot dependency links require Unix");
        Ok(())
    }

    fn checkout(scope: &Scope) -> Result<Self> {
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

        Ok(Self {
            root,
            snapshot: Some(snapshot),
        })
    }

    fn links(&self, repo: &Path, invocation: &Invocation) -> Result<BTreeSet<PathBuf>> {
        let cwd = resolve_cwd(&self.root, &invocation.cwd)?;
        let mut links = BTreeSet::new();
        for dependency in &invocation.dependencies {
            let path: PathBuf = dependency.components().collect();
            let source = repo.join(&path);
            ensure!(
                !path
                    .ancestors()
                    .any(|prefix| repo.join(prefix).is_symlink())
                    && source.is_dir(),
                "expected a dependency directory at {}",
                path.display()
            );
            if let Some(snapshot) = &self.snapshot {
                snapshot
                    .check_ignored(repo, &self.root, &path)
                    .with_context(|| format!("check dependency {}", path.display()))?;
                links.insert(path);
            }
        }
        let Some(snapshot) = &self.snapshot else {
            return Ok(links);
        };
        let Some(path) = relative_program(cwd.strip_prefix(&self.root)?, &invocation.program)?
        else {
            return Ok(links);
        };
        let target = self.root.join(&path);
        let tracked = target
            .try_exists()
            .with_context(|| format!("inspect program {}", path.display()))?;
        let source = if tracked { target } else { repo.join(&path) };
        let metadata = source
            .metadata()
            .with_context(|| format!("inspect program {}", path.display()))?;
        ensure!(metadata.is_file(), "{} is not a file", path.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o111 != 0,
                "{} is not executable",
                path.display()
            );
        }
        if !tracked {
            snapshot.check_ignored(repo, &self.root, &path)?;
            if source.is_symlink() {
                let resolved = source.canonicalize()?;
                let target = resolved.strip_prefix(repo).with_context(|| {
                    format!("{} resolves outside the repository", path.display())
                })?;
                snapshot.check_ignored(repo, &self.root, target)?;
            }
            links.insert(path);
        }
        Ok(links)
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

fn relative_program(mut base: &Path, program: &Path) -> Result<Option<PathBuf>> {
    if program.is_absolute() || program.components().count() < 2 {
        return Ok(None);
    }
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
    ensure!(cwd.is_dir(), "cwd {} is not a directory", path.display());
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
