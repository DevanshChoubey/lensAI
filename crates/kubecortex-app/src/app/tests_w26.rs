//! Settings > AI tools, the "AI client connected" indicator, MCP proposals in the confirmation
//! dialog and the AI CLI handoff, driven through the whole app over the demo fixtures.
//! provenance: derived from the approved mock (`design/mock/index.html`, "AI tools": `mcpPane`,
//! `mcpStatus`, `mcpStrip`, `openMcpProposal`, `cliPane`, `drawHandoff`, `aiTermBody`,
//! `aiCloseRow`, `PROD_AI`; states named per test), read 2026-12-05, and from rules A4, A10, A11,
//! D6 and D7. Fake tools are `/bin/sh` scripts written into temp dirs; no real AI CLI runs, no
//! cluster is contacted and the user's own kubeconfig is never read (the dock's terminal
//! settings point at a fictional kubeconfig in the temp dir).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use crate::screens::settings::ai::AiAction;
#[cfg(unix)]
use crate::shell::window_frame::Platform;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{FixtureBackend, LocalEnv, LocalTerminalConfig, SettingsStore};
#[cfg(unix)]
use kubecortex_core::McpProposalState;
use kubecortex_core::{AiCliTool, ObjectRef, ResourceKind, Settings};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const POD: &str = "checkout-api-7d9f8c6b5-2xkqp";

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A temp dir removed when dropped. Short, so a socket inside fits (108 bytes).
pub(super) struct Dir(PathBuf);

impl Dir {
    pub(super) fn new(tag: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("la26-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(p.join("run")).unwrap();
        std::fs::create_dir_all(p.join("bin")).unwrap();
        Self(p)
    }

    #[cfg(unix)]
    pub(super) fn run(&self) -> PathBuf {
        self.0.join("run")
    }

    /// The temp dir's `bin` folder (made empty with the dir).
    pub(super) fn bin(&self) -> PathBuf {
        self.0.join("bin")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// A fictional kubeconfig naming the demo's contexts; no credentials.
const KUBECONFIG: &str = "apiVersion: v1
kind: Config
clusters:
- name: staging
  cluster:
    server: https://staging.example.invalid
- name: dev
  cluster:
    server: https://dev.example.invalid
contexts:
- name: staging-eu
  context:
    cluster: staging
    user: someone
- name: kind-dev
  context:
    cluster: dev
    user: someone
users:
- name: someone
  user: {}
current-context: staging-eu
";

/// The dock's terminal settings over `dir`: runtime dir `dir/run`, the fictional kubeconfig and
/// `PATH` set to `dir/bin` only.
pub(super) fn local_in(dir: &Path) -> LocalTerminalConfig {
    let kube = dir.join("fixture.kube");
    std::fs::write(&kube, KUBECONFIG).unwrap();
    LocalTerminalConfig {
        shell: None,
        shell_args: Vec::new(),
        runtime_dir: Some(dir.join("run")),
        user_kubeconfigs: Some(vec![kube]),
        working_dir: Some(dir.to_path_buf()),
        environment: Some(LocalEnv {
            home: Some(dir.to_path_buf()),
            temp_dir: dir.to_path_buf(),
            path: Some(dir.join("bin").into_os_string()),
            ..LocalEnv::default()
        }),
    }
}

/// Writes a program for the tool to run, from a child process so this process never holds it open
/// for writing (`ETXTBSY`, see `kubecortex-api`'s `test_program`).
#[cfg(unix)]
fn write_program(path: &Path, text: &str) {
    let status = std::process::Command::new("/bin/sh")
        .args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(text)
        .status();
    assert!(
        status.is_ok_and(|s| s.success()),
        "could not write the program"
    );
}

pub(super) fn build(dir: &Dir, protected: bool) -> H {
    let clock = Arc::new(TestClock::default());
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let mut app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        clock,
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([ContextId("staging-eu".to_owned())]);
    }
    let mut h = harness_over(app, SIZE);
    running(&mut h).api.set_local_terminal(local_in(&dir.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h
}

pub(super) fn running(h: &mut H) -> &mut Running {
    match &mut h.state_mut().mode {
        Mode::Running(running) => running,
        Mode::Unavailable(_) => panic!("the app is unavailable"),
    }
}

pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens the handoff for the pod and waits for its starter prompt, which grows the dialog.
#[cfg(unix)]
fn open_settled_handoff(h: &mut H) {
    running(h).open_handoff(Some(&pod()), false);
    wait_until(h, "the starter prompt", |h| {
        let Mode::Running(r) = &h.state().mode else {
            return false;
        };
        r.ai.handoff.as_ref().is_some_and(|d| !d.reading())
    });
}

/// Clicks the first widget whose label holds `text`. A new egui window measures itself in a
/// hidden first pass and settles over the next frames, so the frames run first and the click
/// lands where the widget rests, as a person's would.
pub(super) fn click(h: &mut H, text: &str) {
    h.run_steps(4);
    h.get_all_by_label_contains(text)
        .next()
        .unwrap_or_else(|| panic!("no {text}"))
        .click();
    h.run_steps(3);
}

fn pod() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("checkout".to_owned()),
        kind: ResourceKind::Pod,
        name: POD.to_owned(),
    }
}

pub(super) fn tool() -> AiCliTool {
    AiCliTool {
        name: "my-ai-cli".to_owned(),
        command: vec![
            "my-ai-cli".to_owned(),
            "--flag".to_owned(),
            "{prompt}".to_owned(),
        ],
    }
}

pub(super) fn save_tool(h: &mut H) {
    running(h).apply_ai(AiAction::CliSave(None, tool()));
    h.run_steps(2);
}

#[cfg(unix)]
#[test]
fn the_server_is_off_until_the_user_starts_it_and_stop_turns_it_off() {
    // derived: mock states mcp-01 (off by default: "It is off until you start it, and it never
    // starts by itself") and mcp-02 (running on a local socket; the status bar's "MCP server on"),
    // and rule D6 (started only by a user action).
    let dir = Dir::new("srv");
    let mut h = build(&dir, false);
    assert!(!shown(&h, "MCP server on"), "off by default: no indicator");
    running(&mut h).open_mcp_settings();
    h.run_steps(3);
    assert!(shown(&h, "It is off until you start it"));
    assert!(
        !dir.run().join("kubecortex").exists(),
        "nothing listens before Start"
    );
    click(&mut h, "Start");
    wait_until(&mut h, "running", |h| shown(h, "Listening on"));
    let socket = dir.run().join("kubecortex").join("mcp.sock");
    assert!(socket.exists(), "the socket is under the runtime folder");
    assert!(shown(&h, "MCP server on"), "the status bar says so");
    click(&mut h, "Stop server");
    wait_until(&mut h, "off again", |h| shown(h, "Nothing listens"));
    assert!(
        !socket.exists(),
        "the socket is removed when the server stops"
    );
}

#[cfg(not(unix))]
#[test]
fn start_on_a_platform_without_unix_sockets_says_why_and_offers_try_again() {
    // derived: rule A1 and the engine's McpError::Unsupported: the server never falls back to TCP
    // (rule D6), so the card shows "Could not start" with the reason and "Try again".
    let dir = Dir::new("srv");
    let mut h = build(&dir, false);
    running(&mut h).open_mcp_settings();
    h.run_steps(3);
    click(&mut h, "Start");
    wait_until(&mut h, "failed", |h| shown(h, "Could not start"));
    assert!(shown(&h, "Try again"));
}

#[test]
fn no_cli_tool_shows_the_empty_state_and_add_opens_the_form() {
    // derived: mock state cli-04 ("No CLI tools yet") and cli-03 (Add a CLI tool opens the form
    // with Name and Command line). Changed in Wave 36 (mock `cliPane` and `clidetectnone`, NOTES
    // F7: "CLI tools Detect with no tools explains itself instead of being greyed"): Detect is
    // clickable; `tests_w36_f7` covers what it says.
    let dir = Dir::new("cli");
    let mut h = build(&dir, false);
    running(&mut h).open_cli_settings();
    h.run_steps(3);
    assert!(shown(&h, "No CLI tools yet"));
    let detect = h
        .get_all_by_label_contains("Detect installed")
        .next()
        .unwrap();
    assert!(!detect.accesskit_node().is_disabled());
    click(&mut h, "Add a CLI tool");
    assert!(shown(&h, "Command line"));
}

#[cfg(unix)]
#[test]
fn a_saved_tool_is_listed_and_detect_checks_path_only() {
    // derived: mock states cli-01 (the list, "Not checked") and cli-02 (Detect installed: "Checked
    // PATH at", "Found" with the path). PATH here is `dir/bin` alone: one directory.
    let dir = Dir::new("det");
    write_program(&dir.0.join("bin").join("my-ai-cli"), "#!/bin/sh\nexit 0\n");
    let mut h = build(&dir, false);
    save_tool(&mut h);
    assert_eq!(
        running(&mut h).api.ai_cli_tools(),
        vec![tool()],
        "kept in the settings"
    );
    running(&mut h).open_cli_settings();
    h.run_steps(3);
    assert!(shown(&h, "Not checked"));
    click(&mut h, "Detect installed");
    wait_until(&mut h, "the check", |h| shown(h, "Checked PATH at"));
    assert!(shown(&h, "Looked in the 1 directory on PATH"));
    assert!(shown(&h, "Found"));
}

#[test]
fn the_handoff_with_no_tool_offers_only_add_a_cli_tool() {
    // derived: mock state cli-16 ("No CLI tool is set up"; Add a CLI tool opens the CLI tools pane
    // with the form).
    let dir = Dir::new("none");
    let mut h = build(&dir, false);
    running(&mut h).open_handoff(Some(&pod()), false);
    h.run_steps(3);
    assert!(shown(&h, "No CLI tool is set up"));
    assert!(!shown(&h, "Open in terminal"));
    click(&mut h, "Add a CLI tool");
    assert!(!running(&mut h).handoff_open());
    assert!(shown(&h, "Command line"), "the form is open");
}

#[test]
fn the_handoff_is_not_offered_on_a_protected_context() {
    // derived: mock states cli-14/cli-15 and rule A11: the dialog names the context as protected,
    // says "Not offered on production" with the reason (PROD_AI_WHY under the heading, so the
    // phrase shows once; review of 2026-12-05), and its button is disabled.
    let dir = Dir::new("prod");
    let mut h = build(&dir, true);
    save_tool(&mut h);
    running(&mut h).open_handoff(Some(&pod()), false);
    h.run_steps(3);
    assert!(shown(&h, "Not offered on production"));
    assert!(shown(&h, crate::confirm::PROD_AI_WHY));
    let ask = h.get_all_by_label_contains("Ask in AI CLI").next().unwrap();
    assert!(ask.accesskit_node().is_disabled());
    assert!(!shown(&h, "Open in terminal"));
}

#[test]
fn the_protected_dialog_says_not_offered_on_production_once() {
    // derived: rule A11 and the review of 2026-12-05: the notice's heading already says "Not
    // offered on production", so its body gives only the reason, and the phrase shows once.
    let dir = Dir::new("prod-once");
    let mut h = build(&dir, true);
    save_tool(&mut h);
    running(&mut h).open_handoff(Some(&pod()), false);
    h.run_steps(3);
    let times = h
        .get_all_by_label_contains("Not offered on production")
        .count();
    assert_eq!(times, 1, "the phrase shows {times} times");
    assert!(shown(&h, crate::confirm::PROD_AI_WHY));
}

#[cfg(unix)]
#[test]
fn a_toast_never_covers_an_open_dialog() {
    // derived: the review of 2026-12-05 (sheet 2): "MCP server listening on ..." sat on the
    // handoff dialog's Open in terminal. A toast is never drawn over an open dialog.
    let dir = Dir::new("toast");
    write_program(&dir.0.join("bin").join("my-ai-cli"), "#!/bin/sh\nexit 0\n");
    let mut h = build(&dir, false);
    // The render's window: with the server on, the dialog is tall enough to reach the toast.
    h.set_size(egui::vec2(1280.0, 860.0));
    save_tool(&mut h);
    let now = running(&mut h).clock.now();
    running(&mut h).start_mcp(now);
    open_settled_handoff(&mut h);
    h.run_steps(6);
    let toast = h
        .get_all_by_label_contains("MCP server listening on")
        .next()
        .expect("the toast")
        .rect();
    let dialog = h
        .ctx
        .memory(|m| m.top_modal_layer().and_then(|l| m.area_rect(l.id)))
        .expect("the dialog is open");
    assert!(
        !toast.intersects(dialog),
        "toast {toast:?} over dialog {dialog:?}"
    );
    // The dialog's own buttons, found inside its rect: Open in terminal and the button that
    // closes it (Cancel while the handoff is settled, Close once it has run). A "Close" outside
    // the dialog is a tab's or the window's, which the next check covers.
    let inside = |label: &str| {
        h.query_all_by_label_contains(label)
            .map(|node| node.rect())
            .find(|rect| dialog.contains_rect(*rect))
    };
    let open = inside("Open in terminal").expect("the dialog's Open in terminal");
    let dismiss = inside("Close")
        .or_else(|| inside("Cancel"))
        .expect("the dialog's Close or Cancel");
    for (button, at) in [("Open in terminal", open), ("Close or Cancel", dismiss)] {
        assert!(
            !toast.intersects(at),
            "toast {toast:?} over the dialog's {button} {at:?}"
        );
    }
    // Every Close on screen, as the check before named it.
    for at in h
        .query_all_by_label_contains("Close")
        .map(|node| node.rect())
    {
        assert!(!toast.intersects(at), "toast {toast:?} over Close {at:?}");
    }
}

/// The toast, the dialog and the window, with the MCP server on and the handoff dialog open.
#[cfg(unix)]
fn toast_over_handoff(platform: Platform, size: egui::Vec2) -> (H, egui::Rect, egui::Rect) {
    let dir = Dir::new("toast-bar");
    write_program(&dir.0.join("bin").join("my-ai-cli"), "#!/bin/sh\nexit 0\n");
    let mut h = build(&dir, false);
    crate::shell::window_frame::publish_platform(&h.ctx, platform);
    h.set_size(size);
    save_tool(&mut h);
    let now = running(&mut h).clock.now();
    running(&mut h).start_mcp(now);
    open_settled_handoff(&mut h);
    h.run_steps(6);
    assert!(
        has_label(&h, "MCP server listening on"),
        "the toast is shown"
    );
    // The toast's whole area (its frame and margins), not only its text.
    let toast = h
        .ctx
        .memory(|m| m.area_rect(egui::Id::new("confirm-toast")))
        .expect("the toast's area");
    let dialog = h
        .ctx
        .memory(|m| m.top_modal_layer().and_then(|l| m.area_rect(l.id)))
        .expect("the dialog is open");
    (h, toast, dialog)
}

#[cfg(unix)]
#[test]
fn a_toast_never_covers_the_top_bar_or_the_window_buttons() {
    // derived: the mock's top bar is `.topbar{min-height:46px}` at the top of every window, and
    // holds the window buttons on Linux and Windows (`.wctl-r`); on macOS the system's buttons sit
    // in the 34 px strip at the top of the sidebar (`.wctl{height:34px}`), inside that band. CI on
    // macOS (run 47586525400, 2026-12-06) drew the toast at y 31 over the window's Close, because
    // "above the dialog" was taken without checking the bar. So on every platform, and in windows
    // short enough that the dialog leaves no room below it, the toast stays below the 46 px band,
    // off the window buttons and off the dialog.
    const TOP_BAR: f32 = 46.0;
    for platform in [Platform::Linux, Platform::MacOs, Platform::Windows] {
        for height in [860.0, 760.0, 700.0] {
            let (h, toast, dialog) = toast_over_handoff(platform, egui::vec2(1280.0, height));
            let case = format!("{platform:?} at height {height}");
            assert!(
                toast.min.y >= TOP_BAR,
                "{case}: toast {toast:?} over the top bar"
            );
            assert!(
                !toast.intersects(dialog),
                "{case}: toast {toast:?} over dialog {dialog:?}"
            );
            for button in ["Close", "Minimise", "Maximise"] {
                for at in h
                    .query_all_by_label_contains(button)
                    .map(|node| node.rect())
                    .filter(|rect| !dialog.contains_rect(*rect))
                {
                    assert!(
                        !toast.intersects(at),
                        "{case}: toast {toast:?} over window {button} {at:?}"
                    );
                }
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn open_in_terminal_starts_the_tool_and_its_kubeconfig_goes_when_the_tab_closes() {
    // derived: mock states cli-10 (Open in terminal), cli-18 (the tab "AI: my-ai-cli (staging-eu)",
    // KubeCortex AI's lines above the tool) and cli-20 (the scoped kubeconfig stays until the tab closes,
    // so Run again uses the same one); rule D7 (mode 0600).
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("go");
    write_program(&dir.0.join("bin").join("my-ai-cli"), "#!/bin/sh\nexit 0\n");
    let mut h = build(&dir, false);
    save_tool(&mut h);
    open_settled_handoff(&mut h);
    assert!(shown(&h, "runs with your own Kubernetes rights"));
    click(&mut h, "Open in terminal");
    let tabs = running(&mut h).w5.dock.ai_tabs();
    let Some((id, title, Some(kube))) = tabs.first().cloned() else {
        panic!("an AI tab with its kubeconfig: {tabs:?}");
    };
    assert_eq!(title, "AI: my-ai-cli (staging-eu)");
    let mode = std::fs::metadata(&kube).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    wait_until(&mut h, "the tool ended", |h| shown(h, "my-ai-cli ended at"));
    assert!(kube.exists(), "it stays after the tool ends");
    running(&mut h).w5.dock.close(id);
    h.run_steps(2);
    assert!(!kube.exists(), "deleted when the tab closes");
}

#[cfg(unix)]
#[test]
fn detect_shows_not_found_whole_beside_a_found_tools_path() {
    // derived: the mock's On PATH column ("Found" with the path under it, or "Not found"); the
    // rule "never a cut-off" means the pill's words are drawn whole, not "Not fo...".
    let dir = Dir::new("whole");
    write_program(&dir.0.join("bin").join("my-ai-cli"), "#!/bin/sh\nexit 0\n");
    let mut h = build(&dir, false);
    save_tool(&mut h);
    let other = AiCliTool {
        name: "other-ai-cli".to_owned(),
        command: vec![
            "other-ai-cli".to_owned(),
            "chat".to_owned(),
            "{prompt}".to_owned(),
        ],
    };
    running(&mut h).apply_ai(AiAction::CliSave(None, other));
    running(&mut h).open_cli_settings();
    click(&mut h, "Detect installed");
    wait_until(&mut h, "the check", |h| shown(h, "Checked PATH at"));
    h.run_steps(4);
    let drawn = h.get_by_label("Not found").rect().width();
    let whole = h.ctx.fonts_mut(|f| {
        f.layout_no_wrap(
            "Not found".to_owned(),
            crate::theme::semibold_font(12.0),
            egui::Color32::WHITE,
        )
        .size()
        .x
    });
    assert!(drawn + 0.5 >= whole, "drawn {drawn}, whole {whole}");
}

#[cfg(unix)]
#[test]
fn a_long_starter_prompt_scrolls_inside_its_box_and_the_dialog_shows_the_rest() {
    // derived: the mock's starter prompt is a `rows="4"` textarea, so the dialog keeps its
    // buttons on the window however long the prompt read from the pod is.
    let dir = Dir::new("tall");
    let mut h = build(&dir, false);
    save_tool(&mut h);
    open_settled_handoff(&mut h);
    h.run_steps(4);
    // The warning is the body's last part: it shows above the buttons, not scrolled away
    // under them behind a tall prompt.
    let warning = h
        .get_by_label_contains("runs with your own Kubernetes rights")
        .rect();
    let button = h.get_by_label_contains("Open in terminal").rect();
    assert!(warning.max.y <= button.min.y, "{warning:?} {button:?}");
    assert!(button.max.y <= SIZE.y, "{button:?}");
}

#[cfg(unix)]
#[test]
fn a_tool_not_on_path_gets_a_tab_that_says_so_and_nothing_is_written() {
    // derived: mock state cli-19 ("my-ai-cli was not found"; "Nothing was started and no
    // kubeconfig was written"; Edit CLI tools and Close tab).
    let dir = Dir::new("nf");
    let mut h = build(&dir, false);
    save_tool(&mut h);
    open_settled_handoff(&mut h);
    click(&mut h, "Open in terminal");
    h.run_steps(3);
    let tabs = running(&mut h).w5.dock.ai_tabs();
    assert!(matches!(tabs.first(), Some((_, _, None))), "{tabs:?}");
    assert!(shown(&h, "my-ai-cli was not found"));
    assert!(shown(&h, "in the 1 directory on PATH"));
    assert_eq!(std::fs::read_dir(dir.run()).unwrap().count(), 0);
}

/// An MCP client over the socket: the hello, initialize, and one proposal.
#[cfg(unix)]
pub(super) struct Client {
    stream: std::os::unix::net::UnixStream,
    read: std::io::BufReader<std::os::unix::net::UnixStream>,
}

#[cfg(unix)]
impl Client {
    pub(super) fn connect(socket: &Path, token: &str) -> Self {
        let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let read = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut client = Self { stream, read };
        client.send(&format!(r#"{{"lens_mcp_hello":1,"token":"{token}"}}"#));
        client.send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#);
        client.recv();
        client.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        client
    }

    fn send(&mut self, line: &str) {
        use std::io::Write;
        writeln!(self.stream, "{line}").unwrap();
    }

    pub(super) fn recv(&mut self) -> String {
        use std::io::BufRead;
        let mut line = String::new();
        self.read.read_line(&mut line).unwrap();
        line
    }

    fn propose_delete(&mut self) -> String {
        self.send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"propose_delete_pod","arguments":{"context":"staging-eu","namespace":"payments","name":"payments-gateway-66b4d7c8f-lm5sd","why":"it is stuck"}}}"#);
        self.recv()
    }
}

#[cfg(unix)]
pub(super) fn with_waiting_proposal(dir: &Dir) -> (H, Client) {
    let mut h = build(dir, false);
    let now = running(&mut h).clock.now();
    running(&mut h).start_mcp(now);
    let api = &running(&mut h).api;
    let (_id, token) = api.mcp_add_client("editor").unwrap();
    api.mcp_set_exposed(&ContextId("staging-eu".to_owned()), true);
    let mut client = Client::connect(&api.mcp_socket(), token.expose());
    let made = client.propose_delete();
    assert!(made.contains("pending"), "{made}");
    wait_until(&mut h, "the strip", |h| {
        shown(h, "An AI client is connected")
    });
    (h, client)
}

#[cfg(unix)]
pub(super) fn first_state(h: &mut H) -> Option<McpProposalState> {
    running(h)
        .api
        .mcp_proposals()
        .first()
        .map(|p| p.state.clone())
}

#[cfg(unix)]
#[test]
fn a_connected_client_shows_the_strip_and_its_proposal_opens_the_normal_confirmation() {
    // derived: mock states mcp-12 (the strip "An AI client is connected", "editor through MCP",
    // "1 proposal waiting", Stop server) and mcp-13 (the normal confirmation with "Proposed by
    // editor through MCP", the client's words, "Later" for Cancel and Decline); rules A4, A10.
    let dir = Dir::new("prop");
    let (mut h, _client) = with_waiting_proposal(&dir);
    assert!(shown(&h, "AI client connected"), "the status bar");
    assert!(shown(&h, "editor through MCP"));
    click(&mut h, "1 proposal waiting");
    wait_until(&mut h, "the dialog", |h| {
        shown(h, "Proposed by editor through MCP")
    });
    assert!(shown(&h, "The client's words: it is stuck"));
    assert!(shown(&h, "Later"));
    assert!(shown(&h, "Decline"));
    assert_eq!(first_state(&mut h), Some(McpProposalState::InReview));
    click(&mut h, "Later");
    assert!(!shown(&h, "Proposed by editor through MCP"));
    assert_eq!(
        first_state(&mut h),
        Some(McpProposalState::Pending),
        "Later keeps it waiting"
    );
}

#[cfg(unix)]
#[test]
fn decline_tells_the_client_and_runs_nothing() {
    // derived: the mock's `mcpdecline` ("Declined. editor was told: declined by the user"); the
    // engine tells a client when it next asks, so the toast says "is told when it asks".
    let dir = Dir::new("dec");
    let (mut h, _client) = with_waiting_proposal(&dir);
    click(&mut h, "1 proposal waiting");
    wait_until(&mut h, "the dialog", |h| {
        shown(h, "Proposed by editor through MCP")
    });
    click(&mut h, "Decline");
    assert!(matches!(
        first_state(&mut h),
        Some(McpProposalState::Declined { .. })
    ));
    assert!(shown(&h, "Declined. editor is told when it asks"));
}

#[cfg(unix)]
#[test]
fn a_context_switch_puts_an_open_proposal_back_to_waiting() {
    // derived: rule A5 (a switch closes an open confirmation) with the mock's Later: a proposal
    // whose dialog closed without an answer waits again, never stays "in review".
    let dir = Dir::new("sw");
    let (mut h, _client) = with_waiting_proposal(&dir);
    click(&mut h, "1 proposal waiting");
    wait_until(&mut h, "the dialog", |h| {
        shown(h, "Proposed by editor through MCP")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    h.run_steps(5);
    assert!(!running(&mut h).confirm.is_open(), "the switch closed it");
    // The engine's rule A5: a switch also ends what was proposed for the old context, with its
    // own reason; either way it is never left "in review".
    assert!(
        matches!(
            first_state(&mut h),
            Some(McpProposalState::Expired { .. } | McpProposalState::Pending)
        ),
        "{:?}",
        first_state(&mut h)
    );
}

#[cfg(unix)]
#[test]
fn stop_server_closes_the_dialog_disconnects_and_leaves_a_note() {
    // derived: mock state mcp-17 ("Stopped at … while a client was connected"; the waiting
    // proposal was cancelled and its confirmation closed; nothing ran).
    let dir = Dir::new("stop");
    let (mut h, _client) = with_waiting_proposal(&dir);
    click(&mut h, "1 proposal waiting");
    wait_until(&mut h, "the dialog", |h| {
        shown(h, "Proposed by editor through MCP")
    });
    let now = running(&mut h).clock.now();
    running(&mut h).stop_mcp(now);
    h.run_steps(3);
    assert!(!running(&mut h).confirm.is_open());
    assert!(matches!(
        first_state(&mut h),
        Some(McpProposalState::Expired { .. })
    ));
    running(&mut h).open_mcp_settings();
    h.run_steps(3);
    assert!(shown(&h, "while a client was connected"));
    assert!(shown(&h, "editor was disconnected"));
}
