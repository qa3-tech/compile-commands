//! Turns a plan and the files found into build steps: compile each object
//! once, link or archive each target in order, copy each target's files.
//! Also decides staleness from modification times gathered by the edge.

use crate::core::entries::{self, Duplicate, GroupFiles};
use crate::core::plan::Plan;
use crate::core::targets::{self, ResolvedTarget, TargetKind};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq)]
pub struct CompileStep {
    pub group: String,
    pub source: String,
    pub object: String,
    /// Read when present; the compiler writes it only if the flags ask.
    pub depfile: String,
    /// Stores the arguments of the last successful compile.
    pub command_file: String,
    pub arguments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkStep {
    pub target: String,
    pub kind: TargetKind,
    pub output: String,
    /// Objects and linked libraries; the output is stale when one is newer.
    pub inputs: Vec<String>,
    pub command_file: String,
    pub arguments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyStep {
    pub target: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildPlan {
    pub compiles: Vec<CompileStep>,
    /// Dependencies first.
    pub links: Vec<LinkStep>,
    pub copies: Vec<CopyStep>,
    pub duplicates: Vec<Duplicate>,
    /// Targets whose source groups hold no files.
    pub empty_targets: Vec<String>,
}

/// Modification times of an output and its inputs. `None` means missing.
#[derive(Debug, Clone, PartialEq)]
pub struct Freshness {
    pub output: Option<SystemTime>,
    pub inputs: Vec<Option<SystemTime>>,
    pub command_changed: bool,
}

/// Stale when the command changed, the output or an input is missing, or an
/// input is newer than the output.
#[must_use]
pub fn is_stale(freshness: &Freshness) -> bool {
    let Some(output_time) = freshness.output else {
        return true;
    };
    freshness.command_changed
        || freshness
            .inputs
            .iter()
            .any(|input| input.is_none_or(|input_time| input_time > output_time))
}

/// Exact text of a command, stored to notice flag changes between builds.
///
/// # Panics
/// Never in practice: a list of strings always serializes.
#[must_use]
pub fn command_text(arguments: &[String]) -> String {
    serde_json::to_string(arguments).expect("a list of strings always serializes")
}

#[must_use]
pub fn build_plan(plan: &Plan, discovered: &[GroupFiles]) -> BuildPlan {
    let mut steps = BuildPlan {
        compiles: Vec::new(),
        links: Vec::new(),
        copies: Vec::new(),
        duplicates: Vec::new(),
        empty_targets: Vec::new(),
    };
    let mut compiled: BTreeSet<String> = BTreeSet::new();

    for target in &plan.targets {
        let objects = target_objects(plan, target, discovered, &mut compiled, &mut steps);
        if objects.is_empty() {
            steps.empty_targets.push(target.name.clone());
            continue;
        }
        steps.links.push(link_step(plan, target, objects));
        steps
            .copies
            .extend(target.files.iter().map(|copy| CopyStep {
                target: target.name.clone(),
                from: copy.from.clone(),
                to: copy_destination(&plan.output_dir, &copy.from, copy.to.as_deref()),
            }));
    }
    steps
}

/// Objects of one target. Adds a compile step for each object not compiled
/// yet; a file found by two of the target's groups keeps the first.
fn target_objects(
    plan: &Plan,
    target: &ResolvedTarget,
    discovered: &[GroupFiles],
    compiled: &mut BTreeSet<String>,
    steps: &mut BuildPlan,
) -> Vec<String> {
    let group_names: Vec<&str> = target.source_groups.iter().map(String::as_str).collect();
    let assigned = entries::assign(&group_names, discovered);
    steps.duplicates.extend(assigned.duplicates);
    let mut objects = Vec::new();
    for owned in assigned.files {
        let Some(group) = plan
            .build_groups
            .iter()
            .find(|group| group.name == owned.group_name)
        else {
            continue;
        };
        let object = entries::object_path(&plan.output_dir, &group.name, &owned.file);
        if compiled.insert(object.clone()) {
            steps.compiles.push(CompileStep {
                group: group.name.clone(),
                arguments: entries::arguments(plan, group, &owned.file, &object),
                depfile: depfile_path(&object),
                command_file: format!("{object}.command"),
                object: object.clone(),
                source: owned.file,
            });
        }
        objects.push(object);
    }
    objects
}

fn link_step(plan: &Plan, target: &ResolvedTarget, objects: Vec<String>) -> LinkStep {
    let output = output_path(&plan.output_dir, &target.output_file);
    let command_file = Path::new(&plan.output_dir)
        .join("obj")
        .join(format!("{}.link.command", target.name))
        .to_string_lossy()
        .into_owned();
    let inputs: Vec<String> = match target.kind {
        TargetKind::Static => objects,
        TargetKind::Executable | TargetKind::Dynamic => {
            let libraries = targets::link_closure(&plan.targets, target)
                .into_iter()
                .map(|library| output_path(&plan.output_dir, &library.output_file));
            objects.into_iter().chain(libraries).collect()
        }
    };
    let arguments = match target.kind {
        TargetKind::Static => [plan.archiver.clone(), "rcs".to_string(), output.clone()]
            .into_iter()
            .chain(inputs.iter().cloned())
            .collect(),
        TargetKind::Executable | TargetKind::Dynamic => std::iter::once(plan.compiler.clone())
            .chain(inputs.iter().cloned())
            .chain(plan.linker_flags.iter().cloned())
            .chain(target.linker_flags.iter().cloned())
            .chain(["-o".to_string(), output.clone()])
            .collect(),
    };
    LinkStep {
        target: target.name.clone(),
        kind: target.kind,
        output,
        inputs,
        command_file,
        arguments,
    }
}

/// Where GCC and Clang write dependencies when the user's flags include
/// `-MMD` or `-MD`: the object path with `.o` replaced by `.d`.
#[must_use]
pub fn depfile_path(object: &str) -> String {
    format!("{}.d", object.strip_suffix(".o").unwrap_or(object))
}

fn output_path(output_dir: &str, file: &str) -> String {
    Path::new(output_dir)
        .join(file)
        .to_string_lossy()
        .into_owned()
}

/// `to` inside the output folder, or the source's own name there.
fn copy_destination(output_dir: &str, from: &str, to: Option<&str>) -> String {
    let relative = match to {
        Some(path) => path.to_string(),
        None => Path::new(from).file_name().map_or_else(
            || from.to_string(),
            |name| name.to_string_lossy().into_owned(),
        ),
    };
    output_path(output_dir, &relative)
}
