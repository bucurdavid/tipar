use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use anyhow::{Context, Result, ensure};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::model::{Check, Invocation, Rule, Scope};
use crate::{engines, git};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    rules: Vec<Rule>,
}

fn read(scope: &Scope, path: &str) -> Result<Config> {
    toml::from_str(&git::read(scope, path)?).with_context(|| format!("invalid {path}"))
}

fn repo_relative(path: &Path) -> bool {
    !path.to_string_lossy().trim().is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

pub(crate) fn rules(scope: &Scope) -> Result<Vec<Rule>> {
    let Config { include, mut rules } = read(scope, "tipar.toml")?;
    for path in include {
        ensure!(
            repo_relative(Path::new(&path)),
            "invalid include path: {path:?}"
        );
        let config = read(scope, &path)?;
        ensure!(
            config.include.is_empty(),
            "{path}: nested includes are not supported"
        );
        rules.extend(config.rules);
    }

    let mut ids = HashSet::new();
    let mut commands = HashMap::new();
    for rule in &mut rules {
        let id = &rule.id;
        ensure!(!id.trim().is_empty(), "rule id cannot be blank");
        ensure!(ids.insert(id), "duplicate rule id: {id}");
        globs(rule)?;
        if let Some(fix) = &rule.fix {
            ensure!(!fix.trim().is_empty(), "{id}: fix cannot be blank");
        }
        if let Check::Ast { pattern } = &rule.check {
            ensure!(!pattern.trim().is_empty(), "{id}: pattern cannot be blank");
        }
        if let Check::Command {
            cwd,
            program,
            project,
            args,
            dependencies,
            ..
        } = &mut rule.check
        {
            ensure!(!program.trim().is_empty(), "{id}: program cannot be blank");
            ensure!(
                repo_relative(cwd),
                "{id}: invalid cwd {cwd:?}, expected a repository path without '..'"
            );
            if let Ok(relative) = cwd.strip_prefix(".")
                && !relative.as_os_str().is_empty()
            {
                *cwd = relative.to_owned();
            }
            for path in dependencies {
                ensure!(
                    !path.as_os_str().is_empty()
                        && path.components().all(|c| matches!(c, Component::Normal(name) if !name.eq_ignore_ascii_case(".git"))),
                    "{id}: dependencies must be directories relative to the repository root: {path:?}"
                );
            }
            let takes_paths = args
                .iter()
                .any(|arg| matches!(arg.as_str(), "{files}" | "{dirs}"));
            ensure!(
                takes_paths != *project,
                "{id}: use {{files}} or {{dirs}} as whole arguments, or set project = true without either argument"
            );
            if let Some(other) =
                commands.insert((cwd.as_path(), program.as_str(), args.as_slice()), id)
            {
                anyhow::bail!(
                    "{id} and {other} run the same check. Combine their paths in one rule."
                );
            }
        }
    }
    Ok(rules)
}

fn globs(rule: &Rule) -> Result<(GlobSet, GlobSet)> {
    ensure!(!rule.paths.is_empty(), "{}: paths cannot be empty", rule.id);
    Ok((
        glob_set(&rule.id, &rule.paths)?,
        glob_set(&rule.id, &rule.exclude)?,
    ))
}

fn glob_set(id: &str, patterns: &[String]) -> Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    for path in patterns {
        ensure!(
            repo_relative(Path::new(path)),
            "{id}: invalid path {path:?}"
        );
        set.add(
            GlobBuilder::new(path.strip_prefix("./").unwrap_or(path))
                .literal_separator(true)
                .build()
                .with_context(|| format!("{id}: invalid glob {path:?}"))?,
        );
    }
    Ok(set.build()?)
}

#[derive(Serialize)]
pub(crate) struct Job<'a> {
    #[serde(skip)]
    pub rule: &'a Rule,
    id: &'a str,
    pub files: Vec<String>,
    pub invocation: Option<Invocation>,
}

pub(crate) fn build<'a>(
    rules: &'a [Rule],
    changes: &[git::Change],
    scope: &Scope,
) -> Result<Vec<Job<'a>>> {
    let mut jobs = Vec::new();
    let mut snapshot = None;
    for rule in rules {
        let (paths, exclude) = globs(rule)?;
        let selected = |path: &str| paths.is_match(path) && !exclude.is_match(path);
        let mut matches: Vec<_> = changes
            .iter()
            .filter(|change| selected(&change.path))
            .collect();
        if matches.iter().any(|change| change.deleted) {
            match &rule.check {
                Check::Forbid {} | Check::Ast { .. } => matches.retain(|change| !change.deleted),
                Check::Command { args, .. } if args.iter().any(|arg| arg == "{files}") => {
                    matches.retain(|change| !change.deleted);
                }
                Check::Command { args, .. } if args.iter().any(|arg| arg == "{dirs}") => {
                    let present = match &snapshot {
                        Some(files) => files,
                        None => snapshot.insert(git::files(scope)?),
                    };
                    let dirs: HashSet<_> = present
                        .iter()
                        .filter(|file| selected(file))
                        .filter_map(|file| Path::new(file).parent())
                        .collect();
                    matches.retain(|change| {
                        !change.deleted
                            || Path::new(&change.path)
                                .parent()
                                .is_some_and(|dir| dirs.contains(dir))
                    });
                }
                Check::Command { .. } => {}
            }
        }
        let files: Vec<_> = matches
            .into_iter()
            .map(|change| change.path.clone())
            .collect();
        let invocation = if files.is_empty() {
            None
        } else {
            engines::prepare(&rule.check, &files)
                .with_context(|| format!("{}: cannot prepare check", rule.id))?
        };
        jobs.push(Job {
            rule,
            id: &rule.id,
            invocation,
            files,
        });
    }
    Ok(jobs)
}
