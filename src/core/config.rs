//! `project.yaml` as data. Unknown keys are errors, so a typo cannot be ignored.

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub project: Project,
    pub compiler: Compiler,
    #[serde(default)]
    pub source_groups: Vec<SourceGroup>,
    #[serde(default = "empty_dependencies")]
    pub dependencies: Dependencies,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default = "empty_build")]
    pub build: Build,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    #[serde(default)]
    pub name: String,
    /// Source file extensions without the dot, such as `[c]` or `[cpp, c]`.
    pub language: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compiler {
    pub compiler_path: String,
    /// Every compile flag, including `-std=...`; c2 adds none of its own.
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub defines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceGroup {
    pub name: String,
    #[serde(default)]
    pub source_dirs: Vec<String>,
    #[serde(default)]
    pub include_dirs: Vec<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub defines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependencies {
    #[serde(default)]
    pub external_includes: Vec<String>,
}

/// An artifact to produce: an executable, a static library or a shared library.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub name: String,
    #[serde(rename = "type", default = "default_target_type")]
    pub target_type: String,
    /// File name in the output folder; defaults from the name and type.
    pub output: Option<String>,
    #[serde(default)]
    pub source_groups: Vec<String>,
    /// Library targets this target links against.
    #[serde(default)]
    pub link_targets: Vec<String>,
    #[serde(default)]
    pub linker_flags: Vec<String>,
    /// Files or folders copied into the output folder.
    #[serde(default)]
    pub files: Vec<FileCopy>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileCopy {
    pub from: String,
    /// Path inside the output folder; defaults to the source's file name.
    pub to: Option<String>,
}

/// Build settings shared by every target. Without `targets`, `output`, `type`
/// and a mode's `source_groups`, `output_name` and `type` describe one implicit
/// target, as in configs written for the earlier build script.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub output: Option<String>,
    pub output_dir: Option<String>,
    #[serde(rename = "type")]
    pub output_type: Option<String>,
    pub linker: Option<Linker>,
    #[serde(default)]
    pub modes: BTreeMap<String, Mode>,
    #[serde(default)]
    pub exclude_patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linker {
    #[serde(default)]
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub output_dir: Option<String>,
    pub output_name: Option<String>,
    #[serde(default)]
    pub source_groups: Vec<String>,
    #[serde(default)]
    pub extra_flags: Vec<String>,
    #[serde(default)]
    pub linker_flags: Vec<String>,
    #[serde(rename = "type")]
    pub output_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigParse {
    Parsed(Box<Config>),
    Invalid(String),
}

/// A fix to show when every phrase appears in a parse error.
struct Hint {
    phrases: &'static [&'static str],
    fix: &'static str,
}

/// Fixes for configs written before `language` became a list and before
/// `standard` moved into `compiler.flags`.
const HINTS: [Hint; 4] = [
    Hint {
        phrases: &["unknown field `standard`"],
        fix: "project.standard is gone: put the flag in compiler.flags, such as -std=c23",
    },
    Hint {
        phrases: &["language:", "expected sequence"],
        fix: "project.language lists source extensions: language: [c]",
    },
    Hint {
        phrases: &["missing field `language`"],
        fix: "add the source extensions to project, such as language: [c]",
    },
    Hint {
        phrases: &["missing field `compiler"],
        fix: "set the compiler, such as compiler: {compiler_path: gcc}",
    },
];

/// Parses `project.yaml` text.
#[must_use]
pub fn parse(text: &str) -> ConfigParse {
    match serde_saphyr::from_str::<Config>(text) {
        Ok(config) => ConfigParse::Parsed(Box::new(config)),
        Err(error) => ConfigParse::Invalid(with_hints(&error.to_string())),
    }
}

fn with_hints(message: &str) -> String {
    HINTS
        .iter()
        .filter(|hint| hint.phrases.iter().all(|phrase| message.contains(phrase)))
        .fold(message.to_string(), |text, hint| {
            format!("{text}\nhint: {}", hint.fix)
        })
}

fn default_target_type() -> String {
    "executable".to_string()
}

fn empty_dependencies() -> Dependencies {
    Dependencies {
        external_includes: Vec::new(),
    }
}

fn empty_build() -> Build {
    Build {
        output: None,
        output_dir: None,
        output_type: None,
        linker: None,
        modes: BTreeMap::new(),
        exclude_patterns: Vec::new(),
    }
}
