use super::*;
use serde_json::json;

fn doc_with_env(rows: serde_json::Value) -> Value {
    json!({ "env": rows })
}

/// Lookup table standing in for the process environment, so a test never has to
/// mutate it (every test thread shares one environment).
fn inherited(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_string())
    }
}

#[test]
fn the_worker_cap_is_bounded_by_cores_and_never_zero() {
    let doc = json!({ "jobsDivisor": 3, "minJobs": 1 });
    // `-j0` means "infinite workers" to make and cargo alike, so a zero would be
    // worse than no cap at all.
    assert_eq!(jobs_for(8_192, 8, &doc), 2, "8 GB / 3 = 2 workers on this host");
    assert_eq!(jobs_for(8_192, 2, &doc), 2, "cores cap it, never memory alone");
    assert_eq!(jobs_for(32_768, 8, &doc), 8, "the core count is the ceiling");
    assert_eq!(jobs_for(0, 8, &doc), 1, "unknown RAM falls back to the floor");
    assert_eq!(jobs_for(512, 8, &doc), 1, "a tiny host still gets one worker");
}

#[test]
fn a_users_own_worker_flag_is_never_doubled() {
    // `MAKEFLAGS=-j8` must not become `-j8 -j2`: make reads jobserver fds from
    // that same variable, and a rewritten value breaks recursive builds.
    let doc = doc_with_env(json!([{ "name": "MAKEFLAGS", "kind": "makeJobs" }]));
    let got = plan_env(&doc, &inherited(&[("MAKEFLAGS", "-j8")]), 2, 1024);
    assert!(got.is_empty(), "an existing -j flag must be left alone: {got:?}");
}

#[test]
fn an_unset_variable_gets_the_memory_derived_cap() {
    let doc = doc_with_env(json!([{ "name": "CARGO_BUILD_JOBS", "kind": "jobs" }]));
    let got = plan_env(&doc, &inherited(&[]), 3, 1024);
    assert_eq!(
        got,
        vec![("CARGO_BUILD_JOBS".to_string(), "3".to_string())],
        "an empty environment gets the cap"
    );
}

#[test]
fn an_append_row_adds_its_token_without_dropping_the_users_value() {
    // `GOFLAGS` carries other flags (`-mod=mod`, `-tags=…`); replacing it would
    // silently change how the user's build runs.
    let doc = doc_with_env(json!([{ "name": "GOFLAGS", "kind": "goJobs", "append": true }]));
    let got = plan_env(&doc, &inherited(&[("GOFLAGS", "-mod=mod")]), 4, 1024);
    assert_eq!(got, vec![("GOFLAGS".to_string(), "-mod=mod -p=4".to_string())]);
}

#[test]
fn an_append_row_whose_flag_is_already_there_stays_untouched() {
    let doc = doc_with_env(json!([{ "name": "GOFLAGS", "kind": "goJobs", "append": true }]));
    let got = plan_env(&doc, &inherited(&[("GOFLAGS", "-p=8")]), 4, 1024);
    assert!(got.is_empty(), "two -p flags would be a duplicate: {got:?}");
}

#[test]
fn a_bare_row_never_overwrites_a_value_the_user_set() {
    // `CARGO_BUILD_JOBS=16` in the shell is a deliberate choice, and the cap
    // exists to help a host that has NOT been tuned by hand.
    let doc = doc_with_env(json!([{ "name": "CARGO_BUILD_JOBS", "kind": "jobs" }]));
    let got = plan_env(&doc, &inherited(&[("CARGO_BUILD_JOBS", "16")]), 2, 1024);
    assert!(got.is_empty(), "the user's own value wins: {got:?}");
}

#[test]
fn every_toolchain_in_the_shipped_document_gets_a_token() {
    // The data file is the whole point: a language it names must be capped, and
    // an unknown `kind` must be skipped rather than emitting a bogus value.
    let doc: Value = serde_json::from_str(TEMPLATE).expect("the shipped document parses");
    let rows = doc["env"].as_array().expect("the shipped document has rows");
    assert!(
        rows.len() >= 4,
        "the shipped document must cover several toolchains: {rows:?}"
    );
    for row in rows {
        let kind = row["kind"].as_str().expect("every row names a kind");
        assert!(
            token_for(kind, 2, 1024).is_some(),
            "the shipped row {kind} has no token rule"
        );
    }
    let unknown = doc_with_env(json!([{ "name": "X", "kind": "noSuchKind" }]));
    assert!(plan_env(&unknown, &inherited(&[]), 2, 1024).is_empty());
}

#[test]
fn the_node_heap_cap_is_a_fraction_of_ram_between_a_floor_and_a_ceiling() {
    let doc = json!({
        "nodeHeapDivisor": 4,
        "nodeHeapFloorMb": 1024,
        "nodeHeapCeilingMb": 8192
    });
    assert_eq!(node_heap_for(8_192, &doc), 2048, "8 GB / 4");
    assert_eq!(node_heap_for(2_048, &doc), 1024, "the floor, not 512");
    assert_eq!(node_heap_for(65_536, &doc), 8192, "the ceiling, not 16 GB");
}

#[test]
fn the_memory_budget_is_a_fraction_of_physical_ram() {
    let doc = json!({ "memoryBudgetPercent": 60 });
    assert_eq!(budget_for(8_192, &doc), 4_915, "60% of 8 GB");
    assert_eq!(budget_for(0, &doc), 0, "an unknown RAM size imposes no budget");
    let capped = json!({ "memoryBudgetPercent": 400 });
    assert_eq!(budget_for(1_000, &capped), 1_000, "the share is clamped to 100%");
}

#[test]
fn this_host_reports_a_usable_ram_size() {
    // Everything above is only as good as this reading: a zero here would leave
    // the guard off and the fan-out uncapped on the machine that crashed.
    let ram = physical_ram_mb();
    assert!(ram > 0, "physical memory must be readable on this platform");
    assert!(jobs() >= 1, "the live cap is never zero");
    assert!(memory_budget_mb() <= ram, "the budget fits in the machine");
}
