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
    assert!(repo.read("tipar.toml").contains("# [[rules]]"));
    assert_eq!(repo.tipar(&["rules"], 0), "");
    assert_eq!(repo.check(&[], 0)["jobs"], json!([]));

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
fn deletions_trigger_only_surviving_matching_dirs_and_project_commands() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "dirs"
paths = ["**/*.in"]
program = "check"
args = ["{dirs}"]

[[rules]]
id = "project"
paths = ["**/*.in"]
program = "check"

[[rules]]
id = "files"
paths = ["**/*.in"]
program = "check"
args = ["{files}", "{dirs}"]

[[rules]]
id = "forbid"
kind = "forbid"
paths = ["**/*.in"]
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
    assert_eq!(jobs[1]["files"].as_array().unwrap().len(), 5);
    for job in [&jobs[2], &jobs[3]] {
        assert_eq!(job["files"], json!(["kept/b.in", "other/nested/b.in"]));
    }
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
paths = ["web/**/*.ts"]
cwd = "web"
program = "sh"
args = ["record.sh", "{files}", "x{dirs}", "{dirs}"]
"#,
    );
    repo.write("web/record.sh", "printf '%s\\n' \"$#\" \"$@\" >> log\n");
    repo.write("web/-flag.ts", "");
    repo.write("web/src/a b;$.ts", "");
    repo.write("web/src/z.ts", "");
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
        json!([
            "record.sh",
            "./-flag.ts",
            "./src/a b;$.ts",
            "./src/z.ts",
            "x{dirs}",
            ".",
            "./src"
        ])
    );
    repo.check(&[], 0);
    assert_eq!(
        repo.read("web/log"),
        "6\n./-flag.ts\n./src/a b;$.ts\n./src/z.ts\nx{dirs}\n.\n./src\n"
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
cwd = "web"
paths = ["**/*.ts"]
[[rules]]
id = "views"
program = "check"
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
    let message = result["error"]
        .as_str()
        .or_else(|| result["diagnostics"][0]["message"].as_str())
        .unwrap();
    assert!(message.contains("tipar-nonexistent-program"));
}

#[test]
fn command_failure_preserves_both_streams_without_a_fix() {
    let repo = Repo::new();
    repo.write(
        "tipar.toml",
        r#"
[[rules]]
id = "check"
paths = ["input"]
program = "sh"
args = ["-c", "echo '[{}]'; echo details >&2; exit 7"]
"#,
    );
    repo.write("input", "");
    let rules = repo.tipar(&["rules"], 0);
    repo.write("tipar.toml", &rules);
    let check = repo.check(&[], 1);
    let finding = &check["diagnostics"][0];
    assert!(finding["fix"].is_null());
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("[{}]\ndetails")
    );
    assert!(!repo.tipar(&["check"], 1).contains("Fix:"));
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
    assert!(text.contains("src/time.ts:2:3: business-clock"));
    assert!(text.contains("Fix: Use businessNow() instead."));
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
pattern = "log($$$ARGS)"
"#,
    );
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
        let message = check["diagnostics"][0]["message"].as_str().unwrap();
        assert!(
            message.contains(expected) && message.contains(file),
            "{message}"
        );
    }
}
