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
        ensure!(!rule.fix.trim().is_empty(), "{id}: fix cannot be blank");
        match &mut rule.check {
            Check::Forbid {} => {}
            Check::Ast { pattern } => {
                ensure!(!pattern.trim().is_empty(), "{id}: pattern cannot be blank")
            }
            Check::Eslint { cwd }
            | Check::Tsc { cwd }
            | Check::GoVet { cwd }
            | Check::Command { cwd, .. } => {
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
        }
        if let Check::Command { program, .. } = &rule.check {
            ensure!(!program.trim().is_empty(), "{id}: program cannot be blank");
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
    let mut go_packages = None;
    for rule in rules {
        let project = match &rule.check {
            Check::Tsc { .. } | Check::GoVet { .. } => true,
            Check::Command { args, .. } => !args.iter().any(|arg| arg == "{files}"),
            _ => false,
        };
        let paths = globs(rule)?;
        let mut files = Vec::new();
        for change in changes {
            if (!project && change.deleted) || !paths.is_match(&change.path) {
                continue;
            }
            if change.deleted && matches!(rule.check, Check::GoVet { .. }) {
                let packages = match &go_packages {
                    Some(packages) => packages,
                    None => go_packages.insert(git::go_packages(scope)?),
                };
                let dir = Path::new(&change.path)
                    .parent()
                    .context("missing Go package directory")?;
                if !packages.contains(dir) {
                    continue;
                }
            }
            files.push(change.path.clone());
        }
        if !files.is_empty() {
            jobs.push(Job {
                rule,
                id: &rule.id,
                invocation: engines::prepare(rule, &files)
                    .with_context(|| format!("{}: cannot prepare check", rule.id))?,
                files,
            });
        }
    }
    Ok(jobs)
}
