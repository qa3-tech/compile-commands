//! Turns a config, the environment and a request (mode, targets, platform)
//! into everything needed to write compile commands or build. Pure: the
//! environment arrives as a record.

use crate::core::config::{Config, SourceGroup};
use crate::core::flags::{self, Split};
use crate::core::targets::{self, Platform, Resolved, ResolvedTarget};

/// Tool variables read from the process environment. A variable that is set,
/// even to an empty string, replaces the matching config value.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub cc: Option<String>,
    pub cflags: Option<String>,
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
    /// Source file extensions, without the dot.
    pub extensions: Vec<String>,
    pub compiler: String,
    /// Compile flags, then preprocessor flags.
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
pub fn empty_environment() -> Environment {
    Environment {
        cc: None,
        cflags: None,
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
    if let Some(message) = check_extensions(&config.project.language) {
        return Planned::Invalid(message);
    }
    if config.source_groups.is_empty() {
        return Planned::Invalid("no source_groups in config".to_string());
    }
    let mode_name = request.mode.as_deref();
    if let Some(name) = mode_name
        && !config.build.modes.contains_key(name)
    {
        return Planned::Invalid(unknown_mode(config, name));
    }
    let mode = mode_name.and_then(|name| config.build.modes.get(name));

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
    let mode_groups = mode
        .map(|mode| &mode.source_groups)
        .filter(|names| !names.is_empty());
    let groups = if !request.target_names.is_empty() {
        build_groups.clone()
    } else if let Some(names) = mode_groups {
        groups_named(config, names.iter())
    } else {
        config.source_groups.clone()
    };

    let extra_flags: &[String] = match mode {
        Some(mode) => &mode.extra_flags,
        None => &[],
    };
    let Split::Words(compile_flags) = compile_flags(config, environment, extra_flags) else {
        return Planned::Invalid(unterminated("CFLAGS"));
    };
    let Split::Words(preprocessor_flags) = preprocessor_flags(config, environment) else {
        return Planned::Invalid(unterminated("CPPFLAGS"));
    };
    let mode_linker_flags: &[String] = match mode {
        Some(mode) => &mode.linker_flags,
        None => &[],
    };
    let Split::Words(linker_flags) = linker_flags(config, environment, mode_linker_flags) else {
        return Planned::Invalid(unterminated("LDFLAGS"));
    };

    Planned::Ready(Box::new(Plan {
        extensions: config.project.language.clone(),
        compiler: environment
            .cc
            .clone()
            .unwrap_or_else(|| config.compiler.compiler_path.clone()),
        flags: compile_flags
            .into_iter()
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

/// `project.language` must list at least one extension, each without a dot.
fn check_extensions(extensions: &[String]) -> Option<String> {
    if extensions.is_empty() {
        return Some("project.language lists no extensions; add some, such as [c]".to_string());
    }
    extensions
        .iter()
        .find(|extension| extension.is_empty() || extension.contains(['.', '/', '\\']))
        .map(|extension| {
            format!(
                "project.language entry '{extension}' must be an extension without the dot, such as c"
            )
        })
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
    let listed = match available.as_slice() {
        [] => "none".to_string(),
        names => names.join(", "),
    };
    format!("mode '{mode_name}' is not in build.modes (available: {listed})")
}

fn compile_flags(config: &Config, environment: &Environment, extra_flags: &[String]) -> Split {
    match environment.cflags.as_deref() {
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
    match environment.ldflags.as_deref() {
        Some(text) => flags::split(text),
        None => {
            let shared = config.build.linker.iter().flat_map(|linker| &linker.flags);
            Split::Words(shared.chain(mode_linker_flags).cloned().collect())
        }
    }
}

fn unterminated(variable: &str) -> String {
    format!("{variable} has an unterminated quote")
}
