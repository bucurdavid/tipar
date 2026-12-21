use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scope {
    Worktree,
    Staged,
    All,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Rule {
    pub id: String,
    pub paths: Vec<String>,
    pub fix: String,
    #[serde(flatten)]
    pub check: Check,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) enum Check {
    Forbid {},
    Ast {
        pattern: String,
    },
    Eslint {
        #[serde(default = "root")]
        cwd: PathBuf,
    },
    Tsc {
        #[serde(default = "root")]
        cwd: PathBuf,
    },
    GoVet {
        #[serde(default = "root")]
        cwd: PathBuf,
    },
    Command {
        #[serde(default = "root")]
        cwd: PathBuf,
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

fn root() -> PathBuf {
    PathBuf::from(".")
}

#[derive(Debug, Serialize)]
pub(crate) struct Invocation {
    pub cwd: PathBuf,
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Finding {
    pub path: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}
