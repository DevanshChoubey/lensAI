//! Settings > AI tools > MCP server, Access tokens: "Add a client" and "Revoke", driven through
//! the whole app over the demo fixtures.
//! provenance: derived from the approved mock (`design/mock/index.html`, commit 6281c7e:
//! `mcpAddForm`, `openMcpRevoke`, `mcpServerTab`, `mcpNotice`, `mcpClientsTab`,
//! `mcpActivityTab`, the actions `mcpadd`, `mcpaddgo`, `mcpaddno`, `mcprevoke`, `mcprevgo`; the
//! mockbar states mcpadd=form/dup/added and mcprev=ask/done, named per test), read 2026-12-05,
//! and from rule D7 (a token is shown once, then masked; it never reaches Activity). No cluster
//! is contacted; the harness is Wave 26's (`tests_w26`).

use super::tests_w26::{Dir, H, build, click, running, shown};
#[cfg(unix)]
use super::tests_w26::{first_state, with_waiting_proposal};
#[cfg(unix)]
use crate::screens::settings::ai::AiAction;
use egui_kittest::kittest::{NodeT, Queryable};
#[cfg(unix)]
use kubecortex_core::McpProposalState;

/// Opens Settings > AI tools > MCP server on the Server tab.
fn open_pane(h: &mut H) {
    running(h).open_mcp_settings();
    h.run_steps(3);
}

/// Types into the text field that has the keyboard (the form focuses its Name field).
fn type_name(h: &mut H, text: &str) {
    h.run_steps(2);
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().is_focused())
        .expect("the Name field has the keyboard")
        .type_text(text);
    h.run_steps(3);
}

fn create_disabled(h: &H) -> bool {
    h.get_all_by_label_contains("Create token")
        .next()
        .expect("Create token")
        .accesskit_node()
        .is_disabled()
}

/// Whether a button whose name holds `text` is on screen.
fn button_shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text)
        .any(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
}

/// Clicks the first button whose name holds `text` (the empty state's sentence also says "Add a
/// client").
fn press(h: &mut H, text: &str) {
    h.run_steps(4);
    h.query_all_by_label_contains(text)
        .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
        .unwrap_or_else(|| panic!("no button {text}"))
        .click();
    h.run_steps(3);
}

#[cfg(unix)]
fn open_tab(h: &mut H, tab: &str) {
    click(h, tab);
    h.run_steps(2);
}

#[test]
fn add_a_client_opens_the_form_and_cancel_closes_it() {
    // derived: mcpadd=form: "Add a client" opens an inline form with Name, the hint "Letters,
    // digits, dots, dashes and underscores, up to 40", "KubeCortex AI creates a token for it and shows
    // it once", Create token and Cancel; the Add a client button is not shown while it is open.
    // mcpaddno closes it and adds nothing.
    let dir = Dir::new("w27-form");
    let mut h = build(&dir, false);
    open_pane(&mut h);
    press(&mut h, "Add a client");
    assert!(shown(
        &h,
        "Letters, digits, dots, dashes and underscores, up to 40."
    ));
    assert!(shown(
        &h,
        "KubeCortex AI creates a token for it and shows it once."
    ));
    assert!(create_disabled(&h), "nothing typed yet");
    assert!(
        !button_shown(&h, "Add a client"),
        "the form replaces the button"
    );
    click(&mut h, "Cancel");
    assert!(!shown(&h, "Create token"));
    assert_eq!(running(&mut h).api.mcp_clients().len(), 0);
}

#[test]
fn a_name_with_other_characters_is_marked_and_cannot_be_created() {
    // derived: the hint's characters (mcpadd=form) with mcpadd=dup's red border and disabled
    // Create token: a name the engine would refuse is never sent.
    let dir = Dir::new("w27-bad");
    let mut h = build(&dir, false);
    open_pane(&mut h);
    press(&mut h, "Add a client");
    type_name(&mut h, "desktop agent");
    assert!(shown(
        &h,
        "Use only letters, digits, dots, dashes and underscores, up to 40."
    ));
    assert!(create_disabled(&h));
}

#[cfg(unix)]
#[test]
fn a_name_already_in_use_is_marked_and_create_token_is_disabled() {
    // derived: mcpadd=dup: "A client named editor already has a token. Pick another name, or
    // rotate that token instead.", the field marked, Create token disabled.
    let dir = Dir::new("w27-dup");
    let mut h = build(&dir, false);
    let _editor = running(&mut h).api.mcp_add_client("editor").unwrap();
    open_pane(&mut h);
    press(&mut h, "Add a client");
    type_name(&mut h, "editor");
    assert!(shown(
        &h,
        "A client named editor already has a token. Pick another name, or rotate that token instead."
    ));
    assert!(create_disabled(&h));
    assert_eq!(running(&mut h).api.mcp_clients().len(), 1);
}

#[cfg(unix)]
#[test]
fn create_token_shows_it_once_with_the_config_and_the_client_and_activity_rows() {
    // derived: mcpadd=added: the notice "Client desktop-agent added at HH:MM:SS", a token row
    // with its token shown once and Copy primary, the client config filled with it (no
    // `<token>`), Clients "desktop-agent ... Not connected", Activity "you, token.create, token
    // desktop-agent, Created, shown once". The demo clock is fixed, so the time is its epoch's.
    let dir = Dir::new("w27-add");
    let mut h = build(&dir, false);
    open_pane(&mut h);
    press(&mut h, "Add a client");
    type_name(&mut h, "desktop-agent");
    assert!(!create_disabled(&h));
    click(&mut h, "Create token");
    let clients = running(&mut h).api.mcp_clients();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].name, "desktop-agent");
    assert!(shown(&h, "Client desktop-agent added at"));
    assert!(shown(&h, "Its token is shown below once."));
    assert!(shown(
        &h,
        "Shown once. It is masked when you leave this page."
    ));
    assert!(!shown(&h, "<token>"), "the config holds the token");
    assert!(!shown(&h, "Create token"), "the form closed");
    let copy = h
        .query_all_by_label_contains("Copy")
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(" Copy"))
        })
        .expect("Copy");
    assert!(!copy.accesskit_node().is_disabled(), "Copy is offered");
    open_tab(&mut h, "Clients");
    assert!(shown(&h, "desktop-agent"));
    assert!(shown(&h, "Not connected"));
    open_tab(&mut h, "Activity");
    assert!(shown(&h, "token.create"));
    assert!(shown(&h, "token desktop-agent"));
    assert!(shown(&h, "Created, shown once"));
    assert!(h.get_all_by_label("you").next().is_some(), "who: you");
}

#[cfg(unix)]
#[test]
fn revoke_asks_first_then_disconnects_the_client_and_cancels_its_waiting_proposal() {
    // derived: mcprev=ask: an alertdialog "Revoke the token for editor?", "Recorded in MCP
    // activity.", Client / Token / Now ("Connected since"), the bullets "The token stops working
    // at once", "editor is disconnected and told \"token revoked\"", "Its waiting proposal (...)
    // is cancelled and its confirmation closed. Nothing runs.", "Nothing it already did through
    // KubeCortex AI is undone", Cancel (Esc) and Revoke token; no typed name. mcprev=done: the notice
    // "Token for editor revoked at", the row and client gone, the config without a token,
    // Activity "token.revoke ... Revoked, editor disconnected".
    let dir = Dir::new("w27-rev");
    let (mut h, mut client) = with_waiting_proposal(&dir);
    open_pane(&mut h);
    let behind = h
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .count();
    press(&mut h, "Revoke");
    assert!(shown(&h, "Revoke the token for editor?"));
    assert!(shown(&h, "Recorded in MCP activity."));
    assert!(shown(&h, "Connected since"));
    assert!(shown(&h, "The token stops working at once."));
    assert!(shown(
        &h,
        "editor is disconnected and told \"token revoked\"."
    ));
    assert!(shown(&h, "Its waiting proposal ("));
    assert!(shown(
        &h,
        "is cancelled and its confirmation closed. Nothing runs."
    ));
    assert!(shown(
        &h,
        "Nothing it already did through KubeCortex AI is undone."
    ));
    assert!(shown(&h, "Cancel"));
    let fields = h
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .count();
    assert_eq!(
        fields, behind,
        "no typed name: no field beyond those behind the dialog"
    );
    click(&mut h, "Revoke token");
    assert!(
        !shown(&h, "Revoke the token for editor?"),
        "the dialog closed"
    );
    assert_eq!(running(&mut h).api.mcp_clients().len(), 0);
    assert!(matches!(
        first_state(&mut h),
        Some(McpProposalState::Expired { .. })
    ));
    let told = client.recv();
    assert!(told.contains("token revoked"), "{told}");
    assert!(shown(&h, "Token for editor revoked at"));
    assert!(shown(&h, "was disconnected and told \"token revoked\""));
    assert!(shown(&h, "<token>"), "the config holds no token");
    assert!(!button_shown(&h, "Revoke"), "no token row is left");
    open_tab(&mut h, "Clients");
    assert!(shown(&h, "No clients yet."));
    open_tab(&mut h, "Activity");
    assert!(shown(&h, "token.revoke"));
    assert!(shown(&h, "Revoked, editor disconnected"));
}

#[cfg(unix)]
#[test]
fn esc_closes_the_revoke_dialog_and_revokes_nothing() {
    // derived: openMcpRevoke's "Cancel Esc": Esc closes the dialog, Settings stays open, the
    // token keeps working.
    let dir = Dir::new("w27-esc");
    let mut h = build(&dir, false);
    let _editor = running(&mut h).api.mcp_add_client("editor").unwrap();
    open_pane(&mut h);
    press(&mut h, "Revoke");
    assert!(shown(&h, "Revoke the token for editor?"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "Revoke the token for editor?"));
    assert!(shown(&h, "Access tokens"), "Settings is still open");
    assert_eq!(running(&mut h).api.mcp_clients().len(), 1);
}

#[cfg(unix)]
#[test]
fn revoking_a_client_whose_token_is_shown_masks_it_and_the_dialog_says_not_connected() {
    // derived: openMcpRevoke without a connection ("Now: Not connected", no disconnect bullet,
    // no proposal bullet) and mcprev=done ("the config no longer holds the token").
    let dir = Dir::new("w27-rev2");
    let mut h = build(&dir, false);
    open_pane(&mut h);
    press(&mut h, "Add a client");
    type_name(&mut h, "desktop-agent");
    click(&mut h, "Create token");
    press(&mut h, "Revoke");
    assert!(shown(&h, "Revoke the token for desktop-agent?"));
    assert!(shown(&h, "Not connected"));
    assert!(!shown(&h, "is disconnected and told"));
    assert!(!shown(&h, "Its waiting proposal"));
    click(&mut h, "Revoke token");
    assert!(shown(&h, "Token for desktop-agent revoked at"));
    assert!(!shown(&h, "Shown once. It is masked"), "the token is gone");
    assert!(shown(&h, "<token>"));
    assert_eq!(running(&mut h).api.mcp_clients().len(), 0);
}

#[cfg(unix)]
#[test]
fn revoking_closes_an_open_confirmation_of_that_clients_proposal() {
    // derived: openMcpRevoke: "Its waiting proposal ... is cancelled and its confirmation
    // closed. Nothing runs." The revoke is applied as the dialog's Revoke token applies it.
    let dir = Dir::new("w27-conf");
    let (mut h, _client) = with_waiting_proposal(&dir);
    click(&mut h, "1 proposal waiting");
    super::tests::wait_until(&mut h, "the dialog", |h| {
        shown(h, "Proposed by editor through MCP")
    });
    let id = running(&mut h).api.mcp_clients()[0].id;
    running(&mut h).apply_ai(AiAction::McpRevoke(id));
    h.run_steps(3);
    assert!(
        !running(&mut h).confirm.is_open(),
        "the confirmation closed"
    );
    assert!(matches!(
        first_state(&mut h),
        Some(McpProposalState::Expired { .. })
    ));
}

#[cfg(unix)]
#[test]
fn the_revoked_client_cannot_connect_again_with_its_token() {
    // derived: openMcpRevoke "The token stops working at once": a new connection with the old
    // token gets the hello refusal.
    let dir = Dir::new("w27-again");
    let mut h = build(&dir, false);
    let now = running(&mut h).clock.now();
    running(&mut h).start_mcp(now);
    let (id, token) = running(&mut h).api.mcp_add_client("editor").unwrap();
    let socket = running(&mut h).api.mcp_socket();
    running(&mut h).apply_ai(AiAction::McpRevoke(id));
    h.run_steps(2);
    let mut stream = std::os::unix::net::UnixStream::connect(&socket).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    {
        use std::io::Write;
        let hello = format!(r#"{{"lens_mcp_hello":1,"token":"{}"}}"#, token.expose());
        writeln!(stream, "{hello}").unwrap();
    }
    let mut answer = String::new();
    {
        use std::io::BufRead;
        std::io::BufReader::new(stream)
            .read_line(&mut answer)
            .unwrap();
    }
    assert!(answer.contains("not authorized"), "{answer}");
}

#[cfg(unix)]
#[test]
fn a_long_result_in_activity_leaves_the_target_readable() {
    // derived: mcpActivityTab after mcprev=done: the Target column reads "staging-eu / payments /
    // ..." in a column of its own width beside the result; the render of 2026-12-05 showed it
    // squeezed to a few letters a line by the long "Expired: the client's token was revoked"
    // result at 1280x860.
    let dir = Dir::new("w27-act");
    let (mut h, _client) = with_waiting_proposal(&dir);
    h.set_size(egui::vec2(1280.0, 860.0));
    let id = running(&mut h).api.mcp_clients()[0].id;
    running(&mut h).apply_ai(AiAction::McpRevoke(id));
    open_pane(&mut h);
    open_tab(&mut h, "Activity");
    h.run_steps(3);
    let target = h
        .get_all_by_label_contains("staging-eu/payments/")
        .next()
        .expect("the proposal's target")
        .rect();
    assert!(target.width() >= 180.0, "target squeezed to {target:?}");
}

#[test]
fn the_opened_form_scrolls_into_view_with_its_buttons() {
    // derived: mcpadd=form (the form's Create token and Cancel are its last line) and the render
    // of 2026-12-05: at 1280x860 they opened below the bottom of the settings sheet. Opening the
    // form brings it into view, buttons included.
    let dir = Dir::new("w27-view");
    let mut h = build(&dir, false);
    h.set_size(egui::vec2(1280.0, 860.0));
    for name in ["editor", "terminal-agent"] {
        let _named = running(&mut h).api.mcp_add_named_client(name);
    }
    open_pane(&mut h);
    press(&mut h, "Add a client");
    h.run_steps(6);
    let cancel = h
        .query_all_by_label("Cancel")
        .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
        .expect("Cancel")
        .rect();
    // The settings sheet ends above the terminal bar, about 80 points from the bottom.
    assert!(cancel.max.y <= 860.0 - 80.0, "Cancel at {cancel:?}");
}

#[cfg(unix)]
#[test]
fn the_clients_tab_draws_a_new_clients_name_and_not_connected_whole() {
    // derived: mcpadd=added's Clients row ("desktop-agent", "Not connected") and the rule "never a
    // cut-off": the render of 2026-12-05 at 1280x860 broke the name over three lines and cut the
    // pill to "Not conn...".
    let dir = Dir::new("w27-cli");
    let mut h = build(&dir, false);
    h.set_size(egui::vec2(1280.0, 860.0));
    let _named = running(&mut h)
        .api
        .mcp_add_named_client("desktop-agent")
        .unwrap();
    open_pane(&mut h);
    open_tab(&mut h, "Clients");
    h.run_steps(4);
    let whole = |h: &H, text: &str, font: egui::FontId| {
        h.ctx.fonts_mut(|f| {
            f.layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
                .size()
                .x
        })
    };
    let name = h.get_by_label("desktop-agent").rect().width();
    let name_whole = whole(&h, "desktop-agent", crate::theme::semibold_font(13.0));
    assert!(
        name + 0.5 >= name_whole,
        "name drawn {name}, whole {name_whole}"
    );
    let pill = h.get_by_label("Not connected").rect().width();
    let pill_whole = whole(&h, "Not connected", crate::theme::semibold_font(12.0));
    assert!(
        pill + 0.5 >= pill_whole,
        "pill drawn {pill}, whole {pill_whole}"
    );
}
