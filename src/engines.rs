use std::collections::{BTreeSet, HashMap, hash_map::Entry};
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};

use ast_grep_core::{AstGrep, Language, Pattern};
use ast_grep_language::SupportLang;

use crate::git;
use crate::model::{Check, Finding, Invocation, Scope};
use crate::snapshot::Workspace;

pub(crate) fn prepare(check: &Check, files: &[String]) -> Result<Option<Invocation>> {
    let Check::Command {
        cwd,
        program,
        project,
        args,
        dependencies,
        timeout,
    } = check
    else {
        return Ok(None);
    };
    let mut expanded = Vec::new();
    for arg in args {
        match arg.as_str() {
            "{files}" => expanded.extend(file_args(cwd, files)?),
            "{dirs}" => {
                let mut dirs = BTreeSet::new();
                for file in files {
                    let dir = relative(cwd, file)?
                        .parent()
                        .context("missing parent directory")?;
                    dirs.insert(if dir.as_os_str().is_empty() {
                        ".".into()
                    } else {
                        format!("./{}", dir.display())
                    });
                }
                expanded.extend(dirs);
            }
            _ => expanded.push(arg.clone()),
        }
    }
    Ok(Some(Invocation {
        cwd: cwd.clone(),
        program: program.into(),
        project: *project,
        args: expanded,
        dependencies: dependencies.clone(),
        timeout: *timeout,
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

pub(crate) fn run(
    check: &Check,
    files: &[String],
    scope: &Scope,
    invocation: Option<&Invocation>,
    workspace: &Workspace,
) -> Result<Vec<Finding>> {
    match check {
        Check::Forbid {} => Ok(files
            .iter()
            .map(|path| Finding {
                path: Some(path.clone()),
                message: "forbidden path".into(),
                ..Finding::default()
            })
            .collect()),
        Check::Ast { pattern } => scan(pattern, files, scope),
        Check::Command { .. } => {
            execute(workspace, invocation.context("missing command invocation")?)
        }
    }
}

fn compile(pattern: &str, lang: SupportLang) -> Result<Pattern> {
    // A final newline lets grammars recognize an implicit statement boundary.
    let source = format!("{pattern}\n");
    let matcher = Pattern::try_new(&source, lang)?;
    // Pattern::has_error only checks the root, not recovered syntax inside it.
    let processed = lang.pre_process_pattern(&source);
    let tree = AstGrep::try_new(&processed, lang).map_err(anyhow::Error::msg)?;
    // An expression fragment can omit the final statement terminator.
    let end = processed.trim_end().len();
    ensure!(
        !tree.root().dfs().any(|node| {
            node.is_error()
                || (node.is_missing() && !(node.kind() == ";" && node.range().start >= end))
        }),
        "invalid syntax in {pattern:?}"
    );
    Ok(matcher)
}

fn scan(pattern: &str, files: &[String], scope: &Scope) -> Result<Vec<Finding>> {
    let mut patterns = HashMap::new();
    let mut findings = Vec::new();
    for path in files {
        let lang = SupportLang::from_path(path)
            .with_context(|| format!("unsupported file for structural pattern: {path}"))?;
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

#[cfg(unix)]
fn execute(workspace: &Workspace, invocation: &Invocation) -> Result<Vec<Finding>> {
    use std::io::{Read, Seek};
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::time::Duration;

    use rustix::io::Errno;
    use rustix::process::{self, Pid, Signal};
    use wait_timeout::ChildExt;

    let program = invocation.program.display();
    let seconds = invocation.timeout.get();
    // Files avoid pipe backpressure and don't require every descendant to close its handles.
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    let mut child = workspace
        .command(invocation)?
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .with_context(|| format!("run {program} in {}", invocation.cwd.display()))?;

    let group = Pid::from_child(&child);
    let waited = child.wait_timeout(Duration::from_secs(seconds.into()));
    // A leader can exit successfully while its children are still running.
    let cleanup = process::kill_process_group(group, Signal::KILL);
    if cleanup.is_err() && !matches!(waited, Ok(Some(_))) {
        let _ = child.kill();
    }
    child.wait().with_context(|| format!("reap {program}"))?;
    if let Err(error) = cleanup
        && error != Errno::SRCH
    {
        return Err(error).with_context(|| format!("stop {program} process group"));
    }

    let status = waited.with_context(|| format!("wait for {program}"))?;
    let mut message = match status {
        Some(status) if status.success() => return Ok(Vec::new()),
        Some(status) => format!("{program} failed ({status})"),
        None => format!("{program} timed out after {seconds}s"),
    };
    for mut stream in [stdout, stderr] {
        let len = stream.metadata()?.len();
        stream.rewind()?;
        let mut bytes = Vec::new();
        stream.take(len).read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        if !text.trim().is_empty() {
            message.push('\n');
            message.push_str(text.trim_end_matches('\n'));
        }
    }
    ensure!(status.is_some(), "{message}");
    Ok(vec![Finding {
        message,
        ..Finding::default()
    }])
}

#[cfg(not(unix))]
fn execute(_: &Workspace, invocation: &Invocation) -> Result<Vec<Finding>> {
    Err(anyhow!(
        "running {} requires Unix process groups",
        invocation.program.display()
    ))
}
