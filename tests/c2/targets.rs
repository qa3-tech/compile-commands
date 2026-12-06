use crate::common::{all, assert_mentions, sample_config, targets_config, words};
use c2::core::config::Config;
use c2::core::targets::{self, Platform, Resolved, ResolvedTarget, TargetKind};
use testferrum::asserts::{assert_equal, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Targets",
        || (),
        |()| (),
        vec![
            test("orders dependencies first", |()| {
                orders_dependencies_first()
            }),
            test("names outputs per platform", |()| {
                names_outputs_per_platform()
            }),
            test("rejects bad targets", |()| rejects_bad_targets()),
            test("selects targets with their libraries", |()| {
                selects_targets_with_their_libraries()
            }),
            test("links libraries in linker order", |()| {
                links_libraries_in_linker_order()
            }),
            test("turns old modes into one target", |()| {
                turns_old_modes_into_one_target()
            }),
        ],
    )
}

fn resolved_targets(config: &Config, mode: Option<&str>) -> Vec<ResolvedTarget> {
    match targets::resolve(config, mode, Platform::Linux) {
        Resolved::Targets(resolved) => resolved,
        Resolved::Invalid(message) => panic!("targets must resolve: {message}"),
    }
}

fn resolve_error(config: &Config, mode: Option<&str>) -> String {
    match targets::resolve(config, mode, Platform::Linux) {
        Resolved::Targets(_) => String::new(),
        Resolved::Invalid(message) => message,
    }
}

fn target_names(targets: &[ResolvedTarget]) -> Vec<&str> {
    targets.iter().map(|target| target.name.as_str()).collect()
}

fn orders_dependencies_first() -> TestResult {
    let resolved = resolved_targets(&targets_config(), None);
    all(vec![
        assert_equal(
            vec!["core", "game", "plugin", "tests"],
            target_names(&resolved),
            "core before its users",
        ),
        assert_equal(
            "libcore.a".to_string(),
            resolved[0].output_file.clone(),
            "static default name",
        ),
    ])
}

fn names_outputs_per_platform() -> TestResult {
    let output = targets::default_output;
    all(vec![
        assert_equal(
            "game.exe".to_string(),
            output("game", TargetKind::Executable, Platform::Windows),
            "exe",
        ),
        assert_equal(
            "game".to_string(),
            output("game", TargetKind::Executable, Platform::Linux),
            "unix",
        ),
        assert_equal(
            "libp.dylib".to_string(),
            output("p", TargetKind::Dynamic, Platform::MacOs),
            "dylib",
        ),
        assert_equal(
            "p.dll".to_string(),
            output("p", TargetKind::Dynamic, Platform::Windows),
            "dll",
        ),
    ])
}

fn rejects_bad_targets() -> TestResult {
    let mutate = |change: &dyn Fn(&mut Config)| {
        let mut config = targets_config();
        change(&mut config);
        resolve_error(&config, None)
    };
    all(vec![
        assert_mentions(
            &mutate(&|config| config.targets[0].source_groups.push("ghost".to_string())),
            "'ghost'",
            "unknown group",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[0].link_targets.push("ghost".to_string())),
            "not a target",
            "unknown link",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[3].link_targets.push("game".to_string())),
            "an executable",
            "links an executable",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[1].link_targets.push("core".to_string())),
            "links itself",
            "links itself",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[1].link_targets.push("plugin".to_string())),
            "cycle",
            "cycle",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[3].name = "game".to_string()),
            "used twice",
            "duplicate name",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[1].target_type = "shared".to_string()),
            "'shared'",
            "bad type",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[1].name = "a/b".to_string()),
            "'a/b'",
            "bad name",
        ),
        assert_mentions(
            &mutate(&|config| config.targets[0].files[1].to = Some("../outside".to_string())),
            "inside the output folder",
            "escaping copy",
        ),
    ])
}

fn selects_targets_with_their_libraries() -> TestResult {
    let resolved = resolved_targets(&targets_config(), None);
    let Resolved::Targets(selected) = targets::select(&resolved, &words(&["tests"])) else {
        return fail("tests must select");
    };
    let unknown = matches!(
        targets::select(&resolved, &words(&["nope"])),
        Resolved::Invalid(_)
    );
    all(vec![
        assert_equal(
            vec!["core", "tests"],
            target_names(&selected),
            "tests and core",
        ),
        assert_true(unknown, "unknown target is an error"),
    ])
}

fn links_libraries_in_linker_order() -> TestResult {
    let mut config = targets_config();
    config.targets[3].link_targets = words(&["plugin"]);
    let resolved = resolved_targets(&config, None);
    let Some(tests_target) = resolved.iter().find(|target| target.name == "tests") else {
        return fail("tests target");
    };
    let closure = targets::link_closure(&resolved, tests_target);
    let names: Vec<&str> = closure.iter().map(|target| target.name.as_str()).collect();
    assert_equal(
        vec!["plugin", "core"],
        names,
        "each library before the ones it uses",
    )
}

fn turns_old_modes_into_one_target() -> TestResult {
    let config = sample_config();
    let resolved = resolved_targets(&config, Some("windows_release"));
    let mut mixed = targets_config();
    if let Some(mode) = mixed.build.modes.get_mut("debug") {
        mode.source_groups.push("core".to_string());
    }
    all(vec![
        assert_equal(
            vec!["sample"],
            target_names(&resolved),
            "one target named after the project",
        ),
        assert_equal(
            "libsample.a".to_string(),
            resolved[0].output_file.clone(),
            "type static",
        ),
        assert_true(
            resolved_targets(&config, None).is_empty(),
            "no mode, no target",
        ),
        assert_mentions(
            &resolve_error(&mixed, Some("debug")),
            "flags only",
            "groups in a mode beside targets",
        ),
    ])
}
