use crate::common::{all, words};
use c2::core::flags::{Split, split};
use testferrum::TestResult;
use testferrum::asserts::assert_equal;
use testferrum::runner::{Suite, suite, test};

pub fn tests() -> Suite {
    suite(
        "Flags",
        || (),
        |()| (),
        vec![test("splits flags", |()| splits_flags())],
    )
}

fn splits_flags() -> TestResult {
    all(vec![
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
        assert_equal(
            Split::Words(words(&["-D$HOME"])),
            split("'-D$HOME'"),
            "single quotes",
        ),
        assert_equal(Split::Words(words(&["a b"])), split("a\\ b"), "backslash"),
        assert_equal(
            Split::UnterminatedQuote,
            split("-DNAME=\"open"),
            "unterminated",
        ),
    ])
}
