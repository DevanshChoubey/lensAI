//! Helpers the app-level tests share: the harness type and the few lookups they all need.

use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::time::Duration;

pub(super) type H = Harness<'static, App>;

pub(super) fn running(h: &mut H) -> &mut Running {
    match &mut h.state_mut().mode {
        Mode::Running(running) => running,
        Mode::Unavailable(_) => panic!("the app is unavailable"),
    }
}

pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

pub(super) fn frames(h: &mut H, n: usize) {
    for _ in 0..n {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}
