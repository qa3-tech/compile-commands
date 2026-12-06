use crate::common::{all, words};
use c2::cli::{self, Command};
use testferrum::asserts::{assert_equal, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Command line",
        || (),
        |()| (),
        vec![
            test("parses generate defaults", |()| parses_generate_defaults()),
            test("parses options", |()| parses_options()),
            test("parses build options", |()| parses_build_options()),
            test("rejects bad arguments", |()| rejects_bad_arguments()),
            test("parses help and version", |()| parses_help_and_version()),
        ],
    )
}

fn parses_generate_defaults() -> TestResult {
    match cli::parse(&words(&["generate"])) {
        Command::Generate(options) => assert_equal(cli::default_options(), options, "defaults"),
        other => fail(&format!("expected Generate, got {other:?}")),
    }
}

fn parses_options() -> TestResult {
    let arguments = words(&[
        "watch",
        "-c",
        "p.yaml",
        "--output",
        "out.json",
        "-m",
        "unit_tests",
        "-v",
        "-i",
        "5",
    ]);
    match cli::parse(&arguments) {
        Command::Watch(watch) => all(vec![
            assert_equal("p.yaml".to_string(), watch.options.config_path, "config"),
            assert_equal("out.json".to_string(), watch.options.output_path, "output"),
            assert_equal(Some("unit_tests".to_string()), watch.options.mode, "mode"),
            assert_true(watch.options.verbose, "verbose"),
            assert_equal(5, watch.interval_seconds, "interval"),
        ]),
        other => fail(&format!("expected Watch, got {other:?}")),
    }
}

fn parses_build_options() -> TestResult {
    let parsed = cli::parse(&words(&[
        "build", "-m", "debug", "-t", "game", "-t", "tests", "-j", "4",
    ]));
    let rejects_output = matches!(
        cli::parse(&words(&["build", "-o", "x.json"])),
        Command::Invalid(_)
    );
    match parsed {
        Command::Build(build) => all(vec![
            assert_equal(
                words(&["game", "tests"]),
                build.options.target_names,
                "targets repeat",
            ),
            assert_equal(Some(4), build.jobs, "jobs"),
            assert_true(rejects_output, "--output is for generate and watch"),
        ]),
        other => fail(&format!("expected Build, got {other:?}")),
    }
}

fn rejects_bad_arguments() -> TestResult {
    let is_invalid =
        |arguments: &[&str]| matches!(cli::parse(&words(arguments)), Command::Invalid(_));
    all(vec![
        assert_true(is_invalid(&["watch", "-i", "0"]), "interval below 1"),
        assert_true(
            is_invalid(&["watch", "-i", "fast"]),
            "interval not a number",
        ),
        assert_true(
            is_invalid(&["generate", "-i", "5"]),
            "interval is watch only",
        ),
        assert_true(is_invalid(&["build", "-j", "0"]), "jobs below 1"),
        assert_true(is_invalid(&["generate", "--config"]), "missing value"),
        assert_true(is_invalid(&["compile"]), "unknown command"),
        assert_true(is_invalid(&["generate", "-x", "1"]), "unknown option"),
    ])
}

fn parses_help_and_version() -> TestResult {
    all(vec![
        assert_equal(Command::Help, cli::parse(&[]), "no arguments"),
        assert_equal(Command::Help, cli::parse(&words(&["-h"])), "-h"),
        assert_equal(
            Command::Version,
            cli::parse(&words(&["--version"])),
            "--version",
        ),
    ])
}
