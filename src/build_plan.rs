//! Turns a plan and the files found into build steps: compile each object
//! once, link or archive each target in order, copy each target's files.
//! Also decides staleness from modification times gathered by the edge.

use crate::entries::{self, Duplicate, GroupFiles};
use crate::plan::Plan;
use crate::targets::{self, ResolvedTarget, TargetKind};
use std::collections::BTreeMap;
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
    let mut compiles: Vec<CompileStep> = Vec::new();
    let mut duplicates = Vec::new();
    let mut empty_targets = Vec::new();
    let mut links = Vec::new();
    let mut copies = Vec::new();

    for target in &plan.targets {
        let objects = target_objects(plan, target, discovered, &mut compiles, &mut duplicates);
        if objects.is_empty() {
            empty_targets.push(target.name.clone());
            continue;
        }
        links.push(link_step(plan, target, objects));
        copies.extend(target.files.iter().map(|copy| CopyStep {
            target: target.name.clone(),
            from: copy.from.clone(),
            to: copy_destination(&plan.output_dir, &copy.from, copy.to.as_deref()),
        }));
    }
    BuildPlan {
        compiles,
        links,
        copies,
        duplicates,
        empty_targets,
    }
}

/// Objects of one target. Adds compile steps for objects not seen before; a
/// file found by two of the target's groups keeps the first.
fn target_objects(
    plan: &Plan,
    target: &ResolvedTarget,
    discovered: &[GroupFiles],
    compiles: &mut Vec<CompileStep>,
    duplicates: &mut Vec<Duplicate>,
) -> Vec<String> {
    let mut owning_group: BTreeMap<String, String> = BTreeMap::new();
    let mut objects = Vec::new();
    for group_name in &target.source_groups {
        let Some(group) = plan
            .build_groups
            .iter()
            .find(|group| &group.name == group_name)
        else {
            continue;
        };
        let files = discovered
            .iter()
            .filter(|found| &found.group_name == group_name)
            .flat_map(|found| &found.files);
        for file in files {
            if let Some(kept_group) = owning_group.get(file) {
                duplicates.push(Duplicate {
                    file: file.clone(),
                    kept_group: kept_group.clone(),
                    skipped_group: group_name.clone(),
                });
                continue;
            }
            owning_group.insert(file.clone(), group_name.clone());
            let object = entries::object_path(&plan.output_dir, group_name, file);
            if !compiles.iter().any(|step| step.object == object) {
                let depfile = depfile_path(&object);
                let arguments = entries::arguments(plan, group, file, &object);
                compiles.push(CompileStep {
                    group: group_name.clone(),
                    source: file.clone(),
                    command_file: format!("{object}.command"),
                    object: object.clone(),
                    depfile,
                    arguments,
                });
            }
            objects.push(object);
        }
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
    if target.kind == TargetKind::Static {
        let arguments = [plan.archiver.clone(), "rcs".to_string(), output.clone()]
            .into_iter()
            .chain(objects.iter().cloned())
            .collect();
        return LinkStep {
            target: target.name.clone(),
            kind: target.kind,
            output,
            inputs: objects,
            command_file,
            arguments,
        };
    }
    let libraries: Vec<String> = targets::link_closure(&plan.targets, target)
        .iter()
        .map(|library| output_path(&plan.output_dir, &library.output_file))
        .collect();
    let inputs: Vec<String> = objects.into_iter().chain(libraries).collect();
    let arguments = std::iter::once(plan.compiler.clone())
        .chain(inputs.iter().cloned())
        .chain(plan.linker_flags.iter().cloned())
        .chain(target.linker_flags.iter().cloned())
        .chain(["-o".to_string(), output.clone()])
        .collect();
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
