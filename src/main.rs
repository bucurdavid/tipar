mod engines;
mod git;
mod init;
mod model;
mod plan;

use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use serde::Serialize;
use serde_json::json;

use model::{Finding, Scope};
use plan::Job;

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
    /// List the rules in the working tree.
    Rules {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Check changed files in the working tree.
    Check {
        /// Check the staged snapshot instead.
        #[arg(long, conflicts_with = "all")]
        staged: bool,
        /// Check all files instead.
        #[arg(long)]
        all: bool,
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
            let rules = plan::rules(Scope::Worktree)?;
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
            dry_run,
            json,
        } => {
            let scope = if staged {
                Scope::Staged
            } else if all {
                Scope::All
            } else {
                Scope::Worktree
            };
            return check(scope, dry_run, json);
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

fn check(scope: Scope, dry_run: bool, json: bool) -> Result<ExitCode> {
    let rules = plan::rules(scope)?;
    let jobs = plan::build(&rules, &git::changes(scope)?, scope)?;
    let mut diagnostics = Vec::new();
    let mut runtime_error = false;
    if !dry_run {
        if scope == Scope::Staged && jobs.iter().any(|job| job.invocation.is_some()) {
            git::require_clean_worktree()?;
        }
        for job in &jobs {
            let findings =
                match engines::run(&job.rule.check, &job.files, scope, job.invocation.as_ref()) {
                    Ok(findings) => findings,
                    Err(error) => {
                        runtime_error = true;
                        vec![Finding {
                            message: format!("{error:#}"),
                            ..Finding::default()
                        }]
                    }
                };
            if scope == Scope::Staged && job.invocation.is_some() {
                git::require_clean_worktree().with_context(|| {
                    format!("{} changed the worktree during a staged check", job.rule.id)
                })?;
            }
            diagnostics.extend(findings.into_iter().map(|finding| Diagnostic {
                id: &job.rule.id,
                fix: job.rule.fix.as_deref(),
                finding,
            }));
        }
    }

    if json {
        println!(
            "{}",
            json!({"scope": scope, "jobs": jobs, "diagnostics": diagnostics})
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

fn print_plan(scope: Scope, jobs: &[Job<'_>]) {
    println!(
        "Scope: {}",
        match scope {
            Scope::Worktree => "worktree",
            Scope::Staged => "staged",
            Scope::All => "all",
        }
    );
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
