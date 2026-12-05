//! The twin's tick: what runs by itself. It holds the data, a clock and a repaint hook and
//! **nothing that can reach a model** (rule D6, by construction: there is no provider field to
//! call). Detectors (task A8) will be evaluated here over rows the engine already holds.

use super::data::{TwinData, locked};
use crate::backend::Repaint;
use kubecortex_core::{Clock, TwinRun};
use std::sync::{Arc, Mutex};

/// One evaluation of the detectors. Cheap to clone; owned by the runner.
#[derive(Clone)]
pub struct TwinTick {
    data: Arc<Mutex<TwinData>>,
    clock: Arc<dyn Clock>,
    repaint: Repaint,
}

impl std::fmt::Debug for TwinTick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwinTick").finish_non_exhaustive()
    }
}

impl TwinTick {
    pub(crate) fn new(data: Arc<Mutex<TwinData>>, clock: Arc<dyn Clock>, repaint: Repaint) -> Self {
        Self {
            data,
            clock,
            repaint,
        }
    }

    /// Runs the detectors once. Does nothing unless the twin is running (a paused or not started
    /// twin watches, detects and investigates nothing). Step 0 has no detectors: it records the
    /// time of the run, and the fixture seed supplies the findings. Returns whether it ran.
    pub fn run(&self) -> bool {
        let mut data = locked(&self.data);
        match data.run {
            TwinRun::Running => {
                data.last_ran = Some(self.clock.now());
                drop(data);
                (self.repaint)();
                true
            }
            TwinRun::NotStarted | TwinRun::Paused => false,
        }
    }
}
