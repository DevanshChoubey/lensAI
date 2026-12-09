//! Expected values are `derived` from the design: section 3 (presets Claude Code with every tool
//! disallowed, Codex read-only, Gemini `-p`, `ollama run <model>`, Custom; offered only when the
//! program is on PATH, Custom always; no `KUBECONFIG`, kubeconfig path or MCP config in the
//! environment) and its "allowlist, don't denylist" brief for the env. The exact flag spellings
//! are `pending` (see `command.rs`), so these tests pin the design's intent, not the spelling.

use super::command::{
    BASE_ENV, CommandError, PRESETS, build_env, offered_presets, program_candidates, resolve,
};
use kubecortex_core::{SreTriageSettings, TriagePreset};
use std::ffi::OsString;

fn settings(preset: Option<TriagePreset>) -> SreTriageSettings {
    SreTriageSettings {
        preset,
        ..SreTriageSettings::default()
    }
}

#[test]
fn claude_code_runs_print_mode_with_every_tool_off_and_no_mcp() {
    let c = resolve(&settings(Some(TriagePreset::ClaudeCode))).unwrap();
    assert_eq!(c.program, "claude");
    assert!(c.args.iter().any(|a| a == "-p"), "{:?}", c.args);
    let at = c.args.iter().position(|a| a == "--tools").expect("--tools");
    assert_eq!(c.args.get(at + 1).map(String::as_str), Some(""));
    assert!(c.args.iter().any(|a| a == "--strict-mcp-config"));
    assert_eq!(c.name, "Claude Code");
}

#[test]
fn codex_runs_exec_in_a_read_only_sandbox() {
    let c = resolve(&settings(Some(TriagePreset::Codex))).unwrap();
    assert_eq!(c.program, "codex");
    assert_eq!(c.args.first().map(String::as_str), Some("exec"));
    let at = c
        .args
        .iter()
        .position(|a| a == "--sandbox")
        .expect("--sandbox");
    assert_eq!(c.args.get(at + 1).map(String::as_str), Some("read-only"));
}

#[test]
fn gemini_runs_with_dash_p() {
    let c = resolve(&settings(Some(TriagePreset::Gemini))).unwrap();
    assert_eq!(c.program, "gemini");
    assert_eq!(c.args.first().map(String::as_str), Some("-p"));
}

#[test]
fn ollama_runs_the_named_model() {
    let mut s = settings(Some(TriagePreset::Ollama));
    assert_eq!(resolve(&s), Err(CommandError::MissingModel));
    s.model = Some("  ".to_owned());
    assert_eq!(resolve(&s), Err(CommandError::MissingModel));
    s.model = Some("llama3".to_owned());
    let c = resolve(&s).unwrap();
    assert_eq!(
        (c.program.as_str(), c.args.as_slice()),
        ("ollama", ["run".to_owned(), "llama3".to_owned()].as_slice())
    );
}

#[test]
fn a_custom_command_is_run_exactly_as_written_without_a_shell() {
    let mut s = settings(Some(TriagePreset::Custom));
    assert_eq!(resolve(&s), Err(CommandError::EmptyCustom));
    s.custom_command = vec![String::new()];
    assert_eq!(resolve(&s), Err(CommandError::EmptyCustom));
    s.custom_command = vec!["my-tool".into(), "--flag".into(), "a b; rm -rf /".into()];
    let c = resolve(&s).unwrap();
    assert_eq!(c.program, "my-tool");
    assert_eq!(c.args, ["--flag", "a b; rm -rf /"]);
    assert_eq!(c.name, "Custom command");
    assert_eq!(c.extra_env.len(), 0);
}

#[test]
fn nothing_chosen_is_not_set() {
    assert_eq!(resolve(&settings(None)), Err(CommandError::NotSet));
}

fn parent() -> Vec<(String, String)> {
    [
        ("PATH", "/usr/bin"),
        ("HOME", "/home/someone"),
        ("https_proxy", "http://proxy.example.com:3128"),
        ("KUBECONFIG", "/home/someone/.kube/config"),
        ("KUBE_TOKEN", "CANARY-ENV-1"),
        ("MCP_SERVER_URL", "unix:///run/mcp.sock"),
        ("CLAUDE_MCP_CONFIG", "/x/mcp.json"),
        ("AWS_ACCESS_KEY_ID", "CANARY-ENV-2"),
        ("AWS_SECRET_ACCESS_KEY", "CANARY-ENV-3"),
        ("AWS_PROFILE", "prod"),
        ("AZURE_CLIENT_SECRET", "CANARY-ENV-4"),
        ("GOOGLE_APPLICATION_CREDENTIALS", "/x/sa.json"),
        ("CLOUDSDK_CORE_PROJECT", "p"),
        ("GITHUB_TOKEN", "CANARY-ENV-5"),
        ("ANTHROPIC_API_KEY", "sk-ant-CANARY-ENV-6"),
        ("OPENAI_API_KEY", "sk-CANARY-ENV-7"),
        ("GEMINI_API_KEY", "CANARY-ENV-8"),
        ("OLLAMA_HOST", "127.0.0.1:11434"),
        ("RANDOM_THING", "x"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

fn names(env: &[(String, String)]) -> Vec<&str> {
    env.iter().map(|(k, _)| k.as_str()).collect()
}

#[test]
fn a_custom_run_gets_only_the_base_names() {
    let env = build_env(&parent(), &[]);
    assert_eq!(names(&env), ["HOME", "PATH", "https_proxy"]);
}

#[test]
fn a_preset_adds_only_its_own_sign_in_names() {
    let claude = resolve(&settings(Some(TriagePreset::ClaudeCode))).unwrap();
    let env = build_env(&parent(), &claude.extra_env);
    assert_eq!(
        names(&env),
        ["ANTHROPIC_API_KEY", "HOME", "PATH", "https_proxy"]
    );
    let mut o = settings(Some(TriagePreset::Ollama));
    o.model = Some("m".into());
    let ollama = resolve(&o).unwrap();
    assert_eq!(
        names(&build_env(&parent(), &ollama.extra_env)),
        ["HOME", "OLLAMA_HOST", "PATH", "https_proxy"]
    );
}

/// The policy is an allowlist, so no name that reads as kubeconfig, MCP or a cloud credential may
/// be on any of the lists.
#[test]
fn no_allowed_name_is_a_kubeconfig_mcp_or_cloud_credential_name() {
    let forbidden = [
        "KUBE",
        "MCP",
        "AWS",
        "AZURE",
        "GOOGLE_APPLICATION",
        "CLOUDSDK",
        "GCP",
    ];
    let mut all: Vec<&str> = BASE_ENV.to_vec();
    for p in PRESETS {
        all.extend(p.env);
    }
    for name in all {
        assert!(
            !forbidden
                .iter()
                .any(|f| name.to_ascii_uppercase().contains(f)),
            "{name}"
        );
    }
}

#[test]
fn a_value_with_a_nul_is_left_out_and_duplicates_collapse() {
    let env = build_env(
        &[
            ("PATH".to_owned(), "a\0b".to_owned()),
            ("HOME".to_owned(), "/h".to_owned()),
            ("home".to_owned(), "/h2".to_owned()),
        ],
        &[],
    );
    assert_eq!(env.len(), 1);
}

#[test]
fn windows_tries_the_script_extensions_and_unix_does_not() {
    assert_eq!(program_candidates("claude", false), ["claude"]);
    assert_eq!(
        program_candidates("claude", true),
        ["claude", "claude.exe", "claude.cmd", "claude.bat"]
    );
    assert_eq!(program_candidates("tool.EXE", true), ["tool.EXE"]);
}

#[test]
fn presets_are_offered_only_when_on_path_and_custom_always() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["claude", "ollama"] {
        let p = dir.path().join(name);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let path = OsString::from(dir.path());
    assert_eq!(
        offered_presets(Some(&path)),
        [
            TriagePreset::ClaudeCode,
            TriagePreset::Ollama,
            TriagePreset::Custom
        ]
    );
    assert_eq!(offered_presets(None), [TriagePreset::Custom]);
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        offered_presets(Some(empty.path().as_os_str())),
        [TriagePreset::Custom]
    );
}
