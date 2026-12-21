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

fn read(scope: Scope, path: &str) -> Result<Config> {
    toml::from_str(&git::read(scope, path)?).with_context(|| format!("invalid {path}"))
}

fn repo_relative(path: &Path) -> bool {
    !path.to_string_lossy().trim().is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

pub(crate) fn rules(scope: Scope) -> Result<Vec<Rule>> {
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
        if let Some(fix) = &rule.fix {
            ensure!(!fix.trim().is_empty(), "{id}: fix cannot be blank");
        }
        if let Check::Ast { pattern } = &rule.check {
            ensure!(!pattern.trim().is_empty(), "{id}: pattern cannot be blank");
        }
        if let Check::Command { cwd, program, .. } = &mut rule.check {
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
            if let Some(other) = commands.insert(&rule.check, id) {
                anyhow::bail!(
                    "{id} and {other} run the same check. Combine their paths in one rule."
                );
            }
        }
        globs(rule)?;
    }
    Ok(rules)
}

fn globs(rule: &Rule) -> Result<GlobSet> {
    ensure!(!rule.paths.is_empty(), "{}: paths cannot be empty", rule.id);
    let mut set = GlobSetBuilder::new();
    for path in &rule.paths {
        ensure!(
            repo_relative(Path::new(path)),
            "{}: invalid path {path:?}",
            rule.id
        );
        set.add(
            GlobBuilder::new(path.strip_prefix("./").unwrap_or(path))
                .literal_separator(true)
                .build()
                .with_context(|| format!("{}: invalid glob {path:?}", rule.id))?,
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
    scope: Scope,
) -> Result<Vec<Job<'a>>> {
    let mut jobs = Vec::new();
    let mut snapshot = None;
    for rule in rules {
        let paths = globs(rule)?;
        let mut matches: Vec<_> = changes
            .iter()
            .filter(|change| paths.is_match(&change.path))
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
                        .filter(|file| paths.is_match(file))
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
        if !files.is_empty() {
            jobs.push(Job {
                rule,
                id: &rule.id,
                invocation: engines::prepare(&rule.check, &files)
                    .with_context(|| format!("{}: cannot prepare check", rule.id))?,
                files,
            });
        }
    }
    Ok(jobs)
}
