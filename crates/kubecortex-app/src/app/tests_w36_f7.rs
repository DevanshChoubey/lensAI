//! Wave 36, the F7 sweep driven through the whole app over the demo fixtures (rule E4): CLI tools
//! Detect with no tools and Remove, the MCP Contexts tick on a protected context, and KEDA Pause
//! on a `ScaledObject` that is not the fixture's own.
//!
//! provenance: derived from `design/mock/NOTES.md` "F7: no greyed-out "later" placeholders
//! (2026-12-09)" and the mock's `cliPane` (`clidetectnone`: "Add a CLI tool first: Detect looks
//! for the programs your commands name", `cliremove`: "Remove asks for confirmation, then it
//! leaves the list. Nothing is uninstalled"), `mcpContextsTab` ("Ticking it asks you to confirm")
//! and `CONFIRMS.kedaPause`. Names are fictional (rule E7).

use super::tests::wait_until;
use super::tests_w26::{Dir, H, build, running, save_tool, shown, tool};
use egui_kittest::kittest::{NodeT as _, Queryable};

/// Clicks the first widget whose label is `text`, or ends with it after an icon (the frames run
/// first, so it is where it rests).
fn press(h: &mut H, text: &str) {
    h.run_steps(4);
    h.query_all_by_label_contains(text)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l == text || l.ends_with(&format!(" {text}")))
        })
        .unwrap_or_else(|| panic!("no {text}"))
        .click();
    h.run_steps(3);
}

#[test]
fn detect_with_no_tools_is_not_greyed_and_says_what_it_needs() {
    let dir = Dir::new("f7-detect");
    let mut h = build(&dir, false);
    running(&mut h).open_cli_settings();
    h.run_steps(3);
    // The hint is under the buttons before anything is pressed (the mock's `.ho-h`).
    assert!(shown(
        &h,
        "Detect looks for the programs your commands name, so it needs a command first."
    ));
    assert!(!shown(&h, "Add a CLI tool first"));
    press(&mut h, "Detect installed");
    assert!(shown(
        &h,
        "Add a CLI tool first: Detect looks for the programs your commands name."
    ));
    assert!(!shown(&h, "Checked PATH at"), "nothing was looked for");
}

#[test]
fn remove_asks_first_cancel_keeps_the_tool_and_remove_drops_it() {
    let dir = Dir::new("f7-remove");
    let mut h = build(&dir, false);
    save_tool(&mut h);
    running(&mut h).open_cli_settings();
    h.run_steps(3);
    assert!(!shown(&h, "from the list?"));
    press(&mut h, "Remove");
    assert!(shown(
        &h,
        "Remove my-ai-cli from the list? Nothing is uninstalled."
    ));
    assert_eq!(running(&mut h).api.ai_cli_tools(), vec![tool()], "not yet");
    press(&mut h, "Cancel");
    assert!(!shown(&h, "from the list?"));
    assert_eq!(running(&mut h).api.ai_cli_tools(), vec![tool()]);
    // Ask again and confirm: the row's Remove opens the question, the question's Remove acts.
    press(&mut h, "Remove");
    let confirm = h
        .get_all_by_label("Remove")
        .next_back()
        .expect("the question's button");
    confirm.click();
    h.run_steps(4);
    assert_eq!(running(&mut h).api.ai_cli_tools().len(), 0);
    assert!(shown(&h, "No CLI tools yet"));
}

#[test]
fn a_protected_context_is_exposed_to_mcp_clients_only_after_the_question() {
    let dir = Dir::new("f7-expose");
    let mut h = build(&dir, true);
    running(&mut h).open_mcp_settings();
    h.run_steps(3);
    h.run_steps(4);
    h.get_by_label_contains("Contexts (").click();
    h.run_steps(3);
    wait_until(&mut h, "the contexts", |h| shown(h, "Expose staging-eu"));
    let staging = kubecortex_core::ContextId("staging-eu".to_owned());
    h.get_by_label("Expose staging-eu").click();
    h.run_steps(3);
    assert!(shown(&h, "Expose staging-eu to MCP clients?"));
    assert!(
        !running(&mut h).api.mcp_exposed().contains(&staging),
        "asked, not done"
    );
    press(&mut h, "Cancel");
    assert!(!shown(&h, "Expose staging-eu to MCP clients?"));
    assert!(!running(&mut h).api.mcp_exposed().contains(&staging));
    h.get_by_label("Expose staging-eu").click();
    h.run_steps(3);
    press(&mut h, "Expose");
    assert!(running(&mut h).api.mcp_exposed().contains(&staging));
    assert!(!shown(&h, "Expose staging-eu to MCP clients?"));
}

#[test]
fn a_context_that_is_not_protected_is_exposed_in_one_click() {
    let dir = Dir::new("f7-expose-one");
    let mut h = build(&dir, true);
    running(&mut h).open_mcp_settings();
    h.run_steps(3);
    h.run_steps(4);
    h.get_by_label_contains("Contexts (").click();
    h.run_steps(3);
    wait_until(&mut h, "the contexts", |h| shown(h, "Expose kind-dev"));
    h.get_by_label("Expose kind-dev").click();
    h.run_steps(3);
    let kind = kubecortex_core::ContextId("kind-dev".to_owned());
    assert!(running(&mut h).api.mcp_exposed().contains(&kind));
}

#[test]
fn the_pause_dialog_names_the_object_that_was_picked() {
    // derived: the mock's `CONFIRMS.kedaPause` dialog and NOTES F7 ("KEDA Pause on every
    // ScaledObject (the dialog names the picked object)"): the fixture has one ScaledObject
    // (`orders-worker`), so the ask names another (`search-indexer`, the mock's second one), and
    // the dialog must name that one. Nothing is found to patch for it, so the dialog says so
    // rather than patching the wrong object.
    let dir = Dir::new("f7-keda");
    let mut h = build(&dir, false);
    h.state_mut()
        .request_ops(crate::screens::ops::OpsRequest::Confirm(
            crate::screens::ops::OpsAsk::KedaPause {
                namespace: "checkout".to_owned(),
                name: "search-indexer".to_owned(),
                pause: true,
            },
        ));
    h.run_steps(4);
    assert_eq!(
        h.state().ops_dialog().as_deref(),
        Some("Pause ScaledObject")
    );
    assert!(shown(&h, "search-indexer"));
    assert!(!shown(&h, "orders-worker"), "no other object is named");
}

/// A loopback HTTP server that answers each connection with `reply` and counts them (rule E4:
/// no real endpoint). Returns its base URL and the request count.
fn loopback(reply: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0_u8; 2048];
            let _read = stream.read(&mut buf);
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _sent = stream.write_all(reply.as_bytes());
        }
    });
    (base, hits)
}

fn point_web_at(h: &mut H, base: &str) {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    running(h).api.set_web(
        std::sync::Arc::new(kubecortex_api::HttpClient::new(
            kubecortex_api::OfflineGate::new(),
            false,
        )),
        std::sync::Arc::new(kubecortex_api::MemoryTokenStore::default()),
        format!("{base}/releases/latest"),
        base.to_owned(),
    );
}

#[test]
fn weekly_asks_the_feed_once_when_turned_on_and_off_asks_nothing() {
    // provenance: derived from rule F6/D6 and the mock: Off sends nothing; turning Weekly on is
    // the explicit action that asks, once. The reply is a release newer than any 0.x build.
    let (base, hits) = loopback(
        "HTTP/1.1 200 OK\r\nContent-Length: 38\r\nConnection: close\r\n\r\n{\"tag_name\":\"v999.0.0\",\"html_url\":\"x\"}",
    );
    let dir = Dir::new("f7-weekly");
    let mut h = build(&dir, false);
    point_web_at(&mut h, &base);
    running(&mut h).open_settings();
    running(&mut h)
        .w7
        .settings
        .as_mut()
        .expect("settings are open")
        .set_pane(crate::screens::settings::Pane::Updates);
    h.run_steps(5);
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "Off asks nothing"
    );
    press(&mut h, "Weekly");
    wait_until(&mut h, "the feed's answer", |h| {
        shown(h, "v999.0.0 is available.")
    });
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    let saved = running(&mut h).api.settings_store().settings();
    assert_eq!(saved.update_check, kubecortex_core::UpdateCheck::Weekly);
    assert!(saved.update_last_checked.is_some());
}
