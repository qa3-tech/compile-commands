use crate::common::{all, words};
use c2::core::watch_state::{self, Message, Tick};
use testferrum::TestResult;
use testferrum::asserts::{assert_equal, assert_true};
use testferrum::runner::{Suite, suite, test};

pub fn tests() -> Suite {
    suite(
        "Watch",
        || (),
        |()| (),
        vec![
            test("writes only changes", |()| writes_only_changes()),
            test("reports once", |()| reports_once()),
            test("reports recovery", |()| reports_recovery()),
        ],
    )
}

fn rendered(text: &str, warnings: &[&str]) -> Tick {
    Tick::Rendered {
        text: text.to_string(),
        entry_count: 1,
        warnings: words(warnings),
    }
}

fn info(text: &str) -> Vec<Message> {
    vec![Message::Info(text.to_string())]
}

fn writes_only_changes() -> TestResult {
    let first = watch_state::step(
        &watch_state::initial_state(),
        rendered("one", &[]),
        "out.json",
    );
    let same = watch_state::step(&first.next, rendered("one", &[]), "out.json");
    let changed = watch_state::step(&same.next, rendered("two", &[]), "out.json");
    all(vec![
        assert_equal(Some("one".to_string()), first.write, "first tick writes"),
        assert_equal(
            info("out.json generated (1 entries)"),
            first.messages,
            "generated",
        ),
        assert_equal(None, same.write, "unchanged: no write"),
        assert_true(same.messages.is_empty(), "unchanged: quiet"),
        assert_equal(
            info("out.json updated (1 entries)"),
            changed.messages,
            "updated",
        ),
    ])
}

fn reports_once() -> TestResult {
    let failed = watch_state::step(
        &watch_state::initial_state(),
        Tick::Failed("bad yaml".to_string()),
        "out.json",
    );
    let again = watch_state::step(
        &failed.next,
        Tick::Failed("bad yaml".to_string()),
        "out.json",
    );
    let warned = watch_state::step(&again.next, rendered("one", &["missing dir"]), "out.json");
    let still = watch_state::step(&warned.next, rendered("one", &["missing dir"]), "out.json");
    all(vec![
        assert_equal(
            vec![Message::Error("bad yaml".to_string())],
            failed.messages,
            "error shown",
        ),
        assert_true(again.messages.is_empty(), "same error not repeated"),
        assert_equal(
            Message::Warning("missing dir".to_string()),
            warned.messages[0].clone(),
            "warning shown",
        ),
        assert_true(still.messages.is_empty(), "same warning not repeated"),
    ])
}

fn reports_recovery() -> TestResult {
    let first = watch_state::step(
        &watch_state::initial_state(),
        rendered("one", &[]),
        "out.json",
    );
    let failed = watch_state::step(
        &first.next,
        Tick::Failed("bad yaml".to_string()),
        "out.json",
    );
    let recovered = watch_state::step(&failed.next, rendered("one", &[]), "out.json");
    all(vec![
        assert_equal(
            info("out.json is current again (1 entries)"),
            recovered.messages,
            "recovery shown",
        ),
        assert_equal(None, recovered.write, "same text: no write"),
    ])
}
