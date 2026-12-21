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
        #[serde(default)]
        args: Vec<String>,
    },
}

fn deserialize_check<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Check, D::Error> {
    let mut fields = toml::Table::deserialize(input)?;
    let default_kind = if fields.contains_key("pattern") {
        "ast"
    } else {
        "command"
    };
    fields.entry("kind").or_insert_with(|| default_kind.into());
    fields.try_into().map_err(|error| {
        serde::de::Error::custom(format!(
            "{error}. Set either pattern or program, or use kind = \"forbid\" for a path rule"
        ))
    })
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
