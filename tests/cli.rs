use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const TIPAR: &str = env!("CARGO_BIN_EXE_tipar");

struct Repo(TempDir);

impl Repo {
    fn new() -> Self {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        let repo = Self(TempDir::new_in(target).unwrap());
        repo.git(&["init", "-q", "--template="]);
        repo.git(&["config", "user.name", "Tester"]);
        repo.git(&["config", "user.email", "tester@example.invalid"]);
        repo
    }

    fn run(&self, program: &str, args: &[&str], status: i32) -> String {
        let bin = Path::new(TIPAR).parent().unwrap();
        let output = Command::new(program)
            .args(args)
            .current_dir(self.0.path())
            .env_clear()
            .env("HOME", self.0.path())
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(status),
            "{program} {args:?}: {output:?}"
        );
        String::from_utf8(output.stdout).unwrap()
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

    fn write(&self, name: &str, text: &str) {
        let path = self.0.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.path().join(name)).unwrap()
    }
}

#[test]
fn init_installs_only_requested_files_and_preserves_edits() {
    let repo = Repo::new();
    let hook = ".git/hooks/pre-commit";
    let skill = ".agents/skills/tipar/SKILL.md";
    repo.tipar(&["init"], 0);
    assert!(!repo.0.path().join(hook).exists());
    assert!(!repo.0.path().join(skill).exists());
    repo.write("app/.env", "");
    assert_eq!(repo.check(&[], 1)["diagnostics"][0]["path"], "app/.env");

    repo.write("tipar.toml", "# custom rules\n");
    let init = ["init", "--hook", "--skill"];
    repo.tipar(&init, 0);
    assert_eq!(repo.read("tipar.toml"), "# custom rules\n");
    assert!(repo.read(skill).contains("tipar"));
    assert!(repo.read(hook).contains("--staged"));

    repo.write(hook, "# custom hook\n");
    repo.write(skill, "Custom skill\n");
    repo.tipar(&init, 0);
    assert_eq!(repo.read(hook), "# custom hook\n");
    assert_eq!(repo.read(skill), "Custom skill\n");
}

#[test]
fn worktree_combines_changes_but_only_all_includes_clean_files() {
    let repo = Repo::new();
    repo.write("tipar.toml", "include = ['policy.toml']\n");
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
    assert!(repo.tipar(&["rules"], 0).contains("no-dumps"));
    repo.write(".gitignore", "ignored.dump\n");
    repo.write("clean.dump", "");
    repo.write("modified.dump", "");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-m", "baseline"]);
    repo.write("modified.dump", "changed");
    repo.write("staged.dump", "");
    repo.git(&["add", "staged.dump"]);
    repo.write("untracked.dump", "");
    repo.write("ignored.dump", "");

    let changed = repo.check(&[], 1);
    assert_eq!(changed["scope"], "worktree");
    assert_eq!(
        changed["jobs"][0]["files"],
        json!(["modified.dump", "staged.dump", "untracked.dump"])
    );
    assert_eq!(changed["diagnostics"].as_array().unwrap().len(), 3);
    let all = repo.check(&["--all"], 1);
    assert_eq!(all["scope"], "all");
    assert_eq!(
        all["jobs"][0]["files"],
        json!([
            "clean.dump",
            "modified.dump",
            "staged.dump",
            "untracked.dump"
        ])
    );
}

#[test]
fn hook_checks_index_versions_of_both_config_and_source() {
    let repo = Repo::new();
    repo.tipar(&["init", "--hook"], 0);
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "no-log"
kind = "ast"
paths = ["**/*.ts"]
pattern = "console.log($$$ARGS)"
fix = "Use logger"
"#,
    );
    repo.write("src/app.ts", "// console.log(0)\nconsole.log(1, 2);\n");
    repo.git(&["add", "."]);
    repo.write("src/app.ts", "logger.info(1, 2);\n");
    repo.check(&[], 0);
    repo.write("tipar.toml", "invalid toml");
    let staged = repo.check(&["--staged"], 1);
    assert_eq!(staged["scope"], "staged");
    let findings = staged["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(finding["id"], "no-log");
    assert_eq!(finding["fix"], "Use logger");
    assert_eq!(finding["path"], "src/app.ts");
    assert_eq!(finding["line"], 2);
    assert_eq!(finding["column"], 1);

    repo.run("git", &["commit", "-m", "blocked"], 1);
    repo.git(&["add", "src/app.ts"]);
    repo.write("src/app.ts", "console.log(3);\n");
    repo.git(&["commit", "-m", "fixed"]);
}

#[test]
fn ast_reports_calls_but_not_strings_or_comments_in_tsx_and_go() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "no-log"
kind = "ast"
paths = ["**/*.tsx"]
pattern = "console.log($$$ARGS)"
fix = "Use logger"

[[rules]]
id = "no-print"
kind = "ast"
paths = ["**/*.go"]
pattern = "fmt.Println($$$ARGS)"
fix = "Use logger"
"#,
    );
    repo.write(
        "app.tsx",
        r#"const view = <p>{"console.log(0)"}</p>;
// console.log(1)
if (view) {
  console.log(view, 2);
}
"#,
    );
    repo.write(
        "main.go",
        r#"package main
import "fmt"
func main() {
    // fmt.Println(0)
    text := "fmt.Println(1)"
    fmt.Println(text, 2)
}
"#,
    );
    let result = repo.check(&[], 1);
    let findings = result["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 2);
    for (path, line, column) in [("app.tsx", 4, 3), ("main.go", 6, 5)] {
        let finding = findings.iter().find(|f| f["path"] == path).unwrap();
        assert_eq!(finding["line"], line, "{path}");
        assert_eq!(finding["column"], column, "{path}");
    }
}

#[test]
fn staged_command_requires_a_clean_worktree() {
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
    repo.write("record.sh", "echo \"$1\" >> log\n");
    repo.write("app.ts", "");
    repo.git(&["add", "."]);
    repo.write("untracked.txt", "");
    repo.check(&["--staged"], 2);
    assert!(!repo.0.path().join("log").exists());

    fs::remove_file(repo.0.path().join("untracked.txt")).unwrap();
    repo.git(&["update-index", "--assume-unchanged", "app.ts"]);
    repo.write("app.ts", "unstaged");
    repo.check(&["--staged"], 2);
    assert!(!repo.0.path().join("log").exists());
    repo.git(&["update-index", "--no-assume-unchanged", "app.ts"]);
    repo.git(&["add", "app.ts"]);
    repo.check(&["--staged"], 0);
    assert_eq!(repo.read("log"), "./app.ts\n");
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
"#,
    );
    repo.write("src/app.ts", "original\n");
    repo.write("rewrite.sh", "echo corrected > \"$1\"\n");
    repo.write("verify.sh", "touch ran-verify\ngrep -qx corrected \"$1\"\n");
    repo.git(&["add", "."]);

    repo.check(&["--staged"], 2);
    assert_eq!(repo.read("src/app.ts"), "corrected\n");
    assert!(!repo.0.path().join("ran-verify").exists());
    assert_eq!(repo.run("git", &["show", ":src/app.ts"], 0), "original\n");
}

#[test]
fn go_vet_plans_only_packages_remaining_in_the_selected_scope() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "vet"
kind = "go-vet"
paths = ["**/*.go"]
fix = "Fix vet findings"
"#,
    );
    repo.write("gone/a.go", "package gone\n");
    repo.write("kept/a.go", "package kept\n");
    repo.write("kept/b.go", "package kept\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-m", "baseline"]);
    repo.git(&["rm", "gone/a.go", "kept/a.go"]);

    let staged = ["--dry-run", "--staged"];
    let args = |flags: &[&str]| repo.check(flags, 0)["jobs"][0]["invocation"]["args"].clone();
    assert_eq!(args(&staged), json!(["vet", "./kept"]));

    repo.write("gone/a.go", "package gone\n");
    assert_eq!(args(&["--dry-run"]), json!(["vet", "./gone", "./kept"]));
    assert_eq!(args(&staged), json!(["vet", "./kept"]));
}

#[test]
fn dry_run_groups_files_without_running_the_command() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "record"
kind = "command"
paths = ["web/**/*.ts"]
fix = "Check files"
cwd = "web"
program = "sh"
args = ["record.sh", "{files}"]
"#,
    );
    repo.write("web/record.sh", "printf '%s\\n' \"$#\" \"$@\" >> log\n");
    repo.write("web/-flag.ts", "");
    repo.write("web/src/a b;$.ts", "");
    repo.write("other.ts", "");

    let preview = repo.tipar(&["check", "--dry-run", "--all"], 0);
    assert!(preview.contains("Scope: all"));
    assert!(preview.contains("record: web/-flag.ts, web/src/a b;$.ts"));
    let plan = repo.check(&["--dry-run"], 0);
    assert!(!repo.0.path().join("web/log").exists());
    assert_eq!(plan["diagnostics"], json!([]));
    let jobs = plan["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["id"], "record");
    let invocation = &jobs[0]["invocation"];
    assert_eq!(invocation["cwd"], "web");
    assert_eq!(invocation["program"], "sh");
    assert_eq!(
        invocation["args"],
        json!(["record.sh", "./-flag.ts", "./src/a b;$.ts"])
    );
    repo.check(&[], 0);
    assert_eq!(repo.read("web/log"), "2\n./-flag.ts\n./src/a b;$.ts\n");
}

#[cfg(unix)]
#[test]
fn eslint_runs_the_project_binary() {
    use std::os::unix::fs::PermissionsExt;

    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "lint"
kind = "eslint"
paths = ["web/**/*.ts"]
cwd = "web"
fix = "Run eslint"
"#,
    );
    repo.write("web/app.ts", "");
    let eslint = "web/node_modules/.bin/eslint";
    repo.write(
        eslint,
        r#"#!/bin/sh
printf '%s\n' "$@" > lint-args
printf '[{"filePath":"%s/app.ts","messages":[{"severity":1,"message":"File ignored because no matching configuration was supplied."}]}]\n' "$PWD"
"#,
    );
    fs::set_permissions(
        repo.0.path().join(eslint),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    repo.check(&[], 0);
    assert!(repo.read("web/lint-args").lines().any(|s| s == "./app.ts"));

    repo.write("web/other.ts", "");
    let incomplete = repo.check(&[], 2);
    assert!(
        incomplete["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("other.ts")
    );

    repo.write(eslint, "#!/bin/sh\necho '[]'\n");
    repo.check(&[], 2);
}

#[test]
fn duplicate_project_checks_explain_how_to_combine_their_paths() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "sources"
kind = "tsc"
cwd = "web"
paths = ["**/*.ts"]
fix = "Fix type errors."
[[rules]]
id = "views"
kind = "tsc"
cwd = "./web"
paths = ["**/*.tsx"]
fix = "Fix type errors."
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
    let message = result["error"]
        .as_str()
        .or_else(|| result["diagnostics"][0]["message"].as_str())
        .unwrap();
    assert!(message.contains("tipar-nonexistent-program"));
}

#[test]
fn invalid_config_reports_a_json_error() {
    let repo = Repo::new();
    repo.write("tipar.toml", "[[rules]]\nkind = 'unknown'\n");
    let result = repo.check(&[], 2);
    assert!(result["error"].as_str().is_some_and(|s| !s.is_empty()));
}
