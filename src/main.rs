mod engines;
mod git;
mod help;
mod init;
mod model;
mod plan;
mod snapshot;

use std::io::{self, Write};
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use clap::Parser;
use serde::Serialize;
use serde_json::json;

use model::{Finding, Requirement, Scope};
use plan::Job;
use snapshot::Workspace;

#[derive(Parser)]
#[command(
    name = "tipar",
    version,
    about = "Find project requirements and check changes against project rules",
    after_long_help = help::ROOT
)]
enum Cli {
    /// Set up Tipar in this repository.
    #[command(after_long_help = help::INIT)]
    Init {
        /// Install the pre-commit hook.
        #[arg(long)]
        hook: bool,
        /// Install the agent skill.
        #[arg(long)]
        skill: bool,
    },
    /// List working-tree rules. Commands require {files} or {dirs} arguments, or project = true.
    #[command(after_long_help = help::RULES)]
    Rules {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Show the project requirements for paths, or for changed paths by default.
    #[command(after_long_help = help::CONTEXT)]
    Context {
        /// Files, directories, or planned files, relative to the current directory.
        #[arg(value_name = "PATH", conflicts_with = "scope")]
        paths: Vec<String>,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Check changed paths in the working tree and summarize the results.
    #[command(after_long_help = help::CHECK)]
    Check {
        #[command(flatten)]
        scope: ScopeArgs,
        /// Show planned and skipped rules, selected paths, and commands without running checks.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
#[group(id = "scope", multiple = false)]
struct ScopeArgs {
    /// Use staged changes from the Git index.
    #[arg(long)]
    staged: bool,
    /// Cover the whole repository instead of only changes.
    #[arg(long)]
    all: bool,
    /// Use committed changes from the merge base with a local ref to HEAD.
    #[arg(long, value_name = "ref")]
    base: Option<String>,
}

impl ScopeArgs {
    fn resolve(&self) -> Result<Scope> {
        Ok(if self.staged {
            Scope::Staged
        } else if self.all {
            Scope::All
        } else if let Some(reference) = &self.base {
            git::base(reference)?
        } else {
            Scope::Worktree
        })
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            if matches!(
                cli,
                Cli::Rules { json: true }
                    | Cli::Context { json: true, .. }
                    | Cli::Check { json: true, .. }
            ) {
                println!("{}", json!({"error": format!("{error:#}")}));
            } else {
                eprintln!("tipar: {error:#}");
            }
            ExitCode::from(2)
        }
    }
}

fn run(cli: &Cli) -> Result<ExitCode> {
    let prefix = match cli {
        Cli::Context { paths, .. } if !paths.is_empty() => git::prefix()?,
        _ => String::new(),
    };
    std::env::set_current_dir(git::root()?)?;
    match *cli {
        Cli::Init { hook, skill } => init::run(hook, skill)?,
        Cli::Rules { json } => {
            let rules = plan::list_rules()?;
            if json {
                println!("{}", serde_json::to_string(&rules)?);
            } else {
                for rule in rules {
                    println!("[[rules]]\n{}", toml::to_string(&rule)?);
                }
            }
        }
        Cli::Context {
            ref paths,
            ref scope,
            json,
        } => context(&prefix, paths, scope, json)?,
        Cli::Check {
            ref scope,
            dry_run,
            json,
        } => return check(&scope.resolve()?, scope.base.as_deref(), dry_run, json),
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Serialize)]
struct ContextReport<'a> {
    scope: &'static str,
    requirements: &'a [Requirement],
}

fn context(prefix: &str, paths: &[String], scope: &ScopeArgs, json: bool) -> Result<()> {
    let scope = scope.resolve()?;
    let (label, files) = if !paths.is_empty() {
        ("paths", git::expand(prefix, paths)?)
    } else if scope == Scope::All {
        (scope.label(), Vec::new())
    } else {
        let changes = git::changes(&scope)?;
        (
            scope.label(),
            changes.into_iter().map(|change| change.path).collect(),
        )
    };
    let requirements = plan::requirements(&scope, &files)?;
    if json {
        let report = ContextReport {
            scope: label,
            requirements: &requirements,
        };
        println!("{}", serde_json::to_string(&report)?);
    } else if requirements.is_empty() {
        println!("No matching requirements.");
    } else {
        for (index, requirement) in requirements.iter().enumerate() {
            if index > 0 {
                println!();
            }
            println!("{}\n{}", requirement.id, requirement.description.trim_end());
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Diagnostic<'a> {
    id: &'a str,
    fix: Option<&'a str>,
    #[serde(flatten)]
    finding: Finding,
}

impl<'a> Diagnostic<'a> {
    fn error(id: &'a str, message: String) -> Self {
        Self {
            id,
            fix: None,
            finding: Finding {
                message,
                ..Finding::default()
            },
        }
    }
}

const NO_MATCH: &str = "no matching inputs";

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "status", content = "reason", rename_all = "lowercase")]
enum Status {
    Passed,
    Failed,
    Skipped(&'static str),
    Error,
    Planned,
}

#[derive(Serialize)]
struct RuleResult<'a> {
    id: &'a str,
    #[serde(flatten)]
    status: Status,
    selected: usize,
}

#[derive(Serialize)]
struct Report<'a> {
    scope: &'static str,
    dry_run: bool,
    jobs: Vec<&'a Job<'a>>,
    results: Vec<RuleResult<'a>>,
    diagnostics: Vec<Diagnostic<'a>>,
}

fn check(scope: &Scope, base: Option<&str>, dry_run: bool, json: bool) -> Result<ExitCode> {
    let rules = plan::load(scope)?;
    let changes = git::changes(scope)?;
    let mut jobs = plan::build(&rules, &changes, scope)?;
    if dry_run && !json {
        println!("Dry run\nScope: {}", scope.label());
        if let (Scope::Base { head, merge_base }, Some(reference)) = (scope, base) {
            println!("Changes from merge base {merge_base} with {reference} to HEAD {head}");
        }
    }

    let workspace = (!dry_run && jobs.iter().any(|job| job.invocation.is_some())).then(|| {
        engines::install_interrupt_handler().and_then(|()| Workspace::prepare(scope, &mut jobs))
    });
    if engines::interrupted() {
        return Ok(ExitCode::from(130));
    }
    let mut builtins = if dry_run {
        Default::default()
    } else {
        engines::builtins(scope, &jobs)
    };

    let mut results = Vec::new();
    let mut diagnostics = Vec::new();
    let (mut passed, mut failed, mut skipped, mut errors) = (0, 0, 0, 0);
    let mut stopped = false;
    for (index, job) in jobs.iter_mut().enumerate() {
        if engines::interrupted() {
            return Ok(ExitCode::from(130));
        }
        let id = job.rule.id.as_str();
        let status = if job.files.is_empty() {
            Status::Skipped(if job.only_deleted {
                "only deletions"
            } else {
                NO_MATCH
            })
        } else if stopped {
            Status::Skipped("workspace verification failed")
        } else if let Some(message) = job.error.take() {
            diagnostics.push(Diagnostic::error(id, message));
            Status::Error
        } else if dry_run {
            Status::Planned
        } else {
            let mut verification = Ok(());
            let outcome = match (&job.invocation, &workspace) {
                (Some(invocation), Some(Ok(workspace))) => {
                    let outcome = engines::execute(workspace, invocation);
                    if engines::interrupted() {
                        return Ok(ExitCode::from(130));
                    }
                    verification = workspace.verify(scope);
                    outcome
                }
                (Some(_), Some(Err(error))) => {
                    Err(anyhow!("shared workspace setup failed: {error:#}"))
                }
                (Some(_), None) => Err(anyhow!("missing command workspace")),
                (None, _) => builtins
                    .remove(&index)
                    .unwrap_or_else(|| Err(anyhow!("missing built-in check result"))),
            };
            let status = match outcome {
                Ok(findings) if findings.is_empty() => Status::Passed,
                Ok(findings) => {
                    diagnostics.extend(findings.into_iter().map(|finding| Diagnostic {
                        id,
                        fix: job.rule.fix.as_deref(),
                        finding,
                    }));
                    Status::Failed
                }
                Err(error) => {
                    diagnostics.push(Diagnostic::error(id, format!("{error:#}")));
                    Status::Error
                }
            };
            if let Err(error) = verification {
                diagnostics.push(Diagnostic::error(id, format!("{error:#}")));
                stopped = true;
                Status::Error
            } else {
                status
            }
        };

        match status {
            Status::Passed => passed += 1,
            Status::Failed => failed += 1,
            Status::Skipped(_) => skipped += 1,
            Status::Error => errors += 1,
            Status::Planned => {}
        }
        if json {
            results.push(RuleResult {
                id,
                status,
                selected: job.files.len(),
            });
        } else {
            print_result(job, status, dry_run, &diagnostics)?;
            diagnostics.clear();
        }
    }
    if engines::interrupted() {
        return Ok(ExitCode::from(130));
    }

    if json {
        let report = Report {
            scope: scope.label(),
            dry_run,
            jobs: jobs.iter().filter(|job| !job.files.is_empty()).collect(),
            results,
            diagnostics,
        };
        let mut stdout = io::stdout().lock();
        serde_json::to_writer(&mut stdout, &report)?;
        writeln!(stdout)?;
    } else if jobs.is_empty() {
        println!("No rules configured.");
    } else if !dry_run {
        let suffix = if errors == 1 { "" } else { "s" };
        println!("{passed} passed, {failed} failed, {skipped} skipped, {errors} error{suffix}");
    }

    Ok(if errors > 0 {
        ExitCode::from(2)
    } else if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn print_result(
    job: &Job<'_>,
    status: Status,
    dry_run: bool,
    diagnostics: &[Diagnostic<'_>],
) -> io::Result<()> {
    let label = match status {
        Status::Passed => return Ok(()),
        Status::Skipped(NO_MATCH) if !dry_run => return Ok(()),
        Status::Skipped(reason) => {
            println!("skipped {}: {reason}", job.rule.id);
            return io::stdout().flush();
        }
        Status::Planned => "planned",
        Status::Failed => "failed",
        Status::Error => "error",
    };
    if dry_run {
        print_plan(job, label);
    }
    for diagnostic in diagnostics {
        if !dry_run {
            print!("{label:<7} ");
        }
        let finding = &diagnostic.finding;
        if let Some(path) = &finding.path {
            print!("{path}");
            if let (Some(line), Some(column)) = (finding.line, finding.column) {
                print!(":{line}:{column}");
            }
            print!(": ");
        }
        println!("{}: {}", diagnostic.id, finding.message);
    }
    if let Some(fix) = diagnostics.first().and_then(|d| d.fix) {
        println!("  Fix: {fix}");
    }
    io::stdout().flush()
}

fn print_plan(job: &Job<'_>, label: &str) {
    print!("{label:<7} {}: ", job.rule.id);
    let selected = job.files.len();
    let paths = if selected == 1 { "path" } else { "paths" };
    if job.invocation.as_ref().is_some_and(|cmd| cmd.project) {
        println!("project check triggered by {selected} {paths}");
    } else {
        println!("{selected} {paths} selected");
    }
    println!("  paths: {}", job.files.join(", "));
    if let Some(cmd) = &job.invocation {
        println!("  cwd: {}", cmd.cwd.display());
        print!("  {}", cmd.program.display());
        for arg in &cmd.args {
            print!(" {arg:?}");
        }
        println!();
    }
}
