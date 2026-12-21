use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    Worktree,
    Staged,
    All,
    Base { head: String, merge_base: String },
}

impl Scope {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Staged => "staged",
            Self::All => "all",
            Self::Base { .. } => "base",
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Requirement {
    pub id: String,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    pub description: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Rule {
    pub id: String,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    pub fix: Option<String>,
    #[serde(flatten, deserialize_with = "deserialize_check")]
    pub check: Check,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) enum Check {
    Forbid {},
    Ast {
        pattern: String,
    },
    Command {
        #[serde(default = "root")]
        cwd: PathBuf,
        program: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        project: bool,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        dependencies: Vec<PathBuf>,
        #[serde(default = "default_timeout", deserialize_with = "timeout_seconds")]
        timeout: NonZeroU32,
    },
}

fn deserialize_check<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Check, D::Error> {
    let mut fields = toml::Table::deserialize(input)?;
    if fields.contains_key("pattern") && fields.contains_key("program") {
        return Err(serde::de::Error::custom(
            "set either pattern or program, not both",
        ));
    }
    let default_kind = if fields.contains_key("pattern") {
        "ast"
    } else {
        "command"
    };
    fields.entry("kind").or_insert_with(|| default_kind.into());
    fields.try_into().map_err(serde::de::Error::custom)
}

fn timeout_seconds<'de, D: serde::Deserializer<'de>>(input: D) -> Result<NonZeroU32, D::Error> {
    NonZeroU32::deserialize(input)
        .map_err(|_| serde::de::Error::custom("timeout must be a positive integer in seconds"))
}

fn root() -> PathBuf {
    PathBuf::from(".")
}

fn default_timeout() -> NonZeroU32 {
    NonZeroU32::new(60).expect("the default timeout is positive")
}

#[derive(Debug, Serialize)]
pub(crate) struct Invocation {
    pub cwd: PathBuf,
    pub program: PathBuf,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub project: bool,
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<PathBuf>,
    pub timeout: NonZeroU32,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Finding {
    pub path: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}
