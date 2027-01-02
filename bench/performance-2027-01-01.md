# Performance round + legacy capture removal — Jan 1, 2027

Bruno on v1.0.13: "the values are updating slowly." No version
bump, push, tag, or publish in this round; the changes land in
the next release.

## Before numbers (bench: corpus/v2-wgc, 12 frames, this VM)

Per-stage means (standalone calls): to_gray 1.99 ms,
anchor(full) 151.13 ms, exp 5.97 ms, badge 2.16 ms,
panel 561.15 ms, feed(NoOcr) ~0 ms.

Full poll, fresh engine: 738.01 ms mean.
Full poll, one engine, repeated frame: first 760.76 ms,
steady 326.66 ms (max 903.50) → busy fraction at poll_ms=300
was 108.9%: the loop could never keep up. On top of that the
shell slept poll_ms AFTER the work, so the true cadence was
300 ms + work, and the preview floored at 1500 ms + work.

## What changed

1. Instrumentation: PollOutcome.timings (anchor/exp/feed/
   panel/total ms, panel_ran) measured inside
   poll_with_pipeline; the shell session worker adds
   capture_ms and writes a "timings" object into the
   throttled reader-diagnostics.jsonl poll entries.
2. Deadline loops: session + preview workers sleep only
   the remainder of poll_ms from the iteration start
   (sleep_remainder in shell live.rs).
3. Preview floor removed: preview_poll_ms returns the
   configured value (already clamped: 300 ms min).
4. Anchor caching: anchor::verify_anchor (local NCC search
   ±6 px at the cached scale, same 0.75 accept bar); the
   engine verifies the cached anchor per poll and runs the
   full multi-scale search in the same poll on a miss or a
   frame-size change.
5. Panel change gate: mesopanel::read_mesos_located returns
   the located amount box (accepted or located-and-rejected;
   the pre-locate shop exclusion and not-found return no
   box). The engine digests the box's exact pixels (FNV-1a)
   and re-presents the last result while they are unchanged;
   any pixel change runs the full read that same tick.
   EXP and feed were already ROI hash-gated (verified).
6. Legacy capture REMOVED (Bruno's addition): capture.rs
   rewritten — WGC (wgc::capture_latest) is the only
   capture method for live, preview, recorder, and the
   strip-reader fallback (a reader fallback over WGC
   frames). PrintWindow/BitBlt FFI, the CaptureBackend
   selection, and the capture_backend_get/set commands are
   deleted; the Settings Backend dropdown is gone (Capture
   keeps Record frames + status); config normalize drops
   the capture_backend key so a saved "legacy" loads
   harmlessly as WGC and is never re-persisted. Recorder
   folders keep the -wgc suffix (the only kind now);
   historical folders untouched.
   Root cause of the "config says legacy" symptom, for the
   record: capture_backend_set DID write "wgc", but the
   frontend's in-memory config snapshot never learned the
   new value, so the next frontend config_save rewrote the
   file with its stale snapshot (no key → Rust default
   "legacy"). Moot now: there is no choice to persist.

## After numbers (same bench, same VM)

Per-stage steady means (from PollOutcome.timings): anchor
6.22 ms, exp 1.98 ms, feed 0.15 ms. Panel stage ran on
84/276 steady polls (the 4 s clock): 77 change-gated,
7 full reads, 5.07 ms mean when ran (was ~561 ms per run,
amortized ~187 ms per poll).

Full poll, one engine, repeated frame: steady 12.04 ms
(max 49.69) → zero-sleep rate 83.1 polls/s; busy fraction
at poll_ms=300: 4.0% of one core, inside the ≤5% budget.
Cold/first poll unchanged (~727-753 ms: CNN load + full
anchor + full panel locate, once per session start).

Effective cadence at poll_ms=300 is now a true 300 ms
(3.33 polls/s) in session and preview alike, with ~96% of
the interval idle.

Caveat: absolute ms are this Linux VM's CPU, not BrunoPC's;
the ratios and the budget fraction are the deliverable.
Capture itself is shell-side (WGC) and not in the core
bench; the legacy removal's perf effect is that the slow
PrintWindow path can no longer be active at all.

## Gates

- Replay gate (corpus v1 + v2-wgc): accepted-wrong = 0,
  same accept/reject profile as before the round.
- tracker-core cargo test: 125/125 (incl. new
  verify_anchor and panel-gate coverage via existing
  suites).
- npm test 244/244 (recorder pins rewritten for the
  removal), npm run check clean, npm run stress ok.
- Shell crate cannot compile on this VM: shell files
  verified by rustfmt parse + TS source pins; the new
  config.rs unit test (capture_backend dropped) runs in
  CI on the next release build. wgc::stop_session is now
  uncalled (was only called by the deleted backend
  switch); harmless dead code, no deny(warnings).
