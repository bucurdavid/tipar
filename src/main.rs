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
    /// List working-tree rules, including exclusions and command timeouts.
    Rules {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Check changed files in the working tree.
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
        /// Preview matching checks, files, and commands without running checks.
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
            return check(&scope, dry_run, json);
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

fn check(scope: &Scope, dry_run: bool, json: bool) -> Result<ExitCode> {
    let rules = plan::rules(scope)?;
    let jobs = plan::build(&rules, &git::changes(scope)?, scope)?;
    let mut diagnostics = Vec::new();
    let mut runtime_error = false;
    if !dry_run {
        let commands: Vec<_> = jobs
            .iter()
            .filter_map(|job| job.invocation.as_ref())
            .collect();
        let workspace = Workspace::prepare(scope, &commands)?;
        for job in &jobs {
            let findings = match engines::run(
                &job.rule.check,
                &job.files,
                scope,
                job.invocation.as_ref(),
                &workspace,
            ) {
                Ok(findings) => findings,
                Err(error) => {
                    runtime_error = true;
                    vec![Finding {
                        message: format!("{error:#}"),
                        ..Finding::default()
                    }]
                }
            };
            let diagnostic = |finding| Diagnostic {
                id: &job.rule.id,
                fix: job.rule.fix.as_deref(),
                finding,
            };
            diagnostics.extend(findings.into_iter().map(diagnostic));
            if job.invocation.is_some()
                && let Err(error) = workspace.verify(scope)
            {
                runtime_error = true;
                diagnostics.push(diagnostic(Finding {
                    message: format!("{error:#}"),
                    ..Finding::default()
                }));
                break;
            }
        }
    }

    if json {
        println!(
            "{}",
            json!({"scope": scope.label(), "jobs": jobs, "diagnostics": diagnostics})
        );
    } else if dry_run {
        print_plan(scope, &jobs);
    } else if jobs.is_empty() {
        println!("No checks matched.");
    } else if diagnostics.is_empty() {
        println!("Checks passed: {}", jobs.len());
    } else {
        for diagnostic in &diagnostics {
            print_diagnostic(diagnostic);
        }
    }

    Ok(if runtime_error {
        ExitCode::from(2)
    } else if diagnostics.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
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

fn print_plan(scope: &Scope, jobs: &[Job<'_>]) {
    println!("Scope: {}", scope.label());
    if let Scope::Base { head, merge_base } = scope {
        println!("Changes from merge base {merge_base} to HEAD {head}");
    }
    if jobs.is_empty() {
        println!("No checks matched.");
    }
    for job in jobs {
        println!("{}: {}", job.rule.id, job.files.join(", "));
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
