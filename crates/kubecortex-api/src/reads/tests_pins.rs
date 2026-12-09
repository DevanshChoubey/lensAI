//! Source-level pin for rules A4 and A10 over the reads. `Confirmation` has a public field and a
//! default, so no type stops code from building one; this test stops the reads (shared by the MCP
//! server and the AI CLI starter prompt) from naming the calls that change a cluster. Carried
//! from the removed assistant's pin test (Wave 31), over the files that stayed.

/// The files that make up the reads, with their text.
const FILES: [(&str, &str); 7] = [
    ("reads/mod.rs", include_str!("mod.rs")),
    ("reads/live.rs", include_str!("live.rs")),
    ("reads/log.rs", include_str!("log.rs")),
    ("reads/mask.rs", include_str!("mask.rs")),
    ("reads/reads_rows.rs", include_str!("reads_rows.rs")),
    ("reads/tools.rs", include_str!("tools.rs")),
    ("reads/view.rs", include_str!("view.rs")),
];

fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| {
        let t = l.trim_start();
        !t.starts_with("//")
    })
}

#[test]
fn a_read_has_no_path_to_a_change() {
    // provenance: derived from rules A4 and A10 ("a proposal only opens the normal confirmation
    // and has no confirm path"; a read never changes anything): none of the reads' files builds a
    // `Confirmation` or calls a method that runs a change.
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
