//! The engine parts the AI tools screens need (Wave 26): the AI CLI tab's files and kind, Run
//! again, "Detect installed", the tool catalog, token rotation and the client rows. Expected
//! values are derived from the approved mock (`design/mock/index.html`, "AI tools", states named
//! per test), from `docs/plans/ai-tools.md` and from rules A11, D6 and D7. Fake tools are
//! `/bin/sh` scripts written into temp dirs; no real AI CLI runs, no cluster is contacted and
//! the user's own kubeconfig is never read.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support::api_over_fixture;
use super::test_support_free::wait_ticket;
#[cfg(unix)]
use super::test_support_free::wait_until;
#[cfg(unix)]
use crate::{AiCliError, AiCliMcp, AiCliRequest};
use crate::{FixtureBackend, LocalEnv, LocalTerminalConfig};
use kubecortex_core::AiCliTool;
#[cfg(unix)]
use kubecortex_core::{ContextId, TermSize, TermState, TerminalKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A temp dir removed when dropped. Short paths, so a socket inside fits (108 bytes).
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("lai-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

/// The dock's terminal settings over `dir`: the runtime dir `dir/run`, the fixture kubeconfig
/// beside it and `PATH` set to `dir/bin` only.
fn local_in(dir: &Path) -> LocalTerminalConfig {
    let run = dir.join("run");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    let kube = dir.join("fixture.kube");
    std::fs::write(&kube, crate::terminal::bench::KUBECONFIG).unwrap();
    LocalTerminalConfig {
        shell: None,
        shell_args: Vec::new(),
        runtime_dir: Some(run),
        user_kubeconfigs: Some(vec![kube]),
        working_dir: Some(dir.to_path_buf()),
        environment: Some(LocalEnv {
            home: Some(dir.to_path_buf()),
            temp_dir: dir.to_path_buf(),
            path: Some(bin.into_os_string()),
            ..LocalEnv::default()
        }),
    }
}

#[cfg(unix)]
fn request(command: &[&str]) -> AiCliRequest {
    AiCliRequest {
        tool: AiCliTool {
            name: "my-ai-cli".to_owned(),
            command: command.iter().map(|s| (*s).to_owned()).collect(),
        },
        context: staging(),
        prompt: "why".to_owned(),
        mcp: None,
    }
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, Iterator::count)
}

#[cfg(unix)]
#[test]
fn a_tool_not_on_path_starts_nothing_and_writes_no_kubeconfig() {
    // derived: mock state cli-19-tab-not-found: "Command not found on PATH: nothing started, no
    // kubeconfig written". PATH here is `dir/bin` alone, which is empty: one directory searched.
    let dir = Dir::new("nf");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(local_in(&dir.0));
    let got = api.open_ai_cli(&request(&["my-ai-cli", "{prompt}"]), TermSize::default());
    assert_eq!(
        got.err(),
        Some(AiCliError::CommandNotFound {
            program: "my-ai-cli".to_owned(),
            searched: 1,
        })
    );
    assert_eq!(files_in(&dir.0.join("run")), 0, "no file may be written");
    let error = AiCliError::CommandNotFound {
        program: "my-ai-cli".to_owned(),
        searched: 1,
    };
    let shown = api.ai_cli_not_started(&staging(), "my-ai-cli", &error);
    assert_eq!(
        shown.kind(),
        &TerminalKind::AiCli {
            context: staging(),
            tool: "my-ai-cli".to_owned()
        }
    );
    let TermState::Failed(e) = shown.state() else {
        panic!(
            "a tab that could not start is Failed, got {:?}",
            shown.state()
        );
    };
    assert!(
        e.message.contains("my-ai-cli was not found on PATH"),
        "{}",
        e.message
    );
}

#[cfg(unix)]
#[test]
fn the_kubeconfig_stays_until_the_tab_closes_and_run_again_uses_it() {
    // derived: mock state cli-20-tab-exited: "Tool exited (code 0): the kubeconfig stays until
    // the tab closes", and "Run again uses the same one"; cli-21: closing deletes it. The fake
    // tool prints the KUBECONFIG it was given and exits 0.
    let dir = Dir::new("keep");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(local_in(&dir.0));
    let tool = dir.0.join("bin").join("my-ai-cli");
    crate::test_program::write(&tool, "#!/bin/sh\necho \"kc=$KUBECONFIG\"\nexit 0\n");
    let opened = api
        .open_ai_cli(&request(&["my-ai-cli", "{prompt}"]), TermSize::default())
        .unwrap();
    let kube = opened.files.kubeconfig().to_path_buf();
    assert_eq!(
        opened.session.kind(),
        &TerminalKind::AiCli {
            context: staging(),
            tool: "my-ai-cli".to_owned()
        }
    );
    wait_until(|| !opened.session.state().is_live());
    // derived: mock cli-20 words the end as the tool's ("my-ai-cli exited with code 0"), not a
    // shell's; the script above exits 0. No KubeCortex AI greeting is printed into the tool's output
    // (the app draws its own lines above it).
    let TermState::Ended { reason, .. } = opened.session.state() else {
        panic!("expected Ended, got {:?}", opened.session.state());
    };
    assert_eq!(reason, "the tool exited with code 0");
    let out = String::from_utf8_lossy(&opened.session.read_from(0).bytes).into_owned();
    assert!(out.contains("kc="), "{out}");
    assert!(!out.contains("kubecortex: this terminal is bound"), "{out}");
    assert!(kube.exists(), "the kubeconfig stays after the tool exited");
    let text = std::fs::read_to_string(&kube).unwrap();
    assert!(text.contains("current-context: staging-eu"));
    assert!(!text.contains("elsewhere"), "one context only: {text}");
    let again = api
        .rerun_ai_cli(&opened.files, TermSize::default())
        .unwrap();
    wait_until(|| !again.state().is_live());
    assert!(kube.exists());
    drop(opened);
    assert!(!kube.exists(), "closing the tab deletes it");
}

#[cfg(unix)]
#[test]
fn run_again_is_refused_once_the_context_is_production() {
    // derived: rule A11 ("Not offered: ... the AI CLI handoff"), checked again on Run again.
    let dir = Dir::new("prod");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(local_in(&dir.0));
    let tool = dir.0.join("bin").join("my-ai-cli");
    crate::test_program::write(&tool, "#!/bin/sh\nexit 0\n");
    let opened = api
        .open_ai_cli(&request(&["my-ai-cli"]), TermSize::default())
        .unwrap();
    api.set_protected(&staging(), true).unwrap();
    assert!(matches!(
        api.rerun_ai_cli(&opened.files, TermSize::default()),
        Err(AiCliError::Unsupported { .. })
    ));
}

#[cfg(unix)]
#[test]
fn the_tabs_mcp_client_has_its_own_token_and_goes_when_the_tab_closes() {
    // derived: mock state cli-11-handoff-pod-mcp: "The tool gets a token for this tab only ...
    // The token is revoked when the tab closes"; the client is named as the tab is.
    let dir = Dir::new("mcp");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(local_in(&dir.0));
    let tool = dir.0.join("bin").join("my-ai-cli");
    crate::test_program::write(&tool, "#!/bin/sh\nexit 0\n");
    let mut asked = request(&["my-ai-cli", "--mcp-config", "{mcp_config}"]);
    asked.mcp = Some(AiCliMcp {
        bridge: PathBuf::from("/opt/example/kubecortex-mcp-bridge"),
    });
    assert_eq!(
        api.open_ai_cli(&asked, TermSize::default()).err(),
        Some(AiCliError::McpNotRunning)
    );
    let socket = Api::mcp_default_socket(&dir.0.join("s"));
    api.mcp_start(&socket).unwrap();
    let opened = api.open_ai_cli(&asked, TermSize::default()).unwrap();
    assert!(opened.files.mcp_connected());
    let config = opened.files.mcp_config().unwrap().to_path_buf();
    assert!(config.exists());
    let names: Vec<String> = api.mcp_clients().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["AI: my-ai-cli (staging-eu)"]);
    drop(opened);
    assert!(api.mcp_clients().is_empty(), "the tab's client is removed");
    assert!(!config.exists());
    api.mcp_stop();
}

#[test]
fn detect_checks_path_only_and_says_how_many_directories() {
    // derived: mock state cli-02-detect: "Looked in the N directories on PATH for the programs
    // your commands name. Nothing was downloaded, installed or run"; found and not found rows.
    let dir = Dir::new("det");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let mut local = local_in(&dir.0);
    let other = dir.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let bin = dir.0.join("bin");
    if let Some(env) = local.environment.as_mut() {
        env.path = Some(std::env::join_paths([&bin, &other]).unwrap());
    }
    api.set_local_terminal(local);
    let found = bin.join("my-ai-cli");
    std::fs::write(&found, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&found, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let tool = |name: &str| AiCliTool {
        name: name.to_owned(),
        command: vec![name.to_owned(), "{prompt}".to_owned()],
    };
    api.set_ai_cli_tools(vec![tool("my-ai-cli"), tool("other-ai-cli")])
        .unwrap();
    let detection = wait_ticket(api.ai_cli_detect());
    assert_eq!(detection.searched, 2);
    let rows: Vec<(&str, Option<&Path>)> = detection
        .tools
        .iter()
        .map(|t| (t.name.as_str(), t.path.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [("my-ai-cli", Some(found.as_path())), ("other-ai-cli", None)]
    );
}

#[test]
fn the_tool_catalog_offers_reads_and_proposals_and_no_shell_forward_or_reveal() {
    // derived: mock state mcp-07b-tools-propose: "Pod shell, node shell, port forwards,
    // revealing a Secret value and revealing Helm values" are not offered to clients (rule D7);
    // proposals change nothing (rule A10).
    let tools = Api::mcp_tools();
    let scale = tools.iter().find(|t| t.name == "propose_scale").unwrap();
    assert!(scale.proposes);
    let list = tools.iter().find(|t| t.name == "list_contexts").unwrap();
    assert!(!list.proposes);
    for t in &tools {
        for banned in ["exec", "shell", "forward", "reveal"] {
            assert!(!t.name.contains(banned), "{} is offered", t.name);
        }
    }
}

#[test]
fn rotating_a_token_stops_the_old_one_and_the_rows_say_when() {
    // derived: mock state mcp-19-token-rotated: "The old token stopped working at once";
    // mcp-05 / mcp-08 show when a client was created and connected. The fixture clock is fixed,
    // so "now" is the fixture's epoch.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    // No Unix random source on this platform: rotation cannot be shown either.
    let Ok((id, first)) = api.mcp_add_client("editor") else {
        return;
    };
    let core = &api.mcp.core;
    assert_eq!(core.authenticate(first.expose().as_bytes()), Some(id));
    let second = api.mcp_rotate_token(id).unwrap();
    assert_eq!(core.authenticate(first.expose().as_bytes()), None);
    assert_eq!(core.authenticate(second.expose().as_bytes()), Some(id));
    let rows = api.mcp_clients();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].created, crate::fixture_epoch());
    assert_eq!(rows[0].connected_since, None);
    assert!(matches!(
        api.mcp_rotate_token(kubecortex_core::McpClientId(999)),
        Err(crate::McpError::UnknownClient)
    ));
}

#[test]
fn ai_cli_tools_are_kept_in_the_settings() {
    // derived: mock state cli-01-settings: the user's commands are listed in Settings and stay.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    assert!(
        api.ai_cli_tools().is_empty(),
        "none until the user adds one"
    );
    let tool = AiCliTool {
        name: "my-ai-cli".to_owned(),
        command: vec!["my-ai-cli".to_owned(), "--flag".to_owned()],
    };
    api.set_ai_cli_tools(vec![tool.clone()]).unwrap();
    assert_eq!(api.ai_cli_tools(), vec![tool.clone()]);
    assert_eq!(api.settings_store().settings().ai_cli_tools, vec![tool]);
}

#[test]
fn the_socket_goes_under_the_terminals_runtime_folder_and_nothing_is_made_before_start() {
    // derived: mock state mcp-01 ("a local socket ... removed when the server stops") and rule
    // D6 (off until the user starts it): the path is `<runtime>/kubecortex/mcp.sock`, the same
    // runtime folder the scoped kubeconfigs use, and asking for it creates nothing.
    let dir = Dir::new("sock");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(local_in(&dir.0));
    let run = dir.0.join("run");
    assert_eq!(api.mcp_socket(), run.join("kubecortex").join("mcp.sock"));
    assert_eq!(files_in(&run), 0);
}
