//! "Stream ended" never shows before the stream's last lines (rule A2: never partial state shown
//! as current). The race: a frame read the new lines, then read the stream's state in a second
//! read; a line and the end arriving between the two made that frame say "Stream ended" without
//! the last line, which showed a frame later (seen as a flaky CI failure on PR 51).
//!
//! provenance: derived from rule A2 and the logs view's contract (`SCREENS.logs` in
//! `design/mock/index.html`: an ended stream keeps its lines). The write is placed between the two
//! reads with `LogSink::after_next_read`, so the test does not depend on timing. Lines are
//! fictional (rule E7).

use super::tests::{Spy, backend, has, probe, wait_for};
use kubecortex_core::StreamState;
use std::sync::Arc;

#[test]
fn stream_ended_never_shows_without_the_lines_sent_before_the_end() {
    // A stream that stays open until the test writes to it.
    let mut spy = Spy::new(backend(Vec::new()));
    spy.silent = true;
    let sink = Arc::clone(&spy.sink);
    let mut h = probe(spy, 100, &[]);
    wait_for(&mut h, "the stream", |_| sink.lock().unwrap().is_some());
    let sink = sink.lock().unwrap().clone().unwrap();
    sink.line("12:00:01 INFO first line".to_owned());
    wait_for(&mut h, "the first line", |h| has(h, "first line"));

    // The next frame reads "second line"; right after that read, the last line and the end
    // arrive, before anything else of that frame is read.
    let late = sink.clone();
    sink.after_next_read(move || {
        late.line("12:00:03 INFO last line".to_owned());
        late.state(StreamState::Ended);
    });
    sink.line("12:00:02 INFO second line".to_owned());

    for frame in 0..8 {
        h.step();
        if has(&h, "Stream ended") {
            assert!(
                has(&h, "second line") && has(&h, "last line"),
                "frame {frame} says Stream ended without the lines sent before the end"
            );
        }
    }
    assert!(has(&h, "Stream ended"), "the end is shown");
    assert!(has(&h, "last line"), "with the last line");
}
