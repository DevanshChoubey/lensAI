//! Settings values (Wave 7): the closed choices a pane offers, the typed document, and what an
//! unreadable value is reported as. No I/O here: `kubecortex-api` reads and writes `settings.toml`.
//!
//! Every value has a file spelling ([`SettingValue::key`]) that is part of the file format: it
//! never changes, so an older file keeps its meaning. A value the file holds that this build does
//! not know is a [`SettingsIssue`], and the default is used (rule A1: never a guess).

use crate::MetricsSource;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A choice with a fixed file spelling.
pub trait SettingValue: Sized + Copy + 'static {
    /// Every choice, in the order a pane lists them.
    const ALL: &'static [Self];
    /// The spelling in `settings.toml`.
    fn key(self) -> &'static str;
    /// The words on the pane's button.
    fn label(self) -> &'static str;
    /// The choice written as `text`, or `None` for an unknown spelling.
    fn from_key(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|v| v.key() == text)
    }
}

macro_rules! setting {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => ($key:literal, $label:literal)),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name { $($(#[$vmeta])* $variant),+ }

        impl SettingValue for $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];
            fn key(self) -> &'static str { match self { $(Self::$variant => $key),+ } }
            fn label(self) -> &'static str { match self { $(Self::$variant => $label),+ } }
        }
    };
}

setting! {
    /// The colour theme.
    Theme {
        /// Follow the system.
        System => ("system", "System"),
        /// Light.
        Light => ("light", "Light"),
        /// Dark.
        Dark => ("dark", "Dark"),
    }
}

setting! {
    /// The text size.
    TextSize {
        /// Small.
        Small => ("small", "Small"),
        /// Default.
        Default => ("default", "Default"),
        /// Large.
        Large => ("large", "Large"),
    }
}

setting! {
    /// Row density of the tables.
    Density {
        /// Compact rows.
        Compact => ("compact", "Compact"),
        /// Comfortable rows.
        Comfortable => ("comfortable", "Comfortable"),
    }
}

setting! {
    /// Whether the app keeps its decorative motion (Wave 18, owner decision 3): the loading
    /// shimmer, the live dot and spinners.
    ReduceMotion {
        /// Use the operating system's setting where the platform reports it. Where it does not,
        /// this behaves as [`ReduceMotion::Full`] (the pane says so).
        FollowSystem => ("follow_system", "Follow system"),
        /// Stop the shimmer, the live dot and spinners; loading placeholders fade slowly.
        Reduce => ("reduce", "Reduce"),
        /// Full motion, whatever the system says.
        Full => ("full", "Full motion"),
    }
}

impl ReduceMotion {
    /// Whether motion is reduced. `system` is what the platform reports about the operating
    /// system's setting: `None` when it does not report one, which counts as no request.
    pub fn is_reduced(self, system: Option<bool>) -> bool {
        match self {
            Self::Reduce => true,
            Self::Full => false,
            Self::FollowSystem => system.unwrap_or(false),
        }
    }
}

setting! {
    /// Where the window buttons (close, minimise, maximise) sit (Wave 22, Y4).
    WindowButtons {
        /// Three dots at the top of the rail.
        Left => ("left", "Left (in the rail)"),
        /// Three round buttons at the end of the top bar.
        Right => ("right", "Right (end of the top bar)"),
    }
}

impl WindowButtons {
    /// The default for a platform: Right on Windows, Left on Linux and macOS (Wave 22, Y4).
    pub const fn for_platform(windows: bool) -> Self {
        if windows { Self::Right } else { Self::Left }
    }

    /// The default for the platform this build runs on.
    pub const fn platform_default() -> Self {
        Self::for_platform(cfg!(target_os = "windows"))
    }
}

setting! {
    /// After this long a dropped watch turns the view stale.
    WatchReconnect {
        /// 5 seconds.
        Secs5 => ("5s", "5 s"),
        /// 15 seconds.
        Secs15 => ("15s", "15 s"),
        /// 60 seconds.
        Secs60 => ("60s", "60 s"),
    }
}

setting! {
    /// Whether the app asks its release feed about a newer version (Wave 36, rule F7). Off until
    /// the user turns it on: nothing leaves the machine for it before that (rule D6).
    UpdateCheck {
        /// Nothing is checked.
        Off => ("off", "Off"),
        /// Once a week, and when the user turns it on.
        Weekly => ("weekly", "Weekly"),
    }
}

setting! {
    /// Idle time before the window locks.
    LockAfter {
        /// Never.
        Never => ("never", "Never"),
        /// 15 minutes without keyboard or pointer input.
        Min15 => ("15min", "15 min"),
        /// 1 hour.
        Hour1 => ("1h", "1 h"),
    }
}

impl LockAfter {
    /// The idle time, or `None` for never.
    pub fn idle(self) -> Option<std::time::Duration> {
        match self {
            Self::Never => None,
            Self::Min15 => Some(std::time::Duration::from_mins(15)),
            Self::Hour1 => Some(std::time::Duration::from_hours(1)),
        }
    }
}

setting! {
    /// Whether pod logs go to the model.
    LogsToModel {
        /// Never sent.
        Off => ("off", "Not sent"),
        /// The last 200 lines with credentials masked. Masking is a heuristic: it catches obvious
        /// credentials, not all.
        Tail200Masked => ("tail200_masked", "Last 200 lines, credentials masked"),
    }
}

setting! {
    /// Which model provider.
    ProviderKind {
        /// Anthropic.
        Anthropic => ("anthropic", "Anthropic"),
        /// `OpenAI`.
        OpenAi => ("openai", "OpenAI"),
        /// Gemini.
        Gemini => ("gemini", "Gemini"),
        /// An OpenAI-compatible endpoint at an address the user gives.
        Compatible => ("compatible", "Compatible endpoint"),
    }
}

setting! {
    /// How Secret values are revealed.
    RevealMode {
        /// One key at a time, each with its own confirmation (the only mode this wave).
        OneKey => ("one_key", "Reveal one key at a time"),
    }
}

/// Why a setting was not used as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsIssue {
    /// A value this build does not know. The default is used, and the file is not rewritten over
    /// it.
    UnknownValue {
        /// The key, for example `appearance.theme`.
        key: String,
        /// The value as written.
        value: String,
    },
    /// The file could not be read or parsed. Defaults are used and the file is left alone.
    Unreadable {
        /// Why, in words for the user.
        reason: String,
    },
}

/// The assistant's settings. The API key is not here and never in the file (rule D7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantSettings {
    /// The provider; `None` until chosen.
    pub provider: Option<ProviderKind>,
    /// The endpoint address (a compatible endpoint's, or an override).
    pub endpoint: Option<String>,
    /// The model id.
    pub model: Option<String>,
    /// Whether pod logs go to the model.
    pub logs: LogsToModel,
    /// Whether logs also go on protected contexts. Off by default (Wave 7 O5).
    pub logs_on_protected: bool,
}

impl Default for AssistantSettings {
    fn default() -> Self {
        Self {
            provider: None,
            endpoint: None,
            model: None,
            logs: LogsToModel::Tail200Masked,
            logs_on_protected: false,
        }
    }
}

setting! {
    /// Which command runs the SRE agent's triage and Explain more (design section 3). Closed list
    /// of presets plus `Custom`; not being set is `None` in [`SreTriageSettings::preset`].
    TriagePreset {
        /// Claude Code, `claude -p`, every tool disallowed.
        ClaudeCode => ("claude-code", "Claude Code"),
        /// Codex, `codex exec`, read-only sandbox.
        Codex => ("codex", "Codex"),
        /// Gemini CLI, `gemini -p`.
        Gemini => ("gemini", "Gemini CLI"),
        /// A local model, `ollama run <model>`.
        Ollama => ("ollama", "Local model via ollama"),
        /// Any program that reads text on stdin and prints an answer.
        Custom => ("custom", "Custom command"),
    }
}

impl TriagePreset {
    /// What the command can see when it runs, in plain words (owner decision 2026-12-09: triage
    /// commands run with the user's `HOME`, so the CLI's own sign-in works; Settings > SRE agent
    /// says this per preset).
    #[must_use]
    pub fn sees(self) -> &'static str {
        match self {
            Self::ClaudeCode => {
                "Runs with every tool off. It reads the masked brief and nothing else."
            }
            Self::Codex => {
                "Its read-only sandbox can still read files in your home folder, including ~/.kube/config. It runs in an empty working folder."
            }
            Self::Gemini => {
                "Runs with your home folder as its home. This app cannot turn its tools off; the empty working folder and the cleared environment are the containment, and it can still read files in your home folder, including ~/.kube/config."
            }
            Self::Ollama => "A local model has no tools. The brief stays on this machine.",
            Self::Custom => {
                "Whatever that command does. It runs with your home folder, an empty working folder and the masked brief on stdin, and it can read what your account can read, including ~/.kube/config."
            }
        }
    }
}

/// The triage command's settings (`[sre_triage]` in `settings.toml`). Which command is chosen and
/// how it is run; whether triage runs by itself is the agent's own standing choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SreTriageSettings {
    /// The chosen preset; `None` until the user chooses (triage then says "not set").
    pub preset: Option<TriagePreset>,
    /// The model name for the `ollama` preset.
    pub model: Option<String>,
    /// The program and its arguments for `custom`, run without a shell.
    pub custom_command: Vec<String>,
    /// How long one run may take, in seconds.
    pub timeout_secs: u32,
    /// How many triage runs may start in an hour.
    pub runs_per_hour: u32,
}

impl SreTriageSettings {
    /// The allowed range of [`Self::timeout_secs`].
    pub const TIMEOUT_SECS: std::ops::RangeInclusive<u32> = 5..=1800;
    /// The allowed range of [`Self::runs_per_hour`].
    pub const RUNS_PER_HOUR: std::ops::RangeInclusive<u32> = 1..=600;
    /// Default run time limit, in seconds.
    pub const DEFAULT_TIMEOUT_SECS: u32 = 120;
    /// Default runs per hour (design section 3).
    pub const DEFAULT_RUNS_PER_HOUR: u32 = 20;
}

impl Default for SreTriageSettings {
    fn default() -> Self {
        Self {
            preset: None,
            model: None,
            custom_command: Vec::new(),
            timeout_secs: Self::DEFAULT_TIMEOUT_SECS,
            runs_per_hour: Self::DEFAULT_RUNS_PER_HOUR,
        }
    }
}

/// The settings document as typed values. `Default` is what a missing file means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The colour theme.
    pub theme: Theme,
    /// The text size.
    pub text_size: TextSize,
    /// Row density.
    pub density: Density,
    /// The "Compact rows (28 px)" setting (Wave 19, U19): every table draws 28 px rows. Off by
    /// default, and then the row density above decides the height.
    #[serde(default)]
    pub compact_rows: bool,
    /// Whether the loading shimmer, the live dot and spinners move (Wave 18).
    #[serde(default = "default_reduce_motion")]
    pub reduce_motion: ReduceMotion,
    /// Where the window buttons sit (Wave 22, Y4). Missing means the platform's default.
    #[serde(default = "WindowButtons::platform_default")]
    pub window_buttons: WindowButtons,
    /// Names of protected contexts.
    pub protected: BTreeSet<String>,
    /// Watch reconnect delay.
    pub watch_reconnect: WatchReconnect,
    /// The assistant.
    pub assistant: AssistantSettings,
    /// Idle time before the lock.
    pub lock_after: LockAfter,
    /// The metrics source of each context that is not on Auto (Wave 16 phase 1), next to the
    /// other per-context setting (`protected`). The user's port-forward choice is kept here.
    pub metrics_sources: BTreeMap<String, MetricsSource>,
    /// The widths the user dragged columns of the Pods list to, in points, by column
    /// (Wave 24). Within [`PODS_COLUMN_WIDTHS`].
    #[serde(default)]
    pub pods_columns: BTreeMap<String, u16>,
    /// The user's own AI command-line tools for "Ask in your AI CLI" (decision P7), in the order
    /// the user added them. Empty until the user adds one; KubeCortex AI never adds or installs a tool.
    #[serde(default)]
    pub ai_cli_tools: Vec<crate::AiCliTool>,
    /// The SRE agent's triage command (Wave 33).
    #[serde(default)]
    pub sre_triage: SreTriageSettings,
    /// Whether the app checks its release feed (Wave 36). Off by default.
    #[serde(default = "default_update_check")]
    pub update_check: UpdateCheck,
    /// When the release feed was last asked, in seconds since 1970 (UTC), so Weekly asks once a
    /// week and not at every start.
    #[serde(default)]
    pub update_last_checked: Option<i64>,
    /// When the user last looked at each context's Problems list, in seconds since 1970 (UTC)
    /// (Wave 37). A problem first seen after it is New.
    #[serde(default)]
    pub problems_seen: BTreeMap<String, i64>,
    /// Best practice skips per context (Wave 39): keys `check:Kind:namespace/name`, sorted. Kept
    /// here only; nothing is written to the cluster.
    #[serde(default)]
    pub check_skips: BTreeMap<String, Vec<String>>,
}

fn default_update_check() -> UpdateCheck {
    UpdateCheck::Off
}

/// The widths a column of the Pods list can be dragged to, in points.
pub const PODS_COLUMN_WIDTHS: std::ops::RangeInclusive<u16> = 48..=1200;

fn default_reduce_motion() -> ReduceMotion {
    ReduceMotion::FollowSystem
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            // Owner decision, 2026-12-05: light until the user chooses.
            theme: Theme::Light,
            text_size: TextSize::Default,
            density: Density::Compact,
            compact_rows: false,
            reduce_motion: ReduceMotion::FollowSystem,
            window_buttons: WindowButtons::platform_default(),
            protected: BTreeSet::new(),
            watch_reconnect: WatchReconnect::Secs15,
            assistant: AssistantSettings::default(),
            lock_after: LockAfter::Min15,
            metrics_sources: BTreeMap::new(),
            pods_columns: BTreeMap::new(),
            ai_cli_tools: Vec::new(),
            sre_triage: SreTriageSettings::default(),
            update_check: UpdateCheck::Off,
            update_last_checked: None,
            problems_seen: BTreeMap::new(),
            check_skips: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Whether `context` is protected.
    pub fn is_protected(&self, context: &str) -> bool {
        self.protected.contains(context)
    }

    /// The metrics source of `context`: Auto unless the user chose otherwise.
    pub fn metrics_source(&self, context: &str) -> MetricsSource {
        self.metrics_sources
            .get(context)
            .cloned()
            .unwrap_or_default()
    }

    /// What the model may be sent of pod logs on `context` (Wave 7 O5, rule C5): a protected
    /// context sends none unless it was turned on for protected contexts too.
    pub fn logs_for(&self, context: &str) -> LogsToModel {
        let a = &self.assistant;
        if self.is_protected(context) && !a.logs_on_protected {
            LogsToModel::Off
        } else {
            a.logs
        }
    }
}

/// What the engine does with the watch reconnect setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchReconnectEffect {
    /// The engine applies this delay.
    Applied(WatchReconnect),
    /// The engine does not apply it, for the reason given; the pane draws the buttons disabled.
    Unsupported {
        /// Why, in words for the user.
        reason: String,
    },
}

/// The display and watch settings as the engine applies them (rule C5: the UI reads these and
/// derives nothing). Text size and density are the saved choices; the screen maps them to its
/// own metrics. Watch reconnect is `Unsupported` while the engine marks a dropped watch stale
/// the moment it drops (rule A2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedSettings {
    /// The text size in force.
    pub text_size: TextSize,
    /// The row density in force.
    pub density: Density,
    /// Whether and how the watch reconnect delay is applied.
    pub watch_reconnect: WatchReconnectEffect,
}

impl Settings {
    /// The display and watch settings as the engine applies them.
    pub fn applied(&self) -> AppliedSettings {
        AppliedSettings {
            text_size: self.text_size,
            density: self.density,
            watch_reconnect: WatchReconnectEffect::Unsupported {
                reason: "a dropped watch turns the view stale the moment it drops, so a view is \
                         never shown as live after its connection was lost"
                    .to_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applied_settings_carry_the_saved_choices_and_say_reconnect_is_unsupported() {
        // provenance: derived from rule A2 (a dropped watch never keeps showing as live): a
        // reconnect delay would show a dropped watch as live, so the engine cannot apply it.
        let settings = Settings {
            text_size: TextSize::Large,
            density: Density::Comfortable,
            watch_reconnect: WatchReconnect::Secs60,
            ..Settings::default()
        };
        let applied = settings.applied();
        assert_eq!(applied.text_size, TextSize::Large);
        assert_eq!(applied.density, Density::Comfortable);
        assert!(matches!(
            applied.watch_reconnect,
            WatchReconnectEffect::Unsupported { ref reason } if reason.contains("stale")
        ));
    }

    #[test]
    fn window_buttons_default_to_the_right_on_windows_and_the_left_elsewhere() {
        // provenance: derived from Wave 22 Y4 (design/mock/NOTES.md): "The default is Left on
        // Linux and macOS and Right on Windows."
        assert_eq!(WindowButtons::for_platform(true), WindowButtons::Right);
        assert_eq!(WindowButtons::for_platform(false), WindowButtons::Left);
        assert_eq!(
            Settings::default().window_buttons,
            WindowButtons::platform_default()
        );
    }

    #[test]
    fn file_spellings_are_unique_and_round_trip() {
        // provenance: derived from the format rule in the module doc: `from_key(key(v)) == v`
        // for every choice, and two choices of one setting never share a spelling.
        fn check<T: SettingValue + PartialEq + std::fmt::Debug>() {
            let mut keys: Vec<&str> = T::ALL.iter().map(|v| v.key()).collect();
            for v in T::ALL {
                assert_eq!(T::from_key(v.key()), Some(*v));
            }
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), T::ALL.len());
            assert_eq!(T::from_key("no-such-choice"), None);
        }
        check::<Theme>();
        check::<TextSize>();
        check::<Density>();
        check::<ReduceMotion>();
        check::<WindowButtons>();
        check::<WatchReconnect>();
        check::<LockAfter>();
        check::<LogsToModel>();
        check::<ProviderKind>();
        check::<RevealMode>();
    }

    #[test]
    fn a_protected_context_with_default_settings_sends_no_logs() {
        // provenance: derived from Wave 7 decision O5 (docs/plans/decisions.md): "Off by default
        // on protected contexts", and the mock's checkbox "Also on protected contexts".
        let mut settings = Settings::default();
        settings.protected.insert("prod-payments".to_owned());
        assert_eq!(settings.logs_for("prod-payments"), LogsToModel::Off);
        assert_eq!(settings.logs_for("staging-eu"), LogsToModel::Tail200Masked);
        settings.assistant.logs_on_protected = true;
        assert_eq!(
            settings.logs_for("prod-payments"),
            LogsToModel::Tail200Masked
        );
        settings.assistant.logs = LogsToModel::Off;
        assert_eq!(settings.logs_for("prod-payments"), LogsToModel::Off);
    }

    #[test]
    fn defaults_are_the_mocks_pressed_buttons() {
        // provenance: observed in design/mock/index.html SET_PANES (2026-11-29): Appearance has
        // Default and Compact pressed (Light since the owner's decision of 2026-12-05); Watch reconnect 15 s; Lock after idle 15 min.
        let s = Settings::default();
        assert_eq!(
            (s.theme, s.text_size, s.density),
            (Theme::Light, TextSize::Default, Density::Compact)
        );
        assert_eq!(s.watch_reconnect, WatchReconnect::Secs15);
        assert_eq!(s.lock_after, LockAfter::Min15);
        assert_eq!(
            s.lock_after.idle(),
            Some(std::time::Duration::from_mins(15))
        );
        assert_eq!(LockAfter::Never.idle(), None);
        assert_eq!(
            LockAfter::Hour1.idle(),
            Some(std::time::Duration::from_hours(1))
        );
    }

    #[test]
    fn reduce_motion_follows_the_system_only_where_the_platform_reports_it() {
        // provenance: derived from Wave 18 owner decision 3 (docs/plans/wave-18.md, 2026-12-01):
        // Reduce and Full are absolute; Follow system claims the OS setting only when the
        // platform reports one, and behaves as Full where it does not.
        assert!(ReduceMotion::Reduce.is_reduced(None));
        assert!(ReduceMotion::Reduce.is_reduced(Some(false)));
        assert!(!ReduceMotion::Full.is_reduced(Some(true)));
        assert!(ReduceMotion::FollowSystem.is_reduced(Some(true)));
        assert!(!ReduceMotion::FollowSystem.is_reduced(Some(false)));
        assert!(!ReduceMotion::FollowSystem.is_reduced(None));
        assert_eq!(
            Settings::default().reduce_motion,
            ReduceMotion::FollowSystem
        );
    }

    #[test]
    fn settings_with_the_old_git_host_field_still_read_and_drop_it_when_written() {
        // provenance: derived from the owner decision of 2026-12-12 (no Git hosts pane): data
        // written by a build that had `git_host` must still read (serde ignores an unknown field
        // unless `deny_unknown_fields` is set, and it is not), and writing it again leaves it out.
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().insert(
            "git_host".to_owned(),
            serde_json::json!({"login": "example-user", "connected_at": 1_765_284_100}),
        );
        let read: Settings = serde_json::from_value(old).unwrap();
        assert_eq!(read, Settings::default());
        let again = serde_json::to_value(&read).unwrap();
        assert!(again.get("git_host").is_none(), "{again}");
    }
}
