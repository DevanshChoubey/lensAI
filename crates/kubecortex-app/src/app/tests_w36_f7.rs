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

// ---- Toolbox and App log (rule F7; owner, 2026-12-09: "build before merging") ----
//
// provenance: derived from design/mock/index.html `SCREENS.toolbox` (panels "Command-line tools"
// with a pill and an Install button on a tool that is not installed, and "Auth plugins your
// kubeconfigs use" with the command and its contexts) and `SCREENS.applog` (time, source, level
// and message, newest first). The SHA-256 of `abc` is the NIST FIPS 180-2 example value, written
// out here, not computed by the code under test. No real network: the host is a fake whose
// downloads are a map (rule E4). Names are fictional (rule E7).

use kubecortex_api::applog::{AppLog, LogLevel};
use kubecortex_api::{InstallError, SearchPaths, Tool, ToolboxHost};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct Machine {
    bin: PathBuf,
    working_download: bool,
    asked: Mutex<Vec<String>>,
}

impl ToolboxHost for Machine {
    fn search_paths(&self) -> SearchPaths {
        SearchPaths {
            app_path: self.bin.to_string_lossy().into_owned(),
            system_path: String::new(),
        }
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn version_of(&self, _tool: Tool, _path: &Path) -> Option<String> {
        Some("1.99.0".to_owned())
    }
    fn kubeconfigs(&self) -> Vec<Option<String>> {
        vec![Some(
            "apiVersion: v1\nkind: Config\nclusters:\n- name: c\n  cluster: {server: \"https://127.0.0.1:6443\"}\nusers:\n- name: u\n  user:\n    exec:\n      apiVersion: client.authentication.k8s.io/v1\n      command: example-auth\ncontexts:\n- name: edge-lab\n  context: {cluster: c, user: u}\n"
                .to_owned(),
        )]
    }
    fn install_dir(&self) -> PathBuf {
        self.bin.clone()
    }
    fn fetch(&self, url: &str) -> Result<Vec<u8>, InstallError> {
        self.asked.lock().unwrap().push(url.to_owned());
        if !self.working_download {
            return Err(InstallError::Download("connection refused".to_owned()));
        }
        if url.ends_with("stable.txt") {
            Ok(b"v1.99.0\n".to_vec())
        } else if url.ends_with(".sha256") {
            Ok(ABC_SHA256.as_bytes().to_vec())
        } else {
            Ok(b"abc".to_vec())
        }
    }
}

fn open_tool_screen(h: &mut H, name: &str) {
    h.get_by_label(name).scroll_to_me();
    h.run_steps(3);
    h.get_by_label(name).click();
    h.run_steps(4);
}

fn machine(dir: &Dir, working_download: bool) -> Arc<Machine> {
    Arc::new(Machine {
        bin: dir.bin(),
        working_download,
        asked: Mutex::new(Vec::new()),
    })
}

#[test]
fn the_toolbox_lists_the_tools_and_the_auth_plugins_and_downloads_nothing_until_install() {
    let dir = Dir::new("f7-toolbox");
    let mut h = build(&dir, false);
    let host = machine(&dir, true);
    running(&mut h).api.set_toolbox(host.clone());
    open_tool_screen(&mut h, "Toolbox");
    wait_until(&mut h, "the panels", |h| {
        shown(h, "Auth plugins your kubeconfigs use")
    });
    assert!(shown(&h, "Command-line tools"));
    assert!(shown(&h, "kubectl") && shown(&h, "helm"));
    assert_eq!(h.get_all_by_label("Not installed").count(), 2);
    assert!(shown(&h, "example-auth") && shown(&h, "edge-lab"));
    h.get_by_label("Not found");
    // No plugin was run, so no row claims a session state.
    assert!(!shown(&h, "Session expired") && !shown(&h, "Working"));
    assert!(!shown(&h, "Sign in"));
    assert!(
        host.asked.lock().unwrap().is_empty(),
        "reading downloads nothing"
    );
}

#[test]
fn install_downloads_checks_and_then_the_tool_is_found_on_the_path() {
    let dir = Dir::new("f7-toolbox-ok");
    let mut h = build(&dir, false);
    let host = machine(&dir, true);
    running(&mut h).api.set_toolbox(host.clone());
    open_tool_screen(&mut h, "Toolbox");
    wait_until(&mut h, "the panels", |h| shown(h, "Install kubectl"));
    h.get_by_label("Install kubectl").click();
    wait_until(&mut h, "kubectl found", |h| {
        shown(h, "Installed kubectl 1.99.0 at")
    });
    wait_until(&mut h, "the re-read", |h| shown(h, "On PATH"));
    assert_eq!(
        std::fs::read(dir.bin().join(if cfg!(windows) {
            "kubectl.exe"
        } else {
            "kubectl"
        }))
        .unwrap(),
        b"abc"
    );
    assert!(!host.asked.lock().unwrap().is_empty());
    // helm was not asked for.
    assert!(
        host.asked
            .lock()
            .unwrap()
            .iter()
            .all(|u| !u.contains("helm"))
    );
}

#[test]
fn a_failed_install_says_why_in_one_line_and_places_nothing() {
    let dir = Dir::new("f7-toolbox-bad");
    let mut h = build(&dir, false);
    running(&mut h).api.set_toolbox(machine(&dir, false));
    open_tool_screen(&mut h, "Toolbox");
    wait_until(&mut h, "the panels", |h| shown(h, "Install helm"));
    h.get_by_label("Install helm").click();
    wait_until(&mut h, "the failure", |h| {
        shown(
            h,
            "Could not install helm: download failed: connection refused. Nothing was placed.",
        )
    });
    assert_eq!(std::fs::read_dir(dir.bin()).unwrap().count(), 0);
    // The button is back: the user can try again.
    h.get_by_label("Install helm");
}

#[test]
fn the_app_log_shows_the_kept_lines_newest_first_with_time_source_and_level() {
    let dir = Dir::new("f7-applog");
    let mut h = build(&dir, false);
    let log = Arc::new(AppLog::new());
    // 51600 s after the epoch is 14:20:00 UTC (14 h = 50400 s, plus 20 min = 1200 s).
    let t = |s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s);
    log.record(
        t(51_600),
        LogLevel::Info,
        "kubecortex_api",
        "context lab opened",
    );
    log.record(
        t(51_660),
        LogLevel::Warn,
        "kubecortex_kube",
        "watch pods dropped; reconnecting",
    );
    running(&mut h).api.set_app_log(log);
    open_tool_screen(&mut h, "App log");
    wait_until(&mut h, "the lines", |h| shown(h, "context lab opened"));
    let newer = h.get_by_label_contains("watch pods dropped").rect();
    let older = h.get_by_label_contains("context lab opened").rect();
    assert!(
        newer.top() < older.top(),
        "newest first: {newer:?} {older:?}"
    );
    h.get_by_label("14:20:00");
    h.get_by_label("14:21:00");
    h.get_by_label("WARN");
    h.get_by_label("INFO");
    h.get_by_label("kubecortex_kube");
}

#[test]
fn a_quiet_run_says_nothing_was_logged_instead_of_inventing_lines() {
    let dir = Dir::new("f7-applog-empty");
    let mut h = build(&dir, false);
    running(&mut h).api.set_app_log(Arc::new(AppLog::new()));
    open_tool_screen(&mut h, "App log");
    wait_until(&mut h, "the note", |h| {
        shown(h, "Nothing has been logged in this run yet.")
    });
}
