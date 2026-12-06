//! What the Helm releases screen reads about the selected release, and what it asks of the app
//! (rules A4, A5, D4, D7).
//!
//! - Reads: the release's history and notes, its newest revision against the one before, and why
//!   write actions are off (`Api::helm_block`). They are asked again when the selection or its
//!   revision changes, when the list was read again, and on F5 or Check again. A read for
//!   another release is dropped at once; the screen also checks the revision before it draws any
//!   of it, so a slow answer is never shown as current.
//! - Requests: Refresh and Check again re-read at once; rollback, uninstall and the values
//!   reveal open the shared confirmation, which binds the run to the revision (rule A5).
//! - Ends: a values reveal that finished is held only if the context, scope and screen are still
//!   the ones it was asked in; a run Helm answered becomes the screen's banner, and the list and
//!   the reads are taken again so what is shown is what Helm now has.

use super::super::Running;
use super::super::helm_values::HelmValues;
use super::super::wave4::Read;
use crate::confirm::{HelmEnd, HelmKind};
use crate::dock::Dock;
use crate::screens::{HelmDetailFeed, HelmRequest};
use crate::shell::Screen;
use egui::Context;
use kubecortex_api::Api;
use kubecortex_core::{HelmBlock, QueryResult, ReleaseDetail, ReleaseDiff, ReleaseRef};
use std::time::Duration;

/// What the reads were asked for. A change in any part asks again.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    release: ReleaseRef,
    revision: i64,
    /// How many list reads had answered: the list was read again, so these are too.
    list_answers: u64,
    /// Bumped by F5 and Check again.
    nonce: u64,
}

/// The reads for the selected release.
#[derive(Default)]
pub(in crate::app) struct HelmReads {
    key: Option<Key>,
    nonce: u64,
    detail: Read<QueryResult<ReleaseDetail>>,
    diff: Read<QueryResult<ReleaseDiff>>,
    /// The two revisions the diff was asked for.
    diff_range: Option<(i64, i64)>,
    block: Read<Option<HelmBlock>>,
}

impl HelmReads {
    /// Asks every read again on the next frame (F5, Check again).
    pub(in crate::app) fn reread(&mut self) {
        self.nonce = self.nonce.wrapping_add(1);
    }

    fn reset(&mut self) {
        *self = Self {
            nonce: self.nonce,
            ..Self::default()
        };
    }

    /// Opens, drops and polls the reads to match `selection` (the release and revision on screen,
    /// `None` when Helm releases is not shown).
    pub(in crate::app) fn sync(
        &mut self,
        api: &Api,
        egui: &Context,
        selection: Option<(ReleaseRef, i64)>,
        list_answers: u64,
    ) {
        let Some((release, revision)) = selection else {
            self.reset();
            return;
        };
        if self.key.as_ref().is_some_and(|k| k.release != release) {
            // Nothing read for the old release is shown for the new one.
            self.reset();
        }
        let key = Key {
            release: release.clone(),
            revision,
            list_answers,
            nonce: self.nonce,
        };
        if self.key.as_ref() != Some(&key) {
            self.detail.ticket = Some(api.release_detail(&release));
            self.block.ticket = Some(api.helm_block(&release.context, Some(&release)));
            self.diff_range = None;
            self.key = Some(key);
        }
        let lost = [self.detail.poll(), self.diff.poll(), self.block.poll()];
        if lost.contains(&true) {
            // A read that never answered is asked again next frame.
            self.key = None;
        }
        self.start_diff(api, &release, revision);
        if self.detail.ticket.is_some() || self.diff.ticket.is_some() || self.block.ticket.is_some()
        {
            egui.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Asks for the diff once the history says which revision is the one before.
    fn start_diff(&mut self, api: &Api, release: &ReleaseRef, revision: i64) {
        let Some(QueryResult::Value(detail)) = &self.detail.result else {
            return;
        };
        if detail.value.row.revision != revision {
            return;
        }
        let range = detail
            .value
            .previous_revision()
            .map(|from| (from, revision));
        if range == self.diff_range {
            return;
        }
        self.diff_range = range;
        if let Some((from, to)) = range {
            self.diff.ticket = Some(api.release_diff(release, from, to));
        } else {
            self.diff.ticket = None;
            self.diff.result = None;
        }
    }

    /// The feed for the frame: `None` while no release is selected.
    pub(in crate::app) fn feed<'a>(&'a self, values: &'a HelmValues) -> Option<HelmDetailFeed<'a>> {
        let key = self.key.as_ref()?;
        Some(HelmDetailFeed {
            release: &key.release,
            detail: self.detail.result.as_ref(),
            diff: self.diff.result.as_ref(),
            block: self.block.result.as_ref(),
            hidden_again: values
                .gone()
                .filter(|(release, _)| **release == key.release)
                .map(|(_, revision)| revision),
        })
    }
}

impl Running {
    /// Carries out what the Helm releases screen asked. `true` when something changed.
    pub(in crate::app) fn helm_request(&mut self, request: HelmRequest) -> bool {
        let scope = self.scope.clone();
        match request {
            HelmRequest::Refresh | HelmRequest::CheckAgain => {
                self.reread_helm();
                true
            }
            HelmRequest::Rollback { release, to } => {
                let kind = HelmKind::Rollback { to };
                self.confirm.request_helm(&self.api, release, kind, scope)
            }
            HelmRequest::Uninstall { release } => {
                let kind = HelmKind::Uninstall;
                self.confirm.request_helm(&self.api, release, kind, scope)
            }
            HelmRequest::RevealValues { release, revision } => {
                let kind = HelmKind::Values { revision };
                self.confirm.request_helm(&self.api, release, kind, scope)
            }
            HelmRequest::HideValues => {
                self.w6.values.hide();
                true
            }
        }
    }

    /// Reads the list and the selected release again at once.
    pub(in crate::app) fn reread_helm(&mut self) {
        self.w6.refresh(self.clock.now());
        self.w6.helm.reread();
    }

    /// The start-of-frame Helm step: how the dialog ended, and F5.
    pub(in crate::app) fn helm_step(&mut self, ui: &egui::Ui) {
        let on_helm = matches!(self.shell.current().screen(), Screen::Helm);
        match self.confirm.take_helm_end() {
            Some(HelmEnd::Values { revealed, scope }) => {
                let context = revealed.release().context.clone();
                if on_helm && self.current.as_ref() == Some(&context) && scope == self.scope {
                    self.w6.values.hold(revealed, context, scope);
                }
            }
            Some(HelmEnd::Ran(ran)) => {
                self.screens.helm_ran(&ran);
                self.reread_helm();
            }
            Some(HelmEnd::Dismissed) | None => {}
        }
        let ctx = ui.ctx();
        let keyboard_is_elsewhere = self.confirm.is_open()
            || self.palette.is_open()
            || self.keymap_open
            || self.w5.edit.is_some()
            || self.w24.modal()
            || self.picker_visible()
            || (self.w5.dock.is_open() && Dock::has_keyboard(ctx));
        if on_helm
            && !keyboard_is_elsewhere
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5))
        {
            self.reread_helm();
        }
    }
}
