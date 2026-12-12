//! Settings > Context (Wave 16 phase 1, `w16ContextPane` in the mock): settings that belong to
//! one context. The first is the metrics source: Auto, In-cluster Service, External URL (a later
//! step, drawn disabled) and Off, with one card per `MetricsSourceStatus`. Opening the pane asks
//! nothing (rule D6): detection runs on the first metrics screen, or on Check now.

use super::context_external;
use super::widgets::{self, Item, Tone, row};
use super::{Action, SettingsScreen, SettingsView};
use crate::screens::pill::{PillTone, pill};
use crate::screens::pod_detail::{NONE_MATCHED, service_words, via_words};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::{
    ContextId, Exporter, MetricsSource, MetricsSourceStatus, MetricsSourceView, MetricsTransport,
    PortForwardAccess, PrometheusCandidate, PrometheusFlavour, UnreachableCause,
};

/// One listed context and its metrics source, from `kubecortex-api`.
pub(crate) struct ContextMetrics {
    /// The context.
    pub id: ContextId,
    /// Its display name.
    pub name: String,
    /// Its metrics source as the API sees it.
    pub view: MetricsSourceView,
}

/// The Role rule an admin adds for the service proxy (no `resourceNames`: the proxy's resource
/// name carries the port and is easy to get wrong).
const PROXY_RULE: &str =
    "- apiGroups: [\"\"]\n  resources: [\"services/proxy\"]\n  verbs: [\"get\"]";

/// What the selected segment of the Metrics source control does, in the context's words.
fn source_help(current: &ContextMetrics) -> String {
    let name = &current.name;
    match &current.view.setting {
        MetricsSource::Auto => format!(
            "Auto: KubeCortex AI looks for a Prometheus Service in {name} and asks you to confirm it \
             before any chart is drawn."
        ),
        MetricsSource::InCluster {
            namespace, service, ..
        } => format!(
            "In-cluster Service: history comes from {namespace}/{service}, the Service you \
             confirmed."
        ),
        MetricsSource::External(external) => format!(
            "External URL: history comes from {}, an address you typed for {name}.",
            external.url
        ),
        MetricsSource::Off => format!(
            "Off: no Prometheus is looked for or queried on {name}. \"Now\" figures from \
             metrics-server are not affected."
        ),
    }
}

/// Why the In-cluster choice is not a button of its own.
const PICK_BELOW: &str = "Use a Service found by Auto: confirm it in the card below.";

/// Why a choose button is off when nothing was found.
const NOTHING_TO_CHOOSE: &str =
    "No Service was found to choose from. Use an External URL to point at a Prometheus elsewhere.";

/// Why Check is off while one runs.
const CHECKING: &str = "A check is running.";

pub(crate) fn flavour_name(flavour: PrometheusFlavour) -> &'static str {
    match flavour {
        PrometheusFlavour::Prometheus => "Prometheus",
        PrometheusFlavour::Thanos => "Thanos",
        PrometheusFlavour::Mimir => "Mimir",
        PrometheusFlavour::VictoriaMetrics => "VictoriaMetrics",
    }
}

/// What each missing exporter turns off, in words (Wave 17 copy, mock s01).
fn exporter_effect(exporter: Exporter) -> &'static str {
    match exporter {
        Exporter::Cadvisor => {
            "Pod CPU, memory, network and filesystem I/O history are drawn as Unsupported (they \
             come from cAdvisor)."
        }
        Exporter::KubeStateMetrics => {
            "Pod restarts, workload charts and the node pod count are drawn as Unsupported (they \
             come from kube-state-metrics)."
        }
        Exporter::NodeExporter => {
            "Node CPU, memory and filesystem charts are drawn as Unsupported (they need \
             node-exporter)."
        }
        Exporter::Kubelet => {
            "Volume charts are drawn as Unsupported (they need the kubelet's volume stats)."
        }
        Exporter::IstioProxy => {
            "The Traffic tiles are drawn as Unsupported (they need the Istio proxy's request \
             metrics)."
        }
    }
}

/// The effects of the missing exporters, then what still works when cAdvisor is scraped.
fn exporters_body(which: &[Exporter]) -> String {
    let mut words: Vec<&str> = which.iter().map(|e| exporter_effect(*e)).collect();
    if !which.contains(&Exporter::Cadvisor) {
        words.push("Pod CPU, memory, network and filesystem I/O history still work.");
    }
    words.join(" ")
}

/// Draws the pane.
pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    let theme = view.theme;
    let Some(first) = view.metrics.first() else {
        widgets::muted(ui, theme, "No contexts are listed.");
        return;
    };
    let current = screen
        .context
        .as_deref()
        .and_then(|id| view.metrics.iter().find(|m| m.id.as_str() == id))
        .unwrap_or(first);
    if view.metrics.iter().any(|m| m.view.checking) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let mut picked = None;
    row(
        ui,
        theme,
        "This context",
        "The settings on this page apply to the context picked here only.",
        |ui| {
            let names: Vec<&str> = view.metrics.iter().map(|m| m.name.as_str()).collect();
            let at = view
                .metrics
                .iter()
                .position(|m| m.id == current.id)
                .unwrap_or(0);
            if let Some(index) = widgets::dropdown(ui, theme, "Context", at, &names)
                && let Some(m) = view.metrics.get(index)
            {
                picked = Some(m.id.0.clone());
            }
        },
    );
    if let Some(id) = picked {
        screen.select_context(&id);
    }
    row(
        ui,
        theme,
        "Metrics source",
        "Where history charts come from. \"Now\" CPU and memory stay on metrics-server; the two \
         are never mixed in one figure.",
        |ui| {
            let external = external_chosen(screen, current);
            mode(screen, ui, theme, current, external, actions);
            let hint = |ui: &mut Ui, text: String| {
                ui.label(RichText::new(text).size(12.0).color(theme.palette.ink_3));
            };
            if external {
                hint(ui, context_external::EXTERNAL_HELP.to_owned());
            } else {
                hint(ui, source_help(current));
                hint(ui, context_external::EXTERNAL_HELP.to_owned());
            }
            if let Some(note) = view.note {
                ui.label(RichText::new(note).color(theme.palette.ink_2));
            }
            if external {
                context_external::card(screen, ui, theme, view.zone, current, actions);
            } else {
                card(screen, ui, theme, view.zone, current, actions);
            }
        },
    );
    super::cost_card::show(ui, view, current, actions);
    super::history_row::show(screen, ui, view, (&current.id, &current.name), actions);
}

/// Whether External URL is the choice drawn: saved, or picked and not saved yet.
fn external_chosen(screen: &SettingsScreen, current: &ContextMetrics) -> bool {
    matches!(current.view.setting, MetricsSource::External(_))
        || screen.external.is_open(current.id.as_str())
}

/// The Auto / In-cluster Service / External URL / Off control.
fn mode(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    theme: &Theme,
    current: &ContextMetrics,
    external: bool,
    actions: &mut Vec<Action>,
) {
    let setting = &current.view.setting;
    let (auto, in_cluster, off) = match setting {
        MetricsSource::Auto => (true, false, false),
        MetricsSource::InCluster { .. } => (false, true, false),
        MetricsSource::External(_) => (false, false, false),
        MetricsSource::Off => (false, false, true),
    };
    let (auto, in_cluster, off) = (auto && !external, in_cluster && !external, off && !external);
    let items = [
        Item {
            label: "Auto",
            pressed: auto,
            off: None,
        },
        Item {
            label: "In-cluster Service",
            pressed: in_cluster,
            off: (!in_cluster).then_some(PICK_BELOW),
        },
        Item {
            label: "External URL",
            pressed: external,
            off: None,
        },
        Item {
            label: "Off",
            pressed: off,
            off: None,
        },
    ];
    match widgets::seg_items(ui, theme, &items, None) {
        Some(0) => {
            screen.external.close(current.id.as_str());
            actions.push(Action::MetricsSource(
                current.id.clone(),
                MetricsSource::Auto,
            ));
        }
        Some(2) => screen.external.open(current.id.as_str()),
        Some(3) => {
            screen.external.close(current.id.as_str());
            actions.push(Action::MetricsSource(
                current.id.clone(),
                MetricsSource::Off,
            ));
        }
        Some(_) | None => {}
    }
}

/// The card's parts, built per status.
struct Card {
    chip: (PillTone, String),
    title: String,
    body: String,
    facts: Vec<(String, String)>,
    snippet: Option<&'static str>,
    buttons: Vec<Button>,
    checked: bool,
    candidates: bool,
}

/// A card button and what it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Check(&'static str),
    UseOne,
    Choose(&'static str),
    PortForward,
    Proxy,
    CopyRule,
    BackToAuto,
    UseExternal,
}

fn card(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    theme: &Theme,
    zone: ClockZone,
    current: &ContextMetrics,
    actions: &mut Vec<Action>,
) {
    let v = &current.view;
    let built = build(&current.name, v, zone);
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if v.checking {
                    pill(ui, p, PillTone::Idle, "Checking");
                } else {
                    pill(ui, p, built.chip.0, &built.chip.1);
                }
                ui.label(
                    RichText::new(&built.title)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
            });
            if !built.body.is_empty() {
                ui.label(RichText::new(&built.body).color(p.ink_2));
            }
            if let Some(snippet) = built.snippet {
                Frame::new()
                    .fill(p.sheet_2)
                    .corner_radius(CornerRadius::same(theme.radii.m))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.label(RichText::new(snippet).monospace().size(12.0).color(p.ink));
                    });
            }
            facts(ui, theme, &built.facts);
            if built.candidates || screen.choosing {
                candidates(screen, ui, theme, current, actions);
            }
            if built.checked
                && let Some(at) = v.checked_at
            {
                ui.label(
                    RichText::new(format!("Checked {}.", format_hms(at, zone)))
                        .size(12.0)
                        .color(p.ink_3),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for button in &built.buttons {
                    press(screen, ui, theme, current, *button, actions);
                }
            });
        });
}

fn facts(ui: &mut Ui, theme: &Theme, facts: &[(String, String)]) {
    if facts.is_empty() {
        return;
    }
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for (name, value) in facts {
                ui.label(RichText::new(name).size(12.0).color(theme.palette.ink_3));
                ui.add(
                    egui::Label::new(RichText::new(value).size(12.5).color(theme.palette.ink))
                        .wrap(),
                );
                ui.end_row();
            }
        });
}

/// The candidates as radio rows; none is chosen until the user picks one.
fn candidates(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    theme: &Theme,
    current: &ContextMetrics,
    actions: &mut Vec<Action>,
) {
    let list: &[PrometheusCandidate] = &current.view.candidates;
    for (index, c) in list.iter().enumerate() {
        let label = format!(
            "{}/{} port {} ({})",
            c.namespace,
            c.service,
            c.port,
            flavour_name(c.flavour)
        );
        if ui
            .radio(
                screen.picking == Some(index),
                RichText::new(label).color(theme.palette.ink),
            )
            .clicked()
        {
            screen.picking = Some(index);
        }
    }
    let chosen = screen.picking.and_then(|i| list.get(i));
    let off = chosen.is_none().then_some("Pick a source first");
    if widgets::button(ui, theme, "Use selected", None, Tone::Primary, off).clicked()
        && let Some(candidate) = chosen
    {
        actions.push(Action::MetricsUse(current.id.clone(), candidate.clone()));
        screen.picking = None;
        screen.choosing = false;
    }
}

fn press(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    theme: &Theme,
    current: &ContextMetrics,
    button: Button,
    actions: &mut Vec<Action>,
) {
    let v = &current.view;
    let id = current.id.clone();
    let busy = v.checking.then_some(CHECKING);
    match button {
        Button::Check(label) => {
            if widgets::button(ui, theme, label, None, Tone::Plain, busy).clicked() {
                actions.push(Action::MetricsCheck(id));
            }
        }
        Button::UseOne => {
            if widgets::button(ui, theme, "Use this source", None, Tone::Primary, busy).clicked()
                && let Some(candidate) = v.candidates.first()
            {
                actions.push(Action::MetricsUse(id, candidate.clone()));
            }
        }
        Button::Choose(label) => {
            let off = if v.candidates.is_empty() {
                Some(NOTHING_TO_CHOOSE)
            } else {
                busy
            };
            if widgets::button(ui, theme, label, None, Tone::Plain, off).clicked() {
                screen.choosing = !screen.choosing;
            }
        }
        Button::PortForward => {
            if widgets::button(
                ui,
                theme,
                "Use port-forward instead",
                None,
                Tone::Primary,
                busy,
            )
            .clicked()
            {
                actions.push(Action::MetricsPortForward(id));
            }
        }
        Button::Proxy => {
            if widgets::button(
                ui,
                theme,
                "Try the API server proxy again",
                None,
                Tone::Plain,
                busy,
            )
            .clicked()
            {
                actions.push(Action::MetricsProxy(id));
            }
        }
        Button::CopyRule => {
            if widgets::button(ui, theme, "Copy the rule", None, Tone::Plain, None).clicked() {
                ui.ctx().copy_text(PROXY_RULE.to_owned());
            }
        }
        Button::UseExternal => {
            if widgets::button(ui, theme, "Use an External URL", None, Tone::Plain, None).clicked()
            {
                screen.external.open(id.as_str());
            }
        }
        Button::BackToAuto => {
            let response = widgets::button(ui, theme, "Change", None, Tone::Plain, busy)
                .on_hover_text("Back to Auto: KubeCortex AI looks again and asks you to confirm.");
            if response.clicked() {
                actions.push(Action::MetricsSource(id, MetricsSource::Auto));
            }
        }
    }
}

/// The transport's words for a fact row.
fn transport_words(view: &MetricsSourceView, zone: ClockZone) -> String {
    via_words(view, zone)
}

fn port_forward_fact(access: PortForwardAccess, namespace: &str) -> Option<(String, String)> {
    let text = match access {
        PortForwardAccess::Allowed => format!(
            "Connects through the node's kubelet instead, so it does not need the service proxy. \
             Needs pods/portforward in {namespace}: you have it (SelfSubjectAccessReview)."
        ),
        PortForwardAccess::Denied => format!(
            "Would connect through the node's kubelet instead, but needs pods/portforward in \
             {namespace}, which your account does not have (SelfSubjectAccessReview)."
        ),
        PortForwardAccess::NotChecked => return None,
    };
    Some(("Port-forward".to_owned(), text))
}

/// The card for `view`'s status. Every word is from the view's fields or fixed text.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per status, each with its own words"
)]
fn build(context: &str, view: &MetricsSourceView, zone: ClockZone) -> Card {
    let svc = view
        .endpoint
        .as_ref()
        .map_or_else(|| "the Service".to_owned(), service_words);
    let namespace = view
        .endpoint
        .as_ref()
        .map_or_else(|| "its namespace".to_owned(), |e| e.namespace.clone());
    let base = |tone: PillTone, chip: &str, title: String| Card {
        chip: (tone, chip.to_owned()),
        title,
        body: String::new(),
        facts: Vec::new(),
        snippet: None,
        buttons: Vec::new(),
        checked: true,
        candidates: false,
    };
    let service_fact = || ("Service".to_owned(), svc.clone());
    match &view.status {
        MetricsSourceStatus::NotChecked => match &view.discover_error {
            Some(error) => Card {
                body: format!(
                    "Listing Services failed: {error}. This is not \"none found\": KubeCortex AI could \
                     not look."
                ),
                buttons: vec![Button::Check("Check again")],
                ..base(
                    PillTone::Bad,
                    "Couldn't look",
                    format!("KubeCortex AI could not look for Prometheus in {context}"),
                )
            },
            None => Card {
                body: "It looks the first time you open a metrics screen on this context (a pod's \
                       Metrics tab). Opening the context does not check. Looking lists Services \
                       in the namespaces you can read; nothing is sent outside the cluster."
                    .to_owned(),
                buttons: vec![Button::Check("Check now")],
                checked: false,
                ..base(
                    PillTone::Idle,
                    "Not checked",
                    format!("KubeCortex AI has not looked for Prometheus in {context} yet"),
                )
            },
        },
        MetricsSourceStatus::Detected { candidates } => match candidates.as_slice() {
            [one] => Card {
                body: format!(
                    "{}/{} port {} ({}). KubeCortex AI reads history only from a source you confirm.",
                    one.namespace,
                    one.service,
                    one.port,
                    flavour_name(one.flavour)
                ),
                buttons: vec![Button::UseOne, Button::Choose("Choose another Service")],
                ..base(
                    PillTone::Ok,
                    "Found one",
                    "One possible source found. Use it?".to_owned(),
                )
            },
            several => Card {
                body: format!(
                    "They may be the same Prometheus under two Services, or different ones. Pick \
                     the one that scrapes {context}."
                ),
                candidates: true,
                ..base(
                    PillTone::Warn,
                    "Pick one",
                    format!(
                        "{} possible sources found. KubeCortex AI does not choose between them",
                        several.len()
                    ),
                )
            },
        },
        MetricsSourceStatus::Configured(_) => Card {
            body: format!(
                "{context} uses {svc}, {}, because you chose it. KubeCortex AI has not asked it anything \
                 since: it checks the first time a metrics screen is opened on this context, or \
                 when you check now.",
                transport_words(view, zone)
            ),
            facts: vec![
                service_fact(),
                ("Transport".to_owned(), transport_words(view, zone)),
                ("Set".to_owned(), "by you".to_owned()),
            ],
            buttons: vec![Button::Check("Check now"), Button::BackToAuto],
            checked: false,
            ..base(
                PillTone::Idle,
                "Not checked yet",
                "Set by you, not checked yet".to_owned(),
            )
        },
        MetricsSourceStatus::Reachable { flavour, version } => {
            let port_forward = view
                .endpoint
                .as_ref()
                .is_some_and(|e| e.transport == MetricsTransport::PortForward);
            let mut facts = vec![
                service_fact(),
                ("Transport".to_owned(), transport_words(view, zone)),
            ];
            if let Some(forwarded) = &view.forwarded {
                facts.push((
                    "Forwarded pod".to_owned(),
                    match &forwarded.replaced {
                        Some(replaced) => format!(
                            "Reconnected on its own at {}: {} restarted, so KubeCortex AI moved to {}, a \
                         ready pod behind the same Service. The transport did not change.",
                            format_hms(replaced.at, zone),
                            replaced.previous,
                            forwarded.pod
                        ),
                        None => forwarded.pod.clone(),
                    },
                ));
            }
            facts.push((
                "Flavour".to_owned(),
                format!("{} (from /api/v1/status/buildinfo)", flavour_name(*flavour)),
            ));
            facts.extend(exporter_rows(view));
            Card {
                facts,
                buttons: if port_forward {
                    vec![Button::Proxy, Button::Check("Check again")]
                } else {
                    vec![Button::Check("Check again"), Button::BackToAuto]
                },
                ..base(
                    PillTone::Ok,
                    "Reachable",
                    match version {
                        Some(v) => format!("{} {v}", flavour_name(*flavour)),
                        None => format!("{}, version not reported", flavour_name(*flavour)),
                    },
                )
            }
        }
        MetricsSourceStatus::ControlPlaneCannotReach {
            detail,
            port_forward,
        } => {
            let mut facts = vec![service_fact(), ("Reported".to_owned(), detail.clone())];
            facts.extend(port_forward_fact(*port_forward, &namespace));
            if *port_forward == PortForwardAccess::NotChecked {
                facts.push((
                    "Port-forward".to_owned(),
                    format!("Needs pods/portforward in {namespace}; whether you have it was not checked."),
                ));
            }
            let mut buttons = Vec::new();
            if *port_forward == PortForwardAccess::Allowed {
                buttons.push(Button::PortForward);
            }
            buttons.push(Button::Check("Check again"));
            Card {
                body: "The cluster's control plane can't reach the Prometheus pod's network. This \
                       is common with Calico or custom networking on EKS, or a security group \
                       that blocks the port. Your permissions are fine and Prometheus may be \
                       running; the connection from the control plane to the pod is what fails."
                    .to_owned(),
                facts,
                buttons,
                ..base(
                    PillTone::Bad,
                    "Can't reach the pod",
                    "The API server can't reach Prometheus through the service proxy".to_owned(),
                )
            }
        }
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds,
            port_forward,
        } => {
            let mut facts = vec![
                service_fact(),
                (
                    "Waited".to_owned(),
                    format!("{seconds} s, no reply from the API server or from Prometheus"),
                ),
            ];
            facts.push((
                "Port-forward".to_owned(),
                match port_forward {
                    PortForwardAccess::Allowed => format!(
                        "Connects through the node's kubelet instead of the control plane, so it \
                         works when the control plane is the problem. Needs pods/portforward in \
                         {namespace}: you have it (SelfSubjectAccessReview)."
                    ),
                    PortForwardAccess::Denied => format!(
                        "Would connect through the node's kubelet instead, but needs \
                         pods/portforward in {namespace}, which your account does not have \
                         (SelfSubjectAccessReview)."
                    ),
                    PortForwardAccess::NotChecked => format!(
                        "Needs pods/portforward in {namespace}; whether you have it was not \
                         checked."
                    ),
                },
            ));
            let mut buttons = Vec::new();
            if *port_forward == PortForwardAccess::Allowed {
                buttons.push(Button::PortForward);
            }
            buttons.push(Button::Check("Check again"));
            Card {
                body: format!(
                    "KubeCortex AI asked {svc} through the API server's service proxy and had no answer \
                     within {seconds} s, KubeCortex AI's limit for one query. The API server had not \
                     said why by then. Two causes are common: the control plane can't reach the \
                     Prometheus pod (Calico or custom networking on EKS, or a security group \
                     that blocks the port), or Prometheus is slow to answer."
                ),
                facts,
                buttons,
                ..base(
                    PillTone::Bad,
                    "No answer",
                    format!("No answer through the API server proxy in {seconds} s"),
                )
            }
        }
        MetricsSourceStatus::ProxyForbidden {
            detail,
            port_forward,
        } => {
            let mut buttons = Vec::new();
            if *port_forward == PortForwardAccess::Allowed {
                buttons.push(Button::PortForward);
            }
            buttons.extend([Button::CopyRule, Button::Check("Check again")]);
            Card {
                body: format!(
                    "This is a permission, not a network problem. The API server answered 403 for \
                     get services/proxy on {svc} ({detail}). A cluster admin can grant it with a \
                     Role in {namespace}:"
                ),
                snippet: Some(PROXY_RULE),
                facts: port_forward_fact(*port_forward, &namespace)
                    .into_iter()
                    .collect(),
                buttons,
                ..base(
                    PillTone::Bad,
                    "No permission",
                    format!("Your account may not use the service proxy in {namespace}"),
                )
            }
        }
        MetricsSourceStatus::BackendAuthRefused { status } => Card {
            body: format!(
                "The request got through the API server to {svc}, but the proxy in front of \
                 Prometheus answered {status}. The API server proxy does not pass your \
                 credentials on, so it sees an anonymous request. If the Service has a plain \
                 port (often 9090, web), pick that one. Or use External URL, which can send a token."
            ),
            buttons: vec![
                Button::Choose("Pick another port"),
                Button::Check("Check again"),
            ],
            ..base(
                PillTone::Bad,
                "Refused by an auth proxy",
                "Prometheus is behind an auth proxy that refused the request".to_owned(),
            )
        },
        MetricsSourceStatus::Unreachable { cause, detail } => match cause {
            UnreachableCause::NotPrometheus => Card {
                body: format!(
                    "{svc} answered GET /api/v1/status/buildinfo, but not with the Prometheus \
                     API ({detail}). The Service or the port is wrong."
                ),
                buttons: vec![
                    Button::Choose("Change Service or port"),
                    Button::Check("Check again"),
                ],
                ..base(
                    PillTone::Bad,
                    "Not Prometheus",
                    "Something answered, but it is not Prometheus".to_owned(),
                )
            },
            UnreachableCause::NoEndpoints => Card {
                body: format!(
                    "The API server answered: {detail}. This is not a network or permission \
                     problem; history comes back when the pod is ready."
                ),
                buttons: vec![Button::Check("Check again")],
                ..base(
                    PillTone::Bad,
                    "Not running",
                    "Prometheus is not running behind the Service".to_owned(),
                )
            },
            UnreachableCause::ServiceNotFound => Card {
                body: format!("{svc}: {detail}."),
                buttons: vec![
                    Button::Choose("Choose a Service"),
                    Button::Check("Check again"),
                ],
                ..base(
                    PillTone::Bad,
                    "Service not found",
                    "The Service does not exist".to_owned(),
                )
            },
            UnreachableCause::Other => Card {
                body: format!("{svc} could not be asked: {detail}."),
                buttons: vec![Button::Check("Check again")],
                ..base(
                    PillTone::Bad,
                    "Unreachable",
                    "Prometheus could not be asked".to_owned(),
                )
            },
        },
        MetricsSourceStatus::ExportersMissing { which } => {
            let flavour = view
                .endpoint
                .as_ref()
                .map_or("Prometheus", |e| flavour_name(e.flavour));
            let mut facts = vec![
                service_fact(),
                ("Transport".to_owned(), transport_words(view, zone)),
            ];
            facts.extend(exporter_rows(view));
            Card {
                body: exporters_body(which),
                facts,
                buttons: vec![Button::Check("Check again")],
                ..base(
                    PillTone::Warn,
                    "Some data missing",
                    format!("{flavour} is reachable, but not everything is scraped"),
                )
            }
        }
        MetricsSourceStatus::NoneFound => Card {
            body: format!(
                "{NONE_MATCHED} Charts stay empty and say so; metrics-server figures are not \
                 affected."
            ),
            buttons: vec![Button::Check("Check again"), Button::UseExternal],
            ..base(
                PillTone::Warn,
                "None found",
                format!("KubeCortex AI looked and found no Prometheus in {context}"),
            )
        },
        MetricsSourceStatus::ExternalFailed(_) => Card {
            body:
                "The External URL for this context could not be used. Open Settings > Context to \
                   see why and to test it again."
                    .to_owned(),
            buttons: vec![Button::Check("Check again"), Button::UseExternal],
            ..base(
                PillTone::Bad,
                "External URL failed",
                format!("The External URL for {context} could not be used"),
            )
        },
        MetricsSourceStatus::Off => Card {
            body: "No Prometheus is looked for or queried on this context. Pod charts say so and \
                   link here. Figures from metrics-server (\"now\" CPU and memory) are not \
                   affected."
                .to_owned(),
            checked: false,
            ..base(
                PillTone::Idle,
                "Off",
                format!("Metrics source is off for {context}"),
            )
        },
    }
}

/// One fact row per exporter the probe asked about.
fn exporter_rows(view: &MetricsSourceView) -> Vec<(String, String)> {
    view.exporters
        .iter()
        .map(|e| {
            let state = if e.scraped {
                format!("Scraped: {}", e.metric)
            } else if let Some(count) = e.unplaced {
                format!(
                    "Scraped, but not usable: {} has {count} series and none says which node it \
                     is about",
                    e.metric
                )
            } else {
                format!("Not scraped: {} has no series", e.metric)
            };
            (e.exporter.label().to_owned(), state)
        })
        .collect()
}
