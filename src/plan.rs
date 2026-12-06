//! Turns a config, the environment and a request (mode, targets, platform)
//! into everything needed to write compile commands or build. Pure: the
//! environment arrives as a record.

use crate::config::{Config, SourceGroup};
use crate::flags::{self, Split};
use crate::targets::{self, Platform, Resolved, ResolvedTarget};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Language {
    C,
    Cpp,
}

/// Tool variables read from the process environment. A variable that is set,
/// even to an empty string, replaces the matching config value.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub cc: Option<String>,
    pub cxx: Option<String>,
    pub cflags: Option<String>,
    pub cxxflags: Option<String>,
    pub cppflags: Option<String>,
    pub ldflags: Option<String>,
    pub ar: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub mode: Option<String>,
    /// Targets to build or show; empty means all.
    pub target_names: Vec<String>,
    pub platform: Platform,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub language: Language,
    pub compiler: String,
    /// `-std=...`, compile flags, then preprocessor flags.
    pub flags: Vec<String>,
    /// Groups shown to the editor.
    pub groups: Vec<SourceGroup>,
    pub external_includes: Vec<String>,
    pub output_dir: String,
    pub exclude_patterns: Vec<String>,
    /// Targets to build, each after the libraries it links.
    pub targets: Vec<ResolvedTarget>,
    /// Every group the selected targets compile.
    pub build_groups: Vec<SourceGroup>,
    /// Shared linker flags: `build.linker.flags`, then the mode's `linker_flags`.
    pub linker_flags: Vec<String>,
    pub archiver: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Planned {
    Ready(Box<Plan>),
    Invalid(String),
}

#[must_use]
pub fn parse_language(name: &str) -> Option<Language> {
    match name {
        "c" => Some(Language::C),
        "c++" | "cpp" | "cxx" => Some(Language::Cpp),
        _ => None,
    }
}

#[must_use]
pub fn empty_environment() -> Environment {
    Environment {
        cc: None,
        cxx: None,
        cflags: None,
        cxxflags: None,
        cppflags: None,
        ldflags: None,
        ar: None,
    }
}

#[must_use]
pub fn default_request() -> Request {
    Request {
        mode: None,
        target_names: Vec::new(),
        platform: Platform::Linux,
    }
}

/// Groups for the editor: the named targets' groups, else an older mode's
/// `source_groups`, else every group. A mode always adds its `extra_flags`.
#[must_use]
pub fn plan(config: &Config, environment: &Environment, request: &Request) -> Planned {
    let Some(language) = parse_language(&config.project.language) else {
        return Planned::Invalid(format!(
            "unknown project.language '{}' (use c, c++, cpp or cxx)",
            config.project.language
        ));
    };
    if config.source_groups.is_empty() {
        return Planned::Invalid("no source_groups in config".to_string());
    }
    let mode_name = request.mode.as_deref();
    let mode = match mode_name {
        None => None,
        Some(name) => match config.build.modes.get(name) {
            Some(mode) => Some(mode),
            None => return Planned::Invalid(unknown_mode(config, name)),
        },
    };
    let all_targets = match targets::resolve(config, mode_name, request.platform) {
        Resolved::Targets(resolved) => resolved,
        Resolved::Invalid(message) => return Planned::Invalid(message),
    };
    let selected = match targets::select(&all_targets, &request.target_names) {
        Resolved::Targets(selected) => selected,
        Resolved::Invalid(message) => return Planned::Invalid(message),
    };
    let build_groups = groups_named(
        config,
        selected.iter().flat_map(|target| &target.source_groups),
    );
    let groups = if !request.target_names.is_empty() {
        build_groups.clone()
    } else if let Some(mode) = mode.filter(|mode| !mode.source_groups.is_empty()) {
        groups_named(config, mode.source_groups.iter())
    } else {
        config.source_groups.clone()
    };

    let extra_flags = mode
        .map(|mode| mode.extra_flags.clone())
        .unwrap_or_default();
    let compile_flags = match compile_flags(config, environment, language, &extra_flags) {
        Split::Words(words) => words,
        Split::UnterminatedQuote => {
            return Planned::Invalid(unterminated(flags_variable(language)));
        }
    };
    let preprocessor_flags = match preprocessor_flags(config, environment) {
        Split::Words(words) => words,
        Split::UnterminatedQuote => return Planned::Invalid(unterminated("CPPFLAGS")),
    };
    let mode_linker_flags = mode
        .map(|mode| mode.linker_flags.clone())
        .unwrap_or_default();
    let linker_flags = match linker_flags(config, environment, &mode_linker_flags) {
        Split::Words(words) => words,
        Split::UnterminatedQuote => return Planned::Invalid(unterminated("LDFLAGS")),
    };

    let standard = config
        .project
        .standard
        .iter()
        .map(|standard| format!("-std={standard}"));
    Planned::Ready(Box::new(Plan {
        language,
        compiler: compiler(config, environment, language),
        flags: standard
            .chain(compile_flags)
            .chain(preprocessor_flags)
            .collect(),
        groups,
        external_includes: config.dependencies.external_includes.clone(),
        output_dir: mode
            .and_then(|mode| mode.output_dir.clone())
            .or_else(|| config.build.output_dir.clone())
            .unwrap_or_else(|| "build".to_string()),
        exclude_patterns: config.build.exclude_patterns.clone(),
        targets: selected,
        build_groups,
        linker_flags,
        archiver: environment.ar.clone().unwrap_or_else(|| "ar".to_string()),
    }))
}

/// Groups with the given names, in config order, each once.
fn groups_named<'a>(config: &Config, names: impl Iterator<Item = &'a String>) -> Vec<SourceGroup> {
    let wanted: Vec<&String> = names.collect();
    config
        .source_groups
        .iter()
        .filter(|group| wanted.contains(&&group.name))
        .cloned()
        .collect()
}

fn unknown_mode(config: &Config, mode_name: &str) -> String {
    let available: Vec<&str> = config.build.modes.keys().map(String::as_str).collect();
    format!(
        "mode '{mode_name}' is not in build.modes (available: {})",
        if available.is_empty() {
            "none".to_string()
        } else {
            available.join(", ")
        }
    )
}

fn compiler(config: &Config, environment: &Environment, language: Language) -> String {
    let from_environment = match language {
        Language::C => environment.cc.clone(),
        Language::Cpp => environment.cxx.clone(),
    };
    let default = match language {
        Language::C => "gcc",
        Language::Cpp => "g++",
    };
    from_environment
        .or_else(|| config.compiler.compiler_path.clone())
        .unwrap_or_else(|| default.to_string())
}

fn compile_flags(
    config: &Config,
    environment: &Environment,
    language: Language,
    extra_flags: &[String],
) -> Split {
    let from_environment = match language {
        Language::C => environment.cflags.as_deref(),
        Language::Cpp => environment.cxxflags.as_deref(),
    };
    match from_environment {
        Some(text) => flags::split(text),
        None => Split::Words(
            config
                .compiler
                .flags
                .iter()
                .chain(extra_flags)
                .cloned()
                .collect(),
        ),
    }
}

fn preprocessor_flags(config: &Config, environment: &Environment) -> Split {
    match environment.cppflags.as_deref() {
        Some(text) => flags::split(text),
        None => Split::Words(
            config
                .compiler
                .defines
                .iter()
                .map(|define| format!("-D{define}"))
                .collect(),
        ),
    }
}

fn linker_flags(config: &Config, environment: &Environment, mode_linker_flags: &[String]) -> Split {
    environment.ldflags.as_deref().map_or_else(
        || {
            let shared = config.build.linker.iter().flat_map(|linker| &linker.flags);
            Split::Words(shared.chain(mode_linker_flags).cloned().collect())
        },
        flags::split,
    )
}

fn flags_variable(language: Language) -> &'static str {
    match language {
        Language::C => "CFLAGS",
        Language::Cpp => "CXXFLAGS",
    }
}

fn unterminated(variable: &str) -> String {
    format!("{variable} has an unterminated quote")
}
