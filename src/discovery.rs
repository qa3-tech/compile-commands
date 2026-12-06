//! Which files count as sources, and which paths `exclude_patterns` removes.

use crate::plan::Language;
use std::path::{Component, Path};

#[must_use]
pub fn source_extensions(language: Language) -> &'static [&'static str] {
    match language {
        Language::C => &["c"],
        Language::Cpp => &["cpp", "cc", "cxx"],
    }
}

#[must_use]
pub fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extensions.contains(&extension))
}

/// Pattern forms:
/// - `name/` excludes any directory called `name`
/// - `*suffix` excludes files whose name ends with `suffix`, such as `*.o`
/// - anything else excludes a path component or a whole path equal to it
#[must_use]
pub fn is_excluded(path: &Path, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pattern| matches_pattern(path, pattern))
}

fn matches_pattern(path: &Path, pattern: &str) -> bool {
    if let Some(directory) = pattern.strip_suffix('/') {
        return has_component(path, directory);
    }
    if let Some(suffix) = pattern.strip_prefix('*') {
        return path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(suffix));
    }
    has_component(path, pattern) || path == Path::new(pattern)
}

fn has_component(path: &Path, name: &str) -> bool {
    path.components().any(|component| match component {
        Component::Normal(part) => part == name,
        _ => false,
    })
}
