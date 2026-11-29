//! Placeholder while the screens are written.
use super::{OpsFeed, Out, Sub};
use crate::shell::ContentCtx;
use egui::Ui;
/// KEDA.
pub(super) fn keda(_ui: &mut Ui, _ctx: &mut ContentCtx<'_>, _sub: &mut Sub, _feed: &OpsFeed<'_>, _out: &mut Vec<Out>) {}
/// VPA.
pub(super) fn vpa(_ui: &mut Ui, _ctx: &mut ContentCtx<'_>, _sub: &mut Sub, _feed: &OpsFeed<'_>, _out: &mut Vec<Out>) {}
/// Karpenter.
pub(super) fn karpenter(_ui: &mut Ui, _ctx: &mut ContentCtx<'_>, _sub: &mut Sub, _feed: &OpsFeed<'_>, _out: &mut Vec<Out>) {}
