//! Fixtures and helpers every suite shares.

use c2::core::config::{self, Config, ConfigParse};
use c2::core::plan::{Plan, Planned, Request, default_request};
use std::fs;
use std::path::PathBuf;
use testferrum::asserts::assert_true;
use testferrum::{TestResult, combine, pass};

/// A config in the older style: one implicit target per mode.
pub const SAMPLE_CONFIG: &str = "
project:
  name: sample
  language: [c]
compiler:
  compiler_path: clang
  flags: [\"-std=c23\", \"-Wall\"]
  defines: [\"FEATURE=1\"]
source_groups:
  - name: main
    source_dirs: [\"src/\"]
    include_dirs: [\"include/\"]
  - name: tests
    source_dirs: [\"tests/\"]
    include_dirs: [\"include/\", \"tests/\"]
    defines: [\"TESTING\"]
dependencies:
  external_includes: [\"vendor/include\"]
build:
  output_dir: build
  exclude_patterns: [\"build/\", \"*_generated.c\"]
  modes:
    unit_tests:
      output_dir: build/tests
      source_groups: [main, tests]
      extra_flags: [\"-O0\"]
    windows_release:
      source_groups: [main]
      extra_flags: [\"-O2\"]
      type: static
";

/// A config with explicit targets: a static library, a shared library and
/// two executables.
pub const TARGETS_CONFIG: &str = "
project:
  name: demo
  language: [c]
compiler:
  compiler_path: gcc
  flags: [\"-MMD\"]
source_groups:
  - name: core
    source_dirs: [\"src/core/\"]
    include_dirs: [\"include/\"]
    flags: [\"-fPIC\"]
  - name: app
    source_dirs: [\"src/app/\"]
    include_dirs: [\"include/\"]
  - name: plugin
    source_dirs: [\"src/plugin/\"]
    include_dirs: [\"include/\"]
  - name: tests
    source_dirs: [\"tests/\"]
targets:
  - name: game
    source_groups: [app]
    link_targets: [core]
    linker_flags: [\"-lm\"]
    files:
      - from: assets/
      - from: config.toml
        to: settings/config.toml
  - name: core
    type: static
    source_groups: [core]
  - name: plugin
    type: dynamic
    source_groups: [plugin]
    link_targets: [core]
    linker_flags: [\"-shared\"]
  - name: tests
    source_groups: [tests]
    link_targets: [core]
build:
  linker:
    flags: [\"-pthread\"]
  modes:
    debug:
      output_dir: build/debug
      extra_flags: [\"-g\"]
";

pub fn words(text: &[&str]) -> Vec<String> {
    text.iter().map(ToString::to_string).collect()
}

/// Runs every check and collects every failure.
pub fn all(results: Vec<TestResult>) -> TestResult {
    results.into_iter().fold(pass(), combine)
}

pub fn assert_mentions(text: &str, needle: &str, message: &str) -> TestResult {
    assert_true(
        text.contains(needle),
        &format!("{message}: '{needle}' not in '{text}'"),
    )
}

fn parsed(text: &str, name: &str) -> Config {
    match config::parse(text) {
        ConfigParse::Parsed(config) => *config,
        ConfigParse::Invalid(message) => panic!("{name} must parse: {message}"),
    }
}

pub fn sample_config() -> Config {
    parsed(SAMPLE_CONFIG, "sample config")
}

pub fn targets_config() -> Config {
    parsed(TARGETS_CONFIG, "targets config")
}

pub fn ready(planned: Planned) -> Option<Plan> {
    match planned {
        Planned::Ready(plan) => Some(*plan),
        Planned::Invalid(_) => None,
    }
}

pub fn invalid_message(planned: Planned) -> String {
    match planned {
        Planned::Ready(_) => String::new(),
        Planned::Invalid(message) => message,
    }
}

pub fn with_mode(mode: &str) -> Request {
    Request {
        mode: Some(mode.to_string()),
        ..default_request()
    }
}

/// A fresh folder in the temporary directory, unique to this run.
pub fn fresh_folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}

pub fn remove_folder(root: PathBuf) {
    let _ = fs::remove_dir_all(root);
}
