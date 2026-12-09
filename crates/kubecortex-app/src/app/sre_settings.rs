//! Settings > SRE agent's side of the running app (Wave 34, slice C): what the pane shows, what
//! its controls do, and the Test run, polled each frame (rule D1: it is a ticket on the background
//! runtime). Turning the agent on also starts the MCP server when it is off, so Send to AI has an
//! outbox; turning it off leaves the server running (the toast says so).

use crate::app::{Contexts, Running};
use crate::screens::settings::Pane;
use crate::screens::settings::sre_pane::{SreData, SreSet, TestLook, WatchRow};
use crate::screens::settings::sre_words::McpLook;
use crate::screens::sre::words;
use kubecortex_api::sre::TriageError;
use kubecortex_api::sre::triage::service::TestReport;
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{McpIndicator, TriagePreset};
use std::time::{Duration, SystemTime};

/// A Test's answer, or `Err(())` when the run was lost.
type TestAnswer = Result<Result<TestReport, TriageError>, ()>;

/// What the app keeps for the pane between frames.
#[derive(Default)]
pub(in crate::app) struct SreSettingsJobs {
    /// The Test run going on.
    test: Option<Ticket<Result<TestReport, TriageError>>>,
    /// The last Test's answer, and when it came; `Err(())` when the run was lost.
    result: Option<(SystemTime, TestAnswer)>,
    /// Why turning the agent on did not start the MCP server.
    note: Option<String>,
    /// The presets found on `PATH`, looked up once when the pane opens (each lookup reads every
    /// `PATH` directory, so not every frame).
    presets: Option<Vec<TriagePreset>>,
}

impl Running {
    /// What Settings > SRE agent shows this frame, or `None` while another pane is open.
    pub(in crate::app) fn sre_settings_data(&self) -> Option<SreData> {
        let open = self
            .w7
            .settings
            .as_ref()
            .is_some_and(|s| s.pane() == Pane::SreAgent);
        open.then(|| self.sre_pane_data())
    }

    fn sre_pane_data(&self) -> SreData {
        let status = self.api.sre_status();
        let triage = self.api.sre_triage_status();
        let listening = matches!(self.api.mcp_indicator(), McpIndicator::Listening { .. });
        let jobs = &self.w5.sre_settings;
        let test = if jobs.test.is_some() {
            Some(TestLook::Running)
        } else {
            jobs.result.as_ref().map(|(at, r)| match r {
                Ok(r) => TestLook::Done(*at, r.clone()),
                Err(()) => TestLook::Lost,
            })
        };
        let mut contexts: Vec<WatchRow> = match &self.contexts {
            Contexts::Loaded(list) => list
                .iter()
                .map(|c| WatchRow {
                    id: c.id.clone(),
                    protected: self.protected.contains(&c.id),
                    listed: true,
                })
                .collect(),
            Contexts::Loading(_) | Contexts::Failed(_) => Vec::new(),
        };
        for id in &status.watched {
            if !contexts.iter().any(|c| &c.id == id) {
                contexts.push(WatchRow {
                    id: id.clone(),
                    protected: self.protected.contains(id),
                    listed: false,
                });
            }
        }
        SreData {
            line: words::status_line(&status, &triage, self.zone),
            status,
            presets: jobs
                .presets
                .clone()
                .unwrap_or_else(|| self.api.sre_triage_presets()),
            thresholds: self.api.sre_thresholds(),
            mutes: self.api.sre_mutes(),
            test,
            note: jobs.note.clone(),
            mcp: McpLook {
                listening,
                can_run: Api::mcp_transport().is_ok(),
                by_agent: self.ai.mcp_started_by_agent.filter(|_| listening),
            },
            contexts,
        }
    }

    /// Carries out what the pane asked for.
    pub(in crate::app) fn apply_sre_set(&mut self, set: SreSet) {
        let now = self.clock.now();
        match set {
            SreSet::On(on) => self.sre_turn(on, now),
            SreSet::Watch(context, on) => self.api.sre_set_watched(&context, on),
            SreSet::Preset(preset) => {
                self.write(|s| s.sre_triage.preset = Some(preset));
                // The last Test was of another command.
                self.w5.sre_settings.result = None;
            }
            SreSet::Model(model) => {
                self.write(|s| s.sre_triage.model = (!model.is_empty()).then_some(model));
                self.w5.sre_settings.result = None;
            }
            SreSet::Custom(command) => {
                self.write(|s| {
                    if !command.is_empty() {
                        s.sre_triage.preset = Some(TriagePreset::Custom);
                    }
                    s.sre_triage.custom_command = command;
                });
                self.w5.sre_settings.result = None;
            }
            SreSet::Auto(on) => self.api.sre_set_triage_auto(on),
            SreSet::RunsPerHour(n) => self.write(|s| s.sre_triage.runs_per_hour = n),
            SreSet::Test => {
                let jobs = &mut self.w5.sre_settings;
                if jobs.test.is_none() {
                    jobs.result = None;
                    jobs.test = Some(self.api.sre_test_triage_command());
                }
            }
            SreSet::Unmute(rule) => {
                let text = if self.api.sre_unmute(&rule) {
                    "Mute rule removed: this detector reports there again"
                } else {
                    "That mute rule was already gone"
                };
                self.confirm.toast(text.to_owned(), now);
            }
        }
    }

    /// On also starts the MCP server when it is off (and this platform can run it); Off leaves
    /// the server running.
    fn sre_turn(&mut self, on: bool, now: SystemTime) {
        self.api.sre_set_on(on);
        self.w5.sre_settings.note = None;
        let listening = matches!(self.api.mcp_indicator(), McpIndicator::Listening { .. });
        if !on {
            let text = if listening {
                "SRE agent off: nothing is watched; the MCP server keeps running until you stop it"
            } else {
                "SRE agent off: nothing is watched"
            };
            self.confirm.toast(text.to_owned(), now);
            return;
        }
        if listening || Api::mcp_transport().is_err() {
            self.confirm.toast("SRE agent on".to_owned(), now);
            return;
        }
        match self.start_mcp_for_agent(now) {
            Ok(_) => self.confirm.toast(
                "SRE agent on; the MCP server started with it, so Send to AI has an outbox"
                    .to_owned(),
                now,
            ),
            Err(reason) => {
                self.w5.sre_settings.note = Some(format!(
                    "The MCP server did not start: {reason}. The agent is on; Send to AI tries again when you send."
                ));
            }
        }
    }

    /// Looks the presets up when the pane opens and forgets them when it closes; checks the Test
    /// run's ticket.
    pub(in crate::app) fn sre_settings_poll(&mut self, ctx: &egui::Context) {
        let open = self
            .w7
            .settings
            .as_ref()
            .is_some_and(|s| s.pane() == Pane::SreAgent);
        let jobs = &mut self.w5.sre_settings;
        match (open, jobs.presets.is_some()) {
            (true, false) => jobs.presets = Some(self.api.sre_triage_presets()),
            (false, true) => jobs.presets = None,
            (true, true) | (false, false) => {}
        }
        let Some(ticket) = jobs.test.as_mut() else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            TicketPoll::Ready(result) => {
                jobs.test = None;
                jobs.result = Some((self.clock.now(), Ok(result)));
                ctx.request_repaint();
            }
            TicketPoll::Lost => {
                jobs.test = None;
                jobs.result = Some((self.clock.now(), Err(())));
            }
        }
    }

    /// Opens Settings > AI tools > SRE agent (the issues list's Settings, the Off card, the
    /// triage line and Why it matters).
    pub(in crate::app) fn open_sre_settings(&mut self) {
        self.open_settings();
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.set_pane(Pane::SreAgent);
        }
    }
}
