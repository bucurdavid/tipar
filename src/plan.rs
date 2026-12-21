use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use anyhow::{Context, Result, ensure};
use globset::{Candidate, GlobBuilder, GlobSet, GlobSetBuilder};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use crate::model::{Check, Invocation, Requirement, Rule, Scope};
use crate::{engines, git};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config<R, Q> {
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    rules: R,
    #[serde(default)]
    requirements: Q,
}

fn repo_relative(path: &Path) -> bool {
    !path.to_string_lossy().trim().is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

pub(crate) fn list_rules() -> Result<Vec<Rule>> {
    let rules = load(&Scope::Worktree)?;
    for rule in &rules {
        let _ = matcher(&rule.id, &rule.paths, &rule.exclude)?;
    }
    Ok(rules)
}

fn read<R, Q>(scope: &Scope, path: &str) -> Result<Config<R, Q>>
where
    R: DeserializeOwned + Default,
    Q: DeserializeOwned + Default,
{
    toml::from_str(&git::read(scope, path)?).with_context(|| format!("invalid {path}"))
}

fn configs<R, Q>(scope: &Scope) -> Result<Vec<Config<R, Q>>>
where
    R: DeserializeOwned + Default,
    Q: DeserializeOwned + Default,
{
    let mut main = read(scope, "tipar.toml")?;
    let include = std::mem::take(&mut main.include);
    let mut configs = vec![main];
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
        configs.push(config);
    }
    Ok(configs)
}

pub(crate) fn requirements(scope: &Scope, files: &[String]) -> Result<Vec<Requirement>> {
    let entries: Vec<Requirement> = configs::<IgnoredAny, Vec<_>>(scope)?
        .into_iter()
        .flat_map(|config| config.requirements)
        .collect();
    let mut ids = HashSet::new();
    for entry in &entries {
        let id = &entry.id;
        ensure!(!id.trim().is_empty(), "requirement id cannot be blank");
        ensure!(ids.insert(id), "duplicate requirement id: {id}");
        ensure!(
            !entry.description.trim().is_empty(),
            "{id}: description cannot be blank"
        );
        ensure!(!entry.paths.is_empty(), "{id}: paths cannot be empty");
    }
    let mut selected = Vec::new();
    for entry in entries {
        let matches = matcher(&entry.id, &entry.paths, &entry.exclude)?;
        if matches!(scope, Scope::All) || files.iter().any(|file| matches(file)) {
            selected.push(entry);
        }
    }
    Ok(selected)
}

pub(crate) fn load(scope: &Scope) -> Result<Vec<Rule>> {
    let mut rules: Vec<Rule> = configs::<Vec<_>, IgnoredAny>(scope)?
        .into_iter()
        .flat_map(|config| config.rules)
        .collect();
    let mut ids = HashSet::new();
    let mut commands = HashMap::new();
    for rule in &mut rules {
        validate(rule)?;
        let id = &rule.id;
        ensure!(ids.insert(id), "duplicate rule id: {id}");
        if let Check::Command {
            cwd, program, args, ..
        } = &rule.check
            && let Some(other) = commands.insert((cwd, program, args), id)
        {
            anyhow::bail!("{id} and {other} run the same check. Combine their paths in one rule.");
        }
    }
    Ok(rules)
}

fn validate(rule: &mut Rule) -> Result<()> {
    let id = &rule.id;
    ensure!(!id.trim().is_empty(), "rule id cannot be blank");
    ensure!(!rule.paths.is_empty(), "{id}: paths cannot be empty");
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
            let valid = !path.as_os_str().is_empty()
                && path.components().all(
                    |c| matches!(c, Component::Normal(name) if !name.eq_ignore_ascii_case(".git")),
                );
            ensure!(
                valid,
                "{id}: dependencies must be directories relative to the repository root: {path:?}"
            );
        }
        let guidance = "Use whole arguments such as args = ['{files}'] or args = ['{dirs}']. \
                        Use project = true without placeholders only for whole-project checks.";
        let mut takes_paths = false;
        for arg in args {
            if matches!(arg.as_str(), "{files}" | "{dirs}") {
                takes_paths = true;
            } else {
                ensure!(
                    !arg.contains("{files}") && !arg.contains("{dirs}"),
                    "{id}: invalid argument {arg:?}. {guidance}"
                );
            }
        }
        ensure!(takes_paths != *project, "{id}: {guidance}");
    }
    Ok(())
}

fn matcher(
    id: &str,
    paths: &[String],
    exclude: &[String],
) -> Result<impl Fn(&str) -> bool + use<>> {
    let paths = glob_set(id, paths)?;
    let exclude = glob_set(id, exclude)?;
    Ok(move |path: &str| {
        let candidate = Candidate::new(path);
        paths.is_match_candidate(&candidate) && !exclude.is_match_candidate(&candidate)
    })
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
    pub files: Vec<&'a str>,
    pub invocation: Option<Invocation>,
    #[serde(skip)]
    pub error: Option<String>,
    #[serde(skip)]
    pub only_deleted: bool,
}

pub(crate) fn build<'a>(
    rules: &'a [Rule],
    changes: &'a [git::Change],
    scope: &Scope,
) -> Result<Vec<Job<'a>>> {
    let mut jobs = Vec::with_capacity(rules.len());
    let mut snapshot = None;
    for rule in rules {
        // Only this rule needs its compiled matchers. Jobs keep the selected paths.
        let selected = matcher(&rule.id, &rule.paths, &rule.exclude)?;
        let mut matches: Vec<_> = changes
            .iter()
            .filter(|change| selected(&change.path))
            .collect();
        let has_deletions = matches.iter().any(|change| change.deleted);
        if has_deletions {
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
            .map(|change| change.path.as_str())
            .collect();
        let (invocation, error) = if files.is_empty() {
            (None, None)
        } else {
            match engines::prepare(&rule.check, &files) {
                Ok(invocation) => (invocation, None),
                Err(error) => (None, Some(format!("cannot prepare check: {error:#}"))),
            }
        };
        jobs.push(Job {
            rule,
            id: &rule.id,
            invocation,
            error,
            only_deleted: has_deletions && files.is_empty(),
            files,
        });
    }
    Ok(jobs)
}
