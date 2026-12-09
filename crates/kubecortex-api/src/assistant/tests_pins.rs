//! Source-level pins for rules A4, A10 and D6. `Confirmation` has a public field and a default,
//! so no type stops code from building one; these tests stop the assistant's own files from
//! naming the calls that change a cluster or the model's payload from being built elsewhere.

/// The files that make up the assistant's engine side, with their text.
const FILES: [(&str, &str); 16] = [
    ("assistant/mod.rs", include_str!("mod.rs")),
    ("assistant/cite.rs", include_str!("cite.rs")),
    ("assistant/fixture.rs", include_str!("fixture.rs")),
    ("assistant/key.rs", include_str!("key.rs")),
    ("reads/mask.rs", include_str!("../reads/mask.rs")),
    ("assistant/provider/mod.rs", include_str!("provider/mod.rs")),
    (
        "assistant/provider/models.rs",
        include_str!("provider/models.rs"),
    ),
    (
        "assistant/provider/status.rs",
        include_str!("provider/status.rs"),
    ),
    (
        "assistant/provider/stream.rs",
        include_str!("provider/stream.rs"),
    ),
    ("reads/live.rs", include_str!("../reads/live.rs")),
    (
        "reads/reads_rows.rs",
        include_str!("../reads/reads_rows.rs"),
    ),
    ("reads/tools.rs", include_str!("../reads/tools.rs")),
    ("assistant/turn.rs", include_str!("turn.rs")),
    ("assistant/vault.rs", include_str!("vault.rs")),
    ("reads/view.rs", include_str!("../reads/view.rs")),
    ("api/wave7.rs", include_str!("../api/wave7.rs")),
];

fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| {
        let t = l.trim_start();
        !t.starts_with("//")
    })
}

#[test]
fn a_proposal_has_no_path_to_a_change() {
    // provenance: derived from rules A4 and A10 ("a proposal only opens the normal confirmation
    // and has no confirm path"): none of the assistant's files builds a `Confirmation` or calls
    // a method that runs a change. Wording differs from the plan's "type-level" pin: see
    // docs/plans/wave-7.md "Step 0 as built".
    let forbidden = [
        "Confirmation",
        ".confirm(",
        ".run_helm_op(",
        ".execute(",
        ".reveal(",
        ".reveal_values(",
        ".apply(",
        ".replace_dry_run(",
        ".exec(",
        ".port_forward(",
        ".open_terminal(",
    ];
    for (name, text) in FILES {
        for line in code_lines(text) {
            for needle in forbidden {
                assert!(!line.contains(needle), "{name} names {needle}: {line}");
            }
        }
    }
}

#[test]
fn only_the_three_user_actions_reach_the_provider() {
    // provenance: derived from rule D6 ("the model is contacted only on a user action"): the
    // provider's two calls appear in exactly the places the UI reaches from a button.
    let mut sites = Vec::new();
    for (name, text) in FILES {
        if name == "assistant/fixture.rs" {
            continue;
        }
        for (n, line) in code_lines(text).enumerate() {
            if line.contains(".stream_turn(") || line.contains(".list_models(") {
                sites.push(format!("{name}:{n}"));
            }
        }
    }
    // `turn.rs` streams (one site, reached only from `assistant_send`); `wave7.rs` lists models
    // (two sites: `assistant_models` and `assistant_test`).
    assert_eq!(sites.len(), 3, "{sites:?}");
    let in_file = |name: &str| sites.iter().filter(|s| s.starts_with(name)).count();
    assert_eq!(in_file("assistant/turn.rs"), 1);
    assert_eq!(in_file("api/wave7.rs"), 2);
}
