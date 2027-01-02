# Phantom meso regression — v1.0.15 exact-grade path (Jan 1, 2027)

## The incident (Bruno live, v1.0.15)

Confirmed balance 447,335, feed total 168, picked up 210.
The finder's segmentation dropped the leading '4' and read
47,335 — exact-grade (the grade measures the digits found,
not the digit missed; 47,335 is well-formed thousands
grammar). Diagnostics: "accepted 47335 on one exact-grade
sighting"; the ledger logged delta −400,000 as a spend
(spend_window: true); 23 s later the true 447,335 landed
and the +400,000 was credited as a pickup: meso_picked_up
400,210, inventory_gained 400,871.

## Why the drop-size guard did not stop it (code, not guess)

`update_exact`'s guard actually worked: for last=447,335,
value=47,335, `last - value (400,000) <= last / 2 (223,667)`
is false, so single-sighting confirmation was REFUSED. (By
construction it always is for a miss: a stripped leading
digit exceeds the remainder, so a miss always drops more
than half the balance.)

The hole was the fallback. On refusal, `update_exact`
delegated to the tiered `update()`, whose bar for a
digit-length change is 3 sightings. The panel runs every
poll since the latency round, and a segmentation miss is
deterministic — the finder produced the identical 47,335
on every poll — so the tiers confirmed it within seconds.
Two further defects compounded it:

- `accept()` moved the baseline down with the "spend", so
  the return read became a +400,000 inventory GAIN.
- The diagnostics note printed "on one exact-grade
  sighting" for any accepted exact read, mislabelling the
  tiered acceptance and sending diagnosis to the wrong
  layer first.

## The three layers of the fix (all in tracker-core)

1. **Tracker guard** (`pickup::MesoInventoryTracker`):
   - `is_leading_digit_miss(candidate, confirmed)`:
     candidate == confirmed mod 10^k. Such a candidate is
     refused outright — never fast path, never tiers —
     while it remains a miss of the confirmed balance. The
     one exception is a pending shop/trade re-baseline
     (a real purchase can produce the pattern), and even
     then it must sustain: ≥ 8 sightings spanning ≥ 20 s
     (`route_guarded`, accept kind `Suspect`).
   - A bare digit-count drop (no miss signature) is never
     single-sighting confirmable in `update_exact`; it
     delegates to the tiers as before.
   - `accept()` re-baselines the return half of a reversal
     pair (recent ≥ 10,000 drop restored within 60 s), so
     `gained()` cannot credit a drop-and-return.
   - The tracker now records HOW each read resolved
     (`MesoAcceptKind`), and `meso_note` reports it
     truthfully; a refused miss reads "rejected: looks
     like a missed leading digit of 447335".

2. **Ledger guards** (`pickup::MesoLedger`, now
   time-aware; the engine calls `on_anchor` on every
   accepted reading, not only on changes):
   - Feed-plausibility cap: a positive delta credits at
     once only up to feed_window + 2,500
     (`FEED_CREDIT_MARGIN`). The excess is held
     (`HeldCredit`) and reconciles once the higher balance
     sustains across readings spanning ≥ 5 s; a fall back
     below the jumped-to anchor cancels it first.
   - Reversal-pair watch: a spend-like drop whose
     magnitude is feed-implausible, followed within 60 s
     by a (near-)equal restoring jump that is likewise
     feed-implausible, re-baselines instead of crediting.
     Small pairs (e.g. the 2,940 → 2,900 → 2,950 Bruno
     sequence) never engage it.

3. **Fixtures**: the exact live sequence replayed at
   engine level (`meso_phantom_leading_digit_miss_never_credits`:
   miss never confirms on either path, picked_up pinned at
   210, gained 0, note names the guard, no ±400,000
   discrepancy), plus tracker/ledger unit fixtures for
   each guard and its expiry/control cases. All v1.0.15
   fixtures stay green, including the 455,999 spend
   scenario (single-sighting spend confirmation and
   monotonic picked_up unchanged).

## Corpus evidence for the miss shape

The labelled corpus has no leading-digit-miss frame, so
one was synthesised from a real panel: painting out the
leading '4' of frame-000051's 483,455 panel with the
panel's own background makes the finder read **83,455 as
`MesoRead::Exact`** (finder mean 0.809, weakest digit
0.749, white-box passed) — a miss of 483,455 carrying
full exact-grade evidence. Pinned as a regression test
(`painted_out_leading_digit_reads_exact_grade_miss_and_tracker_refuses`),
which also asserts the tracker refuses that very read
against the confirmed balance.

## Suite results after the fix

- cargo test: 141 passing (121 lib + 6 phase5 + 5 phase6
  + 9 proof), 0 failed. (Was 130; +11 new tests.)
- Corpus replay (replay_gate): WGC MESOS 10/10 exact,
  legacy MESOS 1/1, accepted-wrong total **0**.
  corpus_eval: MESOS new 5/5 exact, accepted-wrong 0.
- npm test 256/256, tsc clean, stress ok (278 checks).

## Notes / accepted trade-offs

- A genuine balance that lands EXACTLY on the miss
  pattern mid-grind (e.g. spending precisely 400,000 with
  no shop window read in between) is refused until the
  balance moves off the pattern (any pickup changes the
  trailing digits) or a shop re-baseline plus sustain
  confirms it. The displayed balance can lag in that one
  corner; picked_up is never wrong because of it.
- `update`/`update_exact`/`on_anchor` gained a `now: f64`
  parameter. Autoscan (one-shot, clock-less) passes 0.0:
  its suspect sightings can never satisfy the sustain
  span on their own.
