# UX recheck: the frozen window (2026-11-30)

## Evidence
- Frozen pid 970142 and the newer instance: main thread (tid == pid) in `ep_poll` at ~0 CPU, other
  threads in futex wait, 14 threads, Vulkan threads present (wgpu Vulkan on native Wayland).
  /proc was gone before this agent could re-read it (owner ran pkill 00:20:19).
- A UI thread doing heavy work (hypothesis 2) would burn CPU; a Mutex stall (3) would show the main
  thread in `futex_wait`, not `ep_poll`. Neither matches. `ep_poll` at 0 CPU means the event loop
  is idle: the app is waiting for an event that does not come (hypotheses 1/4).
- Hypothesis 4 is refuted by reading the code: every backend slot, log, forward and terminal sink
  calls the `Repaint` closure (`lens-api/src/backend.rs`, `logs.rs`, `forward.rs`, `api.rs`), wired
  to `egui::Context::request_repaint` in `main.rs`.
- Hypothesis 2 measured: `perf_tests.rs` draws a synthetic 277-node Topology (budget 100 ms per
  frame, derived from the responsiveness threshold). Result: NOT OBTAINED (the shared machine was saturated by parallel builds; the test compiled-and-ran was never completed). Treat as unrun.
- Hypothesis 1 matches. eframe 0.36.2 (`native/run.rs`): on Wayland `request_redraw` is only
  delivered after the compositor's frame callback; eframe deliberately does not poll. If a callback
  is lost or withheld, input and repaint requests alike are swallowed and the window stays frozen
  with the loop idle in `ep_poll`. Reports of the same pattern (NVIDIA, GNOME, wgpu Vulkan):
  emilk/egui #7561 (hybrid graphics freeze), #3924, PR #8631 (eframe: keep running when Wayland frame
  callbacks stop; not in 0.36.2), apertrust issue 774 (RTX 5060 GNOME, blocked in the driver's
  acquire under FIFO). This machine: RTX 4090, GNOME Wayland. The newer instance recovering later
  fits a late frame callback (window shown again / moved).
- The app uses eframe defaults: wgpu, `AutoVsync` (FIFO), HighPerformance adapter.

## Change
`main.rs`: surface `present_mode: AutoNoVsync` (Mailbox/Immediate) so presenting never waits on the
compositor. The app only repaints on input or data, so idle CPU is unchanged. Test:
`the_surface_does_not_wait_on_the_compositor`.

## Confidence and what remains unverified
- Root cause: the Wayland frame-callback stall (medium-high confidence as the class; not proved,
  no stack from the frozen process). The present-mode change is a mitigation of unknown
  sufficiency: if the callback itself is lost at the winit level, only the upstream fix (PR #8631)
  or a glow/EGL renderer helps. Cannot be verified headless.
- Next time it freezes: before killing, `cat /proc/PID/task/*/wchan`, `/proc/PID/stack` is not
  readable, so run with `RUST_LOG=eframe=trace,egui_wgpu=trace,wgpu=warn` to see "request_redraw"
  with no following paint, and try `WGPU_BACKEND=gl` or `WGPU_POWER_PREF=low` to bisect.
- Fallback options not taken (larger): enable eframe `glow`; patch eframe to the PR #8631 logic.
