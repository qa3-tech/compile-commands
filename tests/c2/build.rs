use crate::common::{TARGETS_CONFIG, all, fresh_folder, remove_folder, words};
use c2::cli;
use c2::commands::build;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::{Duration, SystemTime};
use testferrum::asserts::{assert_equal, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail, skip};

/// Runs gcc on a real project; each test skips when gcc is missing.
pub fn tests() -> Suite {
    suite(
        "Real build",
        create_build_project,
        remove_folder,
        vec![
            test("builds, runs and skips current work", |root: &PathBuf| {
                builds_runs_and_skips_current_work(root)
            }),
            test("rebuilds after a header change", |root: &PathBuf| {
                rebuilds_after_header_change(root)
            }),
            test("plain flags do not force rebuilds", |root: &PathBuf| {
                plain_flags_do_not_force_rebuilds(root)
            }),
            test("reports compile errors", |root: &PathBuf| {
                reports_compile_errors(root)
            }),
        ],
    )
}

struct ProjectFile {
    path: &'static str,
    text: &'static str,
}

const PROJECT_FILES: [ProjectFile; 8] = [
    ProjectFile {
        path: "include/core.h",
        text: "int core_value(void);\n",
    },
    ProjectFile {
        path: "src/core/core.c",
        text: "#include \"core.h\"\nint core_value(void) { return 41; }\n",
    },
    ProjectFile {
        path: "src/app/main.c",
        text: "#include \"core.h\"\nint main(void) { return core_value() == 41 ? 0 : 1; }\n",
    },
    ProjectFile {
        path: "src/plugin/plugin.c",
        text: "#include \"core.h\"\nint plugin_value(void) { return core_value(); }\n",
    },
    ProjectFile {
        path: "tests/test.c",
        text: "int main(void) { return 0; }\n",
    },
    ProjectFile {
        path: "assets/sounds/beep.txt",
        text: "beep\n",
    },
    ProjectFile {
        path: "config.toml",
        text: "debug = true\n",
    },
    ProjectFile {
        path: "project.yaml",
        text: TARGETS_CONFIG,
    },
];

fn create_build_project() -> PathBuf {
    let root = fresh_folder("c2-build");
    for file in &PROJECT_FILES {
        let path = root.join(file.path);
        fs::create_dir_all(path.parent().expect("parent")).expect("create folders");
        fs::write(path, file.text).expect("write file");
    }
    root
}

fn has_gcc() -> bool {
    Process::new("gcc")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn build_options(targets: &[&str]) -> cli::BuildOptions {
    cli::BuildOptions {
        options: cli::Options {
            mode: Some("debug".to_string()),
            target_names: words(targets),
            ..cli::default_options()
        },
        jobs: Some(2),
    }
}

fn builds_runs_and_skips_current_work(root: &Path) -> TestResult {
    if !has_gcc() {
        return skip("gcc not installed");
    }
    let first = build::build(&build_options(&[]), root);
    let ran = Process::new(root.join("build/debug/game"))
        .status()
        .is_ok_and(|status| status.success());
    let second = build::build(&build_options(&[]), root);
    all(vec![
        assert_true(
            first
                .as_ref()
                .is_ok_and(|summary| summary.contains("4 compiled, 4 linked, 2 copied")),
            &format!("first build: {first:?}"),
        ),
        assert_true(ran, "game runs"),
        assert_true(
            root.join("build/debug/settings/config.toml").is_file()
                && root.join("build/debug/assets/sounds/beep.txt").is_file(),
            "files copied",
        ),
        assert_equal(
            Ok("Up to date: build/debug".to_string()),
            second,
            "second build does nothing",
        ),
    ])
}

fn rebuilds_after_header_change(root: &Path) -> TestResult {
    if !has_gcc() {
        return skip("gcc not installed");
    }
    let future = SystemTime::now() + Duration::from_secs(5);
    let touched = fs::File::options()
        .write(true)
        .open(root.join("include/core.h"))
        .and_then(|file| file.set_modified(future));
    let rebuilt = build::build(&build_options(&["game"]), root);
    all(vec![
        assert_true(touched.is_ok(), "header touched"),
        assert_true(
            rebuilt
                .as_ref()
                .is_ok_and(|summary| summary.contains("2 compiled, 2 linked")),
            &format!("game and core rebuild: {rebuilt:?}"),
        ),
    ])
}

fn plain_flags_do_not_force_rebuilds(root: &Path) -> TestResult {
    if !has_gcc() {
        return skip("gcc not installed");
    }
    let plain_config = TARGETS_CONFIG
        .replace("  flags: [\"-MMD\"]\n", "")
        .replace("output_dir: build/debug", "output_dir: build/plain");
    if fs::write(root.join("plain.yaml"), plain_config).is_err() {
        return fail("cannot write plain.yaml");
    }
    let options = cli::BuildOptions {
        options: cli::Options {
            config_path: "plain.yaml".to_string(),
            mode: Some("debug".to_string()),
            ..cli::default_options()
        },
        jobs: Some(2),
    };
    let first = build::build(&options, root);
    let second = build::build(&options, root);
    all(vec![
        assert_true(first.is_ok(), &format!("first build: {first:?}")),
        assert_equal(
            Ok("Up to date: build/plain".to_string()),
            second,
            "without -MMD there is no dependency file, and no forced rebuild",
        ),
    ])
}

fn reports_compile_errors(root: &Path) -> TestResult {
    if !has_gcc() {
        return skip("gcc not installed");
    }
    let source = root.join("tests/test.c");
    let original = fs::read_to_string(&source).unwrap_or_default();
    let _ = fs::write(&source, "int main(void) { return }\n");
    let failed = build::build(&build_options(&["tests"]), root);
    let _ = fs::write(&source, original);
    assert_equal(
        Err("compilation failed".to_string()),
        failed,
        "a compile error fails the build",
    )
}
