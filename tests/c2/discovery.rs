use crate::common::{all, words};
use c2::core::discovery::{has_extension, is_excluded};
use std::path::Path;
use testferrum::TestResult;
use testferrum::asserts::{assert_false, assert_true};
use testferrum::runner::{Suite, suite, test};

pub fn tests() -> Suite {
    suite(
        "Discovery",
        || (),
        |()| (),
        vec![
            test("excludes patterns", |()| excludes_patterns()),
            test("matches extensions", |()| matches_extensions()),
        ],
    )
}

fn excludes_patterns() -> TestResult {
    let patterns = words(&["build/", "*_generated.c", "vendor"]);
    all(vec![
        assert_true(
            is_excluded(Path::new("out/build/x.c"), &patterns),
            "directory pattern",
        ),
        assert_true(
            is_excluded(Path::new("src/api_generated.c"), &patterns),
            "suffix pattern",
        ),
        assert_true(
            is_excluded(Path::new("vendor/lib.c"), &patterns),
            "component pattern",
        ),
        assert_false(
            is_excluded(Path::new("src/builder.c"), &patterns),
            "no partial match",
        ),
    ])
}

fn matches_extensions() -> TestResult {
    let c_only = words(&["c"]);
    let mixed = words(&["cpp", "c"]);
    all(vec![
        assert_true(has_extension(Path::new("a/b.c"), &c_only), "c"),
        assert_false(has_extension(Path::new("a/b.cc"), &c_only), "cc is not c"),
        assert_true(
            has_extension(Path::new("a/b.cpp"), &mixed),
            "cpp in a mixed list",
        ),
        assert_false(
            has_extension(Path::new("a/Makefile"), &mixed),
            "no extension",
        ),
    ])
}
