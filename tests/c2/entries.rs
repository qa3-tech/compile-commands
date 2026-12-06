use crate::common::{all, ready, sample_config, words};
use c2::core::entries::{self, Duplicate, GroupFiles, object_path};
use c2::core::plan::{self, default_request, empty_environment};
use testferrum::asserts::{assert_equal, assert_false, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Entries",
        || (),
        |()| (),
        vec![
            test("object paths never collide", |()| {
                object_paths_never_collide()
            }),
            test("assigns each file to its first group", |()| {
                assigns_each_file_to_its_first_group()
            }),
            test("builds sorted entries without duplicates", |()| {
                builds_sorted_entries_without_duplicates()
            }),
            test("renders valid JSON", |()| renders_valid_json()),
        ],
    )
}

fn group_files(group_name: &str, files: &[&str]) -> GroupFiles {
    GroupFiles {
        group_name: group_name.to_string(),
        files: words(files),
    }
}

fn object_paths_never_collide() -> TestResult {
    all(vec![
        assert_true(
            object_path("build", "main", "src/a/util.c")
                != object_path("build", "main", "src/b/util.c"),
            "same name, other folder",
        ),
        assert_true(
            object_path("build", "main", "src/util.c")
                != object_path("build", "main", "src/util.cpp"),
            "same stem, other extension",
        ),
        assert_false(
            object_path("build", "main", "../shared/x.c").contains(".."),
            "stays inside build",
        ),
    ])
}

fn assigns_each_file_to_its_first_group() -> TestResult {
    let discovered = vec![
        group_files("tests", &["tests/t.c", "src/a.c"]),
        group_files("main", &["src/a.c"]),
    ];
    let assigned = entries::assign(&["main", "tests"], &discovered);
    let owners: Vec<String> = assigned
        .files
        .iter()
        .map(|owned| format!("{}:{}", owned.group_name, owned.file))
        .collect();
    all(vec![
        assert_equal(
            words(&["main:src/a.c", "tests:tests/t.c"]),
            owners,
            "order of group names decides, not order found",
        ),
        assert_equal(
            vec![Duplicate {
                file: "src/a.c".to_string(),
                kept_group: "main".to_string(),
                skipped_group: "tests".to_string(),
            }],
            assigned.duplicates,
            "duplicate reported",
        ),
    ])
}

fn builds_sorted_entries_without_duplicates() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &default_request(),
    )) else {
        return fail("plan should be ready");
    };
    let discovered = vec![
        group_files("main", &["src/z.c", "src/a.c"]),
        group_files("tests", &["tests/t.c", "src/a.c"]),
    ];
    let built = entries::build(&plan, "/project", &discovered);
    let files: Vec<&str> = built
        .entries
        .iter()
        .map(|entry| entry.file.as_str())
        .collect();
    all(vec![
        assert_equal(
            vec!["src/a.c", "src/z.c", "tests/t.c"],
            files,
            "sorted, one entry per file",
        ),
        assert_equal(1, built.duplicates.len(), "duplicate reported"),
        assert_equal(
            words(&[
                "clang",
                "-std=c23",
                "-Wall",
                "-DFEATURE=1",
                "-Iinclude/",
                "-Ivendor/include",
                "-c",
                "-o",
                "build/obj/main/src/a.c.o",
                "src/a.c",
            ]),
            built.entries[0].arguments.clone(),
            "argument order; first group's flags",
        ),
    ])
}

fn renders_valid_json() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &default_request(),
    )) else {
        return fail("plan should be ready");
    };
    let discovered = vec![group_files("main", &["src/a b.c"])];
    let text = entries::render(&entries::build(&plan, "/project", &discovered).entries);
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(value) => all(vec![
            assert_equal(
                Some("src/a b.c"),
                value[0]["file"].as_str(),
                "file with a space",
            ),
            assert_true(value[0]["arguments"].is_array(), "arguments array"),
        ]),
        Err(error) => fail(&format!("invalid JSON: {error}")),
    }
}
