use c2::app::{render_project, write_if_changed};
use c2::build_plan::{self, Freshness, is_stale};
use c2::builder;
use c2::cli::{self, Command};
use c2::config::{self, Config, ConfigParse};
use c2::depfile;
use c2::discovery::{has_extension, is_excluded};
use c2::entries::{self, GroupFiles, object_path};
use c2::flags::{Split, split};
use c2::plan::{
    self, Environment, Language, Plan, Planned, Request, default_request, empty_environment,
};
use c2::targets::{self, Platform, Resolved, ResolvedTarget, TargetKind};
use c2::watch::{self, Message, Tick};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};
use std::time::{Duration, SystemTime};
use testferrum::asserts::{assert_equal, assert_false, assert_true};
use testferrum::cli::run_cli;
use testferrum::runner::{Suite, suite, test};
use testferrum::{TestResult, combine, fail, skip};

// ============================================================
// Helpers
// ============================================================

fn words(text: &[&str]) -> Vec<String> {
    text.iter().map(ToString::to_string).collect()
}

const SAMPLE_CONFIG: &str = "
project:
  name: sample
  language: c
  standard: c23
compiler:
  compiler_path: clang
  flags: [\"-Wall\"]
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

fn sample_config() -> Config {
    match config::parse(SAMPLE_CONFIG) {
        ConfigParse::Parsed(config) => *config,
        ConfigParse::Invalid(message) => panic!("sample config must parse: {message}"),
    }
}

fn ready(planned: Planned) -> Option<Plan> {
    match planned {
        Planned::Ready(plan) => Some(*plan),
        Planned::Invalid(_) => None,
    }
}

fn invalid_message(planned: Planned) -> String {
    match planned {
        Planned::Ready(_) => String::new(),
        Planned::Invalid(message) => message,
    }
}

fn with_mode(mode: &str) -> Request {
    Request {
        mode: Some(mode.to_string()),
        ..default_request()
    }
}

fn assert_contains(text: &str, needle: &str, message: &str) -> TestResult {
    assert_true(
        text.contains(needle),
        &format!("{message}: '{needle}' not in '{text}'"),
    )
}

// ============================================================
// Command line
// ============================================================

fn parses_generate_defaults() -> TestResult {
    match cli::parse(&words(&["generate"])) {
        Command::Generate(options) => assert_equal(cli::default_options(), options, "defaults"),
        other => fail(&format!("expected Generate, got {other:?}")),
    }
}

fn parses_options() -> TestResult {
    match cli::parse(&words(&[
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
    ])) {
        Command::Watch(watch) => combine(
            combine(
                assert_equal("p.yaml".to_string(), watch.options.config_path, "config"),
                assert_equal("out.json".to_string(), watch.options.output_path, "output"),
            ),
            combine(
                combine(
                    assert_equal(Some("unit_tests".to_string()), watch.options.mode, "mode"),
                    assert_true(watch.options.verbose, "verbose"),
                ),
                assert_equal(5, watch.interval_seconds, "interval"),
            ),
        ),
        other => fail(&format!("expected Watch, got {other:?}")),
    }
}

fn rejects_bad_arguments() -> TestResult {
    let is_invalid =
        |arguments: &[&str]| matches!(cli::parse(&words(arguments)), Command::Invalid(_));
    combine(
        combine(
            assert_true(is_invalid(&["watch", "-i", "0"]), "interval below 1"),
            assert_true(
                is_invalid(&["watch", "-i", "fast"]),
                "interval not a number",
            ),
        ),
        combine(
            combine(
                assert_true(
                    is_invalid(&["generate", "-i", "5"]),
                    "interval is watch only",
                ),
                assert_true(is_invalid(&["generate", "--config"]), "missing value"),
            ),
            combine(
                assert_true(is_invalid(&["compile"]), "unknown command"),
                assert_true(is_invalid(&["generate", "-x", "1"]), "unknown option"),
            ),
        ),
    )
}

fn parses_help_and_version() -> TestResult {
    combine(
        combine(
            assert_equal(Command::Help, cli::parse(&[]), "no arguments"),
            assert_equal(Command::Help, cli::parse(&words(&["-h"])), "-h"),
        ),
        assert_equal(
            Command::Version,
            cli::parse(&words(&["--version"])),
            "--version",
        ),
    )
}

// ============================================================
// Config
// ============================================================

fn parses_minimal_config() -> TestResult {
    match config::parse("project:\n  name: tiny\n") {
        ConfigParse::Parsed(config) => combine(
            assert_equal(
                "c".to_string(),
                config.project.language,
                "language defaults to c",
            ),
            assert_true(config.source_groups.is_empty(), "no groups"),
        ),
        ConfigParse::Invalid(message) => fail(&message),
    }
}

fn accepts_any_mode_name() -> TestResult {
    let config = sample_config();
    combine(
        assert_true(config.build.modes.contains_key("unit_tests"), "unit_tests"),
        assert_true(
            config.build.modes.contains_key("windows_release"),
            "windows_release",
        ),
    )
}

fn rejects_unknown_keys() -> TestResult {
    match config::parse(
        "project:\n  name: tiny\nsource_groups:\n  - name: main\n    source_dir: [src]\n",
    ) {
        ConfigParse::Parsed(_) => fail("a misspelled key must not be ignored"),
        ConfigParse::Invalid(message) => assert_contains(&message, "source_dir", "names the key"),
    }
}

// ============================================================
// Flags
// ============================================================

fn splits_flags() -> TestResult {
    combine(
        combine(
            assert_equal(
                Split::Words(words(&["-O2", "-g"])),
                split("  -O2   -g "),
                "whitespace",
            ),
            assert_equal(
                Split::Words(words(&["-DNAME=two words"])),
                split("-DNAME=\"two words\""),
                "double quotes",
            ),
        ),
        combine(
            combine(
                assert_equal(
                    Split::Words(words(&["-D$HOME"])),
                    split("'-D$HOME'"),
                    "single quotes",
                ),
                assert_equal(Split::Words(words(&["a b"])), split("a\\ b"), "backslash"),
            ),
            assert_equal(
                Split::UnterminatedQuote,
                split("-DNAME=\"open"),
                "unterminated",
            ),
        ),
    )
}

// ============================================================
// Plan
// ============================================================

fn plans_from_config() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &default_request(),
    )) else {
        return fail("plan should be ready");
    };
    combine(
        combine(
            assert_equal("clang".to_string(), plan.compiler, "compiler"),
            assert_equal(
                words(&["-std=c23", "-Wall", "-DFEATURE=1"]),
                plan.flags,
                "flags",
            ),
        ),
        combine(
            assert_equal(2, plan.groups.len(), "all groups"),
            assert_equal("build".to_string(), plan.output_dir, "output dir"),
        ),
    )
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
    combine(
        assert_equal("cc".to_string(), plan.compiler, "CC wins"),
        assert_equal(
            words(&["-std=c23", "-O3", "-DTEXT=a b"]),
            plan.flags,
            "CFLAGS replaces flags and extra_flags; empty CPPFLAGS removes defines",
        ),
    )
}

fn mode_selects_groups() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &with_mode("windows_release"),
    )) else {
        return fail("plan should be ready");
    };
    combine(
        combine(
            assert_equal(1, plan.groups.len(), "one group"),
            assert_equal(
                words(&["-std=c23", "-Wall", "-O2", "-DFEATURE=1"]),
                plan.flags,
                "extra flags",
            ),
        ),
        assert_equal(
            "build".to_string(),
            plan.output_dir,
            "falls back to build.output_dir",
        ),
    )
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
    combine(
        assert_contains(
            &unknown,
            "available: unit_tests, windows_release",
            "lists modes",
        ),
        assert_contains(&missing, "'ghost'", "names the missing group"),
    )
}

fn plans_cpp_and_rejects_unknown_language() -> TestResult {
    let mut config = sample_config();
    config.project.language = "c++".to_string();
    config.compiler.compiler_path = None;
    let cpp = ready(plan::plan(
        &config,
        &empty_environment(),
        &default_request(),
    ));
    config.project.language = "rust".to_string();
    let unknown = invalid_message(plan::plan(
        &config,
        &empty_environment(),
        &default_request(),
    ));
    let Some(cpp) = cpp else {
        return fail("c++ plan should be ready");
    };
    combine(
        combine(
            assert_equal("g++".to_string(), cpp.compiler, "c++ defaults to g++"),
            assert_equal(Language::Cpp, cpp.language, "language"),
        ),
        assert_contains(&unknown, "rust", "names the language"),
    )
}

// ============================================================
// Entries
// ============================================================

fn object_paths_never_collide() -> TestResult {
    combine(
        combine(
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
        ),
        assert_false(
            object_path("build", "main", "../shared/x.c").contains(".."),
            "stays inside build",
        ),
    )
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
        GroupFiles {
            group_name: "main".to_string(),
            files: words(&["src/z.c", "src/a.c"]),
        },
        GroupFiles {
            group_name: "tests".to_string(),
            files: words(&["tests/t.c", "src/a.c"]),
        },
    ];
    let built = entries::build(&plan, "/project", &discovered);
    let files: Vec<&str> = built
        .entries
        .iter()
        .map(|entry| entry.file.as_str())
        .collect();
    let first = &built.entries[0];
    combine(
        combine(
            assert_equal(
                vec!["src/a.c", "src/z.c", "tests/t.c"],
                files,
                "sorted, one entry per file",
            ),
            assert_equal(1, built.duplicates.len(), "duplicate reported"),
        ),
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
            first.arguments.clone(),
            "argument order; first group's flags",
        ),
    )
}

fn renders_valid_json() -> TestResult {
    let Some(plan) = ready(plan::plan(
        &sample_config(),
        &empty_environment(),
        &default_request(),
    )) else {
        return fail("plan should be ready");
    };
    let discovered = vec![GroupFiles {
        group_name: "main".to_string(),
        files: words(&["src/a b.c"]),
    }];
    let text = entries::render(&entries::build(&plan, "/project", &discovered).entries);
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(value) => combine(
            assert_equal(
                Some("src/a b.c"),
                value[0]["file"].as_str(),
                "file with a space",
            ),
            assert_true(value[0]["arguments"].is_array(), "arguments array"),
        ),
        Err(error) => fail(&format!("invalid JSON: {error}")),
    }
}

// ============================================================
// Discovery
// ============================================================

fn excludes_patterns() -> TestResult {
    let patterns = words(&["build/", "*_generated.c", "vendor"]);
    combine(
        combine(
            assert_true(
                is_excluded(Path::new("out/build/x.c"), &patterns),
                "directory pattern",
            ),
            assert_true(
                is_excluded(Path::new("src/api_generated.c"), &patterns),
                "suffix pattern",
            ),
        ),
        combine(
            assert_true(
                is_excluded(Path::new("vendor/lib.c"), &patterns),
                "component pattern",
            ),
            assert_false(
                is_excluded(Path::new("src/builder.c"), &patterns),
                "no partial match",
            ),
        ),
    )
}

fn matches_extensions() -> TestResult {
    combine(
        assert_true(has_extension(Path::new("a/b.c"), &["c"]), "c"),
        assert_false(has_extension(Path::new("a/b.cc"), &["c"]), "cc is not c"),
    )
}

// ============================================================
// Watch step
// ============================================================

fn rendered(text: &str, warnings: &[&str]) -> Tick {
    Tick::Rendered {
        text: text.to_string(),
        entry_count: 1,
        warnings: words(warnings),
    }
}

fn watch_writes_only_changes() -> TestResult {
    let first = watch::step(&watch::initial_state(), rendered("one", &[]), "out.json");
    let same = watch::step(&first.next, rendered("one", &[]), "out.json");
    let changed = watch::step(&same.next, rendered("two", &[]), "out.json");
    combine(
        combine(
            assert_equal(Some("one".to_string()), first.write, "first tick writes"),
            assert_equal(
                vec![Message::Info("out.json generated (1 entries)".to_string())],
                first.messages,
                "generated",
            ),
        ),
        combine(
            combine(
                assert_equal(None, same.write, "unchanged: no write"),
                assert_true(same.messages.is_empty(), "unchanged: quiet"),
            ),
            assert_equal(
                vec![Message::Info("out.json updated (1 entries)".to_string())],
                changed.messages,
                "updated",
            ),
        ),
    )
}

fn watch_reports_once() -> TestResult {
    let failed = watch::step(
        &watch::initial_state(),
        Tick::Failed("bad yaml".to_string()),
        "out.json",
    );
    let again = watch::step(
        &failed.next,
        Tick::Failed("bad yaml".to_string()),
        "out.json",
    );
    let warned = watch::step(&again.next, rendered("one", &["missing dir"]), "out.json");
    let still = watch::step(&warned.next, rendered("one", &["missing dir"]), "out.json");
    combine(
        combine(
            assert_equal(
                vec![Message::Error("bad yaml".to_string())],
                failed.messages,
                "error shown",
            ),
            assert_true(again.messages.is_empty(), "same error not repeated"),
        ),
        combine(
            assert_equal(
                Message::Warning("missing dir".to_string()),
                warned.messages[0].clone(),
                "warning shown",
            ),
            assert_true(still.messages.is_empty(), "same warning not repeated"),
        ),
    )
}

// ============================================================
// Project on disk
// ============================================================

fn create_project() -> PathBuf {
    let root = std::env::temp_dir().join(format!("c2-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for directory in ["src/a", "src/b", "src/build", "tests", "include"] {
        fs::create_dir_all(root.join(directory)).expect("create test folders");
    }
    for file in [
        "src/a/util.c",
        "src/b/util.c",
        "src/build/skip.c",
        "src/api_generated.c",
        "src/ignored.cpp",
        "tests/t.c",
    ] {
        fs::write(root.join(file), "int x;\n").expect("create test files");
    }
    fs::write(root.join("project.yaml"), SAMPLE_CONFIG).expect("write config");
    root
}

fn remove_project(root: PathBuf) {
    let _ = fs::remove_dir_all(root);
}

fn renders_project_on_disk(root: &Path) -> TestResult {
    match render_project(&cli::default_options(), &empty_environment(), root) {
        Ok(result) => {
            let files: Vec<String> = result
                .groups
                .iter()
                .flat_map(|group| group.files.clone())
                .collect();
            combine(
                assert_equal(
                    words(&["src/a/util.c", "src/b/util.c", "tests/t.c"]),
                    files,
                    "excluded and non-C files left out",
                ),
                assert_equal(3, result.entry_count, "entries"),
            )
        }
        Err(message) => fail(&message),
    }
}

fn writes_only_when_changed(root: &Path) -> TestResult {
    let output = root.join("compile_commands.json");
    let first = write_if_changed(&output, "[]\n");
    let second = write_if_changed(&output, "[]\n");
    combine(
        combine(
            assert_equal(Ok(true), first, "first write"),
            assert_equal(Ok(false), second, "unchanged"),
        ),
        assert_false(
            root.join("compile_commands.json.c2-tmp").exists(),
            "no temporary left",
        ),
    )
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
    combine(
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
    )
}

// ============================================================
// Targets
// ============================================================

const TARGETS_CONFIG: &str = "
project:
  name: demo
  language: c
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

fn targets_config() -> Config {
    match config::parse(TARGETS_CONFIG) {
        ConfigParse::Parsed(config) => *config,
        ConfigParse::Invalid(message) => panic!("targets config must parse: {message}"),
    }
}

fn resolved_targets(config: &Config, mode: Option<&str>) -> Vec<ResolvedTarget> {
    match targets::resolve(config, mode, Platform::Linux) {
        Resolved::Targets(resolved) => resolved,
        Resolved::Invalid(message) => panic!("targets must resolve: {message}"),
    }
}

fn resolve_error(config: &Config) -> String {
    match targets::resolve(config, None, Platform::Linux) {
        Resolved::Targets(_) => String::new(),
        Resolved::Invalid(message) => message,
    }
}

fn target_names(targets: &[ResolvedTarget]) -> Vec<&str> {
    targets.iter().map(|target| target.name.as_str()).collect()
}

fn orders_dependencies_first() -> TestResult {
    let resolved = resolved_targets(&targets_config(), None);
    combine(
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
    )
}

fn names_outputs_per_platform() -> TestResult {
    combine(
        combine(
            assert_equal(
                "game.exe".to_string(),
                targets::default_output("game", TargetKind::Executable, Platform::Windows),
                "exe",
            ),
            assert_equal(
                "game".to_string(),
                targets::default_output("game", TargetKind::Executable, Platform::Linux),
                "unix",
            ),
        ),
        combine(
            assert_equal(
                "libp.dylib".to_string(),
                targets::default_output("p", TargetKind::Dynamic, Platform::MacOs),
                "dylib",
            ),
            assert_equal(
                "p.dll".to_string(),
                targets::default_output("p", TargetKind::Dynamic, Platform::Windows),
                "dll",
            ),
        ),
    )
}

fn rejects_bad_targets() -> TestResult {
    let mutate = |change: &dyn Fn(&mut Config)| {
        let mut config = targets_config();
        change(&mut config);
        resolve_error(&config)
    };
    let unknown_group = mutate(&|config| config.targets[0].source_groups.push("ghost".to_string()));
    let unknown_link = mutate(&|config| config.targets[0].link_targets.push("ghost".to_string()));
    let links_executable =
        mutate(&|config| config.targets[3].link_targets.push("game".to_string()));
    let cycle = mutate(&|config| config.targets[1].link_targets.push("plugin".to_string()));
    let duplicate = mutate(&|config| config.targets[3].name = "game".to_string());
    let bad_type = mutate(&|config| config.targets[1].target_type = "shared".to_string());
    let bad_name = mutate(&|config| config.targets[1].name = "a/b".to_string());
    let escaping = mutate(&|config| config.targets[0].files[1].to = Some("../outside".to_string()));
    combine(
        combine(
            combine(
                assert_contains(&unknown_group, "'ghost'", "unknown group"),
                assert_contains(&unknown_link, "not a target", "unknown link"),
            ),
            combine(
                assert_contains(&links_executable, "an executable", "links an executable"),
                assert_contains(&cycle, "cycle", "cycle"),
            ),
        ),
        combine(
            combine(
                assert_contains(&duplicate, "used twice", "duplicate name"),
                assert_contains(&bad_type, "'shared'", "bad type"),
            ),
            combine(
                assert_contains(&bad_name, "'a/b'", "bad name"),
                assert_contains(&escaping, "inside the output folder", "escaping copy"),
            ),
        ),
    )
}

fn selects_targets_with_their_libraries() -> TestResult {
    let resolved = resolved_targets(&targets_config(), None);
    let selected = match targets::select(&resolved, &words(&["tests"])) {
        Resolved::Targets(selected) => selected,
        Resolved::Invalid(message) => return fail(&message),
    };
    let unknown = matches!(
        targets::select(&resolved, &words(&["nope"])),
        Resolved::Invalid(_)
    );
    combine(
        assert_equal(
            vec!["core", "tests"],
            target_names(&selected),
            "tests and core",
        ),
        assert_true(unknown, "unknown target is an error"),
    )
}

fn links_libraries_in_linker_order() -> TestResult {
    let mut config = targets_config();
    config.targets[3].link_targets = words(&["plugin"]);
    let resolved = resolved_targets(&config, None);
    let tests_target = resolved
        .iter()
        .find(|target| target.name == "tests")
        .expect("tests target");
    let closure: Vec<&str> = targets::link_closure(&resolved, tests_target)
        .iter()
        .map(|target| target.name.as_str())
        .collect();
    assert_equal(
        vec!["plugin", "core"],
        closure,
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
    let mixed_error = match targets::resolve(&mixed, Some("debug"), Platform::Linux) {
        Resolved::Targets(_) => String::new(),
        Resolved::Invalid(message) => message,
    };
    combine(
        combine(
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
        ),
        combine(
            assert_true(
                resolved_targets(&config, None).is_empty(),
                "no mode, no target",
            ),
            assert_contains(
                &mixed_error,
                "flags only",
                "groups in a mode beside targets",
            ),
        ),
    )
}

// ============================================================
// Build plan
// ============================================================

fn demo_plan(request: &Request) -> Option<Plan> {
    let environment = Environment {
        ldflags: None,
        ..empty_environment()
    };
    ready(plan::plan(&targets_config(), &environment, request))
}

fn demo_files() -> Vec<GroupFiles> {
    vec![
        GroupFiles {
            group_name: "core".to_string(),
            files: words(&["src/core/core.c"]),
        },
        GroupFiles {
            group_name: "app".to_string(),
            files: words(&["src/app/main.c"]),
        },
        GroupFiles {
            group_name: "plugin".to_string(),
            files: words(&["src/plugin/plugin.c"]),
        },
        GroupFiles {
            group_name: "tests".to_string(),
            files: Vec::new(),
        },
    ]
}

fn compiles_shared_groups_once() -> TestResult {
    let Some(plan) = demo_plan(&with_mode("debug")) else {
        return fail("plan should be ready");
    };
    let mut files = demo_files();
    files[3].files = words(&["tests/test.c"]);
    let steps = build_plan::build_plan(&plan, &files);
    let core_steps = steps
        .compiles
        .iter()
        .filter(|step| step.group == "core")
        .count();
    let core_step = steps
        .compiles
        .iter()
        .find(|step| step.group == "core")
        .expect("core compile");
    combine(
        combine(
            assert_equal(4, steps.compiles.len(), "four objects"),
            assert_equal(1, core_steps, "core compiled once"),
        ),
        combine(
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
        ),
    )
}

fn links_archives_and_copies() -> TestResult {
    let Some(plan) = demo_plan(&with_mode("debug")) else {
        return fail("plan should be ready");
    };
    let mut files = demo_files();
    files[3].files = words(&["tests/test.c"]);
    let steps = build_plan::build_plan(&plan, &files);
    let link = |name: &str| {
        steps
            .links
            .iter()
            .find(|step| step.target == name)
            .map(|step| step.arguments.clone())
            .unwrap_or_default()
    };
    let copies: Vec<&str> = steps.copies.iter().map(|copy| copy.to.as_str()).collect();
    combine(
        combine(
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
        ),
        combine(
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
        ),
    )
}

fn reports_targets_without_sources() -> TestResult {
    let Some(plan) = demo_plan(&default_request()) else {
        return fail("plan should be ready");
    };
    let steps = build_plan::build_plan(&plan, &demo_files());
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

// ============================================================
// Dependency files and staleness
// ============================================================

fn parses_dependency_files() -> TestResult {
    let continued = "build/a.o: src/a.c include/a.h \\\n  include/b\\ c.h\n";
    combine(
        combine(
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
        ),
        assert_true(depfile::parse("").is_empty(), "empty file"),
    )
}

fn decides_staleness() -> TestResult {
    let older = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let newer = SystemTime::UNIX_EPOCH + Duration::from_secs(200);
    let fresh = Freshness {
        output: Some(newer),
        inputs: vec![Some(older)],
        command_changed: false,
    };
    combine(
        combine(
            assert_false(is_stale(&fresh), "fresh"),
            assert_true(
                is_stale(&Freshness {
                    output: None,
                    ..fresh.clone()
                }),
                "missing output",
            ),
        ),
        combine(
            combine(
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
            ),
            assert_true(
                is_stale(&Freshness {
                    command_changed: true,
                    ..fresh
                }),
                "command changed",
            ),
        ),
    )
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
        Command::Build(build) => combine(
            combine(
                assert_equal(
                    words(&["game", "tests"]),
                    build.options.target_names,
                    "targets repeat",
                ),
                assert_equal(Some(4), build.jobs, "jobs"),
            ),
            assert_true(rejects_output, "--output is for generate and watch"),
        ),
        other => fail(&format!("expected Build, got {other:?}")),
    }
}

// ============================================================
// Real build (needs gcc)
// ============================================================

fn create_build_project() -> PathBuf {
    let root = std::env::temp_dir().join(format!("c2-build-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let files = [
        ("include/core.h", "int core_value(void);\n"),
        (
            "src/core/core.c",
            "#include \"core.h\"\nint core_value(void) { return 41; }\n",
        ),
        (
            "src/app/main.c",
            "#include \"core.h\"\nint main(void) { return core_value() == 41 ? 0 : 1; }\n",
        ),
        (
            "src/plugin/plugin.c",
            "#include \"core.h\"\nint plugin_value(void) { return core_value(); }\n",
        ),
        ("tests/test.c", "int main(void) { return 0; }\n"),
        ("assets/sounds/beep.txt", "beep\n"),
        ("config.toml", "debug = true\n"),
        ("project.yaml", TARGETS_CONFIG),
    ];
    for file in files {
        let path = root.join(file.0);
        fs::create_dir_all(path.parent().expect("parent")).expect("create folders");
        fs::write(path, file.1).expect("write file");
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
    let first = builder::build(&build_options(&[]), root);
    let ran = Process::new(root.join("build/debug/game"))
        .status()
        .is_ok_and(|status| status.success());
    let second = builder::build(&build_options(&[]), root);
    combine(
        combine(
            assert_true(
                first
                    .as_ref()
                    .is_ok_and(|summary| summary.contains("4 compiled, 4 linked, 2 copied")),
                &format!("first build: {first:?}"),
            ),
            assert_true(ran, "game runs"),
        ),
        combine(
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
        ),
    )
}

fn rebuilds_after_header_change(root: &Path) -> TestResult {
    if !has_gcc() {
        return skip("gcc not installed");
    }
    let header = root.join("include/core.h");
    let future = SystemTime::now() + Duration::from_secs(5);
    let touched = fs::File::options()
        .write(true)
        .open(&header)
        .and_then(|file| file.set_modified(future));
    let rebuilt = builder::build(&build_options(&["game"]), root);
    combine(
        assert_true(touched.is_ok(), "header touched"),
        assert_true(
            rebuilt
                .as_ref()
                .is_ok_and(|summary| summary.contains("2 compiled, 2 linked")),
            &format!("game and core rebuild: {rebuilt:?}"),
        ),
    )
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
    let first = builder::build(&options, root);
    let second = builder::build(&options, root);
    combine(
        assert_true(first.is_ok(), &format!("first build: {first:?}")),
        assert_equal(
            Ok("Up to date: build/plain".to_string()),
            second,
            "without -MMD there is no dependency file, and no forced rebuild",
        ),
    )
}

fn reports_compile_errors(root: &Path) -> TestResult {
    if !has_gcc() {
        return skip("gcc not installed");
    }
    let source = root.join("tests/test.c");
    let original = fs::read_to_string(&source).unwrap_or_default();
    let _ = fs::write(&source, "int main(void) { return }\n");
    let failed = builder::build(&build_options(&["tests"]), root);
    let _ = fs::write(&source, original);
    assert_equal(
        Err("compilation failed".to_string()),
        failed,
        "a compile error fails the build",
    )
}

fn generate_suites() -> Vec<Suite> {
    vec![
        suite(
            "Command line",
            || (),
            |()| (),
            vec![
                test("parses generate defaults", |()| parses_generate_defaults()),
                test("parses options", |()| parses_options()),
                test("rejects bad arguments", |()| rejects_bad_arguments()),
                test("parses help and version", |()| parses_help_and_version()),
            ],
        ),
        suite(
            "Config",
            || (),
            |()| (),
            vec![
                test("parses a minimal config", |()| parses_minimal_config()),
                test("accepts any mode name", |()| accepts_any_mode_name()),
                test("rejects unknown keys", |()| rejects_unknown_keys()),
            ],
        ),
        suite(
            "Flags",
            || (),
            |()| (),
            vec![test("splits flags", |()| splits_flags())],
        ),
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
                test("plans C++ and rejects unknown language", |()| {
                    plans_cpp_and_rejects_unknown_language()
                }),
            ],
        ),
        suite(
            "Entries",
            || (),
            |()| (),
            vec![
                test("object paths never collide", |()| {
                    object_paths_never_collide()
                }),
                test("builds sorted entries without duplicates", |()| {
                    builds_sorted_entries_without_duplicates()
                }),
                test("renders valid JSON", |()| renders_valid_json()),
            ],
        ),
        suite(
            "Discovery",
            || (),
            |()| (),
            vec![
                test("excludes patterns", |()| excludes_patterns()),
                test("matches extensions", |()| matches_extensions()),
            ],
        ),
        suite(
            "Watch",
            || (),
            |()| (),
            vec![
                test("writes only changes", |()| watch_writes_only_changes()),
                test("reports once", |()| watch_reports_once()),
            ],
        ),
    ]
}

fn build_suites() -> Vec<Suite> {
    vec![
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
        ),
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
                test("parses build options", |()| parses_build_options()),
            ],
        ),
        suite(
            "Real build",
            create_build_project,
            remove_project,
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
        ),
        suite(
            "Project on disk",
            create_project,
            remove_project,
            vec![
                test("renders a project", |root: &PathBuf| {
                    renders_project_on_disk(root)
                }),
                test("writes only when changed", |root: &PathBuf| {
                    writes_only_when_changed(root)
                }),
                test("reports a missing source directory", |root: &PathBuf| {
                    reports_missing_source_directory(root)
                }),
            ],
        ),
    ]
}

fn main() -> ExitCode {
    run_cli(
        generate_suites()
            .into_iter()
            .chain(build_suites())
            .collect(),
    )
}
