use crate::common::{all, assert_mentions, sample_config, words};
use c2::core::config::{self, ConfigParse};
use testferrum::asserts::{assert_equal, assert_true};
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, fail};

pub fn tests() -> Suite {
    suite(
        "Config",
        || (),
        |()| (),
        vec![
            test("parses a minimal config", |()| parses_minimal_config()),
            test("accepts any mode name", |()| accepts_any_mode_name()),
            test("rejects unknown keys", |()| rejects_unknown_keys()),
            test("shows fixes for old configs", |()| {
                shows_fixes_for_old_configs()
            }),
        ],
    )
}

fn invalid(text: &str) -> String {
    match config::parse(text) {
        ConfigParse::Parsed(_) => String::new(),
        ConfigParse::Invalid(message) => message,
    }
}

fn parses_minimal_config() -> TestResult {
    let text = "project:\n  name: tiny\n  language: [cpp, c]\ncompiler:\n  compiler_path: g++\n";
    match config::parse(text) {
        ConfigParse::Parsed(config) => all(vec![
            assert_equal(words(&["cpp", "c"]), config.project.language, "extensions"),
            assert_equal("g++".to_string(), config.compiler.compiler_path, "compiler"),
            assert_true(config.source_groups.is_empty(), "no groups"),
        ]),
        ConfigParse::Invalid(message) => fail(&message),
    }
}

fn accepts_any_mode_name() -> TestResult {
    let config = sample_config();
    all(vec![
        assert_true(config.build.modes.contains_key("unit_tests"), "unit_tests"),
        assert_true(
            config.build.modes.contains_key("windows_release"),
            "windows_release",
        ),
    ])
}

fn rejects_unknown_keys() -> TestResult {
    let message = invalid(
        "project:\n  language: [c]\ncompiler:\n  compiler_path: cc\nsource_groups:\n  - name: main\n    source_dir: [src]\n",
    );
    assert_mentions(
        &message,
        "source_dir",
        "a misspelled key is an error that names it",
    )
}

fn shows_fixes_for_old_configs() -> TestResult {
    let compiler = "compiler:\n  compiler_path: cc\n";
    let string_language = invalid(&format!("project:\n  language: c\n{compiler}"));
    let standard = invalid(&format!(
        "project:\n  language: [c]\n  standard: c23\n{compiler}"
    ));
    let no_language = invalid(&format!("project:\n  name: tiny\n{compiler}"));
    let no_compiler = invalid("project:\n  language: [c]\n");
    let no_path = invalid("project:\n  language: [c]\ncompiler:\n  flags: [-g]\n");
    all(vec![
        assert_mentions(
            &string_language,
            "hint: project.language lists",
            "plain string",
        ),
        assert_mentions(&standard, "-std=c23", "standard moved to flags"),
        assert_mentions(
            &no_language,
            "hint: add the source extensions",
            "missing language",
        ),
        assert_mentions(&no_compiler, "hint: set the compiler", "missing compiler"),
        assert_mentions(&no_path, "hint: set the compiler", "missing compiler_path"),
    ])
}
