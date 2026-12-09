//! The triage command: presets and their flags in one table, the environment a run gets, and the
//! PATH check (design sections 3 and 6).
//!
//! **Flags.** [`PRESETS`] is the one place a preset's program and arguments are written. The design
//! fixes the intent (Claude Code: every tool disallowed; Codex: read-only sandbox; Gemini CLI:
//! `-p`; ollama: `run <model>`), not the spelling. No flag below has been observed against a real
//! CLI release (no real AI CLI runs in this repo's tests), so every row's `provenance` is
//! `pending`: check each against that tool's `--help` on a dated release before relying on it. A
//! wrong flag fails closed for the program (it exits non-zero and the issue is `NotTriaged`); what
//! it cannot catch is a flag that is accepted but does less than intended, which is why the
//! containment below does not depend on any flag.
//!
//! **Containment, not a sandbox.** A run gets an empty working directory, an environment built
//! from an allowlist, and the masked brief on stdin. `HOME` (or `USERPROFILE`) is on the list
//! because a signed-in CLI finds its login there; that leaves the user's own `~/.kube/config` and
//! tool config readable by a program that ignores the environment. The design says the same of a
//! Custom command: its own tools cannot be switched off by the app.

use kubecortex_core::{SettingValue, SreTriageSettings, TriagePreset};
use std::ffi::OsStr;
use std::path::PathBuf;

/// One preset's way of being run.
#[derive(Debug, Clone, Copy)]
pub struct PresetSpec {
    /// The preset.
    pub preset: TriagePreset,
    /// The program, looked up on `PATH`.
    pub program: &'static str,
    /// The arguments before any model name.
    pub args: &'static [&'static str],
    /// The vendor's own sign-in variables, passed on top of [`BASE_ENV`].
    pub env: &'static [&'static str],
    /// Where the flags come from. `pending` for every row (see the module doc).
    pub provenance: &'static str,
}

/// The four presets with a program of their own. `Custom` has none: the user gives the command.
pub const PRESETS: [PresetSpec; 4] = [
    PresetSpec {
        preset: TriagePreset::ClaudeCode,
        program: "claude",
        // `--tools ""` turns every built-in tool off; the disallowed list repeats the common ones
        // so a build that reads `--tools` differently still refuses them; `--strict-mcp-config`
        // with no config loads no MCP server.
        args: &[
            "-p",
            "--tools",
            "",
            "--disallowedTools",
            "Bash,Edit,Write,Read,Glob,Grep,WebFetch,WebSearch,Task,NotebookEdit",
            "--strict-mcp-config",
        ],
        env: &["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"],
        provenance: "observed: `claude --help`, Claude Code 2.1.258, 2026-12-09 (-p; --tools \"\" disables all built-in tools; --disallowedTools; --strict-mcp-config); env names pending",
    },
    PresetSpec {
        preset: TriagePreset::Codex,
        program: "codex",
        // The run directory is not a git repository, so the repository check is skipped; the
        // trailing `-` asks for the prompt on stdin.
        args: &[
            "exec",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "-",
        ],
        env: &["OPENAI_API_KEY", "CODEX_HOME"],
        provenance: "observed: `codex exec --help`, codex-cli 0.153.4, 2026-12-09 (--sandbox read-only; --skip-git-repo-check; `-` reads the prompt from stdin); env names pending",
    },
    PresetSpec {
        preset: TriagePreset::Gemini,
        program: "gemini",
        // The brief arrives on stdin; `-p` makes the run non-interactive. Its tools cannot be
        // switched off by a flag here: containment is the empty directory and the env.
        args: &["-p", "Answer the request given on standard input."],
        env: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        provenance: "pending: flag spellings not checked against a dated release of the CLI",
    },
    PresetSpec {
        preset: TriagePreset::Ollama,
        program: "ollama",
        // The model name is appended.
        args: &["run"],
        env: &["OLLAMA_HOST"],
        provenance: "pending: flag spellings not checked against a dated release of the CLI",
    },
];

/// Names every run's environment may carry (compared in upper case, so `https_proxy` is
/// `HTTPS_PROXY`). The list is the whole policy: a name not here is not passed, whatever it is.
/// Not here, on purpose: `KUBECONFIG` and every `KUBE*`, anything with `MCP`, `AWS_*`, `AZURE_*`,
/// `GOOGLE_APPLICATION_CREDENTIALS`, `CLOUDSDK_*`, tokens of any other tool.
pub const BASE_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SYSTEMROOT",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "HOMEDRIVE",
    "HOMEPATH",
    "USERNAME",
];

/// Why the chosen command cannot be run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// No command is chosen.
    #[error("no triage command is set; choose one in Settings > SRE agent")]
    NotSet,
    /// The `ollama` preset needs a model name.
    #[error("the ollama preset needs a model name")]
    MissingModel,
    /// The Custom command has no program.
    #[error("the Custom command is empty")]
    EmptyCustom,
    /// The program is not on `PATH` (the app never downloads one).
    #[error("{program} was not found on PATH; install it yourself, the app never downloads one")]
    NotFound {
        /// The program named.
        program: String,
    },
}

/// A command ready to run: what it is called, and its program and arguments (the program not yet
/// looked up on `PATH`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The preset.
    pub preset: TriagePreset,
    /// The name its words wear ("Claude Code", "Custom command").
    pub name: String,
    /// The program, as the user or the table names it.
    pub program: String,
    /// The arguments.
    pub args: Vec<String>,
    /// Sign-in variable names this command may be passed beyond [`BASE_ENV`].
    pub extra_env: Vec<&'static str>,
}

fn spec(preset: TriagePreset) -> Option<&'static PresetSpec> {
    PRESETS.iter().find(|p| p.preset == preset)
}

/// The command `settings` chose.
///
/// # Errors
///
/// [`CommandError::NotSet`], [`CommandError::MissingModel`] or [`CommandError::EmptyCustom`].
pub fn resolve(settings: &SreTriageSettings) -> Result<Resolved, CommandError> {
    let preset = settings.preset.ok_or(CommandError::NotSet)?;
    let name = preset.label().to_owned();
    match preset {
        TriagePreset::Custom => {
            let (program, args) = settings
                .custom_command
                .split_first()
                .filter(|(p, _)| !p.trim().is_empty())
                .ok_or(CommandError::EmptyCustom)?;
            Ok(Resolved {
                preset,
                name,
                program: program.clone(),
                args: args.to_vec(),
                extra_env: Vec::new(),
            })
        }
        TriagePreset::ClaudeCode
        | TriagePreset::Codex
        | TriagePreset::Gemini
        | TriagePreset::Ollama => {
            let row = spec(preset).ok_or(CommandError::NotSet)?;
            let mut args: Vec<String> = row.args.iter().map(|a| (*a).to_owned()).collect();
            if preset == TriagePreset::Ollama {
                let model = settings
                    .model
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                    .ok_or(CommandError::MissingModel)?;
                args.push(model.to_owned());
            }
            Ok(Resolved {
                preset,
                name,
                program: row.program.to_owned(),
                args,
                extra_env: row.env.to_vec(),
            })
        }
    }
}

/// The file names to try for `program`: as given, and on Windows with the executable and script
/// extensions npm-installed CLIs use. The `.cmd` and `.bat` launch path is `pending` (not seen on
/// a Windows machine).
pub fn program_candidates(program: &str, windows: bool) -> Vec<String> {
    let mut out = vec![program.to_owned()];
    if windows {
        let lower = program.to_ascii_lowercase();
        if ![".exe", ".cmd", ".bat"].iter().any(|e| lower.ends_with(e)) {
            out.extend(
                [".exe", ".cmd", ".bat"]
                    .iter()
                    .map(|e| format!("{program}{e}")),
            );
        }
    }
    out
}

/// Looks `program` up on `path` (the `PATH` value). Nothing is run or downloaded.
///
/// # Errors
///
/// [`CommandError::NotFound`].
pub fn find_program(program: &str, path: Option<&OsStr>) -> Result<PathBuf, CommandError> {
    program_candidates(program, cfg!(windows))
        .iter()
        .find_map(|c| crate::find_on_path(c, path))
        .ok_or_else(|| CommandError::NotFound {
            program: program.to_owned(),
        })
}

/// The presets worth offering: those whose program is on `path`, in table order, then `Custom`,
/// which is always offered (design section 3).
pub fn offered_presets(path: Option<&OsStr>) -> Vec<TriagePreset> {
    let mut out: Vec<TriagePreset> = PRESETS
        .iter()
        .filter(|p| find_program(p.program, path).is_ok())
        .map(|p| p.preset)
        .collect();
    out.push(TriagePreset::Custom);
    out
}

/// The environment of a run: the entries of `parent` whose names are in [`BASE_ENV`] or in
/// `extra`, compared in upper case; sorted by name, each name once. A value with a NUL is left
/// out.
pub fn build_env(parent: &[(String, String)], extra: &[&str]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = parent
        .iter()
        .filter(|(name, value)| {
            let up = name.to_ascii_uppercase();
            !value.contains('\0')
                && (BASE_ENV.contains(&up.as_str()) || extra.contains(&up.as_str()))
        })
        .cloned()
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    out
}
