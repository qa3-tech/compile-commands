use crate::common::{SAMPLE_CONFIG, all, fresh_folder, remove_folder, words};
use c2::cli;
use c2::core::plan::empty_environment;
use c2::project::{render_project, write_if_changed};
use std::fs;
use std::path::{Path, PathBuf};
use testferrum::asserts::{assert_equal, assert_false, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Project on disk",
        create_project,
        remove_folder,
        vec![
            test("renders a project", |root: &PathBuf| renders_project(root)),
            test("finds every listed extension", |root: &PathBuf| {
                finds_every_listed_extension(root)
            }),
            test("writes only when changed", |root: &PathBuf| {
                writes_only_when_changed(root)
            }),
            test("reports a missing source directory", |root: &PathBuf| {
                reports_missing_source_directory(root)
            }),
        ],
    )
}

fn create_project() -> PathBuf {
    let root = fresh_folder("c2-test");
    for directory in ["src/a", "src/b", "src/build", "tests", "include"] {
        fs::create_dir_all(root.join(directory)).expect("create test folders");
    }
    let files = [
        "src/a/util.c",
        "src/b/util.c",
        "src/build/skip.c",
        "src/api_generated.c",
        "src/engine.cpp",
        "tests/t.c",
    ];
    for file in files {
        fs::write(root.join(file), "int x;\n").expect("create test files");
    }
    fs::write(root.join("project.yaml"), SAMPLE_CONFIG).expect("write config");
    root
}

fn found_files(options: &cli::Options, root: &Path) -> Result<Vec<String>, String> {
    let rendered = render_project(options, &empty_environment(), root)?;
    Ok(rendered
        .groups
        .iter()
        .flat_map(|group| group.files.clone())
        .collect())
}

fn renders_project(root: &Path) -> TestResult {
    match render_project(&cli::default_options(), &empty_environment(), root) {
        Ok(result) => all(vec![
            assert_equal(3, result.entry_count, "entries"),
            assert_equal(
                Ok(words(&["src/a/util.c", "src/b/util.c", "tests/t.c"])),
                found_files(&cli::default_options(), root),
                "excluded files and other extensions left out",
            ),
        ]),
        Err(message) => fail(&message),
    }
}

fn finds_every_listed_extension(root: &Path) -> TestResult {
    let mixed = SAMPLE_CONFIG.replace("language: [c]", "language: [cpp, c]");
    if fs::write(root.join("mixed.yaml"), mixed).is_err() {
        return fail("cannot write mixed.yaml");
    }
    let options = cli::Options {
        config_path: "mixed.yaml".to_string(),
        ..cli::default_options()
    };
    assert_equal(
        Ok(words(&[
            "src/a/util.c",
            "src/b/util.c",
            "src/engine.cpp",
            "tests/t.c",
        ])),
        found_files(&options, root),
        "c and cpp files",
    )
}

fn writes_only_when_changed(root: &Path) -> TestResult {
    let output = root.join("compile_commands.json");
    let first = write_if_changed(&output, "[]\n");
    let second = write_if_changed(&output, "[]\n");
    all(vec![
        assert_equal(Ok(true), first, "first write"),
        assert_equal(Ok(false), second, "unchanged"),
        assert_false(
            root.join("compile_commands.json.c2-tmp").exists(),
            "no temporary left",
        ),
    ])
}

fn reports_missing_source_directory(root: &Path) -> TestResult {
    let options = cli::Options {
        mode: Some("windows_release".to_string()),
        ..cli::default_options()
    };
    fs::rename(root.join("tests"), root.join("tests_moved")).expect("move tests");
    let with_mode = render_project(&options, &empty_environment(), root);
    let without_mode = render_project(&cli::default_options(), &empty_environment(), root);
    fs::rename(root.join("tests_moved"), root.join("tests")).expect("restore tests");
    all(vec![
        assert_equal(
            Ok(Vec::<String>::new()),
            with_mode.map(|result| result.warnings),
            "mode skips the tests group",
        ),
        assert_true(
            without_mode.is_ok_and(|result| {
                result
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("'tests/'"))
            }),
            "missing folder is a warning",
        ),
    ])
}
