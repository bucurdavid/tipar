use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Command;

const HOOK: &str = ".git/hooks/pre-commit";
const SKILL: &str = ".agents/skills/tipar/SKILL.md";

fn regular_file(path: &str) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("cannot inspect {path}")),
    }
}

fn detect_eslint() -> Result<bool> {
    for name in [
        "eslint.config.js",
        "eslint.config.mjs",
        "eslint.config.cjs",
        "eslint.config.ts",
        "eslint.config.mts",
        "eslint.config.cts",
        ".eslintrc",
        ".eslintrc.js",
        ".eslintrc.cjs",
        ".eslintrc.yaml",
        ".eslintrc.yml",
        ".eslintrc.json",
    ] {
        if regular_file(name)? {
            return Ok(true);
        }
    }
    if regular_file("package.json")? {
        let data = fs::read("package.json")?;
        if let Ok(pkg) = serde_json::from_slice::<serde_json::Value>(&data) {
            return Ok(pkg
                .get("eslintConfig")
                .is_some_and(serde_json::Value::is_object));
        }
    }
    Ok(false)
}

fn starter() -> Result<String> {
    let mut rules = String::from(
        r#"[[rules]]
id = "no-env"
kind = "forbid"
paths = ["**/.env"]
fix = "Keep .env local. Remove it from the index and add it to .gitignore."
"#,
    );
    let mut tools = Vec::new();
    if detect_eslint()? {
        tools.push("ESLint");
        rules.push_str(
            r#"
[[rules]]
id = "eslint"
kind = "eslint"
paths = ["**/*.{js,jsx,mjs,cjs,ts,tsx,mts,cts}"]
fix = "Fix the ESLint diagnostics in the changed files."
"#,
        );
    }
    if regular_file("tsconfig.json")? {
        tools.push("TypeScript");
        rules.push_str(
            r#"
[[rules]]
id = "tsc"
kind = "tsc"
paths = ["**/*.{ts,tsx,mts,cts}", "tsconfig.json"]
fix = "Resolve the type errors reported by tsc."
"#,
        );
    }
    if regular_file("go.mod")? {
        tools.push("Go");
        rules.push_str(
            r#"
[[rules]]
id = "go-vet"
kind = "go-vet"
paths = ["**/*.go"]
fix = "Fix the go vet diagnostics in the affected packages."
"#,
        );
    }
    if tools.is_empty() {
        println!("No ESLint, TypeScript, or Go configuration found at the repository root.");
    } else {
        println!("Detected: {}", tools.join(", "));
    }
    Ok(rules)
}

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
    let rules = starter()?;
    if regular_file("tipar.toml")? {
        println!("Kept the existing tipar.toml.");
    } else {
        install("tipar.toml", &rules)?;
        println!("Created tipar.toml.");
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
        for parent in [".agents", ".agents/skills", ".agents/skills/tipar"] {
            directory(parent)?;
        }
        if regular_file(SKILL)? {
            println!("Kept the existing {SKILL}.");
        } else {
            install(SKILL, include_str!("../SKILL.md"))?;
            println!("Installed {SKILL}.");
        }
    }
    println!("Review tipar.toml, then run `tipar check --plan` before `tipar check`.");
    if !hook {
        println!("Run `tipar init --hook` to check staged files before each commit.");
    }
    println!("Stage tipar.toml before using the pre-commit hook.");
    if !skill {
        println!("Run `tipar init --skill` to install Tipar instructions for coding agents.");
    }
    Ok(())
}
