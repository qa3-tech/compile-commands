//! Targets: what to produce. Resolves explicit `targets`, or the one implicit
//! target of an older mode-based config, validates them and orders them so
//! every target comes after the libraries it links.

use crate::config::{Config, FileCopy, Target};
use std::path::{Component, Path};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TargetKind {
    Executable,
    Static,
    Dynamic,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Platform {
    Linux,
    MacOs,
    Windows,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTarget {
    pub name: String,
    pub kind: TargetKind,
    pub output_file: String,
    pub source_groups: Vec<String>,
    pub link_targets: Vec<String>,
    pub linker_flags: Vec<String>,
    pub files: Vec<FileCopy>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Resolved {
    /// Dependencies first.
    Targets(Vec<ResolvedTarget>),
    Invalid(String),
}

/// Maps `std::env::consts::OS` to a platform; other systems name files like Linux.
#[must_use]
pub fn platform_from_os(os: &str) -> Platform {
    match os {
        "macos" | "ios" => Platform::MacOs,
        "windows" => Platform::Windows,
        _ => Platform::Linux,
    }
}

#[must_use]
pub fn parse_kind(text: &str) -> Option<TargetKind> {
    match text {
        "executable" => Some(TargetKind::Executable),
        "static" => Some(TargetKind::Static),
        "dynamic" => Some(TargetKind::Dynamic),
        _ => None,
    }
}

#[must_use]
pub fn default_output(name: &str, kind: TargetKind, platform: Platform) -> String {
    match kind {
        TargetKind::Executable => match platform {
            Platform::Windows => format!("{name}.exe"),
            Platform::Linux | Platform::MacOs => name.to_string(),
        },
        TargetKind::Static => format!("lib{name}.a"),
        TargetKind::Dynamic => match platform {
            Platform::Windows => format!("{name}.dll"),
            Platform::MacOs => format!("lib{name}.dylib"),
            Platform::Linux => format!("lib{name}.so"),
        },
    }
}

/// Every target, dependencies first. Without `targets`, a mode that lists
/// `source_groups` yields one implicit target; otherwise there are none.
#[must_use]
pub fn resolve(config: &Config, mode_name: Option<&str>, platform: Platform) -> Resolved {
    let mode = mode_name.and_then(|name| config.build.modes.get(name));
    if config.targets.is_empty() {
        return match mode {
            Some(mode) if !mode.source_groups.is_empty() => {
                implicit_target(config, mode_name, platform)
            }
            _ => Resolved::Targets(Vec::new()),
        };
    }
    if let Some(name) = mode_name
        && let Some(mode) = mode
        && !mode.source_groups.is_empty()
    {
        return Resolved::Invalid(format!(
            "mode '{name}' lists source_groups; with targets, a mode holds flags only"
        ));
    }
    let mut resolved = Vec::new();
    for target in &config.targets {
        match resolve_target(config, target, platform) {
            Resolved::Targets(mut one) => resolved.append(&mut one),
            invalid @ Resolved::Invalid(_) => return invalid,
        }
    }
    if let Some(message) = check_links(&resolved) {
        return Resolved::Invalid(message);
    }
    order(resolved)
}

/// The named targets and every library they link, in build order.
/// No names selects every target.
#[must_use]
pub fn select(targets: &[ResolvedTarget], names: &[String]) -> Resolved {
    if names.is_empty() {
        return Resolved::Targets(targets.to_vec());
    }
    let mut wanted: Vec<String> = Vec::new();
    let mut pending: Vec<String> = names.to_vec();
    while let Some(name) = pending.pop() {
        if wanted.contains(&name) {
            continue;
        }
        let Some(target) = targets.iter().find(|target| target.name == name) else {
            let available: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
            return Resolved::Invalid(format!(
                "target '{name}' does not exist (available: {})",
                if available.is_empty() {
                    "none".to_string()
                } else {
                    available.join(", ")
                }
            ));
        };
        pending.extend(target.link_targets.iter().cloned());
        wanted.push(name);
    }
    Resolved::Targets(
        targets
            .iter()
            .filter(|target| wanted.contains(&target.name))
            .cloned()
            .collect(),
    )
}

/// Targets this one links, directly or through other libraries, in the order
/// a linker needs: each library before the libraries it uses.
#[must_use]
pub fn link_closure<'a>(
    targets: &'a [ResolvedTarget],
    target: &ResolvedTarget,
) -> Vec<&'a ResolvedTarget> {
    let mut needed: Vec<&str> = Vec::new();
    let mut pending: Vec<&str> = target.link_targets.iter().map(String::as_str).collect();
    while let Some(name) = pending.pop() {
        if needed.contains(&name) {
            continue;
        }
        needed.push(name);
        if let Some(found) = targets.iter().find(|candidate| candidate.name == name) {
            pending.extend(found.link_targets.iter().map(String::as_str));
        }
    }
    targets
        .iter()
        .rev()
        .filter(|candidate| needed.contains(&candidate.name.as_str()))
        .collect()
}

fn implicit_target(config: &Config, mode_name: Option<&str>, platform: Platform) -> Resolved {
    let Some(mode) = mode_name.and_then(|name| config.build.modes.get(name)) else {
        return Resolved::Targets(Vec::new());
    };
    let type_text = mode
        .output_type
        .clone()
        .or_else(|| config.build.output_type.clone());
    let kind = match type_text.as_deref().map(parse_kind) {
        None => TargetKind::Executable,
        Some(Some(kind)) => kind,
        Some(None) => return Resolved::Invalid(unknown_kind(type_text.as_deref().unwrap_or(""))),
    };
    let name = if config.project.name.is_empty() {
        "app".to_string()
    } else {
        config.project.name.clone()
    };
    let output_file = mode
        .output_name
        .clone()
        .or_else(|| config.build.output.clone())
        .unwrap_or_else(|| default_output(&name, kind, platform));
    let target = ResolvedTarget {
        name,
        kind,
        output_file,
        source_groups: mode.source_groups.clone(),
        link_targets: Vec::new(),
        linker_flags: Vec::new(),
        files: Vec::new(),
    };
    match check_groups(config, &target) {
        Some(message) => Resolved::Invalid(message),
        None => Resolved::Targets(vec![target]),
    }
}

fn resolve_target(config: &Config, target: &Target, platform: Platform) -> Resolved {
    if target.name.is_empty()
        || !target
            .name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character))
    {
        return Resolved::Invalid(format!(
            "target name '{}' must be letters, digits, '-', '_' or '.'",
            target.name
        ));
    }
    if config
        .targets
        .iter()
        .filter(|other| other.name == target.name)
        .count()
        > 1
    {
        return Resolved::Invalid(format!("target name '{}' is used twice", target.name));
    }
    let Some(kind) = parse_kind(&target.target_type) else {
        return Resolved::Invalid(format!(
            "target '{}': {}",
            target.name,
            unknown_kind(&target.target_type)
        ));
    };
    if target.source_groups.is_empty() {
        return Resolved::Invalid(format!("target '{}' lists no source_groups", target.name));
    }
    if let Some(copy) = target
        .files
        .iter()
        .find(|copy| !is_inside(copy.to.as_deref().unwrap_or(".")))
    {
        return Resolved::Invalid(format!(
            "target '{}': files 'to: {}' must be a relative path inside the output folder",
            target.name,
            copy.to.as_deref().unwrap_or("")
        ));
    }
    if let Some(copy) = target.files.iter().find(|copy| copy.from.is_empty()) {
        return Resolved::Invalid(format!(
            "target '{}': a files entry has an empty 'from' ({copy:?})",
            target.name
        ));
    }
    let resolved = ResolvedTarget {
        name: target.name.clone(),
        kind,
        output_file: target
            .output
            .clone()
            .unwrap_or_else(|| default_output(&target.name, kind, platform)),
        source_groups: target.source_groups.clone(),
        link_targets: target.link_targets.clone(),
        linker_flags: target.linker_flags.clone(),
        files: target.files.clone(),
    };
    match check_groups(config, &resolved) {
        Some(message) => Resolved::Invalid(message),
        None => Resolved::Targets(vec![resolved]),
    }
}

fn check_groups(config: &Config, target: &ResolvedTarget) -> Option<String> {
    target
        .source_groups
        .iter()
        .find(|name| {
            !config
                .source_groups
                .iter()
                .any(|group| &group.name == *name)
        })
        .map(|name| {
            format!(
                "target '{}' names source group '{name}', which does not exist",
                target.name
            )
        })
}

fn check_links(targets: &[ResolvedTarget]) -> Option<String> {
    for target in targets {
        for linked_name in &target.link_targets {
            if linked_name == &target.name {
                return Some(format!("target '{}' links itself", target.name));
            }
            match targets
                .iter()
                .find(|candidate| &candidate.name == linked_name)
            {
                None => {
                    return Some(format!(
                        "target '{}' links '{linked_name}', which is not a target",
                        target.name
                    ));
                }
                Some(linked) if linked.kind == TargetKind::Executable => {
                    return Some(format!(
                        "target '{}' links '{linked_name}', an executable; only libraries can be linked",
                        target.name
                    ));
                }
                Some(_) => {}
            }
        }
    }
    None
}

/// Orders targets so each comes after everything it links, keeping the
/// written order otherwise. Reports a cycle instead of looping.
fn order(targets: Vec<ResolvedTarget>) -> Resolved {
    let mut placed: Vec<ResolvedTarget> = Vec::new();
    let mut remaining = targets;
    while !remaining.is_empty() {
        let mut ready: Vec<ResolvedTarget> = Vec::new();
        let mut waiting: Vec<ResolvedTarget> = Vec::new();
        for target in remaining {
            if target
                .link_targets
                .iter()
                .all(|name| placed.iter().any(|done| &done.name == name))
            {
                ready.push(target);
            } else {
                waiting.push(target);
            }
        }
        if ready.is_empty() {
            let names: Vec<&str> = waiting.iter().map(|target| target.name.as_str()).collect();
            return Resolved::Invalid(format!(
                "targets link each other in a cycle: {}",
                names.join(", ")
            ));
        }
        placed.extend(ready);
        remaining = waiting;
    }
    Resolved::Targets(placed)
}

fn is_inside(path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

fn unknown_kind(text: &str) -> String {
    format!("unknown type '{text}' (use executable, static or dynamic)")
}
