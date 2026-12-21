use std::collections::{BTreeSet, HashMap, hash_map::Entry};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, anyhow, ensure};
use ast_grep_core::{AstGrep, Language, Pattern};
use ast_grep_language::SupportLang;
use serde::Deserialize;

use crate::git;
use crate::model::{Check, Finding, Invocation, Rule, Scope};

pub(crate) fn prepare(rule: &Rule, files: &[String]) -> Result<Option<Invocation>> {
    let (cwd, program, args) = match &rule.check {
        Check::Forbid {} | Check::Ast { .. } => return Ok(None),
        Check::Eslint { cwd } => {
            let mut args = vec!["--format".into(), "json".into(), "--".into()];
            args.extend(file_args(cwd, files)?);
            (cwd, node_bin(cwd, "eslint")?, args)
        }
        Check::Tsc { cwd } => (
            cwd,
            node_bin(cwd, "tsc")?,
            vec!["--noEmit".into(), "--pretty".into(), "false".into()],
        ),
        Check::GoVet { cwd } => {
            let mut packages = BTreeSet::new();
            for file in files {
                let file = relative(cwd, file)?;
                let dir = file.parent().context("missing Go package directory")?;
                packages.insert(if dir.as_os_str().is_empty() {
                    ".".into()
                } else {
                    format!("./{}", dir.display())
                });
            }
            let mut args = vec!["vet".into()];
            args.extend(packages);
            (cwd, "go".into(), args)
        }
        Check::Command { cwd, program, args } => {
            let mut expanded = Vec::new();
            for arg in args {
                if arg == "{files}" {
                    expanded.extend(file_args(cwd, files)?);
                } else {
                    expanded.push(arg.clone());
                }
            }
            (cwd, program.into(), expanded)
        }
    };
    Ok(Some(Invocation {
        cwd: cwd.clone(),
        program,
        args,
    }))
}

fn relative<'a>(cwd: &Path, file: &'a str) -> Result<&'a Path> {
    let base = cwd.strip_prefix(".").unwrap_or(cwd);
    Path::new(file)
        .strip_prefix(base)
        .ok()
        .filter(|path| !path.as_os_str().is_empty())
        .with_context(|| format!("{file} is not under cwd {}", cwd.display()))
}

fn file_args(cwd: &Path, files: &[String]) -> Result<Vec<String>> {
    files
        .iter()
        .map(|file| {
            let path = relative(cwd, file)?;
            Ok(format!("./{}", path.display()))
        })
        .collect()
}

fn node_bin(cwd: &Path, name: &str) -> Result<PathBuf> {
    let bin = Path::new("node_modules/.bin").join(name);
    if !cwd.try_exists()? {
        return Ok(bin);
    }
    let (root, cwd) = resolve_cwd(cwd)?;
    let mut prefix = PathBuf::new();
    for dir in cwd.ancestors() {
        if dir.join(&bin).try_exists()? {
            return Ok(prefix.join(bin));
        }
        if dir == root {
            break;
        }
        prefix.push("..");
    }
    Ok(bin)
}

fn resolve_cwd(cwd: &Path) -> Result<(PathBuf, PathBuf)> {
    let root = std::env::current_dir()?.canonicalize()?;
    let resolved = cwd
        .canonicalize()
        .with_context(|| format!("resolve cwd {}", cwd.display()))?;
    ensure!(
        resolved.starts_with(&root),
        "cwd {} resolves outside the repository",
        cwd.display()
    );
    Ok((root, resolved))
}

pub(crate) fn run(
    rule: &Rule,
    files: &[String],
    scope: Scope,
    invocation: Option<&Invocation>,
) -> Result<Vec<Finding>> {
    match &rule.check {
        Check::Forbid {} => Ok(files
            .iter()
            .map(|path| Finding {
                path: Some(path.clone()),
                message: "forbidden path".into(),
                ..Finding::default()
            })
            .collect()),
        Check::Ast { pattern } => scan(pattern, files, scope),
        check => {
            let invocation = invocation.context("missing external invocation")?;
            let (root, cwd) = resolve_cwd(&invocation.cwd)?;
            let program = &invocation.program;
            let output = Command::new(program)
                .current_dir(&cwd)
                .args(&invocation.args)
                .output()
                .with_context(|| format!("run {} in {}", program.display(), cwd.display()))?;
            if matches!(check, Check::Eslint { .. }) {
                return eslint(&output, &root, &cwd, files);
            }
            if output.status.success() {
                Ok(Vec::new())
            } else {
                Ok(vec![failure(program, &output)])
            }
        }
    }
}

fn compile(pattern: &str, lang: SupportLang) -> Result<Pattern> {
    // Go needs a final newline for automatic semicolon insertion.
    let source = format!("{pattern}\n");
    let matcher = Pattern::try_new(&source, lang)?;
    // Pattern::has_error only checks the root, not recovered syntax inside it.
    let tree =
        AstGrep::try_new(&lang.pre_process_pattern(&source), lang).map_err(anyhow::Error::msg)?;
    ensure!(
        !tree
            .root()
            .dfs()
            .any(|node| node.is_error() || node.is_missing()),
        "invalid syntax in {pattern:?}"
    );
    Ok(matcher)
}

fn scan(pattern: &str, files: &[String], scope: Scope) -> Result<Vec<Finding>> {
    let mut patterns = HashMap::new();
    let mut findings = Vec::new();
    for path in files {
        let lang = SupportLang::from_path(path).with_context(|| {
            format!("unsupported AST file {path}; expected TypeScript, TSX or Go")
        })?;
        let matcher: &Pattern = match patterns.entry(lang) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(
                compile(pattern, lang)
                    .with_context(|| format!("invalid {lang} AST pattern for {path}"))?,
            ),
        };
        let text = git::read(scope, path)?;
        let tree = AstGrep::try_new(&text, lang).map_err(|err| anyhow!("parse {path}: {err}"))?;
        for node in tree.root().find_all(matcher) {
            let start = node.start_pos();
            findings.push(Finding {
                path: Some(path.clone()),
                line: Some(start.line() + 1),
                column: Some(start.column(&node) + 1),
                message: format!("matched {pattern}"),
            });
        }
    }
    Ok(findings)
}

fn failure(program: &Path, output: &Output) -> Finding {
    let mut message = format!("{} failed ({})", program.display(), output.status);
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        if !text.trim().is_empty() {
            message.push('\n');
            message.push_str(text.trim());
        }
    }
    Finding {
        message,
        ..Finding::default()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EslintFile {
    file_path: PathBuf,
    messages: Vec<EslintMessage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EslintMessage {
    severity: u8,
    line: Option<usize>,
    column: Option<usize>,
    message: String,
    rule_id: Option<String>,
}

fn eslint(output: &Output, root: &Path, cwd: &Path, files: &[String]) -> Result<Vec<Finding>> {
    ensure!(
        matches!(output.status.code(), Some(0 | 1)),
        "{}",
        failure(Path::new("eslint"), output).message
    );
    let reports: Vec<EslintFile> = serde_json::from_slice(&output.stdout).with_context(|| {
        format!(
            "invalid ESLint JSON: {}",
            failure(Path::new("eslint"), output).message
        )
    })?;
    let mut missing: BTreeSet<_> = files.iter().map(Path::new).collect();
    let mut findings = Vec::new();
    for report in reports {
        ensure!(
            !report.file_path.as_os_str().is_empty(),
            "empty ESLint filePath"
        );
        let path = cwd.join(report.file_path);
        let path = path.strip_prefix(root).unwrap_or(&path);
        missing.remove(path);
        for diagnostic in report.messages {
            if diagnostic.severity == 1 {
                continue;
            }
            let mut message = diagnostic.message;
            ensure!(
                !message.trim().is_empty(),
                "empty ESLint message for {}",
                path.display()
            );
            if let Some(id) = diagnostic.rule_id {
                message.push_str(&format!(" ({id})"));
            }
            findings.push(Finding {
                path: Some(path.display().to_string()),
                line: diagnostic.line,
                column: diagnostic.column,
                message,
            });
        }
    }
    if let Some(path) = missing.first() {
        anyhow::bail!("ESLint returned no report for {}", path.display());
    }
    if !output.status.success() {
        if let Some(first) = findings.first_mut() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.trim().is_empty() {
                first.message.push('\n');
                first.message.push_str(stderr.trim());
            }
        } else {
            findings.push(failure(Path::new("eslint"), output));
        }
    }
    Ok(findings)
}
