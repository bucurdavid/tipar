mod engines;
mod git;
mod init;
mod model;
mod plan;
mod snapshot;

use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use serde::Serialize;
use serde_json::json;

use model::{Finding, Scope};
use plan::Job;
use snapshot::Workspace;

#[derive(Parser)]
#[command(
    name = "tipar",
    version,
    about = "Check changed files against project rules"
)]
enum Cli {
    /// Set up Tipar in this repository.
    Init {
        /// Install the pre-commit hook.
        #[arg(long)]
        hook: bool,
        /// Install the agent skill.
        #[arg(long)]
        skill: bool,
    },
    /// List working-tree rules. Commands require {files} or {dirs} arguments, or project = true.
    Rules {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Report each rule's result for changed paths in the working tree.
    Check {
        /// Check the Git index. Commands use a temporary checkout if there are unstaged edits.
        #[arg(long, conflicts_with = "all")]
        staged: bool,
        /// Check all files instead.
        #[arg(long)]
        all: bool,
        /// Check committed changes from the merge base with a local ref to HEAD.
        #[arg(long, value_name = "ref", conflicts_with_all = ["staged", "all"])]
        base: Option<String>,
        /// Show planned and skipped rules, selected paths, and commands without running checks.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            if matches!(
                cli,
                Cli::Rules { json: true } | Cli::Check { json: true, .. }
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
    std::env::set_current_dir(git::root()?)?;
    match *cli {
        Cli::Init { hook, skill } => init::run(hook, skill)?,
        Cli::Rules { json } => {
            let rules = plan::rules(&Scope::Worktree)?;
            if json {
                println!("{}", serde_json::to_string(&rules)?);
            } else {
                for rule in rules {
                    println!("[[rules]]\n{}", toml::to_string(&rule)?);
                }
            }
        }
        Cli::Check {
            staged,
            all,
            ref base,
            dry_run,
            json,
        } => {
            let scope = if staged {
                Scope::Staged
            } else if all {
                Scope::All
            } else if let Some(reference) = base {
                git::base(reference)?
            } else {
                Scope::Worktree
            };
            return check(&scope, base.as_deref(), dry_run, json);
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Serialize)]
struct Diagnostic<'a> {
    id: &'a str,
    fix: Option<&'a str>,
    #[serde(flatten)]
    finding: Finding,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Passed,
    Failed,
    Skipped,
    Error,
    Planned,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Error => "error",
            Self::Planned => "planned",
        }
    }
}

#[derive(Serialize)]
struct RuleResult<'a> {
    id: &'a str,
    status: Status,
    selected: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

fn check(scope: &Scope, base: Option<&str>, dry_run: bool, json: bool) -> Result<ExitCode> {
    let rules = plan::rules(scope)?;
    let jobs = plan::build(&rules, &git::changes(scope)?, scope)?;
    let selected: Vec<_> = jobs.iter().filter(|job| !job.files.is_empty()).collect();
    let workspace = (!dry_run && !selected.is_empty()).then(|| {
        let commands: Vec<_> = selected
            .iter()
            .filter_map(|job| job.invocation.as_ref())
            .collect();
        Workspace::prepare(scope, &commands)
    });

    let mut results = Vec::new();
    let mut diagnostics = Vec::new();
    let mut stopped = false;
    for job in &jobs {
        let id = job.rule.id.as_str();
        let mut report = |finding| {
            diagnostics.push(Diagnostic {
                id,
                fix: job.rule.fix.as_deref(),
                finding,
            })
        };
        let (status, reason) = match &workspace {
            _ if job.files.is_empty() => (Status::Skipped, Some("no matching inputs")),
            None => (Status::Planned, None),
            Some(Err(_)) if job.invocation.is_none() => {
                (Status::Skipped, Some("shared workspace setup failed"))
            }
            Some(Err(error)) => {
                report(Finding {
                    message: format!("shared workspace setup failed: {error:#}"),
                    ..Finding::default()
                });
                (Status::Error, None)
            }
            Some(Ok(_)) if stopped => (Status::Skipped, Some("workspace verification failed")),
            Some(Ok(workspace)) => {
                let mut status = match engines::run(
                    &job.rule.check,
                    &job.files,
                    scope,
                    job.invocation.as_ref(),
                    workspace,
                ) {
                    Ok(findings) if findings.is_empty() => Status::Passed,
                    Ok(findings) => {
                        findings.into_iter().for_each(&mut report);
                        Status::Failed
                    }
                    Err(error) => {
                        report(Finding {
                            message: format!("{error:#}"),
                            ..Finding::default()
                        });
                        Status::Error
                    }
                };
                if job.invocation.is_some()
                    && let Err(error) = workspace.verify(scope)
                {
                    report(Finding {
                        message: format!("{error:#}"),
                        ..Finding::default()
                    });
                    status = Status::Error;
                    stopped = true;
                }
                (status, None)
            }
        };
        results.push(RuleResult {
            id,
            status,
            selected: job.files.len(),
            reason,
        });
    }

    if json {
        println!(
            "{}",
            json!({
                "scope": scope.label(), "dry_run": dry_run, "jobs": selected,
                "results": results, "diagnostics": diagnostics
            })
        );
    } else {
        if dry_run {
            println!("Dry run\nScope: {}", scope.label());
            if let (Scope::Base { head, merge_base }, Some(reference)) = (scope, base) {
                println!("Changes from merge base {merge_base} with {reference} to HEAD {head}");
            }
        }
        if jobs.is_empty() {
            println!("No rules configured.");
        }
        for (job, result) in jobs.iter().zip(&results) {
            print_result(job, result);
        }
        for diagnostic in &diagnostics {
            print_diagnostic(diagnostic);
        }
    }

    Ok(if results.iter().any(|r| r.status == Status::Error) {
        ExitCode::from(2)
    } else if results.iter().any(|r| r.status == Status::Failed) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn print_result(job: &Job<'_>, result: &RuleResult<'_>) {
    print!("{:<7} {}: ", result.status.label(), result.id);
    if let Some(reason) = result.reason {
        println!("{reason}");
        return;
    }
    let paths = if result.selected == 1 {
        "path"
    } else {
        "paths"
    };
    if job.invocation.as_ref().is_some_and(|cmd| cmd.project) {
        println!("project check triggered by {} {paths}", result.selected);
    } else {
        println!("{} {paths} selected", result.selected);
    }
    if result.status == Status::Planned {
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
}

fn print_diagnostic(diagnostic: &Diagnostic<'_>) {
    let finding = &diagnostic.finding;
    if let Some(path) = &finding.path {
        print!("{path}");
        if let (Some(line), Some(column)) = (finding.line, finding.column) {
            print!(":{line}:{column}");
        }
        print!(": ");
    }
    println!("{}: {}", diagnostic.id, finding.message);
    if let Some(fix) = diagnostic.fix {
        println!("  Fix: {fix}");
    }
}
