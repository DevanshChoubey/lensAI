//! Settings > Context > Metrics source > External URL (Wave 36, `w16ExtCard` in the mock): the
//! address, how to sign in, Test and Save. What is typed lives here; a secret (token, password,
//! secret access key) is handed to the app once, on Test or Save, and is cleared from the form at
//! once. It is never part of what the screen draws again, and never of an `Action`'s `Debug`
//! text (rule D7).

use super::context_pane::ContextMetrics;
use super::widgets::{self, Tone};
use super::{Action, SettingsScreen};
use crate::screens::pill::{PillTone, pill};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, TextEdit, Ui};
use kubecortex_api::ExternalSecret;
use kubecortex_core::{
    AwsCredentials, Exporter, ExternalAuth, ExternalFailure, ExternalPrometheus, ExternalTest,
    MetricsSource, MetricsSourceStatus,
};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// The mock's line under the Metrics source control while External URL is the choice.
pub(super) const EXTERNAL_HELP: &str = "External URL: a Prometheus-compatible address you type \
     for this context (Thanos, Mimir, a hosted Prometheus).";

const KEYCHAIN_NOTE: &str =
    "Kept in the system keychain only; never shown again, logged or sent anywhere but this URL.";

/// Which authentication is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthKind {
    None,
    Bearer,
    Basic,
    SigV4,
}

impl AuthKind {
    const ALL: [Self; 4] = [Self::None, Self::Bearer, Self::Basic, Self::SigV4];

    fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Bearer => "Bearer token",
            Self::Basic => "Basic",
            Self::SigV4 => "AWS SigV4",
        }
    }
}

/// Where the `SigV4` keys come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AwsSource {
    Profile,
    Keys,
}

/// What the Test button last did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TestState {
    /// Not run since the form changed.
    Idle,
    /// Asked, no answer yet.
    Running,
    /// Answered.
    Done(ExternalTest, SystemTime),
    /// The test could not be run at all (the words say why).
    Unavailable(String),
}

/// A secret being typed. `Debug` never prints it.
#[derive(Default, PartialEq, Eq)]
struct Typed(String);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(..)")
    }
}

impl Typed {
    fn take(&mut self) -> Option<ExternalSecret> {
        let text = std::mem::take(&mut self.0);
        (!text.trim().is_empty()).then(|| ExternalSecret::new(text))
    }

    fn peek(&self) -> Option<ExternalSecret> {
        (!self.0.trim().is_empty()).then(|| ExternalSecret::new(self.0.clone()))
    }
}

/// One context's form.
#[derive(Debug)]
pub(crate) struct Form {
    /// The External URL choice is open (picked, maybe not saved yet).
    pub open: bool,
    seeded: bool,
    url: String,
    auth: AuthKind,
    token: Typed,
    user: String,
    password: Typed,
    region: String,
    aws: AwsSource,
    profile: String,
    key_id: String,
    secret: Typed,
    /// What the Test button last did.
    pub test: TestState,
    /// Whether the keychain holds the secret this auth needs: `None` until asked.
    pub secret_saved: Option<bool>,
    /// The auth the answer in `secret_saved` is about.
    saved_for: Option<AuthKind>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            open: false,
            seeded: false,
            url: String::new(),
            auth: AuthKind::None,
            token: Typed::default(),
            user: String::new(),
            password: Typed::default(),
            region: String::new(),
            aws: AwsSource::Profile,
            profile: String::new(),
            key_id: String::new(),
            secret: Typed::default(),
            test: TestState::Idle,
            secret_saved: None,
            saved_for: None,
        }
    }
}

impl Form {
    /// Fills the form from the saved setting, once.
    fn seed(&mut self, setting: &MetricsSource) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        let MetricsSource::External(saved) = setting else {
            return;
        };
        self.open = true;
        self.url.clone_from(&saved.url);
        match &saved.auth {
            ExternalAuth::None => self.auth = AuthKind::None,
            ExternalAuth::Bearer => self.auth = AuthKind::Bearer,
            ExternalAuth::Basic { user } => {
                self.auth = AuthKind::Basic;
                self.user.clone_from(user);
            }
            ExternalAuth::SigV4 {
                region,
                credentials,
            } => {
                self.auth = AuthKind::SigV4;
                self.region.clone_from(region);
                match credentials {
                    AwsCredentials::Profile { name } => {
                        self.aws = AwsSource::Profile;
                        self.profile.clone_from(name);
                    }
                    AwsCredentials::Keys { access_key_id } => {
                        self.aws = AwsSource::Keys;
                        self.key_id.clone_from(access_key_id);
                    }
                }
            }
        }
    }

    /// The address and sign-in as typed, `None` while a field they need is empty.
    fn config(&self) -> Option<ExternalPrometheus> {
        let url = self.url.trim();
        if url.is_empty() {
            return None;
        }
        let auth = match self.auth {
            AuthKind::None => ExternalAuth::None,
            AuthKind::Bearer => ExternalAuth::Bearer,
            AuthKind::Basic => ExternalAuth::Basic {
                user: self.user.trim().to_owned(),
            },
            AuthKind::SigV4 => ExternalAuth::SigV4 {
                region: self.region.trim().to_owned(),
                credentials: match self.aws {
                    AwsSource::Profile => AwsCredentials::Profile {
                        name: self.profile.trim().to_owned(),
                    },
                    AwsSource::Keys => AwsCredentials::Keys {
                        access_key_id: self.key_id.trim().to_owned(),
                    },
                },
            },
        };
        Some(ExternalPrometheus {
            url: url.to_owned(),
            auth,
        })
    }

    /// The secret typed for the picked auth, if any.
    fn typed(&self) -> Option<ExternalSecret> {
        match (self.auth, self.aws) {
            (AuthKind::Bearer, _) => self.token.peek(),
            (AuthKind::Basic, _) => self.password.peek(),
            (AuthKind::SigV4, AwsSource::Keys) => self.secret.peek(),
            (AuthKind::None, _) | (AuthKind::SigV4, AwsSource::Profile) => None,
        }
    }

    fn take_typed(&mut self) -> Option<ExternalSecret> {
        match (self.auth, self.aws) {
            (AuthKind::Bearer, _) => self.token.take(),
            (AuthKind::Basic, _) => self.password.take(),
            (AuthKind::SigV4, AwsSource::Keys) => self.secret.take(),
            (AuthKind::None, _) | (AuthKind::SigV4, AwsSource::Profile) => None,
        }
    }

    /// Whether the picked auth keeps a secret in the keychain.
    fn needs_secret(&self) -> bool {
        match (self.auth, self.aws) {
            (AuthKind::Bearer | AuthKind::Basic, _) | (AuthKind::SigV4, AwsSource::Keys) => true,
            (AuthKind::None, _) | (AuthKind::SigV4, AwsSource::Profile) => false,
        }
    }

    /// A field changed: the last test no longer describes the form. Whether the keychain holds
    /// the secret does not change with a keystroke in another field, so it is kept (and asked
    /// again only when the auth kind changes).
    fn changed(&mut self) {
        self.test = TestState::Idle;
    }
}

/// Every context's form, by context id.
#[derive(Debug, Default)]
pub(crate) struct Forms {
    by_context: BTreeMap<String, Form>,
}

impl Forms {
    pub(crate) fn form(&mut self, context: &str) -> &mut Form {
        self.by_context.entry(context.to_owned()).or_default()
    }

    /// The Test button was pressed for `context`: running until [`Forms::tested`].
    pub(crate) fn testing(&mut self, context: &str) {
        self.form(context).test = TestState::Running;
    }

    /// The Test answered at `at`.
    pub(crate) fn tested(&mut self, context: &str, result: TestState) {
        self.form(context).test = result;
    }

    /// The keychain answered whether the secret of the picked auth is saved.
    pub(crate) fn secret_saved(&mut self, context: &str, saved: bool) {
        let form = self.form(context);
        form.secret_saved = Some(saved);
        form.saved_for = Some(form.auth);
    }

    /// The External URL choice was picked for `context` (without saving anything).
    pub(crate) fn open(&mut self, context: &str) {
        self.form(context).open = true;
    }

    /// Another source was picked: the form closes.
    pub(crate) fn close(&mut self, context: &str) {
        let form = self.form(context);
        form.open = false;
        form.test = TestState::Idle;
    }

    /// Whether the External URL choice is open for `context`.
    pub(crate) fn is_open(&self, context: &str) -> bool {
        self.by_context.get(context).is_some_and(|f| f.open)
    }
}

/// A labelled text field (`field()` in the mock).
fn field(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    text: &mut String,
    secret: bool,
    width: Option<f32>,
    hint: Option<&str>,
) -> bool {
    ui.add_space(10.0);
    ui.label(
        RichText::new(label)
            .font(theme::medium_font(13.0))
            .color(theme.palette.ink),
    );
    let response = ui
        .add(
            TextEdit::singleline(text)
                .password(secret)
                .margin(Margin::symmetric(10, 7))
                .desired_width(width.unwrap_or(f32::INFINITY)),
        )
        .on_hover_text(label);
    let changed = response.changed();
    if let Some(hint) = hint {
        ui.label(RichText::new(hint).size(12.0).color(theme.palette.ink_3));
    }
    changed
}

fn secret_field(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    typed: &mut Typed,
    saved: bool,
    hint: &str,
) -> bool {
    let shown = if saved {
        format!("{hint} A value is saved: type to replace it.")
    } else {
        hint.to_owned()
    };
    field(ui, theme, label, &mut typed.0, true, None, Some(&shown))
}

/// The seg control over `labels`; the index clicked.
fn seg(ui: &mut Ui, theme: &Theme, labels: &[&str], at: usize) -> Option<usize> {
    let items: Vec<widgets::Item<'_>> = labels
        .iter()
        .enumerate()
        .map(|(i, label)| widgets::Item {
            label,
            pressed: i == at,
            off: None,
        })
        .collect();
    widgets::seg_items(ui, theme, &items, None)
}

/// The result card of the Test (or the saved source's own check) in the mock's words.
struct Shown {
    tone: PillTone,
    chip: String,
    title: String,
    body: String,
}

fn status_text(status: u16) -> String {
    match status {
        401 => "401 Unauthorized".to_owned(),
        403 => "403 Forbidden".to_owned(),
        other => other.to_string(),
    }
}

fn failure(failure: &ExternalFailure, auth: &ExternalAuth, context: &str) -> Shown {
    let sigv4 = matches!(auth, ExternalAuth::SigV4 { .. });
    let title = failure.title(sigv4).to_owned();
    match failure {
        ExternalFailure::Refused { status } => Shown {
            tone: PillTone::Bad,
            chip: "Refused".to_owned(),
            title,
            body: if sigv4 {
                format!(
                    "Answered {}: the request signature was not accepted. Check the region and \
                     that the profile or keys may query this workspace. Nothing else was tried.",
                    status_text(*status)
                )
            } else {
                format!(
                    "Answered {}. Check the token or user name and password, and that the \
                     account may read here. Nothing else was tried.",
                    status_text(*status)
                )
            },
        },
        ExternalFailure::CannotConnect { detail } => Shown {
            tone: PillTone::Bad,
            chip: "Can't connect".to_owned(),
            title,
            body: format!(
                "{detail}. The address may be wrong, or only reachable from another network (VPN)."
            ),
        },
        ExternalFailure::NotPrometheus { path, detail } => Shown {
            tone: PillTone::Bad,
            chip: "Not Prometheus".to_owned(),
            title,
            body: format!(
                "GET {path}: {detail}. The path is probably missing a prefix such as /prometheus."
            ),
        },
        ExternalFailure::QueryRefused { detail } => Shown {
            tone: PillTone::Warn,
            chip: "Query refused".to_owned(),
            title,
            body: format!(
                "The address is Prometheus, but it refused a query ({detail}). The figures \
                 cannot be checked until it answers."
            ),
        },
        ExternalFailure::Offline => Shown {
            tone: PillTone::Idle,
            chip: "Offline".to_owned(),
            title,
            body: format!(
                "Nothing was sent. Turn the Offline switch off to test or use this URL; until \
                 then charts on {context} say Offline."
            ),
        },
        ExternalFailure::CredentialsUnavailable { detail } => Shown {
            tone: PillTone::Bad,
            chip: "No credentials".to_owned(),
            title,
            body: format!("{detail}. Nothing was sent."),
        },
    }
}

fn reachable(
    version: Option<&str>,
    path: &str,
    elapsed_ms: u64,
    missing: &[Exporter],
    sigv4: bool,
) -> Shown {
    let version = version.map_or_else(
        || "version not reported".to_owned(),
        |v| format!("version {v}"),
    );
    let series = if missing.is_empty() {
        "The series KubeCortex AI needs are there: container_cpu_usage_seconds_total, \
         kube_pod_container_status_restarts_total, node_memory_MemAvailable_bytes."
            .to_owned()
    } else {
        let names: Vec<&str> = missing.iter().map(|e| e.label()).collect();
        format!(
            "Not everything is scraped: {} missing. Charts that need them are drawn as \
             Unsupported.",
            names.join(", ")
        )
    };
    Shown {
        tone: PillTone::Ok,
        chip: "Reachable".to_owned(),
        title: if sigv4 {
            "Signed request accepted".to_owned()
        } else {
            "Prometheus-compatible".to_owned()
        },
        body: format!("Answered {path} in {elapsed_ms} ms ({version}). {series}"),
    }
}

/// The saved source's last check. Only what the check held is drawn: no time, no path and no
/// series list, because none was measured here.
fn checked(version: Option<&str>, missing: &[Exporter], sigv4: bool) -> Shown {
    let version = version.map_or_else(
        || "version not reported".to_owned(),
        |v| format!("version {v}"),
    );
    let (chip, tone, series) = if missing.is_empty() {
        ("Reachable", PillTone::Ok, String::new())
    } else {
        let names: Vec<&str> = missing.iter().map(|e| e.label()).collect();
        (
            "Reachable",
            PillTone::Warn,
            format!(
                " Not everything is scraped: {} missing. Charts that need them are drawn as \
                 Unsupported.",
                names.join(", ")
            ),
        )
    };
    Shown {
        tone,
        chip: chip.to_owned(),
        title: if sigv4 {
            "Signed request accepted".to_owned()
        } else {
            "Prometheus-compatible".to_owned()
        },
        body: format!("The saved address answered when last checked ({version}).{series}"),
    }
}

/// What to show for the Test, or for the saved source's last check when no test was run.
fn shown(
    form: &Form,
    current: &ContextMetrics,
    config: Option<&ExternalPrometheus>,
) -> Option<(Shown, Option<SystemTime>)> {
    let auth = config.map_or(&ExternalAuth::None, |c| &c.auth);
    let sigv4 = matches!(auth, ExternalAuth::SigV4 { .. });
    match &form.test {
        TestState::Done(result, at) => Some((
            match result {
                ExternalTest::Reachable {
                    version,
                    path,
                    elapsed_ms,
                    missing,
                } => reachable(version.as_deref(), path, *elapsed_ms, missing, sigv4),
                ExternalTest::Failed(f) => failure(f, auth, &current.name),
            },
            Some(*at),
        )),
        TestState::Unavailable(words) => Some((
            Shown {
                tone: PillTone::Idle,
                chip: "Not tested".to_owned(),
                title: "The test could not run".to_owned(),
                body: words.clone(),
            },
            None,
        )),
        TestState::Running | TestState::Idle => {
            // The saved source's own check answers when nothing was tested and the form still
            // describes what is saved.
            let saved =
                matches!(&current.view.setting, MetricsSource::External(e) if Some(e) == config);
            if !saved {
                return None;
            }
            let at = current.view.checked_at;
            match &current.view.status {
                MetricsSourceStatus::ExternalFailed(f) => {
                    Some((failure(f, auth, &current.name), at))
                }
                MetricsSourceStatus::Reachable { version, .. } => {
                    Some((checked(version.as_deref(), &[], sigv4), at))
                }
                MetricsSourceStatus::ExportersMissing { which } => {
                    Some((checked(None, which, sigv4), at))
                }
                MetricsSourceStatus::NotChecked
                | MetricsSourceStatus::NoneFound
                | MetricsSourceStatus::Detected { .. }
                | MetricsSourceStatus::Configured(_)
                | MetricsSourceStatus::ProxyForbidden { .. }
                | MetricsSourceStatus::BackendAuthRefused { .. }
                | MetricsSourceStatus::ControlPlaneCannotReach { .. }
                | MetricsSourceStatus::NoAnswerThroughProxy { .. }
                | MetricsSourceStatus::Unreachable { .. }
                | MetricsSourceStatus::Off => None,
            }
        }
    }
}

/// The External URL card.
#[expect(
    clippy::too_many_lines,
    reason = "one card: header, fields per auth, result, footer, buttons"
)]
pub(super) fn card(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    theme: &Theme,
    zone: ClockZone,
    current: &ContextMetrics,
    actions: &mut Vec<Action>,
) {
    let p = &theme.palette;
    let context = current.id.clone();
    let form = screen.external.form(context.as_str());
    form.seed(&current.view.setting);
    let mut changed = false;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            let config = form.config();
            let result = shown(form, current, config.as_ref());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match (&form.test, &result) {
                    (TestState::Running, _) => pill(ui, p, PillTone::Idle, "Testing"),
                    (_, Some((r, _))) => pill(ui, p, r.tone, &r.chip),
                    (_, None) => pill(ui, p, PillTone::Idle, "Not tested"),
                };
                ui.label(
                    RichText::new(format!("External URL for {}", current.name))
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
            });
            changed |= field(
                ui,
                theme,
                "URL",
                &mut form.url,
                false,
                None,
                Some("The Prometheus HTTP API base. KubeCortex AI adds /api/v1/... to it."),
            );
            ui.add_space(12.0);
            ui.label(RichText::new("Authentication").font(theme::medium_font(13.0)).color(p.ink));
            let labels: Vec<&str> = AuthKind::ALL.iter().map(|a| a.label()).collect();
            let at = AuthKind::ALL.iter().position(|a| *a == form.auth).unwrap_or(0);
            if let Some(i) = seg(ui, theme, &labels, at)
                && let Some(kind) = AuthKind::ALL.get(i)
                && *kind != form.auth
            {
                form.auth = *kind;
                changed = true;
            }
            let saved = form.secret_saved == Some(true) && form.saved_for == Some(form.auth);
            match form.auth {
                AuthKind::None => {
                    ui.label(
                        RichText::new(
                            "Sent with no credentials. Use this only for an address on a network \
                             you trust.",
                        )
                        .size(12.0)
                        .color(p.ink_3),
                    );
                }
                AuthKind::Bearer => {
                    changed |= secret_field(
                        ui,
                        theme,
                        "Token",
                        &mut form.token,
                        saved,
                        &format!("Sent as Authorization: Bearer. {KEYCHAIN_NOTE}"),
                    );
                }
                AuthKind::Basic => {
                    changed |= field(ui, theme, "User name", &mut form.user, false, None, None);
                    changed |= secret_field(ui, theme, "Password", &mut form.password, saved, KEYCHAIN_NOTE);
                }
                AuthKind::SigV4 => {
                    changed |= field(
                        ui,
                        theme,
                        "Region",
                        &mut form.region,
                        false,
                        Some(200.0),
                        Some("Requests are signed for service aps in this region."),
                    );
                    ui.add_space(10.0);
                    ui.label(RichText::new("Credentials").font(theme::medium_font(13.0)).color(p.ink));
                    let at = usize::from(form.aws == AwsSource::Keys);
                    if let Some(i) = seg(ui, theme, &["Named profile", "Access keys"], at) {
                        let next = if i == 1 { AwsSource::Keys } else { AwsSource::Profile };
                        if next != form.aws {
                            form.aws = next;
                            changed = true;
                        }
                    }
                    match form.aws {
                        AwsSource::Keys => {
                            changed |= field(ui, theme, "Access key ID", &mut form.key_id, false, None, None);
                            changed |= secret_field(
                                ui,
                                theme,
                                "Secret access key",
                                &mut form.secret,
                                saved,
                                KEYCHAIN_NOTE,
                            );
                        }
                        AwsSource::Profile => {
                            changed |= field(
                                ui,
                                theme,
                                "Profile",
                                &mut form.profile,
                                false,
                                Some(260.0),
                                Some(
                                    "From your AWS config and credentials files. KubeCortex AI reads \
                                     that one profile when it signs a request and keeps nothing \
                                     from it.",
                                ),
                            );
                        }
                    }
                }
            }
            if let Some((r, at)) = &result {
                ui.add_space(8.0);
                Frame::new()
                    .fill(p.sheet_2)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(CornerRadius::same(theme.radii.m))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            pill(ui, p, r.tone, &r.chip);
                            ui.label(RichText::new(&r.title).font(theme::semibold_font(13.0)).color(p.ink));
                        });
                        ui.label(RichText::new(&r.body).color(p.ink_2));
                        if let Some(at) = at {
                            ui.label(
                                RichText::new(format!("Checked {}.", format_hms(*at, zone)))
                                    .size(12.0)
                                    .color(p.ink_3),
                            );
                        }
                    });
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Saving this URL is your standing choice for KubeCortex AI to read from it \
                     while a metrics screen is open on {} or the SRE agent watches it. The \
                     Offline switch blocks it: while Offline is on, nothing is sent here.",
                    current.name
                ))
                .size(12.0)
                .color(p.ink_3),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let running = form.test == TestState::Running;
                let off_test = if config.is_none() {
                    Some("Type the URL first.")
                } else if running {
                    Some("A test is running.")
                } else {
                    missing_secret(form)
                };
                if widgets::button(ui, theme, "Test", None, Tone::Plain, off_test).clicked()
                    && let Some(external) = config.clone()
                {
                    let secret = form.typed();
                    form.test = TestState::Running;
                    actions.push(Action::ExternalTest {
                        context: context.clone(),
                        external,
                        secret,
                    });
                }
                let off_save = config
                    .is_none()
                    .then_some("Type the URL first.")
                    .or_else(|| missing_secret(form));
                if widgets::button(ui, theme, "Save", None, Tone::Primary, off_save).clicked()
                    && let Some(external) = config
                {
                    let secret = form.take_typed();
                    actions.push(Action::ExternalSave {
                        context: context.clone(),
                        external,
                        secret,
                    });
                    form.secret_saved = None;
                    form.saved_for = None;
                }
            });
        });
    if changed {
        let form = screen.external.form(context.as_str());
        form.changed();
    }
    // Ask the keychain once per auth whether its secret is saved, so the field can say so.
    let form = screen.external.form(context.as_str());
    if form.needs_secret()
        && form.saved_for != Some(form.auth)
        && let Some(config) = form.config()
    {
        actions.push(Action::ExternalSecretSaved {
            context,
            auth: config.auth,
        });
        form.saved_for = Some(form.auth);
    }
}

/// Why Test and Save cannot go on: the auth needs a secret and there is none, typed or saved.
fn missing_secret(form: &Form) -> Option<&'static str> {
    let saved = form.secret_saved == Some(true) && form.saved_for == Some(form.auth);
    (form.needs_secret() && form.typed().is_none() && !saved).then_some(
        match (form.auth, form.aws) {
            (AuthKind::Bearer, _) => "Type the token first.",
            (AuthKind::Basic, _) => "Type the password first.",
            (AuthKind::SigV4 | AuthKind::None, _) => "Type the secret access key first.",
        },
    )
}
