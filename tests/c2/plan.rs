use crate::common::{
    all, assert_mentions, invalid_message, ready, sample_config, with_mode, words,
};
use c2::core::plan::{self, Environment, default_request, empty_environment};
use testferrum::asserts::{assert_equal, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Plan",
        || (),
        |()| (),
        vec![
            test("plans from config", |()| plans_from_config()),
            test("environment replaces config", |()| {
                environment_replaces_config()
            }),
            test("mode selects groups", |()| mode_selects_groups()),
            test("reports bad modes", |()| reports_bad_modes()),
            test("checks extensions", |()| checks_extensions()),
        ],
    )
}

fn plans_from_config() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &default_request(),
    )) else {
        return fail("plan should be ready");
    };
    all(vec![
        assert_equal("clang".to_string(), plan.compiler, "compiler"),
        assert_equal(
            words(&["-std=c23", "-Wall", "-DFEATURE=1"]),
            plan.flags,
            "only the config's flags, then defines",
        ),
        assert_equal(words(&["c"]), plan.extensions, "extensions"),
        assert_equal(2, plan.groups.len(), "all groups"),
        assert_equal("build".to_string(), plan.output_dir, "output dir"),
    ])
}

fn environment_replaces_config() -> TestResult {
    let environment = Environment {
        cc: Some("cc".to_string()),
        cflags: Some("-O3 '-DTEXT=a b'".to_string()),
        cppflags: Some(String::new()),
        ..empty_environment()
    };
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &environment,
        &with_mode("unit_tests"),
    )) else {
        return fail("plan should be ready");
    };
    all(vec![
        assert_equal("cc".to_string(), plan.compiler, "CC wins"),
        assert_equal(
            words(&["-O3", "-DTEXT=a b"]),
            plan.flags,
            "CFLAGS replaces flags and extra_flags; empty CPPFLAGS removes defines",
        ),
    ])
}

fn mode_selects_groups() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &with_mode("windows_release"),
    )) else {
        return fail("plan should be ready");
    };
    all(vec![
        assert_equal(1, plan.groups.len(), "one group"),
        assert_equal(
            words(&["-std=c23", "-Wall", "-O2", "-DFEATURE=1"]),
            plan.flags,
            "extra flags",
        ),
        assert_equal(
            "build".to_string(),
            plan.output_dir,
            "falls back to build.output_dir",
        ),
    ])
}

fn reports_bad_modes() -> TestResult {
    let mut config = sample_config();
    let unknown = invalid_message(plan::plan(
        &config,
        &empty_environment(),
        &with_mode("nope"),
    ));
    if let Some(mode) = config.build.modes.get_mut("unit_tests") {
        mode.source_groups.push("ghost".to_string());
    }
    let missing = invalid_message(plan::plan(
        &config,
        &empty_environment(),
        &with_mode("unit_tests"),
    ));
    all(vec![
        assert_mentions(
            &unknown,
            "available: unit_tests, windows_release",
            "lists modes",
        ),
        assert_mentions(&missing, "'ghost'", "names the missing group"),
    ])
}

fn checks_extensions() -> TestResult {
    let with_extensions = |extensions: &[&str]| {
        let mut config = sample_config();
        config.project.language = words(extensions);
        plan::plan(&config, &empty_environment(), &default_request())
    };
    let mixed = ready(with_extensions(&["cpp", "c"]));
    let empty = invalid_message(with_extensions(&[]));
    let dotted = invalid_message(with_extensions(&["cpp", ".c"]));
    all(vec![
        assert_true(
            mixed.is_some_and(|plan| plan.extensions == words(&["cpp", "c"])),
            "any list of extensions",
        ),
        assert_mentions(&empty, "lists no extensions", "empty list"),
        assert_mentions(&dotted, "'.c'", "names the entry with a dot"),
    ])
}
