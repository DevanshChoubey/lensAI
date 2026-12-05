//! The Metrics tab of the pod detail (Wave 16 phase 1, `w16PodMetrics` in the mock): "Now" from
//! metrics-server, then "History" from the context's Prometheus with the range picker and the
//! CPU, memory and restart charts. Detection runs the first time this tab is shown on a context
//! (not when the pod or the context opens). Every state of the source draws its own words; a
//! chart is drawn only from an answer, and an answer that is not a value says so (rule A1).

use super::{DetailView, PodDetailEvent, Read, ReadState};
use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::charts::{self, ChartBody, ChartSpec};
use crate::screens::metrics::MetricsEvent;
use crate::screens::metrics::card::{CardInput, cached_notice, unanswered};
use crate::screens::metrics::loading::{self, Loading};
use crate::screens::metrics::object_charts::{
    Drawn, PairAsk, answer_for, cached_age, one_model, pair_model,
};
use crate::screens::metrics::reread::{self, Rereading};
use crate::screens::metrics::source::{SourceInput, source_state};
use crate::screens::metrics::words::{
    chart_rows, chart_words, exporter_word, figure, gaps_notice, millis_of, now_title,
    partial_notes, range_label, sampled_line_cached, share_source_lines, shared_source_note,
    ticks_for, via_words,
};

/// The charts the pod tab draws, in order; the last two are pairs (rx/tx, read/write).
const DRAWN: [MetricQuery; 5] = [
    MetricQuery::CpuUsage,
    MetricQuery::MemoryWorkingSet,
    MetricQuery::Restarts,
    MetricQuery::NetRx,
    MetricQuery::PodFsRead,
];
use crate::screens::settings::widgets::{self, Item, Tone};
use crate::shell::format_hms;
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use kubecortex_api::{
    Api, LineLabel, PodHistory, StartReason, Started, Ticket, TicketPoll, build_chart,
};
use kubecortex_core::{
    MetricQuery, MetricRange, MetricUnit, MetricsSourceView, ObjectRef, PodDetail, PodUsage,
    PrometheusEndpoint, QueryResult,
};
use std::time::{Duration, SystemTime};

/// The history of one range from one source, as far as it got.
enum History {
    /// Asked, not answered.
    Pending {
        ticket: Ticket<PodHistory>,
        /// When the range query was sent, by the injected clock (the label counts from it).
        since: SystemTime,
        /// What the same question had drawn before it was asked again, kept on screen until the
        /// new answer lands (a read again of the same range, never a new range or source).
        kept: Option<Box<PodHistory>>,
    },
    /// The runtime stopped before it answered. A re-read of the same range keeps what was drawn
    /// before it (`kept`); a first read has nothing to keep.
    Lost {
        /// The answer that was on screen when the re-read was asked.
        kept: Option<Box<PodHistory>>,
    },
    /// The answer.
    Done(PodHistory),
}

/// The tab's state; alive while the detail screen is.
pub(super) struct MetricsTab {
    range: MetricRange,
    now: Option<Read<PodUsage>>,
    /// What the history was asked from, so a new source or range asks again.
    asked: Option<(PrometheusEndpoint, MetricRange)>,
    /// Read again was pressed: ask the same question again, keeping what it drew.
    reread: bool,
    history: Option<History>,
}

impl Default for MetricsTab {
    fn default() -> Self {
        Self {
            range: MetricRange::Hour1,
            now: None,
            asked: None,
            reread: false,
            history: None,
        }
    }
}

/// Everything the tab draws from this frame.
pub(super) struct TabInput<'a> {
    pub(super) view: &'a DetailView<'a>,
    pub(super) api: &'a Api,
    pub(super) target: &'a ObjectRef,
    pub(super) pod: &'a Read<PodDetail>,
    pub(super) context: &'a str,
}

impl MetricsTab {
    /// Draws the tab. The first draw on a context asks for detection and for "now".
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        input: &TabInput<'_>,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let api = input.api;
        let context = &input.target.context;
        if self.now.is_none() {
            api.metrics_open(context);
            self.now = Some(Read::start(api.pod_usage_now(input.target)));
        }
        if let Some(now) = &mut self.now {
            now.poll();
        }
        let source = api.metrics_source(context);
        self.ask_history(api, input.target, &source);
        self.poll_history();
        let waiting = source.checking
            || matches!(self.history, Some(History::Pending { .. }))
            || self.now.as_ref().is_some_and(|n| n.ticket.is_some());
        if waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let theme = &input.view.theme;
        self.now_line(ui, input);
        ui.add_space(14.0);
        let charts = source.can_query();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("History")
                    .font(theme::semibold_font(13.0))
                    .color(theme.palette.ink),
            );
            if charts && let Some(endpoint) = &source.endpoint {
                ui.label(
                    RichText::new(format!(
                        "Source: Prometheus {}/{}, {}",
                        endpoint.namespace,
                        endpoint.service,
                        via_words(&source, input.view.zone)
                    ))
                    .size(12.0)
                    .color(theme.palette.ink_3),
                );
            }
        });
        if charts {
            self.range_picker(ui, theme);
        }
        ui.add_space(8.0);
        if charts {
            self.charts(ui, input, &source, events);
        } else {
            let mut out = Vec::new();
            source_state(
                ui,
                &SourceInput {
                    theme,
                    zone: input.view.zone,
                    context_name: input.context,
                    context,
                    subject: "this pod",
                },
                &source,
                self.now_known(),
                &mut out,
            );
            pod_events(out, events);
        }
    }

    fn now_known(&self) -> bool {
        matches!(
            self.now.as_ref().map(|n| &n.state),
            Some(ReadState::Done(QueryResult::Value(_)))
        )
    }

    fn ask_history(&mut self, api: &Api, target: &ObjectRef, source: &MetricsSourceView) {
        if !source.can_query() {
            return;
        }
        let Some(endpoint) = source.endpoint.clone() else {
            return;
        };
        let key = (endpoint, self.range);
        let same = self.asked.as_ref() == Some(&key);
        if same && !self.reread {
            return;
        }
        // Only the same question asked again keeps what it drew; a new range or source is a new
        // question and shows the skeleton (Wave 18).
        // Only an answer that says when it was read can be kept: the marker names that time.
        let kept = if same {
            self.take_drawn().filter(|h| h.read_at.is_some())
        } else {
            None
        };
        self.reread = false;
        let ticket = api.pod_metrics_history(target, self.range);
        // The label counts from here, where the query is sent.
        let since = api.now();
        self.history = ticket.map(|ticket| History::Pending {
            ticket,
            since,
            kept,
        });
        self.asked = Some(key);
    }

    /// The answer on screen, when there is one (an answer, or one kept through a read again).
    fn take_drawn(&mut self) -> Option<Box<PodHistory>> {
        match self.history.take() {
            Some(History::Done(history)) => Some(Box::new(history)),
            Some(History::Pending { kept, .. } | History::Lost { kept }) => kept,
            None => None,
        }
    }

    fn poll_history(&mut self) {
        if let Some(History::Pending { ticket, .. }) = &mut self.history {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(history) => self.history = Some(History::Done(history)),
                TicketPoll::Lost => {
                    let kept = self.take_drawn();
                    self.history = Some(History::Lost { kept });
                }
            }
        }
    }

    /// "CPU now 205m · Memory now 322 MiB · from metrics-server, sampled 07:59:40".
    fn now_line(&self, ui: &mut Ui, input: &TabInput<'_>) {
        let theme = &input.view.theme;
        let p = &theme.palette;
        // "Now" and what it says share one row (Wave 19, U13).
        let muted = |ui: &mut Ui, text: &str| {
            ui.horizontal_wrapped(|ui| {
                now_title(ui, theme);
                ui.label(RichText::new(text).color(p.ink_3));
            });
        };
        match self.now.as_ref().map(|n| &n.state) {
            None | Some(ReadState::Pending) => muted(ui, "Reading metrics-server"),
            Some(ReadState::Lost) => muted(
                ui,
                "CPU and memory now: not read (the request stopped before it answered).",
            ),
            Some(ReadState::Done(QueryResult::Unsupported { .. })) => muted(
                ui,
                "CPU and memory now: unknown. This cluster has no metrics server \
                 (metrics.k8s.io is not served). History, when drawn, comes from Prometheus and \
                 is never used as a \"now\" figure.",
            ),
            Some(ReadState::Done(QueryResult::Error(error))) => muted(
                ui,
                &format!("CPU and memory now: not read ({}).", error.message),
            ),
            Some(ReadState::Done(QueryResult::Value(snapshot))) => {
                let usage = &snapshot.value;
                let cpu = i64::try_from(usage.cpu_millis).unwrap_or(i64::MAX);
                let memory = i64::try_from(usage.memory_bytes).unwrap_or(i64::MAX);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    now_title(ui, theme);
                    figure(ui, theme, "CPU now", &MetricUnit::Millicores.format(cpu));
                    ui.add_space(16.0);
                    figure(ui, theme, "Memory now", &MetricUnit::Bytes.format(memory));
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new(format!(
                            "from metrics-server, sampled {}",
                            format_hms(usage.at, input.view.zone)
                        ))
                        .size(11.5)
                        .color(p.ink_3),
                    );
                });
            }
        }
    }

    fn range_picker(&mut self, ui: &mut Ui, theme: &Theme) {
        let items: Vec<Item<'_>> = MetricRange::ALL
            .iter()
            .map(|r| Item {
                label: range_label(*r),
                pressed: *r == self.range,
                off: None,
            })
            .collect();
        if let Some(index) = widgets::seg_items(ui, theme, &items, None)
            && let Some(range) = MetricRange::ALL.get(index)
        {
            self.range = *range;
        }
    }

    fn charts(
        &mut self,
        ui: &mut Ui,
        input: &TabInput<'_>,
        source: &MetricsSourceView,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let theme = &input.view.theme;
        match &self.history {
            None => self.loading(ui, input, None),
            Some(History::Pending {
                since, kept: None, ..
            }) => self.loading(ui, input, Some(*since)),
            Some(History::Pending {
                since,
                kept: Some(drawn),
                ..
            }) => {
                // The same range read again: what was drawn stays until the new answer lands,
                // under one marker that says a read is in flight (decision 10).
                let (since, drawn) = (*since, (**drawn).clone());
                if let Some(read_at) = drawn.read_at {
                    reread::marker(
                        ui,
                        &Rereading {
                            theme,
                            zone: input.view.zone,
                            now: input.view.now,
                            read_at,
                            since,
                        },
                    );
                }
                self.answered(ui, input, source, &drawn, true, events);
            }
            Some(History::Lost { kept: Some(drawn) }) => {
                // A lost re-read keeps the charts, which are still true for their time
                // (decision 11).
                let drawn = (**drawn).clone();
                if let Some(read_at) = drawn.read_at
                    && reread::lost(ui, theme, input.view.zone, read_at)
                {
                    input.api.metrics_read_again(&input.target.context);
                    self.reread = true;
                }
                self.answered(ui, input, source, &drawn, true, events);
            }
            Some(History::Lost { kept: None }) => {
                let mut again = false;
                notice(
                    ui,
                    theme,
                    NoticeTone::Bad,
                    "History was not read",
                    "The request stopped before Prometheus answered. Nothing is drawn.",
                    |ui| {
                        again = widgets::button(ui, theme, "Read again", None, Tone::Plain, None)
                            .clicked();
                    },
                );
                if again {
                    self.reread = true;
                }
            }
            Some(History::Done(history)) => {
                let history = history.clone();
                if self.answered(ui, input, source, &history, false, events) {
                    input.api.metrics_read_again(&input.target.context);
                    self.reread = true;
                }
            }
        }
    }

    /// The charts as skeletons: asked, not answered (Wave 18).
    fn loading(&self, ui: &mut Ui, input: &TabInput<'_>, since: Option<SystemTime>) {
        loading::show(
            ui,
            &Loading {
                theme: &input.view.theme,
                zone: input.view.zone,
                now: input.view.now,
                since,
                range: self.range,
                queries: &DRAWN,
                per_row: 3,
            },
        );
    }

    fn spec<'a>(
        &self,
        input: &TabInput<'_>,
        title: &'a str,
        unit_note: &'a str,
        source: String,
        notes: Vec<String>,
    ) -> ChartSpec<'a> {
        ChartSpec {
            title,
            unit_note,
            source,
            notes,
            range_label: range_label(self.range),
            ticks: ticks_for(self.range),
            zone: input.view.zone,
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one pass: the shared line, then each chart with its own"
    )]
    fn answered(
        &self,
        ui: &mut Ui,
        input: &TabInput<'_>,
        source: &MetricsSourceView,
        history: &PodHistory,
        quiet: bool,
        events: &mut Vec<PodDetailEvent>,
    ) -> bool {
        let theme = &input.view.theme;
        let (started, restarts) = match &input.pod.state {
            ReadState::Done(QueryResult::Value(snapshot)) => (
                snapshot.value.row.created.map(millis_of),
                Some(snapshot.value.row.restarts),
            ),
            ReadState::Pending | ReadState::Lost | ReadState::Done(_) => (None, None),
        };
        let started = started.map(|at_millis| Started {
            at_millis,
            reason: StartReason::PodStarted,
        });
        let models = pod_models(history, started);
        let age = cached_age(history.read_at, history.cached, input.view.now);
        // `quiet`: a marker or a notice above says what the read is doing, so no cached notice.
        let again = !quiet
            && age.is_some_and(|age| cached_notice(ui, theme, age, history.range.step_seconds()));
        if let Some(words) = models
            .iter()
            .find_map(|(_, m)| m.as_ref().ok())
            .and_then(|m| gaps_notice(m, ticks_for(self.range), input.view.zone))
        {
            notice(
                ui,
                theme,
                NoticeTone::Warn,
                "Gaps in the data",
                &words,
                |_| {},
            );
            ui.add_space(8.0);
        }
        // The sample line is said once under History; a chart from another source keeps its own
        // (Wave 19, U13).
        let lines: Vec<Option<String>> = models
            .iter()
            .map(|(query, model)| {
                model.as_ref().ok().map(|m| {
                    sampled_line_cached(m, input.view.zone, Some(exporter_word(*query)), age)
                })
            })
            .collect();
        let (shared, own) = share_source_lines(&lines);
        if let Some(shared) = &shared {
            shared_source_note(ui, theme, shared);
        }
        chart_rows(ui, models.len(), 3, |ui, index| {
            let Some((query, model)) = models.get(index) else {
                return;
            };
            let (title, unit_note) = chart_words(*query);
            match model {
                Ok(model) => {
                    let notes = partial_notes(model, ticks_for(self.range), input.view.zone);
                    let line = own.get(index).cloned().unwrap_or_default();
                    let spec = self.spec(input, title, unit_note, line, notes);
                    charts::chart(ui, theme, &spec, &ChartBody::Model(model));
                }
                Err(why) => {
                    let not_zero = match (query, restarts) {
                        (MetricQuery::Restarts, Some(n)) => format!(
                            "This is not zero restarts. The pod's status says {n} restarts now."
                        ),
                        _ => "This is not zero.".to_owned(),
                    };
                    let mut out = Vec::new();
                    unanswered(
                        ui,
                        &CardInput {
                            theme,
                            zone: input.view.zone,
                            context: &input.target.context,
                            source,
                        },
                        *query,
                        why,
                        &not_zero,
                        &mut out,
                    );
                    pod_events(out, events);
                }
            }
        });
        again
    }
}

/// The pod tab's charts from its history: CPU, memory and restarts one query each, then network
/// rx/tx and filesystem read/write as pairs.
fn pod_models(history: &PodHistory, started: Option<Started>) -> Vec<Drawn> {
    let charts = &history.charts;
    let started_millis = started.map(|s| s.at_millis);
    let mut out: Vec<Drawn> = kubecortex_api::POD_CHARTS
        .iter()
        .map(|query| {
            one_model(*query, answer_for(charts, *query), |reply| {
                build_chart(*query, reply, started_millis)
            })
        })
        .collect();
    let ask = |query, prefix| PairAsk {
        query,
        answer: answer_for(charts, query),
        prefix,
        dashed: false,
    };
    out.push(pair_model(
        &ask(MetricQuery::NetRx, "rx"),
        &ask(MetricQuery::NetTx, "tx"),
        LineLabel::Interface,
        started,
        false,
    ));
    out.push(pair_model(
        &ask(MetricQuery::PodFsRead, "read"),
        &ask(MetricQuery::PodFsWrite, "write"),
        LineLabel::Whole,
        started,
        false,
    ));
    out
}

/// The shared tab's events as the pod detail's.
fn pod_events(out: Vec<MetricsEvent>, events: &mut Vec<PodDetailEvent>) {
    for event in out {
        events.push(match event {
            MetricsEvent::Settings(context) => PodDetailEvent::MetricsSettings(context),
            MetricsEvent::UseCandidate { context, candidate } => {
                PodDetailEvent::MetricsUseCandidate { context, candidate }
            }
            MetricsEvent::UsePortForward(context) => PodDetailEvent::MetricsUsePortForward(context),
        });
    }
}
