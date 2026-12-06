//! Compile command entries and their JSON form.

use crate::core::config::SourceGroup;
use crate::core::plan::Plan;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// One entry of a JSON compilation database. `arguments` keeps each argument
/// whole, so paths and defines with spaces need no quoting.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub directory: String,
    pub arguments: Vec<String>,
    pub file: String,
    pub output: String,
}

/// Source files found for one group, in the order found.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupFiles {
    pub group_name: String,
    pub files: Vec<String>,
}

/// A file listed by two groups: the first group keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Duplicate {
    pub file: String,
    pub kept_group: String,
    pub skipped_group: String,
}

/// A source file and the group whose flags compile it.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedFile {
    pub group_name: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assigned {
    pub files: Vec<OwnedFile>,
    pub duplicates: Vec<Duplicate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entries {
    pub entries: Vec<Entry>,
    pub duplicates: Vec<Duplicate>,
}

/// Gives each file to the first of the named groups that found it, in the
/// order of `group_names`, and reports the rest as duplicates.
#[must_use]
pub fn assign(group_names: &[&str], discovered: &[GroupFiles]) -> Assigned {
    let mut assigned = Assigned {
        files: Vec::new(),
        duplicates: Vec::new(),
    };
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    let found = group_names.iter().flat_map(|group_name| {
        discovered
            .iter()
            .filter(move |group| group.group_name == *group_name)
            .flat_map(|group| &group.files)
            .map(move |file| OwnedFile {
                group_name: (*group_name).to_string(),
                file: file.clone(),
            })
    });
    for candidate in found {
        match owners.get(&candidate.file) {
            Some(owner) => assigned.duplicates.push(Duplicate {
                file: candidate.file,
                kept_group: owner.clone(),
                skipped_group: candidate.group_name,
            }),
            None => {
                owners.insert(candidate.file.clone(), candidate.group_name.clone());
                assigned.files.push(candidate);
            }
        }
    }
    assigned
}

/// Object file for a source: `<output_dir>/obj/<group>/<source>.o`, so
/// `src/a/util.c` and `src/b/util.c` never collide, and a file in two groups
/// gets one object per group. Root and parent components are dropped or
/// renamed so the object stays inside.
#[must_use]
pub fn object_path(output_dir: &str, group: &str, source: &str) -> String {
    let mut relative = PathBuf::from("obj");
    relative.push(group);
    for component in Path::new(source).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::ParentDir => relative.push("_up"),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    let file_name = relative.file_name().map_or_else(
        || "unnamed.o".to_string(),
        |name| format!("{}.o", name.to_string_lossy()),
    );
    relative.set_file_name(file_name);
    Path::new(output_dir)
        .join(relative)
        .to_string_lossy()
        .into_owned()
}

/// Compiler, plan flags, group flags, includes, group defines, then the
/// compile-only step for this file.
#[must_use]
pub fn arguments(plan: &Plan, group: &SourceGroup, source: &str, object: &str) -> Vec<String> {
    let includes = group
        .include_dirs
        .iter()
        .chain(&plan.external_includes)
        .map(|directory| format!("-I{directory}"));
    let defines = group.defines.iter().map(|define| format!("-D{define}"));
    std::iter::once(plan.compiler.clone())
        .chain(plan.flags.iter().cloned())
        .chain(group.flags.iter().cloned())
        .chain(includes)
        .chain(defines)
        .chain([
            "-c".to_string(),
            "-o".to_string(),
            object.to_string(),
            source.to_string(),
        ])
        .collect()
}

/// Builds one entry per file, sorted by file. A file that two groups list
/// keeps the first group's flags and is reported as a duplicate.
#[must_use]
pub fn build(plan: &Plan, directory: &str, discovered: &[GroupFiles]) -> Entries {
    let group_names: Vec<&str> = plan
        .groups
        .iter()
        .map(|group| group.name.as_str())
        .collect();
    let assigned = assign(&group_names, discovered);
    let mut entries: Vec<Entry> = assigned
        .files
        .iter()
        .filter_map(|owned| {
            let group = plan
                .groups
                .iter()
                .find(|group| group.name == owned.group_name)?;
            let object = object_path(&plan.output_dir, &group.name, &owned.file);
            Some(Entry {
                directory: directory.to_string(),
                arguments: arguments(plan, group, &owned.file, &object),
                file: owned.file.clone(),
                output: object,
            })
        })
        .collect();
    entries.sort_by(|left, right| left.file.cmp(&right.file));
    Entries {
        entries,
        duplicates: assigned.duplicates,
    }
}

/// Pretty JSON with a trailing newline.
///
/// # Panics
/// Never in practice: entries hold only strings, which always serialize.
#[must_use]
pub fn render(entries: &[Entry]) -> String {
    let text = serde_json::to_string_pretty(entries).expect("entries of strings always serialize");
    text + "\n"
}
