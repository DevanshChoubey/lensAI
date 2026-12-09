//! What a Metrics tab says when history cannot be asked: one state per source status, shared
//! by the pod, node, workload and claim tabs (Wave 16, Wave 17).

use super::MetricsEvent;
use super::words::{NONE_MATCHED, service_words, settings_link};
use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::settings::widgets::{self, Tone};
use crate::shell::{ClockZone, format_hms};
use crate::theme::Theme;
use egui::Ui;
use kubecortex_core::{
    ContextId, MetricsSourceStatus, MetricsSourceView, PortForwardAccess, UnreachableCause,
};

/// Who a source state is drawn for.
pub(crate) struct SourceInput<'a> {
    /// The theme.
    pub(crate) theme: &'a Theme,
    /// The zone times are shown in.
    pub(crate) zone: ClockZone,
    /// The context's name as shown.
    pub(crate) context_name: &'a str,
    /// The context.
    pub(crate) context: &'a ContextId,
    /// "this pod", "this node", "checkout-api".
    pub(crate) subject: &'a str,
}

/// What the tab says when history cannot be asked: one state per source status.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per source status, each with its own words and buttons"
)]
pub(crate) fn source_state(
    ui: &mut Ui,
    input: &SourceInput<'_>,
    source: &MetricsSourceView,
    now_known: bool,
    events: &mut Vec<MetricsEvent>,
) {
    let theme = input.theme;
    let c = input.context_name;
    let zone = input.zone;
    let context: &ContextId = input.context;
    let checked = source.checked_at.map_or_else(String::new, |at| {
        format!(" Checked {}.", format_hms(at, zone))
    });
    let namespace = source
        .endpoint
        .as_ref()
        .map_or_else(|| "its namespace".to_owned(), |e| e.namespace.clone());
    let svc = source
        .endpoint
        .as_ref()
        .map_or_else(|| "the Service".to_owned(), service_words);
    let mut link = |ui: &mut Ui, label: &str| {
        if settings_link(ui, theme, label) {
            events.push(MetricsEvent::Settings(context.clone()));
        }
    };
    let mut use_port_forward = false;
    let mut use_candidate = None;
    match &source.status {
        MetricsSourceStatus::NotChecked => match &source.discover_error {
            Some(error) => notice(
                ui,
                theme,
                NoticeTone::Bad,
                &format!("Can't look for Prometheus in {c}"),
                &format!(
                    "Listing Services failed: {error}. This is not \"none found\": KubeCortex AI could \
                     not look."
                ),
                |ui| link(ui, "Metrics source settings"),
            ),
            None => notice(
                ui,
                theme,
                NoticeTone::Info,
                &format!("Looking for Prometheus in {c}"),
                "This is the first metrics screen opened on this context, so KubeCortex AI is listing \
                 Services to find one. Nothing is drawn until it answers.",
                |_| {},
            ),
        },
        MetricsSourceStatus::Configured(endpoint) => notice(
            ui,
            theme,
            NoticeTone::Info,
            &format!("Checking {}", service_words(endpoint)),
            "You set this source; this is the first metrics screen opened on the context since, \
             so KubeCortex AI is asking it now. Nothing is drawn until it answers.",
            |_| {},
        ),
        MetricsSourceStatus::Detected { candidates } => match candidates.as_slice() {
            [one] => notice(
                ui,
                theme,
                NoticeTone::Info,
                &format!("Found one Prometheus. Use it for {c}?"),
                &format!(
                    "{}/{} port {}. KubeCortex AI draws history only from a source you confirm.",
                    one.namespace, one.service, one.port
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        if widgets::button(ui, theme, "Use it", None, Tone::Primary, None).clicked()
                        {
                            use_candidate = Some(one.clone());
                        }
                        link(ui, "Open in settings");
                    });
                },
            ),
            several => notice(
                ui,
                theme,
                NoticeTone::Warn,
                &format!("{} possible Prometheus sources in {c}", several.len()),
                "KubeCortex AI does not choose between them. Pick one in settings; charts are drawn \
                 after that.",
                |ui| link(ui, "Choose a source"),
            ),
        },
        MetricsSourceStatus::NoneFound => {
            if now_known {
                notice(
                    ui,
                    theme,
                    NoticeTone::Info,
                    &format!("No history for {}", input.subject),
                    &format!(
                        "{c} has metrics-server only. It keeps the latest sample, not a history, \
                         so the figures above are all there is. Charts need a Prometheus source \
                         for this context; none was found.{checked}"
                    ),
                    |ui| link(ui, "Metrics source settings"),
                );
            } else {
                notice(
                    ui,
                    theme,
                    NoticeTone::Info,
                    &format!("No Prometheus found in {c}"),
                    &format!("{NONE_MATCHED}{checked}"),
                    |ui| link(ui, "Set a source in settings"),
                );
            }
        }
        MetricsSourceStatus::ExternalFailed(failure) => notice(
            ui,
            theme,
            NoticeTone::Bad,
            &format!("Can't read history from the External URL for {c}"),
            &format!(
                "{}. Nothing else was tried; this is not \"no data\".",
                failure.title(false)
            ),
            |ui| link(ui, "Metrics source settings"),
        ),
        MetricsSourceStatus::Off => notice(
            ui,
            theme,
            NoticeTone::Info,
            &format!("Metrics source is off for {c}"),
            "No Prometheus is queried on this context. The \"now\" figures above come from \
             metrics-server and are not affected.",
            |ui| link(ui, "Metrics source settings"),
        ),
        MetricsSourceStatus::ProxyForbidden { port_forward, .. } => {
            let allowed = *port_forward == PortForwardAccess::Allowed;
            let body = if allowed {
                format!(
                    "Your account may not use services/proxy in {namespace} (the API server \
                     answered 403). You may use pods/portforward there, which does not need the \
                     proxy."
                )
            } else {
                format!(
                    "Your account may not use services/proxy in {namespace} (the API server \
                     answered 403). A cluster admin can grant it."
                )
            };
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history: no permission",
                &body,
                |ui| {
                    ui.horizontal(|ui| {
                        if allowed
                            && widgets::button(
                                ui,
                                theme,
                                "Use port-forward instead",
                                None,
                                Tone::Primary,
                                None,
                            )
                            .clicked()
                        {
                            use_port_forward = true;
                        }
                        link(ui, "See the rule in settings");
                    });
                },
            );
        }
        MetricsSourceStatus::ControlPlaneCannotReach {
            detail,
            port_forward,
        } => {
            let tail = match port_forward {
                PortForwardAccess::Allowed => {
                    "Port-forward goes through the node instead.".to_owned()
                }
                PortForwardAccess::Denied => format!(
                    "Port-forward would go through the node, but your account may not use \
                     pods/portforward in {namespace}."
                ),
                PortForwardAccess::NotChecked => {
                    "Whether port-forward is allowed was not checked.".to_owned()
                }
            };
            let allowed = *port_forward == PortForwardAccess::Allowed;
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history: the control plane can't reach Prometheus",
                &format!(
                    "The API server proxy could not reach the Prometheus pod ({detail}). Common \
                     with Calico or custom networking on EKS. {tail}"
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        if allowed
                            && widgets::button(
                                ui,
                                theme,
                                "Use port-forward instead",
                                None,
                                Tone::Primary,
                                None,
                            )
                            .clicked()
                        {
                            use_port_forward = true;
                        }
                        link(ui, "Details in settings");
                    });
                },
            );
        }
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds,
            port_forward,
        } => {
            let tail = match port_forward {
                PortForwardAccess::Allowed => {
                    "Port-forward goes through the node instead.".to_owned()
                }
                PortForwardAccess::Denied => format!(
                    "Port-forward would go through the node, but your account may not use \
                     pods/portforward in {namespace}."
                ),
                PortForwardAccess::NotChecked => {
                    "Whether port-forward is allowed was not checked.".to_owned()
                }
            };
            let allowed = *port_forward == PortForwardAccess::Allowed;
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history: no answer through the API server proxy",
                &format!(
                    "No answer from Prometheus through the API server proxy within {seconds} s. \
                     The control plane may not reach the pod (common with Calico or custom \
                     networking on EKS), or Prometheus is slow. {tail}"
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        if allowed
                            && widgets::button(
                                ui,
                                theme,
                                "Use port-forward instead",
                                None,
                                Tone::Primary,
                                None,
                            )
                            .clicked()
                        {
                            use_port_forward = true;
                        }
                        link(ui, "Details in settings");
                    });
                },
            );
        }
        MetricsSourceStatus::BackendAuthRefused { status } => notice(
            ui,
            theme,
            NoticeTone::Bad,
            "Can't read history: refused by an auth proxy",
            &format!(
                "An auth proxy in front of Prometheus answered {status}. The API server proxy \
                 does not pass your credentials on."
            ),
            |ui| link(ui, "Pick another port in settings"),
        ),
        MetricsSourceStatus::Unreachable { cause, detail } => {
            let (title, body, label) = match cause {
                UnreachableCause::NotPrometheus => (
                    "Can't read history: that port is not Prometheus",
                    format!("{svc} answered, but not with the Prometheus API ({detail})."),
                    "Change Service or port",
                ),
                UnreachableCause::NoEndpoints => (
                    "Can't read history: Prometheus is not running",
                    format!("The Service has no ready endpoints ({detail})."),
                    "Metrics source settings",
                ),
                UnreachableCause::ServiceNotFound => (
                    "Can't read history: the Service does not exist",
                    format!("{detail}."),
                    "Change Service",
                ),
                UnreachableCause::Other => (
                    "Can't read history",
                    format!("{svc} could not be asked: {detail}."),
                    "Metrics source settings",
                ),
            };
            notice(ui, theme, NoticeTone::Bad, title, &body, |ui| {
                link(ui, label);
            });
        }
        // Reachable and ExportersMissing draw charts; the tab does not come here for them
        // unless the view has no endpoint, which the API never sends with those states.
        MetricsSourceStatus::Reachable { .. } | MetricsSourceStatus::ExportersMissing { .. } => {
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history",
                "The source answered, but no Service is recorded for it. Check it again in \
                 settings.",
                |ui| link(ui, "Metrics source settings"),
            );
        }
    }
    if use_port_forward {
        events.push(MetricsEvent::UsePortForward(context.clone()));
    }
    if let Some(candidate) = use_candidate {
        events.push(MetricsEvent::UseCandidate {
            context: context.clone(),
            candidate,
        });
    }
}
