use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const TIPAR: &str = env!("CARGO_BIN_EXE_tipar");

struct Repo(TempDir);

impl Repo {
    fn new() -> Self {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        let repo = Self(TempDir::new_in(target).unwrap());
        repo.git(&["init", "-q", "--template="]);
        repo
    }

    fn command(&self, program: &str) -> Command {
        let bin = Path::new(TIPAR).parent().unwrap();
        let mut command = Command::new(program);
        command
            .current_dir(self.0.path())
            .env_clear()
            .env("HOME", self.0.path())
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    fn output(&self, program: &str, args: &[&str], status: i32) -> Output {
        let output = self.command(program).args(args).output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(status),
            "{program} {args:?}: {output:?}"
        );
        output
    }

    fn run(&self, program: &str, args: &[&str], status: i32) -> String {
        String::from_utf8(self.output(program, args, status).stdout).unwrap()
    }

    fn git(&self, args: &[&str]) {
        self.run("git", args, 0);
    }

    fn tipar(&self, args: &[&str], status: i32) -> String {
        self.run(TIPAR, args, status)
    }

    fn check(&self, flags: &[&str], status: i32) -> Value {
        let mut args = vec!["check", "--json"];
        args.extend_from_slice(flags);
        let text = self.tipar(&args, status);
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
    }

    fn context(&self, args: &[&str], status: i32) -> Value {
        self.context_in("", args, status)
    }

    fn context_in(&self, dir: &str, args: &[&str], status: i32) -> Value {
        let output = self
            .command(TIPAR)
            .current_dir(self.0.path().join(dir))
            .args(["context", "--json"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(status),
            "context {args:?} in {dir:?}: {output:?}"
        );
        serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|e| panic!("{e}: context {args:?} in {dir:?}: {output:?}"))
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ]);
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.path().join(name)).unwrap()
    }
}

/// A valid requirement. `paths` is a TOML array.
fn requirement(id: &str, paths: &str) -> String {
    format!("[[requirements]]\nid = '{id}'\npaths = {paths}\ndescription = 'About {id}'\n")
}

fn ids(context: &Value) -> Vec<&str> {
    context["requirements"]
        .as_array()
        .unwrap_or_else(|| panic!("no requirements: {context}"))
        .iter()
        .map(|requirement| requirement["id"].as_str().unwrap())
        .collect()
}

#[test]
fn init_installs_only_requested_files_and_preserves_edits() {
    let repo = Repo::new();
    let hook = ".git/hooks/pre-commit";
    let skill = ".agents/skills/tipar/SKILL.md";
    let example = ".agents/skills/tipar/references/booking-platform.toml";
    repo.tipar(&["init"], 0);
    assert!(!repo.0.path().join(hook).exists());
    assert!(!repo.0.path().join(skill).exists());
    assert!(!repo.0.path().join(example).exists());
    assert!(repo.read("tipar.toml").contains("# [[rules]]"));
    assert!(repo.read("tipar.toml").contains("# [[requirements]]"));
    assert!(ids(&repo.context(&["--all"], 0)).is_empty());
    assert_eq!(repo.tipar(&["rules"], 0), "");
    assert_eq!(repo.check(&[], 0)["jobs"], json!([]));
    assert_eq!(repo.check(&[], 0)["results"], json!([]));
    assert_eq!(repo.tipar(&["check"], 0), "No rules configured.\n");

    repo.write("tipar.toml", "# custom rules\n");
    let init = ["init", "--hook", "--skill"];
    repo.tipar(&init, 0);
    assert_eq!(repo.read("tipar.toml"), "# custom rules\n");
    assert!(repo.read(skill).contains("name: tipar"));
    assert!(ids(&repo.context(&["--all"], 0)).is_empty());
    assert_eq!(repo.tipar(&["rules"], 0), "");
    assert!(repo.read(hook).contains("--staged"));

    repo.write(hook, "# custom hook\n");
    repo.write(skill, "Custom skill\n");
    repo.write(example, "# custom example\n");
    repo.tipar(&init, 0);
    assert_eq!(repo.read(hook), "# custom hook\n");
    assert_eq!(repo.read(skill), "Custom skill\n");
    assert_eq!(repo.read(example), "# custom example\n");
}

#[test]
fn bundled_skill_matches_the_skills_sh_directory() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !root.join("SKILL.md").exists(),
        "a root SKILL.md makes skills.sh install the entire repository"
    );

    let repo = Repo::new();
    repo.tipar(&["init", "--skill"], 0);
    let source = root.join("skills/tipar");
    for file in ["SKILL.md", "references/booking-platform.toml"] {
        assert_eq!(
            repo.read(&format!(".agents/skills/tipar/{file}")),
            fs::read_to_string(source.join(file)).unwrap()
        );
    }
    assert!(
        repo.read(".agents/skills/tipar/SKILL.md")
            .contains("](references/booking-platform.toml)")
    );
}

#[cfg(unix)]
#[test]
fn init_rejects_a_symlink_in_place_of_skill_references() {
    let repo = Repo::new();
    let skill = repo.0.path().join(".agents/skills/tipar");
    fs::create_dir_all(&skill).unwrap();
    let outside = TempDir::new().unwrap();
    std::os::unix::fs::symlink(outside.path(), skill.join("references")).unwrap();

    repo.tipar(&["init", "--skill"], 2);
    assert!(!skill.join("SKILL.md").exists());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn hook_reads_config_and_includes_from_the_index() {
    let repo = Repo::new();
    repo.tipar(&["init", "--hook"], 0);
    repo.write("tipar.toml", "include = ['policy.toml']");
    repo.write(
        "policy.toml",
        r#"
[[rules]]
id = "no-dumps"
kind = "forbid"
paths = ["**/*.dump"]
fix = "Remove the dump"
"#,
    );
    repo.write("a.dump", "");
    repo.git(&["add", "."]);
    repo.write("tipar.toml", "invalid toml");
    repo.write("policy.toml", "");
    fs::remove_file(repo.0.path().join("a.dump")).unwrap();
    let staged = repo.check(&["--staged"], 1);
    assert_eq!(staged["scope"], "staged");
    let finding = &staged["diagnostics"][0];
    assert_eq!(finding["id"], "no-dumps");
    assert_eq!(finding["fix"], "Remove the dump");
    assert_eq!(finding["path"], "a.dump");
    repo.run("git", &["hook", "run", "pre-commit"], 1);
    repo.git(&["add", "a.dump"]);
    repo.git(&["hook", "run", "pre-commit"]);
}

#[test]
fn base_requires_a_ref_and_conflicts_with_other_scopes() {
    let repo = Repo::new();
    repo.write("tipar.toml", "");
    let result = repo.check(&["--base", "missing..ref"], 2);
    assert!(result["error"].is_string(), "{result}");
    repo.tipar(&["check", "--base"], 2);
    for scope in ["--all", "--staged"] {
        let output = repo.output(TIPAR, &["check", "--base", "HEAD", scope], 2);
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("--base") && error.contains(scope), "{error}");
    }
}

#[test]
fn base_uses_the_merge_base_and_reads_only_committed_inputs() {
    let repo = Repo::new();
    repo.git(&["config", "user.name", "Fixture"]);
    repo.git(&["config", "user.email", "fixture@example.invalid"]);
    let commit = |message: &str| {
        repo.git(&["add", "."]);
        repo.git(&["commit", "-qm", message]);
    };
    repo.write("tipar.toml", "include = ['policy.toml']\n");
    repo.write(
        "policy.toml",
        r#"
[[rules]]
id = "clock"
paths = ["**/*.ts"]
exclude = ["generated/**"]
pattern = "Date.now()"

[[rules]]
id = "read"
paths = ["timer.ts"]
program = "sh"
args = ["check.sh", "{files}"]
"#,
    );
    repo.write(
        "check.sh",
        "grep -qF 'Date.now()' \"$1\" && test ! -e local.txt\n",
    );
    repo.write("other.ts", "Date.now();\n");
    commit("common ancestor");
    repo.git(&["branch", "topic"]);
    repo.write("other.ts", "clock();\n");
    commit("base branch change");
    repo.git(&["branch", "upstream"]);
    repo.git(&["switch", "-q", "topic"]);
    repo.write("timer.ts", "Date.now();\n");
    repo.write("generated/file.ts", "Date.now();\n");
    commit("topic branch change");

    repo.write("timer.ts", "clock();\n");
    repo.write("policy.toml", "invalid toml");
    repo.git(&["add", "."]);
    repo.write("tipar.toml", "invalid toml");
    repo.write("check.sh", "exit 1\n");
    repo.write("local.txt", "untracked");
    let result = repo.check(&["--base", "upstream"], 1);
    let preview = repo.tipar(&["check", "--base", "upstream", "--dry-run"], 0);
    assert!(preview.contains("Scope: base") && preview.contains("upstream"));
    assert_eq!(result["results"][0]["status"], "failed");
    assert_eq!(result["results"][1]["status"], "passed");
    assert_eq!(result["scope"], "base");
    assert_eq!(result["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(result["jobs"][0]["files"], json!(["timer.ts"]));
    assert_eq!(result["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(result["diagnostics"][0]["id"], "clock");
    assert_eq!(repo.read("timer.ts"), "clock();\n");
    assert_eq!(repo.read("local.txt"), "untracked");
    assert_eq!(
        repo.run("git", &["show", ":policy.toml"], 0),
        "invalid toml"
    );
}

#[test]
fn staged_command_uses_the_clean_worktree_but_refuses_hidden_edits() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "record"
kind = "command"
paths = ["**/*.ts"]
program = "sh"
args = ["record.sh", "{files}"]
fix = "Check files"
"#,
    );
    repo.write(".gitignore", "/log\n");
    repo.write(
        "record.sh",
        "test ! -e untracked.txt && echo \"$1\" >> log\n",
    );
    repo.write("app.ts", "");
    repo.git(&["add", "."]);
    repo.write("untracked.txt", "");
    repo.check(&["--staged"], 0);
    assert!(!repo.0.path().join("log").exists());

    fs::remove_file(repo.0.path().join("untracked.txt")).unwrap();
    for flag in ["assume-unchanged", "skip-worktree"] {
        repo.git(&["update-index", &format!("--{flag}"), "app.ts"]);
        repo.write("app.ts", flag);
        repo.check(&["--staged"], 2);
        assert!(!repo.0.path().join("log").exists());
        repo.git(&["update-index", &format!("--no-{flag}"), "app.ts"]);
        repo.git(&["add", "app.ts"]);
    }
    repo.check(&["--staged"], 0);
    assert_eq!(repo.read("log"), "./app.ts\n");
}

#[test]
fn staged_command_shares_only_the_named_binary_and_explicit_dependencies() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "lint"
paths = ["web/**/*.ts"]
cwd = "web"
program = "./node_modules/.bin/lint"
args = ["{files}"]
"#,
    );
    repo.write(".gitignore", "web/node_modules/\nweb/.env\nweb/.tools/\n");
    repo.write("web/app.ts", "staged");
    repo.git(&["add", "."]);
    repo.write("web/app.ts", "unstaged");
    repo.write("web/extra.ts", "");
    repo.write("web/.env", "");
    repo.write("web/.tools/secrets", "private");
    repo.write("web/node_modules/config", "dependency");
    let rule = repo.read("tipar.toml");
    repo.write(
        "tipar.toml",
        &rule.replace("./node_modules/.bin/lint", "./.tools/bin/lint"),
    );
    repo.git(&["add", "tipar.toml"]);
    repo.write(
        "web/.tools/bin/lint",
        "#!/bin/sh\ntest ! -e .tools/secrets && test ! -e node_modules\n",
    );
    repo.run("chmod", &["+x", "web/.tools/bin/lint"], 0);
    repo.check(&["--staged"], 0);
    repo.write(
        "tipar.toml",
        &format!("{rule}dependencies = ['web/node_modules']\n"),
    );
    repo.git(&["add", "tipar.toml"]);
    let tool = "web/node_modules/.bin/lint";
    repo.write(
        tool,
        r#"#!/bin/sh
set -e
test "$#" = 1
test "$1" = ./app.ts
test ! -e extra.ts
test ! -e .env
cat "$1" node_modules/config > "$HOME/observed"
"#,
    );
    repo.run("chmod", &["+x", tool], 0);
    repo.check(&["--staged"], 0);
    assert_eq!(repo.read("observed"), "stageddependency");
    assert_eq!(repo.read("web/app.ts"), "unstaged");
}

#[test]
fn temporary_checkout_does_not_run_git_filters() {
    let repo = Repo::new();
    repo.write(".gitattributes", "input filter=probe\n");
    repo.write("input", "original\n");
    repo.write(
        "tipar.toml",
        "[[rules]]\nid='read'\npaths=['input']\nprogram='cat'\nargs=['{files}']\n",
    );
    repo.git(&["add", "."]);
    for key in ["filter.probe.clean", "filter.probe.smudge"] {
        repo.git(&["config", key, "touch \"$HOME/ran-filter\"; cat"]);
    }
    repo.write("input", "changed\n");
    repo.check(&["--staged"], 0);
    assert!(!repo.0.path().join("ran-filter").exists());
}

#[test]
fn staged_check_stops_when_a_command_rewrites_source() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "rewrite"
kind = "command"
paths = ["src/app.ts"]
program = "sh"
args = ["rewrite.sh", "{files}"]
fix = "Format the source"

[[rules]]
id = "verify"
kind = "command"
paths = ["src/app.ts"]
program = "sh"
args = ["verify.sh", "{files}"]
fix = "Check formatting"

[[rules]]
id = "absent"
kind = "forbid"
paths = ["absent"]
"#,
    );
    repo.write("src/app.ts", "original\n");
    repo.write(".gitignore", "/before\n");
    repo.write(
        "rewrite.sh",
        "cat \"$1\" > \"$HOME/before\"\necho corrected > \"$1\"\n",
    );
    repo.write(
        "verify.sh",
        "touch \"$HOME/ran-verify\"\ngrep -qx corrected \"$1\"\n",
    );
    repo.git(&["add", "."]);

    repo.write("src/app.ts", "unstaged\n");
    let result = repo.check(&["--staged"], 2);
    assert_eq!(result["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(
        result["results"],
        json!([
            {"id":"rewrite","selected":1,"status":"error"},
            {"id":"verify","selected":1,"status":"skipped","reason":"workspace verification failed"},
            {"id":"absent","selected":0,"status":"skipped","reason":"no matching inputs"}
        ])
    );
    assert!(result["diagnostics"][0]["fix"].is_null());
    let text = repo.tipar(&["check", "--staged"], 2);
    assert!(
        text.contains("verify") && text.contains("workspace verification failed"),
        "{text}"
    );
    assert!(!text.contains("Format the source") && !text.contains("Check formatting"));
    assert_eq!(repo.read("before"), "original\n");
    assert_eq!(repo.read("src/app.ts"), "unstaged\n");
    assert!(!repo.0.path().join("ran-verify").exists());
    assert_eq!(repo.run("git", &["show", ":src/app.ts"], 0), "original\n");

    repo.git(&["restore", "src/app.ts"]);
    repo.check(&["--staged"], 2);
    assert_eq!(repo.read("src/app.ts"), "corrected\n");
    assert!(!repo.0.path().join("ran-verify").exists());
    assert_eq!(repo.run("git", &["show", ":src/app.ts"], 0), "original\n");
}

#[test]
fn deletions_trigger_only_surviving_matching_dirs_and_project_commands() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "dirs"
paths = ["**/*.in"]
exclude = ["**/generated.in"]
program = "check"
args = ["{dirs}"]

[[rules]]
id = "project"
paths = ["**/*.in"]
program = "check"
project = true

[[rules]]
id = "files"
paths = ["**/*.in"]
program = "check"
args = ["{files}", "{dirs}"]

[[rules]]
id = "forbid"
kind = "forbid"
paths = ["**/*.in"]
exclude = ["**/generated.in"]
"#,
    );
    let deleted = ["gone/a.in", "kept/a.in", "other/a.in"];
    for path in deleted {
        repo.write(path, "");
    }
    repo.git(&["add", "."]);
    for path in deleted {
        fs::remove_file(repo.0.path().join(path)).unwrap();
    }
    repo.write("gone/a.in/config.out", "");
    repo.write("kept/b.in", "");
    repo.write("other/b.out", "");
    repo.write("other/generated.in", "");
    repo.write("other/nested/b.in", "");
    let plan = repo.check(&["--dry-run"], 0);
    let jobs = &plan["jobs"];
    assert_eq!(
        jobs[0]["files"],
        json!(["kept/a.in", "kept/b.in", "other/nested/b.in"])
    );
    assert_eq!(
        jobs[0]["invocation"]["args"],
        json!(["./kept", "./other/nested"])
    );
    assert_eq!(jobs[1]["files"].as_array().unwrap().len(), 6);
    assert_eq!(jobs[1]["invocation"]["project"], true);
    assert_eq!(jobs[1]["invocation"]["args"], json!([]));
    assert_eq!(plan["results"][1]["selected"], 6);
    assert_eq!(
        jobs[2]["files"],
        json!(["kept/b.in", "other/generated.in", "other/nested/b.in"])
    );
    assert_eq!(jobs[3]["files"], json!(["kept/b.in", "other/nested/b.in"]));
    let all = repo.check(&["--all", "--dry-run"], 0);
    assert_eq!(
        all["jobs"][0]["files"],
        json!(["kept/b.in", "other/nested/b.in"])
    );
}

#[test]
fn dry_run_groups_files_without_running_the_command() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "record"
paths = ["**/*.ts"]
exclude = ["./web/generated/**", "other.ts"]
cwd = "web"
program = "sh"
args = ["record.sh", "{files}", "x{literal}", "{dirs}"]
"#,
    );
    repo.write("web/record.sh", "printf '%s\\n' \"$#\" \"$@\" >> log\n");
    repo.write("web/-flag.ts", "");
    repo.write("web/src/a b;$.ts", "");
    repo.write("web/src/z.ts", "");
    repo.write("web/generated/skipped.ts", "");
    repo.write("other.ts", "");

    let preview = repo.tipar(&["check", "--dry-run", "--all"], 0);
    assert!(preview.contains("Scope: all"));
    assert!(preview.starts_with("Dry run"));
    assert!(
        preview
            .contains("planned record: 3 paths selected\n  paths: web/-flag.ts, web/src/a b;$.ts")
    );
    assert!(preview.contains("cwd: web\n  sh \"record.sh\" \"./-flag.ts\""));
    let plan = repo.check(&["--dry-run"], 0);
    assert!(!repo.0.path().join("web/log").exists());
    assert_eq!(plan["diagnostics"], json!([]));
    assert_eq!(plan["dry_run"], true);
    assert_eq!(
        plan["results"],
        json!([{"id":"record","selected":3,"status":"planned"}])
    );
    let jobs = plan["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["id"], "record");
    let invocation = &jobs[0]["invocation"];
    assert_eq!(invocation["cwd"], "web");
    assert_eq!(invocation["program"], "sh");
    assert_eq!(
        invocation["args"],
        json!([
            "record.sh",
            "./-flag.ts",
            "./src/a b;$.ts",
            "./src/z.ts",
            "x{literal}",
            ".",
            "./src"
        ])
    );
    repo.check(&[], 0);
    assert_eq!(
        repo.read("web/log"),
        "6\n./-flag.ts\n./src/a b;$.ts\n./src/z.ts\nx{literal}\n.\n./src\n"
    );
}

#[test]
fn duplicate_project_checks_explain_how_to_combine_their_paths() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "sources"
program = "check"
project = true
cwd = "web"
paths = ["**/*.ts"]
[[rules]]
id = "views"
program = "check"
project = true
cwd = "./web"
paths = ["**/*.tsx"]
"#,
    );
    let result = repo.check(&["--dry-run"], 2);
    let error = result["error"].as_str().unwrap();
    assert!(error.contains("sources") && error.contains("views") && error.contains("paths"));
}

#[test]
fn missing_executable_fails_the_check() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "missing"
kind = "command"
paths = ["**/*.ts"]
program = "tipar-nonexistent-program"
args = ["{files}"]
fix = "Install the tool"
"#,
    );
    repo.write("app.ts", "");
    let result = repo.check(&[], 2);
    assert_eq!(result["results"][0]["status"], "error");
    let message = result["diagnostics"][0]["message"].as_str().unwrap();
    assert!(message.contains("tipar-nonexistent-program"));
    assert!(result["diagnostics"][0]["fix"].is_null());
    assert!(!repo.tipar(&["check"], 2).contains("Install the tool"));
}

#[test]
fn command_failure_preserves_both_streams_and_optional_fix() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "check"
paths = ["input"]
program = "sh"
timeout = 5
project = true
args = ["-c", "echo '[{}]'; echo details >&2; exit 7"]
"#,
    );
    repo.write("input", "");
    let rules = repo.tipar(&["rules"], 0);
    repo.write("tipar.toml", &rules);
    let check = repo.check(&[], 1);
    assert_eq!(check["results"][0]["status"], "failed");
    let finding = &check["diagnostics"][0];
    assert!(finding["fix"].is_null());
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("[{}]\ndetails")
    );
    assert!(!repo.tipar(&["check"], 1).contains("Fix:"));

    repo.write(
        "tipar.toml",
        &format!("{rules}\nfix = 'Update the input'\n"),
    );
    let failed = repo.check(&[], 1);
    assert_eq!(failed["diagnostics"][0]["fix"], "Update the input");
    assert!(repo.tipar(&["check"], 1).contains("Update the input"));
}

#[test]
fn command_timeout_keeps_both_streams_even_when_the_command_changes_its_inputs() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "slow-check"
paths = ["noisy.sh"]
program = "sh"
args = ["noisy.sh"]
project = true
timeout = 1
"#,
    );
    repo.write(
        "noisy.sh",
        r#"burst() { awk 'BEGIN { for (i = 0; i < 20000; i++) print "0123456789abcdef" }'; }
burst
burst >&2
echo stdout-end
echo stderr-end >&2
echo changed >> noisy.sh
sleep 7 &
wait
"#,
    );
    repo.git(&["add", "."]);
    repo.write("noisy.sh", "# unstaged\n");
    let start = Instant::now();
    let result = repo.check(&["--staged"], 2);
    let elapsed = start.elapsed();
    assert_eq!(result["results"][0]["status"], "error");
    assert!(elapsed < Duration::from_secs(5), "waited {elapsed:?}");
    assert_eq!(repo.read("noisy.sh"), "# unstaged\n");
    let finding = &result["diagnostics"][0];
    assert_eq!(finding["id"], "slow-check");
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("timed out"));
    assert!(message.contains("stdout-end") && message.contains("stderr-end"));
    assert!(
        result["diagnostics"][1]["message"]
            .as_str()
            .unwrap()
            .contains("changed")
    );
}

#[test]
fn invalid_rules_fail_even_without_matches() {
    let repo = Repo::new();
    for (fields, expected) in [
        ("pattern = ' '", "blank"),
        (
            "pattern = 'a()'\nprogram = 'cmd'",
            "either pattern or program",
        ),
        ("pattern = 'a()'\ncwd = '.'", "cwd"),
        ("pattern = 'a()'\nargs = []", "args"),
        ("kind = 'ast'", "pattern"),
        ("kind = 'go-vet'", "go-vet"),
        ("kind = 'forbid'\nprogram = 'cmd'", "program"),
        ("kind = 'forbid'\ntimeout = 1", "timeout"),
        ("kind = 'forbid'\nproject = false", "project"),
        ("pattern = 'a()'\nproject = true", "project"),
        ("program = 'cmd'\nproject = 'true'", "boolean"),
        ("pattern = 'a()'\ntimeout = 1", "timeout"),
        ("program = 'cmd'\ntimeout = 'soon'", "timeout"),
        ("program = 'cmd'\ntimeout = 0", "timeout"),
        ("program = 'cmd'\ntimeout = -1", "timeout"),
        ("program = 'cmd'\ntimeout = 1.5", "timeout"),
        ("program = 'cmd'\ntimeout = 4294967296", "timeout"),
        (
            "program = 'cmd'\nproject = true\nexclude = ['../outside']",
            "outside",
        ),
        ("program = 'cmd'\nproject = true\nexclude = ['[']", "glob"),
        ("program = 'cmd'\ndependencies = ['.git']", "dependencies"),
        (
            "program = 'cmd'\ndependencies = ['../private']",
            "dependencies",
        ),
        ("program = 'cmd'\nother = 1", "other"),
        ("program = 'cmd'\nfix = ' '", "fix"),
        ("program = 'cmd'\ncwd = '../outside'", "cwd"),
        ("", "program"),
    ] {
        repo.write(
            "tipar.toml",
            &format!("[[rules]]\nid = 'bad'\npaths = ['absent']\n{fields}"),
        );
        let result = repo.check(&[], 2);
        assert!(
            result["error"].as_str().unwrap().contains(expected),
            "{result}"
        );
    }
}

#[test]
fn invalid_globs_in_later_rules_prevent_partial_lists_and_execution() {
    let repo = Repo::new();
    repo.write("input", "");
    for fields in ["paths = ['[']", "paths = ['absent']\nexclude = ['[']"] {
        let config = format!(
            r#"
[[rules]]
id = "first"
paths = ["input"]
program = "touch"
args = ["ran"]
project = true

[[rules]]
id = "later"
kind = "forbid"
{fields}
"#
        );
        repo.write("tipar.toml", &config);
        for command in ["rules", "check"] {
            let output = repo.output(TIPAR, &[command], 2);
            assert!(output.stdout.is_empty(), "{output:?}");
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(error.contains("later: invalid glob"), "{error}");
        }
        assert!(!repo.0.path().join("ran").exists());
    }
}

#[test]
fn staged_patterns_read_both_rules_and_partial_edits_from_the_index() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "business-clock"
paths = ["src/**/*.ts"]
pattern = "Date.now()"
fix = "Use businessNow() instead."
"#,
    );
    repo.write("src/time.ts", "// Date.now()\n  Date.now();\n");
    repo.git(&["add", "."]);
    repo.write("src/time.ts", "businessNow();\n");
    repo.check(&[], 0);
    repo.write("tipar.toml", "# no active rules");
    let staged = repo.check(&["--staged"], 1);
    assert_eq!(
        staged["diagnostics"],
        json!([{
            "id": "business-clock", "path": "src/time.ts", "line": 2, "column": 3,
            "message": "matched Date.now()", "fix": "Use businessNow() instead."
        }])
    );
    let text = repo.tipar(&["check", "--staged"], 1);
    let mut lines = text.lines();
    let finding = lines.next().unwrap();
    assert!(
        finding.contains("failed")
            && finding.contains("business-clock")
            && finding.contains("src/time.ts:2:3")
            && finding.contains("Date.now()"),
        "{text}"
    );
    assert!(
        lines.next().unwrap().contains("Use businessNow() instead."),
        "{text}"
    );
}

#[test]
fn structural_rules_match_calls_across_bundled_grammars() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "calls"
kind = "ast"
paths = ["src/**"]
exclude = ["src/generated/**"]
pattern = "log($$$ARGS)"
"#,
    );
    repo.write("src/generated/skip.ts", "log(0);");
    let sources = [
        ("a.go", "package app\nfunc main() { log(1) }\n"),
        ("b.js", "const text = 'log(1)'; log(2);"),
        ("c.py", "# log(1)\nlog(2, 3)\n"),
        ("d.rs", "fn main() { log(1); }"),
        ("e.ts", "const n: number = 1; log(n);"),
        ("f.tsx", "const el = <p>{log(1)}</p>;"),
    ];
    for (name, source) in sources {
        repo.write(&format!("src/{name}"), source);
    }
    let check = repo.check(&[], 1);
    let findings = check["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), sources.len(), "{check}");
    for (finding, (name, _)) in findings.iter().zip(sources) {
        assert_eq!(finding["path"], format!("src/{name}"));
        assert!(finding["fix"].is_null());
    }
}

#[test]
fn structural_matches_still_require_syntax_and_allow_patterns_without_literals() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "calls"
paths = ["*.ts"]
pattern = "$FN($$$ARGS)"

[[rules]]
id = "save"
paths = ["*.ts"]
pattern = "$OBJ.save($$$ARGS)"
"#,
    );
    repo.write("a.ts", "read();\n");
    repo.write("b.ts", "// api.save()\nconst note = 'api.save()';\n");
    repo.write("c.ts", "api.save(item);\n");
    let report = repo.check(&[], 1);
    let hits: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| (hit["id"].as_str().unwrap(), hit["path"].as_str().unwrap()))
        .collect();
    assert_eq!(
        hits,
        [("calls", "a.ts"), ("calls", "c.ts"), ("save", "c.ts")]
    );
}

#[test]
fn pattern_errors_are_contextual_and_only_reported_when_scanning() {
    let repo = Repo::new();
    for (file, pattern, expected) in [
        ("a.ts", "call(1 + )", "invalid"),
        ("b.unsupported", "call()", "unsupported"),
    ] {
        repo.write(
            "tipar.toml",
            &format!("[[rules]]\nid = 'scan'\npaths = ['{file}']\npattern = '{pattern}'"),
        );
        repo.write(file, "call();");
        repo.tipar(&["rules"], 0);
        let preview = repo.check(&["--dry-run"], 0);
        assert!(preview["jobs"][0]["invocation"].is_null());
        let check = repo.check(&[], 2);
        assert_eq!(check["results"][0]["status"], "error");
        let message = check["diagnostics"][0]["message"].as_str().unwrap();
        assert!(
            message.contains(expected) && message.contains(file),
            "{message}"
        );
    }
}

#[test]
fn embedded_placeholders_are_never_literal_arguments() {
    let repo = Repo::new();
    for (mode, token) in [
        ("args = ['--input={files}']", "{files}"),
        ("args = ['{files}', 'x{dirs}']", "{dirs}"),
        ("args = ['{files}.txt', '{dirs}']", "{files}"),
        ("project = true\nargs = ['x{dirs}']", "{dirs}"),
        ("project = true\nargs = ['--input={files}']", "{files}"),
    ] {
        repo.write(
            "tipar.toml",
            &format!("[[rules]]\nid='embedded'\npaths=['absent']\nprogram='cmd'\n{mode}"),
        );
        let result = repo.check(&["--dry-run"], 2);
        let error = result["error"].as_str().unwrap();
        assert!(
            error.contains("embedded") && error.contains(token),
            "{error}"
        );
    }
}

#[test]
fn commands_require_one_input_mode_before_selection() {
    let repo = Repo::new();
    for mode in [
        "",
        "args = []",
        "project = false",
        "project = true\nargs = ['{dirs}']",
        "project = true\nargs = ['{files}']",
    ] {
        repo.write(
            "tipar.toml",
            &format!("[[rules]]\nid = 'missing-mode'\npaths = ['absent']\nprogram = 'cmd'\n{mode}"),
        );
        for result in [
            repo.check(&[], 2),
            repo.check(&["--dry-run"], 2),
            serde_json::from_str(&repo.tipar(&["rules", "--json"], 2)).unwrap(),
        ] {
            let error = result["error"].as_str().unwrap();
            for part in ["missing-mode", "{files}", "{dirs}", "project = true"] {
                assert!(error.contains(part), "{error}");
            }
        }
    }
}

#[test]
fn mixed_results_keep_rule_order_and_continue_after_errors() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "missing"
paths = ["input"]
program = "tipar-nonexistent-program"
args = ["{files}"]
project = false

[[rules]]
id = "excluded"
paths = ["input"]
exclude = ["input"]
program = "check"
args = ["{dirs}"]

[[rules]]
id = "blocked"
paths = ["input"]
kind = "forbid"
fix = "Remove the input"

[[rules]]
id = "removed"
paths = ["old.ts"]
program = "false"
args = ["{files}"]

[[rules]]
id = "project"
paths = ["input", "other"]
program = "sh"
args = ["-c", "test $# = 0 && echo ran >> log"]
project = true
"#,
    );
    repo.write("input", "");
    repo.write("other", "");
    repo.write("old.ts", "");
    repo.git(&["add", "old.ts"]);
    fs::remove_file(repo.0.path().join("old.ts")).unwrap();
    let rules = repo.tipar(&["rules"], 0);
    assert!(!rules.contains("project = false"));
    assert!(rules.contains("project = true"));
    repo.write("tipar.toml", &rules);
    let result = repo.check(&[], 2);
    assert_eq!(result["dry_run"], false);
    assert_eq!(
        result["results"],
        json!([
            {"id":"missing","selected":1,"status":"error"},
            {"id":"excluded","selected":0,"status":"skipped","reason":"no matching inputs"},
            {"id":"blocked","selected":1,"status":"failed"},
            {"id":"removed","selected":0,"status":"skipped","reason":"only deletions"},
            {"id":"project","selected":2,"status":"passed"}
        ])
    );
    assert_eq!(result["jobs"].as_array().unwrap().len(), 3);
    assert_eq!(result["diagnostics"][0]["id"], "missing");
    assert_eq!(result["diagnostics"][1]["id"], "blocked");
    assert_eq!(repo.read("log"), "ran\n");
    let text = repo.tipar(&["check"], 2);
    assert!(
        !text.contains("excluded") && !text.contains("project"),
        "{text}"
    );
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let mut expect_line = |parts: &[&str]| {
        let line = lines
            .next()
            .unwrap_or_else(|| panic!("missing {parts:?}: {text}"));
        assert!(parts.iter().all(|part| line.contains(*part)), "{text}");
    };
    expect_line(&["error", "missing", "tipar-nonexistent-program"]);
    expect_line(&["failed", "blocked", "input", "forbidden path"]);
    expect_line(&["Remove the input"]);
    expect_line(&["skipped", "removed", "only deletions"]);
    expect_line(&["1 passed", "1 failed", "2 skipped", "1 error"]);
    assert!(lines.next().is_none(), "{text}");

    let preview = repo.tipar(&["check", "--dry-run"], 0);
    let mut rest = preview.as_str();
    for part in [
        "planned missing",
        "tipar-nonexistent-program",
        "skipped excluded",
        "no matching inputs",
        "planned blocked",
        "skipped removed",
        "only deletions",
        "planned project",
        "2 paths",
    ] {
        rest = rest
            .split_once(part)
            .unwrap_or_else(|| panic!("missing {part}: {preview}"))
            .1;
    }
}

#[test]
fn missing_dependency_only_blocks_its_own_staged_command() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "blocked"
paths = ["input"]
kind = "forbid"

[[rules]]
id = "read"
paths = ["input"]
program = "sh"
args = ["-c", 'cat "$1" > "$HOME/observed"', "read", "{files}"]

[[rules]]
id = "project"
paths = ["input"]
program = "sh"
args = ["-c", 'touch "$HOME/unexpected"']
project = true
dependencies = ["missing"]
fix = "Edit the input"

[[rules]]
id = "other"
paths = ["other"]
program = "false"
project = true
"#,
    );
    repo.git(&["add", "tipar.toml"]);
    repo.write("input", "staged");
    repo.write("other", "unstaged");
    let empty = repo.check(&["--staged"], 0);
    assert_eq!(empty["jobs"], json!([]));
    assert_eq!(empty["results"].as_array().unwrap().len(), 4);
    assert!(
        empty["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "skipped")
    );
    repo.git(&["add", "input"]);
    repo.write("input", "unstaged");
    let preview = repo.check(&["--staged", "--dry-run"], 0);
    assert_eq!(preview["results"][2]["status"], "planned");
    assert_eq!(preview["results"][3]["status"], "skipped");
    assert_eq!(preview["diagnostics"], json!([]));
    let result = repo.check(&["--staged"], 2);
    assert_eq!(result["jobs"], preview["jobs"]);
    assert_eq!(
        result["results"],
        json!([
            {"id":"blocked","selected":1,"status":"failed"},
            {"id":"read","selected":1,"status":"passed"},
            {"id":"project","selected":1,"status":"error"},
            {"id":"other","selected":0,"status":"skipped","reason":"no matching inputs"}
        ])
    );
    let diagnostics = result["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2);
    assert_eq!(diagnostics[0]["id"], "blocked");
    assert_eq!(diagnostics[1]["id"], "project");
    assert!(
        diagnostics[1]["message"]
            .as_str()
            .unwrap()
            .contains("missing")
    );
    assert!(diagnostics[1]["fix"].is_null());
    assert_eq!(repo.read("observed"), "staged");
    assert!(!repo.0.path().join("unexpected").exists());
}

#[test]
fn a_conflicting_dependency_link_only_blocks_its_own_command() {
    let repo = Repo::new();
    repo.write(".gitignore", "Tools/\ntools/\n");
    repo.write("Tools/bin/config", "local");
    repo.write("input", "index");
    let commands = [
        ("root", "['Tools']"),
        ("nested", "['tools/bin']"),
        ("other", "[]"),
    ];
    let rules = commands.map(|(id, dependencies)| {
        format!(
            "[[rules]]\nid='{id}'\npaths=['input']\nprogram='true'\nargs=['{id}', '{{files}}']\ndependencies={dependencies}\n"
        )
    });
    repo.write("tipar.toml", &rules.concat());
    repo.git(&["add", "."]);
    repo.write("input", "local");

    let result = repo.check(&["--staged"], 2);
    assert_eq!(result["results"][0]["status"], "passed", "{result}");
    assert_eq!(result["results"][1]["status"], "error");
    assert_eq!(result["results"][2]["status"], "passed");
    assert_eq!(result["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(repo.read("Tools/bin/config"), "local");
    assert!(!repo.0.path().join("Tools/bin").is_symlink());
}

#[test]
fn path_outside_cwd_only_prevents_its_own_invocation() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "web-only"
paths = ["app.ts"]
cwd = "web"
program = "sh"
args = ["-c", 'touch "$HOME/unexpected"', "check", "{files}"]
fix = "Reformat source"

[[rules]]
id = "read"
paths = ["app.ts"]
program = "sh"
args = ["-c", 'cat "$1" > observed', "read", "{files}"]

[[rules]]
id = "clock"
paths = ["app.ts"]
pattern = "Date.now()"

[[rules]]
id = "blocked"
paths = ["app.ts"]
kind = "forbid"
"#,
    );
    repo.write("web/config", "");
    repo.write("app.ts", "Date.now();");
    let check = repo.check(&[], 2);
    assert_eq!(
        check["results"],
        json!([
            {"id":"web-only","selected":1,"status":"error"},
            {"id":"read","selected":1,"status":"passed"},
            {"id":"clock","selected":1,"status":"failed"},
            {"id":"blocked","selected":1,"status":"failed"}
        ])
    );
    assert_eq!(check["jobs"][0]["id"], "web-only");
    assert!(check["jobs"][0]["invocation"].is_null());
    let findings = check["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 3);
    assert_eq!(findings[0]["id"], "web-only");
    assert!(findings[0]["fix"].is_null());
    let message = findings[0]["message"].as_str().unwrap();
    assert!(
        message.contains("app.ts") && message.contains("web"),
        "{message}"
    );
    assert_eq!(findings[1]["id"], "clock");
    assert_eq!(findings[2]["id"], "blocked");
    assert!(!repo.0.path().join("unexpected").exists());
    assert_eq!(repo.read("observed"), "Date.now();");
}

#[test]
fn overlapping_patterns_read_one_staged_blob_and_isolate_invalid_patterns() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "broken"
paths = ["app.ts"]
pattern = "call(1 + )"
fix = "Replace the call"

[[rules]]
id = "call"
paths = ["**/*.ts"]
pattern = "call()"

[[rules]]
id = "log"
paths = ["app.ts"]
pattern = "log()"
"#,
    );
    repo.write("app.ts", "log();\ncall();\n");
    repo.git(&["add", "."]);
    repo.write("app.ts", "other();");
    let output = repo
        .command(TIPAR)
        .env("GIT_TRACE2_EVENT", repo.0.path().join(".git/events"))
        .args(["check", "--staged", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    for (i, (id, status, line)) in [
        ("broken", "error", Value::Null),
        ("call", "failed", json!(2)),
        ("log", "failed", json!(1)),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(result["results"][i]["status"], status, "{result}");
        assert_eq!(result["diagnostics"][i]["id"], id);
        assert_eq!(result["diagnostics"][i]["line"], line);
    }
    assert!(result["diagnostics"][0]["fix"].is_null());
    let trace = repo.read(".git/events");
    let reads = trace
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|event| event["event"] == "start")
        .filter(|event| {
            event["argv"].as_array().unwrap().ends_with(&[
                json!("cat-file"),
                json!("blob"),
                json!(":0:app.ts"),
            ])
        })
        .count();
    assert_eq!(reads, 1, "source blob reads");
}

#[cfg(unix)]
#[test]
fn interrupt_stops_the_staged_command_and_child_and_removes_the_checkout() {
    use rustix::io::Errno;
    use rustix::process::{self, Pid, Signal};
    use std::os::unix::process::CommandExt;
    fn within(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while !done() {
            if start.elapsed() >= Duration::from_secs(seconds) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "slow"
paths = ["input"]
program = "sh"
args = ["check.sh", "{files}"]
timeout = 12
"#,
    );
    repo.write(
        "check.sh",
        r#"grep -qx staged "$1" || exit 1
sleep 8 &
printf '%s\n' "$PWD" "$$" "$!" > "$HOME/starting"
mv "$HOME/starting" "$HOME/ready"
wait
"#,
    );
    repo.write("input", "staged\n");
    repo.git(&["add", "."]);
    repo.write("input", "unstaged\n");

    let mut cli = repo
        .command(TIPAR)
        .args(["check", "--staged"])
        .env("TMPDIR", repo.0.path().join(".git"))
        .process_group(0)
        .spawn()
        .unwrap();
    let ready = repo.0.path().join("ready");
    let started = within(5, || {
        assert!(
            cli.try_wait().unwrap().is_none(),
            "CLI exited before command started"
        );
        ready.exists()
    });
    let interrupt = process::kill_process_group(Pid::from_child(&cli), Signal::INT);
    if !within(3, || cli.try_wait().unwrap().is_some()) {
        let _ = cli.kill();
        within(1, || cli.try_wait().unwrap().is_some());
        panic!("CLI did not exit promptly after SIGINT");
    }
    interrupt.unwrap();
    assert!(started, "command never became ready");
    assert!(!cli.try_wait().unwrap().unwrap().success());
    let record = repo.read("ready");
    let mut lines = record.lines();
    let checkout = Path::new(lines.next().unwrap());
    assert_ne!(checkout, repo.0.path().canonicalize().unwrap());
    assert!(
        !checkout.try_exists().unwrap(),
        "checkout survived: {checkout:?}"
    );
    for _ in 0..2 {
        let pid = Pid::from_raw(lines.next().unwrap().parse().unwrap()).unwrap();
        assert!(
            within(2, || process::getpgid(Some(pid)) == Err(Errno::SRCH)),
            "surviving process {pid:?}"
        );
    }
    assert_eq!(repo.read("input"), "unstaged\n");
    assert_eq!(repo.run("git", &["show", ":input"], 0), "staged\n");
}

#[test]
fn timeout_without_mutation_is_an_error_and_later_rules_run() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "slow"
paths = ["input"]
program = "sleep"
args = ["7"]
project = true
timeout = 1
fix = "Edit the input"

[[rules]]
id = "read"
paths = ["input"]
program = "cat"
args = ["{files}"]
"#,
    );
    repo.write("input", "");
    let result = repo.check(&[], 2);
    assert_eq!(result["results"][0]["status"], "error");
    assert_eq!(result["results"][1]["status"], "passed");
    assert!(result["diagnostics"][0]["fix"].is_null());
    assert!(
        result["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("timed out")
    );
}

#[test]
fn context_paths_select_requirements_for_files_directories_and_planned_files() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        &[
            "include = ['policy.toml']\n",
            &requirement("src", "['src/**']"),
            &requirement("old", "['src-old/**']"),
            &requirement("tracked", "['src/billing/tracked.ts']"),
            &requirement("untracked", "['src/billing/new.ts']"),
            &requirement("ignored", "['src/billing/debug.log']"),
            &requirement("planned", "['src/planned.ts']"),
            &requirement("handwritten", "['src/**']\nexclude = ['src/gen/**']"),
            &requirement("route", r"['app/\[id\]/**']"),
            &requirement("lookalike", "['app/i/**']"),
            &requirement("colon", "[':x/**']"),
            &requirement("deleted", "['gone/file.js']"),
        ]
        .concat(),
    );
    repo.write(
        "policy.toml",
        &[
            requirement("docs", "['docs/**']"),
            requirement("typescript", "['**/*.ts']"),
        ]
        .concat(),
    );
    repo.write(".gitignore", "*.log\n");
    for path in [
        "src/billing/tracked.ts",
        "src/billing/new.ts",
        "src/billing/debug.log",
        "src/gen/out.js",
        "src-old/a.js",
        "app/[id]/page.js",
        "app/i/page.js",
        ":x/a.js",
        "docs/guide.md",
        "gone/file.js",
    ] {
        repo.write(path, "");
    }
    repo.git(&["add", "src/billing/tracked.ts", "gone/file.js"]);
    fs::remove_file(repo.0.path().join("gone/file.js")).unwrap();

    let in_src: &[&str] = &["src", "tracked", "untracked", "handwritten", "typescript"];
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "",
            &["src/planned.ts"],
            &["src", "planned", "handwritten", "typescript"],
        ),
        (
            "",
            &["./src/billing/tracked.ts"],
            &["src", "tracked", "handwritten", "typescript"],
        ),
        // Naming an ignored file selects it. Naming its directory does not.
        (
            "",
            &["src/billing/debug.log"],
            &["src", "ignored", "handwritten"],
        ),
        ("", &["src"], in_src),
        ("", &["src/"], in_src),
        ("", &["src/gen"], &["src"]),
        ("", &["src/gen/planned.js"], &["src"]),
        ("", &["app/[id]"], &["route"]),
        ("", &["app/[id]/planned.js"], &["route"]),
        ("", &[":x"], &["colon"]),
        ("", &["gone"], &["deleted"]),
        ("", &["docs", "docs/guide.md", "src-old"], &["old", "docs"]),
        (
            "",
            &["docs/a.ts", "src-old/b.ts"],
            &["old", "docs", "typescript"],
        ),
        (
            "",
            &["."],
            &[
                "src",
                "old",
                "tracked",
                "untracked",
                "handwritten",
                "route",
                "lookalike",
                "colon",
                "deleted",
                "docs",
                "typescript",
            ],
        ),
        ("", &["unrelated.txt"], &[]),
        (
            "src/billing",
            &["tracked.ts"],
            &["src", "tracked", "handwritten", "typescript"],
        ),
        ("src/billing", &["."], in_src),
        ("src/billing", &["docs/guide.md"], &["src", "handwritten"]),
    ];
    for (dir, paths, expected) in cases {
        let context = repo.context_in(dir, paths, 0);
        assert_eq!(context["scope"], "paths");
        assert_eq!(ids(&context), *expected, "{paths:?} in {dir:?}");
    }
}

#[test]
fn inherited_literal_pathspecs_reach_project_commands_but_not_context() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        &[
            r#"
[[rules]]
id = "environment"
paths = ["view/**"]
program = "sh"
args = ["-c", 'test "$GIT_LITERAL_PATHSPECS" = 1']
project = true

"#,
            &requirement("view", r"['view/\[id\]/**']"),
            &requirement("decoy", r"[':(literal)view/\[id\]/**']"),
        ]
        .concat(),
    );
    repo.write("view/[id]/page.ts", "");
    repo.write(":(literal)view/[id]/page.ts", "");
    let run = |args: &[&str]| -> Value {
        let output = repo
            .command(TIPAR)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    assert_eq!(ids(&run(&["context", "--json", "view/[id]"])), ["view"]);
    assert_eq!(run(&["check", "--json"])["results"][0]["status"], "passed");
}

#[test]
fn context_rejects_paths_it_cannot_place_in_the_repository() {
    let repo = Repo::new();
    repo.write("tipar.toml", &requirement("everything", "['**']"));
    repo.write("src/app.ts", "");
    for (target, link) in [
        ("src", "link"),
        ("src/app.ts", "link.ts"),
        ("absent", "dangling"),
    ] {
        repo.run("ln", &["-s", target, link], 0);
    }
    fs::create_dir(repo.0.path().join("empty")).unwrap();
    repo.write(".gitignore", "*.log\n");
    repo.write("logs/debug.log", "");
    repo.git(&["init", "-q", "--template=", "nested"]);
    repo.write("nested/app.ts", "");
    repo.git(&[
        "-C",
        "nested",
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "fixture",
    ]);
    let absolute = repo.0.path().join("src/app.ts");
    for path in [
        "",
        absolute.to_str().unwrap(),
        "..",
        "../outside.ts",
        "src/../src/app.ts",
        ".git",
        ".git/config",
        ".GIT/config",
        "src/.git/config",
        "link",
        "link/app.ts",
        "link/planned.ts",
        "link.ts",
        "dangling",
        "planned/",
        "src/app.ts/",
        "empty",
        "logs",
        "nested",
    ] {
        // A valid path next to it must not hide the mistake.
        for paths in [&[path][..], &["src", path]] {
            let result = repo.context(paths, 2);
            assert!(
                result["error"].as_str().is_some_and(|e| !e.is_empty()),
                "{paths:?}: {result}"
            );
        }
    }
    assert_eq!(ids(&repo.context(&["empty/planned.ts"], 0)), ["everything"]);
    repo.context_in("src", &["../src/app.ts"], 2);

    for path in ["planned/", "empty", "logs", "nested"] {
        let output = repo.output(TIPAR, &["context", path], 2);
        assert!(output.stdout.is_empty(), "{output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(path) && error.contains("paths of the"),
            "{error}"
        );
    }
}

#[test]
fn context_defaults_to_worktree_changes_including_deletions_and_renames() {
    let repo = Repo::new();
    let config: String = ["added", "removed", "before", "after", "kept"]
        .iter()
        .map(|id| requirement(id, &format!("['{id}.ts']")))
        .collect();
    repo.write("tipar.toml", &config);
    for path in ["removed.ts", "before.ts", "kept.ts", "sub/file.ts"] {
        repo.write(path, "same content\n");
    }
    repo.commit();
    assert_eq!(
        repo.context(&[], 0),
        json!({"scope": "worktree", "requirements": []})
    );

    repo.write("added.ts", "");
    fs::remove_file(repo.0.path().join("removed.ts")).unwrap();
    repo.git(&["mv", "before.ts", "after.ts"]);
    for dir in ["", "sub"] {
        let context = repo.context_in(dir, &[], 0);
        assert_eq!(context["scope"], "worktree");
        assert_eq!(ids(&context), ["added", "removed", "before", "after"]);
    }
}

#[test]
fn context_staged_reads_config_includes_and_paths_from_the_index() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        &format!(
            "include = ['policy.toml']\n{}",
            requirement("main", "['staged.ts']")
        ),
    );
    repo.write(
        "policy.toml",
        &[
            requirement("included", "['staged.ts']"),
            requirement("unstaged", "['unstaged.ts']"),
        ]
        .concat(),
    );
    repo.write("staged.ts", "");
    repo.git(&["add", "."]);
    repo.write("unstaged.ts", "");
    repo.write("tipar.toml", "invalid toml");
    for path in ["policy.toml", "staged.ts"] {
        fs::remove_file(repo.0.path().join(path)).unwrap();
    }

    let context = repo.context(&["--staged"], 0);
    assert_eq!(context["scope"], "staged");
    assert_eq!(ids(&context), ["main", "included"]);
    repo.context(&[], 2);
}

#[test]
fn context_base_reads_commits_since_the_merge_base() {
    let repo = Repo::new();
    repo.write("tipar.toml", "include = ['policy.toml']\n");
    let policy: String = ["topic", "removed", "upstream", "local"]
        .iter()
        .map(|id| requirement(id, &format!("['{id}.ts']")))
        .collect();
    repo.write("policy.toml", &policy);
    repo.write("removed.ts", "");
    repo.commit();
    repo.git(&["branch", "topic"]);
    repo.write("upstream.ts", "");
    repo.commit();
    repo.git(&["branch", "upstream"]);
    repo.git(&["switch", "-q", "topic"]);
    repo.write("topic.ts", "");
    fs::remove_file(repo.0.path().join("removed.ts")).unwrap();
    repo.commit();

    repo.write("local.ts", "");
    repo.write("policy.toml", "invalid toml");
    repo.git(&["add", "."]);
    repo.write("tipar.toml", "invalid toml");
    let context = repo.context(&["--base", "upstream"], 0);
    assert_eq!(context["scope"], "base");
    assert_eq!(ids(&context), ["topic", "removed"]);

    let missing = repo.context(&["--base", "no-such-ref"], 2);
    assert!(missing["error"].is_string(), "{missing}");
}

#[test]
fn context_all_lists_requirements_that_match_no_file() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        &[
            requirement("future", "['planned/**']"),
            requirement("partial", "['absent/**', '*.md']\nexclude = ['README.md']"),
        ]
        .concat(),
    );
    assert_eq!(
        repo.context(&["--all"], 0),
        json!({"scope": "all", "requirements": [
            {"id": "future", "paths": ["planned/**"], "description": "About future"},
            {
                "id": "partial",
                "paths": ["absent/**", "*.md"],
                "exclude": ["README.md"],
                "description": "About partial"
            }
        ]})
    );
}

#[test]
fn context_accepts_either_paths_or_one_scope() {
    let repo = Repo::new();
    repo.write("tipar.toml", "");
    let cases: &[&[&str]] = &[
        &["a.ts", "--staged"],
        &["a.ts", "--all"],
        &["a.ts", "--base", "HEAD"],
        &["--staged", "--all"],
        &["--staged", "--base", "HEAD"],
        &["--all", "--base", "HEAD"],
    ];
    for flags in cases {
        let args = [&["context", "--json"][..], flags].concat();
        let output = repo.output(TIPAR, &args, 2);
        assert!(output.stdout.is_empty(), "{output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("cannot be used with"), "{flags:?}: {error}");
    }
}

#[test]
fn requirements_never_change_check_or_rules() {
    let repo = Repo::new();
    let rules = r#"
[[rules]]
id = "blocked"
kind = "forbid"
paths = ["input"]
fix = "Remove the input"

[[rules]]
id = "passes"
paths = ["input"]
program = "true"
project = true

[[rules]]
id = "unmatched"
kind = "forbid"
paths = ["absent"]
"#;
    let main = |extra: &str| format!("include = ['policy.toml']\n{extra}\n{rules}");
    repo.write("start", "");
    repo.commit();
    repo.git(&["branch", "start"]);
    let observe = |config: &str, policy: &str| -> Vec<Output> {
        repo.write("tipar.toml", config);
        repo.write("policy.toml", policy);
        // --base reads the commit. The other scopes need a change after it.
        repo.write("input", "committed");
        repo.commit();
        repo.write("input", "staged");
        repo.git(&["add", "."]);
        let commands: [(&[&str], i32); 12] = [
            (&["check"], 1),
            (&["check", "--json"], 1),
            (&["check", "--all"], 1),
            (&["check", "--all", "--json"], 1),
            (&["check", "--staged"], 1),
            (&["check", "--staged", "--json"], 1),
            (&["check", "--base", "start"], 1),
            (&["check", "--base", "start", "--json"], 1),
            (&["check", "--dry-run"], 0),
            (&["check", "--dry-run", "--json"], 0),
            (&["rules"], 0),
            (&["rules", "--json"], 0),
        ];
        commands
            .iter()
            .map(|(args, status)| repo.output(TIPAR, args, *status))
            .collect()
    };
    let baseline = observe(&main(""), "");

    let valid = requirement("input-notes", "['input']");
    for (requirements, context_status) in [
        (valid.as_str(), 0),
        ("requirements = 'none'", 2),
        ("requirements = [1]", 2),
        ("[requirements]\nid = 1", 2),
        (&*requirement("bad-glob", "['[']"), 2),
        (&*requirement("wrong-type", "'input'"), 2),
        (&*valid.replace("About input-notes", " "), 2),
        (&*format!("{valid}{valid}"), 2),
    ] {
        for (config, policy) in [(main(requirements), ""), (main(""), requirements)] {
            assert_eq!(observe(&config, policy), baseline, "{config}\n{policy}");
            repo.context(&["input"], context_status);
        }
    }

    repo.write("tipar.toml", &valid);
    assert_eq!(repo.tipar(&["check"], 0), "No rules configured.\n");
    assert_eq!(repo.tipar(&["rules"], 0), "");
}

#[test]
fn context_neither_validates_nor_runs_rules() {
    let repo = Repo::new();
    let notes = requirement("notes", "['input']");
    repo.write("input", "");
    for rules in [
        "rules = 5",
        "[[rules]]",
        "[[rules]]\nid = 1\npaths = 'input'",
        "[[rules]]\nid = 'bad'\npaths = ['[']\nkind = 'unknown'",
        "[[rules]]\nid = 'bad'\npaths = ['input']\npattern = 'a()'\nprogram = 'b'",
        "[[rules]]\nid = 'run'\npaths = ['**']\nprogram = 'touch'\nargs = ['ran']\nproject = true",
    ] {
        for (config, policy) in [(rules, ""), ("", rules)] {
            repo.write(
                "tipar.toml",
                &format!("include = ['policy.toml']\n{config}\n{notes}"),
            );
            repo.write("policy.toml", policy);
            repo.git(&["add", "."]);
            for args in [&["input"], &["--staged"], &["--all"]] {
                assert_eq!(ids(&repo.context(args, 0)), ["notes"], "{rules}");
            }
            assert_eq!(ids(&repo.context(&[], 0)), ["notes"], "{rules}");
        }
    }
    assert!(!repo.0.path().join("ran").exists());
    // The last rule is valid, so the marker would have appeared had it run.
    repo.check(&[], 0);
    assert!(repo.0.path().join("ran").exists());
}

#[test]
fn broken_config_files_fail_every_command() {
    let repo = Repo::new();
    let include = "include = ['policy.toml']";
    for (config, policy) in [
        ("invalid toml", ""),
        ("requirement = []", ""),
        (include, "invalid toml"),
        (include, "other = 1"),
        (include, "include = ['nested.toml']"),
        ("include = ['absent.toml']", ""),
        ("include = ['../policy.toml']", ""),
    ] {
        repo.write("tipar.toml", config);
        repo.write("policy.toml", policy);
        for args in [
            &["check", "--json"][..],
            &["rules", "--json"],
            &["context", "--json"],
            &["context", "--json", "--all"],
            &["context", "--json", "input"],
        ] {
            let result: Value = serde_json::from_str(&repo.tipar(args, 2)).unwrap();
            assert!(
                result["error"].is_string(),
                "{args:?} {config} {policy}: {result}"
            );
        }
    }
}

#[test]
fn invalid_requirements_fail_context_even_without_matches() {
    let repo = Repo::new();
    let valid = requirement("notes", "['absent/**']");
    let include = format!("include = ['policy.toml']\n{valid}");
    for (config, policy, expected) in [
        (&*requirement(" ", "['absent']"), "", "blank"),
        (&*requirement("bad", "[]"), "", "paths"),
        (&*valid.replace("About notes", " "), "", "blank"),
        (&*valid.replace("description", "summary"), "", "summary"),
        (&*format!("{valid}fix = 'Edit it'"), "", "fix"),
        (
            "[[requirements]]\nid = 'a'\npaths = ['b']",
            "",
            "description",
        ),
        (&*requirement("bad", "['absent', '[']"), "", "glob"),
        (&*requirement("bad", "['../outside']"), "", "../outside"),
        (
            &*requirement("bad", "['absent']\nexclude = ['[']"),
            "",
            "glob",
        ),
        (&*format!("{valid}{valid}"), "", "notes"),
        (&*include, &*valid, "notes"),
        (&*include, &*requirement("bad", "['[']"), "glob"),
    ] {
        repo.write("tipar.toml", config);
        repo.write("policy.toml", policy);
        for args in [&["unrelated.ts"], &["--all"]] {
            let result = repo.context(args, 2);
            assert!(
                result["error"]
                    .as_str()
                    .is_some_and(|e| e.contains(expected)),
                "expected {expected:?} for {config}\n{policy}: {result}"
            );
        }
    }
}

#[test]
fn context_text_shows_ids_and_full_descriptions() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[requirements]]
id = "money"
paths = ["src/billing/**"]
description = """
Store amounts in cents.

  - Round once, at the end.
See docs/money.md.
"""

[[requirements]]
id = "tests"
paths = ["src/**"]
description = "Cover every branch."
"#,
    );
    assert_eq!(
        repo.tipar(&["context", "src/billing/invoice.ts"], 0),
        "money\nStore amounts in cents.\n\n  - Round once, at the end.\nSee docs/money.md.\n\n\
         tests\nCover every branch.\n"
    );
    assert_eq!(
        repo.tipar(&["context", "README.md"], 0),
        "No matching requirements.\n"
    );
    assert_eq!(
        repo.context(&["README.md"], 0),
        json!({"scope": "paths", "requirements": []})
    );
}

#[test]
fn help_works_outside_a_repository() {
    // The other fixtures live under target, which is inside Tipar's own repository.
    let dir = TempDir::new().unwrap();
    let run = |args: &[&str], status: i32| {
        let output = Command::new(TIPAR)
            .current_dir(dir.path())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    run(&["rules"], 2);
    assert_eq!(run(&["help"], 0), run(&["--help"], 0));
    for command in ["init", "rules", "context", "check"] {
        let help = run(&["help", command], 0);
        assert_eq!(help, run(&[command, "--help"], 0));
        let short = run(&[command, "-h"], 0);
        assert!(short.len() < help.len(), "{command}: {short}");
    }
    assert!(run(&["help", "context"], 0).contains("[[requirements]]"));
}
