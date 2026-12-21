use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map::Entry};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, ensure};

use ast_grep_core::matcher::PatternNode;
use ast_grep_core::{AstGrep, Language, MatchStrictness, Pattern};
use ast_grep_language::SupportLang;

use crate::git;
use crate::model::{Check, Finding, Invocation, Scope};
use crate::snapshot::Workspace;

pub(crate) fn prepare(check: &Check, files: &[&str]) -> Result<Option<Invocation>> {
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

fn file_args(cwd: &Path, files: &[&str]) -> Result<Vec<String>> {
    files
        .iter()
        .map(|file| {
            let path = relative(cwd, file)?;
            Ok(format!("./{}", path.display()))
        })
        .collect()
}

pub(crate) fn builtins(
    scope: &Scope,
    jobs: &[crate::plan::Job<'_>],
) -> HashMap<usize, Result<Vec<Finding>>> {
    let mut results = HashMap::new();
    let mut sources: BTreeMap<&str, Vec<(usize, &str)>> = BTreeMap::new();
    for (index, job) in jobs.iter().enumerate() {
        if interrupted() {
            return results;
        }
        if job.files.is_empty() || job.error.is_some() {
            continue;
        }
        match &job.rule.check {
            Check::Forbid {} => {
                let findings = job
                    .files
                    .iter()
                    .map(|&path| Finding {
                        path: Some(path.to_owned()),
                        message: "forbidden path".into(),
                        ..Finding::default()
                    })
                    .collect();
                results.insert(index, Ok(findings));
            }
            Check::Ast { pattern } => {
                for &path in &job.files {
                    sources.entry(path).or_default().push((index, pattern));
                }
            }
            Check::Command { .. } => {}
        }
    }

    let mut patterns = HashMap::new();
    for (path, rules) in sources {
        if interrupted() {
            break;
        }
        let lang = SupportLang::from_path(path);
        let mut source = None;
        let mut apply = |index: usize, pattern: &str, findings: &mut Vec<Finding>| -> Result<()> {
            let lang =
                lang.with_context(|| format!("unsupported file for structural pattern: {path}"))?;
            let matcher: &Pattern = match patterns.entry((index, lang)) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(
                    compile(pattern, lang)
                        .with_context(|| format!("invalid {lang} AST pattern for {path}"))?,
                ),
            };
            let tree = source
                .get_or_insert_with(|| {
                    let text = git::read(scope, path)?;
                    AstGrep::try_new(&text, lang).map_err(|err| anyhow!("parse {path}: {err}"))
                })
                .as_ref()
                .map_err(|error| anyhow!("{error:#}"))?;
            if matches!(matcher.strictness, MatchStrictness::Smart)
                && let Some(literal) = required_literal(&matcher.node)
                && !tree.source().contains(literal)
            {
                return Ok(());
            }
            for node in tree.root().find_all(matcher) {
                let start = node.start_pos();
                findings.push(Finding {
                    path: Some(path.to_owned()),
                    line: Some(start.line() + 1),
                    column: Some(start.column(&node) + 1),
                    message: format!("matched {pattern}"),
                });
            }
            Ok(())
        };
        for (index, pattern) in rules {
            if interrupted() {
                return results;
            }
            let result = results.entry(index).or_insert_with(|| Ok(Vec::new()));
            if let Ok(findings) = result
                && let Err(error) = apply(index, pattern, findings)
            {
                *result = Err(error);
            }
        }
    }
    results
}

// Smart matching requires the exact text of named terminals. It can skip
// punctuation after a variadic capture, so unnamed tokens aren't reliable.
fn required_literal(node: &PatternNode) -> Option<&str> {
    match node {
        PatternNode::Terminal {
            is_named: true,
            text,
            ..
        } => Some(text),
        PatternNode::Internal { children, .. } => children.iter().find_map(required_literal),
        _ => None,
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

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install_interrupt_handler() -> Result<()> {
    ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::Relaxed))
        .context("install interrupt handler")
}

pub(crate) fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

#[cfg(unix)]
pub(crate) fn execute(workspace: &Workspace, invocation: &Invocation) -> Result<Vec<Finding>> {
    use std::io::{Read, Seek};
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use rustix::io::Errno;
    use rustix::process::{self, Pid, Signal};
    use wait_timeout::ChildExt;

    let program = invocation.program.display();
    let seconds = invocation.timeout.get();
    // Files avoid pipe backpressure and don't require every descendant to close its handles.
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    let mut command = workspace.command(invocation)?;
    command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    ensure!(!interrupted(), "interrupted");
    let mut child = command
        .spawn()
        .with_context(|| format!("run {program} in {}", invocation.cwd.display()))?;

    let group = Pid::from_child(&child);
    let timeout = Duration::from_secs(seconds.into());
    let start = Instant::now();
    let waited = loop {
        let remaining = timeout.saturating_sub(start.elapsed());
        if interrupted() || remaining.is_zero() {
            break Ok(None);
        }
        match child.wait_timeout(remaining.min(Duration::from_millis(50))) {
            Ok(None) => continue,
            outcome => break outcome,
        }
    };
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
    ensure!(!interrupted(), "interrupted");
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
pub(crate) fn execute(_: &Workspace, invocation: &Invocation) -> Result<Vec<Finding>> {
    Err(anyhow!(
        "running {} requires Unix process groups",
        invocation.program.display()
    ))
}
