use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Command;

const HOOK: &str = ".git/hooks/pre-commit";
const SKILL_FILES: [(&str, &str); 2] = [
    (
        ".agents/skills/tipar/references/booking-platform.toml",
        include_str!("../skills/tipar/references/booking-platform.toml"),
    ),
    (
        ".agents/skills/tipar/SKILL.md",
        include_str!("../skills/tipar/SKILL.md"),
    ),
];

fn regular_file(path: &str) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("cannot inspect {path}")),
    }
}

const STARTER: &str = r#"# Set paths relative to the Git root. Uncomment and edit what you need.

# Rules run in `tipar check`. See `tipar help rules`.
# For a project-wide command, replace the args line with project = true.
# [[rules]]
# id = "check"
# paths = ["**/*"]
# program = "your-command"
# args = ["{files}"] # Use "{dirs}" for directories.

# Requirements appear in `tipar context`. See `tipar help context`.
# [[requirements]]
# id = "decision"
# paths = ["src/**/*"]
# description = "State the decision and the reason for it."
"#;

fn check_hook_location() -> Result<()> {
    ensure!(
        fs::symlink_metadata(".git")?.is_dir()
            && !Path::new(".git/worktrees").try_exists()?
            && !Path::new(".git/commondir").try_exists()?,
        "refusing to install a hook in a linked or shared Git directory"
    );
    let dirs = Command::new("git")
        .args(["rev-parse", "--git-dir", "--git-common-dir"])
        .output()?;
    ensure!(
        dirs.status.success() && dirs.stdout == b".git\n.git\n",
        "cannot verify that .git is the local, unshared Git directory"
    );
    let config = Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .output()?;
    match config.status.code() {
        Some(1) => Ok(()),
        Some(0) => {
            bail!("core.hooksPath is set. Add `tipar check --staged` to your hook manually.")
        }
        _ => bail!(
            "cannot check core.hooksPath: {}",
            String::from_utf8_lossy(&config.stderr).trim_end()
        ),
    }
}

fn directory(path: &str) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            ensure!(
                fs::symlink_metadata(path)?.is_dir(),
                "expected a directory, not a file or symlink: {path}"
            );
            Ok(())
        }
        Err(error) => Err(error).with_context(|| format!("cannot create {path}")),
    }
}

fn install(path: &str, content: &str) -> Result<File> {
    let mut file = File::create_new(path)
        .with_context(|| format!("cannot create {path}. Tipar never replaces existing files"))?;
    file.write_all(content.as_bytes())
        .with_context(|| format!("cannot write {path}"))?;
    Ok(file)
}

pub fn run(hook: bool, skill: bool) -> Result<()> {
    if hook {
        check_hook_location()?;
    }
    if regular_file("tipar.toml")? {
        println!("Kept the existing tipar.toml.");
    } else {
        install("tipar.toml", STARTER)?;
        println!("Created tipar.toml. Uncomment and edit the examples you need.");
    }
    if hook {
        directory(".git/hooks")?;
        if regular_file(HOOK)? {
            println!(
                "Kept the existing {HOOK}. Verify that it runs `tipar check --staged` or add the command manually."
            );
        } else {
            let file = install(HOOK, "#!/bin/sh\nexec tipar check --staged\n")?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
            println!("Installed {HOOK}. Make sure Git can find tipar on PATH.");
        }
    }
    if skill {
        for parent in [
            ".agents",
            ".agents/skills",
            ".agents/skills/tipar",
            ".agents/skills/tipar/references",
        ] {
            directory(parent)?;
        }
        for (path, content) in SKILL_FILES {
            if regular_file(path)? {
                println!("Kept the existing {path}.");
            } else {
                install(path, content)?;
                println!("Installed {path}.");
            }
        }
    }
    println!("Review tipar.toml, then run `tipar check`.");
    if !hook {
        println!("Run `tipar init --hook` to check staged files before each commit.");
    }
    println!("Stage tipar.toml before using the pre-commit hook.");
    if !skill {
        println!("Run `tipar init --skill` to install Tipar instructions for coding agents.");
    }
    Ok(())
}
