use crate::common::{all, ready, targets_config, with_mode, words};
use c2::core::build_plan::{self, BuildPlan, Freshness, is_stale};
use c2::core::depfile;
use c2::core::entries::GroupFiles;
use c2::core::plan::{self, Plan, Request, default_request, empty_environment};
use std::time::{Duration, SystemTime};
use testferrum::asserts::{assert_equal, assert_false, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Build plan",
        || (),
        |()| (),
        vec![
            test("compiles shared groups once", |()| {
                compiles_shared_groups_once()
            }),
            test("links, archives and copies", |()| {
                links_archives_and_copies()
            }),
            test("reports targets without sources", |()| {
                reports_targets_without_sources()
            }),
            test("selected target limits editor groups", |()| {
                selected_target_limits_editor_groups()
            }),
            test("parses dependency files", |()| parses_dependency_files()),
            test("decides staleness", |()| decides_staleness()),
        ],
    )
}

fn demo_plan(request: &Request) -> Option<Plan> {
    ready(plan::plan(&targets_config(), &empty_environment(), request))
}

/// Files for every demo group; `tests_files` fills the tests group.
fn demo_files(tests_files: &[&str]) -> Vec<GroupFiles> {
    let group = |group_name: &str, files: &[&str]| GroupFiles {
        group_name: group_name.to_string(),
        files: words(files),
    };
    vec![
        group("core", &["src/core/core.c"]),
        group("app", &["src/app/main.c"]),
        group("plugin", &["src/plugin/plugin.c"]),
        group("tests", tests_files),
    ]
}

fn debug_steps() -> Option<BuildPlan> {
    let plan = demo_plan(&with_mode("debug"))?;
    Some(build_plan::build_plan(
        &plan,
        &demo_files(&["tests/test.c"]),
    ))
}

fn compiles_shared_groups_once() -> TestResult {
    let Some(steps) = debug_steps() else {
        return fail("plan should be ready");
    };
    let core_steps: Vec<_> = steps
        .compiles
        .iter()
        .filter(|step| step.group == "core")
        .collect();
    let Some(core_step) = core_steps.first() else {
        return fail("core compile");
    };
    all(vec![
        assert_equal(4, steps.compiles.len(), "four objects"),
        assert_equal(1, core_steps.len(), "core compiled once"),
        assert_equal(
            words(&[
                "gcc",
                "-MMD",
                "-g",
                "-fPIC",
                "-Iinclude/",
                "-c",
                "-o",
                "build/debug/obj/core/src/core/core.c.o",
                "src/core/core.c",
            ]),
            core_step.arguments.clone(),
            "only flags from the config, plus -c -o",
        ),
        assert_equal(
            "build/debug/obj/core/src/core/core.c.d".to_string(),
            core_step.depfile.clone(),
            "where the compiler writes dependencies for -MMD",
        ),
    ])
}

fn links_archives_and_copies() -> TestResult {
    let Some(steps) = debug_steps() else {
        return fail("plan should be ready");
    };
    let link = |name: &str| {
        steps
            .links
            .iter()
            .find(|step| step.target == name)
            .map(|step| step.arguments.clone())
            .unwrap_or_default()
    };
    let copies: Vec<&str> = steps.copies.iter().map(|copy| copy.to.as_str()).collect();
    all(vec![
        assert_equal(
            words(&[
                "ar",
                "rcs",
                "build/debug/libcore.a",
                "build/debug/obj/core/src/core/core.c.o",
            ]),
            link("core"),
            "archive",
        ),
        assert_equal(
            words(&[
                "gcc",
                "build/debug/obj/app/src/app/main.c.o",
                "build/debug/libcore.a",
                "-pthread",
                "-lm",
                "-o",
                "build/debug/game",
            ]),
            link("game"),
            "objects, libraries, shared then target linker flags",
        ),
        assert_equal(
            words(&[
                "gcc",
                "build/debug/obj/plugin/src/plugin/plugin.c.o",
                "build/debug/libcore.a",
                "-pthread",
                "-shared",
                "-o",
                "build/debug/libplugin.so",
            ]),
            link("plugin"),
            "-shared only because the target's linker_flags say so",
        ),
        assert_equal(
            vec!["build/debug/assets", "build/debug/settings/config.toml"],
            copies,
            "copy destinations",
        ),
    ])
}

fn reports_targets_without_sources() -> TestResult {
    let Some(plan) = demo_plan(&default_request()) else {
        return fail("plan should be ready");
    };
    let steps = build_plan::build_plan(&plan, &demo_files(&[]));
    assert_equal(words(&["tests"]), steps.empty_targets, "tests has no files")
}

fn selected_target_limits_editor_groups() -> TestResult {
    let request = Request {
        target_names: words(&["tests"]),
        ..default_request()
    };
    let Some(plan) = demo_plan(&request) else {
        return fail("plan should be ready");
    };
    let groups: Vec<&str> = plan
        .groups
        .iter()
        .map(|group| group.name.as_str())
        .collect();
    assert_equal(
        vec!["core", "tests"],
        groups,
        "the target and the library it links",
    )
}

fn parses_dependency_files() -> TestResult {
    let continued = "build/a.o: src/a.c include/a.h \\\n  include/b\\ c.h\n";
    all(vec![
        assert_equal(
            words(&["src/a.c", "include/a.h", "include/b c.h"]),
            depfile::parse(continued),
            "continued line, escaped space",
        ),
        assert_equal(
            words(&["C:\\src\\a.c"]),
            depfile::parse("C:\\build\\a.o: C:\\src\\a.c\n"),
            "Windows drive",
        ),
        assert_true(depfile::parse("").is_empty(), "empty file"),
    ])
}

fn decides_staleness() -> TestResult {
    let older = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let newer = SystemTime::UNIX_EPOCH + Duration::from_secs(200);
    let fresh = Freshness {
        output: Some(newer),
        inputs: vec![Some(older)],
        command_changed: false,
    };
    all(vec![
        assert_false(is_stale(&fresh), "fresh"),
        assert_true(
            is_stale(&Freshness {
                output: None,
                ..fresh.clone()
            }),
            "missing output",
        ),
        assert_true(
            is_stale(&Freshness {
                inputs: vec![Some(newer + Duration::from_secs(1))],
                ..fresh.clone()
            }),
            "newer input",
        ),
        assert_true(
            is_stale(&Freshness {
                inputs: vec![None],
                ..fresh.clone()
            }),
            "missing input",
        ),
        assert_true(
            is_stale(&Freshness {
                command_changed: true,
                ..fresh
            }),
            "command changed",
        ),
    ])
}
