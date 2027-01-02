# Meso latency round — Jan 1, 2027

Bruno on v1.0.14: "the mesos counter is still really delayed
compared to the EXP, the exp will update almost immediately,
but the mesos takes minutes." His diagnostics slice (Lv 20
session) showed inventory_mesos frozen at 440,906 for ~7
minutes while feed_mesos climbed 1,036 -> 1,802, a 15,093
spend leaving inventory_gained stuck at -14,831, and
meso_picked_up stepping DOWN 1,559 -> 875 when a reading
finally landed. No version bump, no push.

## What caused the freeze (mechanisms, in order of weight)

1. **The CNN veto at the panel reader.** The panel read
   needed two recognisers to agree; the CNN systematically
   misreads this panel's font ('1' -> '[', one '8' variant
   -> '6'), so it vetoed correct finder reads poll after
   poll. Reader-level corpus proof: before this round the
   panel reader read only 3 of 10 labelled WGC panels
   exactly (7 rejected) while the FINDER read all 10
   correctly (see the evidence dump below).
2. **Two-sighting confirmation x the 4 s panel clock.**
   Every balance change needed two consistent accepted
   sightings, and sightings were attempted at most once
   per 4 s of engine time — with vetoes resetting the
   pending pair, minutes of lag was the arithmetic result.
   Engine-level proof: the replay gate confirmed 0 of 10
   labelled balances.
3. **A change-gate pin (found by the replay gate during
   this round).** The performance round's panel change
   gate trusted a located box forever. On closed-inventory
   frames the finder locates a scenery candidate; that box
   pinned the gate, so when the real panel opened the
   reader never re-located. The gate now trusts a located
   box indefinitely only when it produced a value or
   carries panel-shaped evidence; weak rejected boxes
   expire on the relocate throttle (below).

The two display bugs were separate mechanisms:
- **Negative gained:** `MesoInventoryTracker::gained()` was
  `last - baseline` with a baseline that only moved after
  shop-excluded reads. A plain spend therefore sat in the
  figure forever (-14,831 = 441,168 - 455,999 exactly).
- **The step-down:** the ledger's shop-rebaseline branch
  DISCARDED the window's feed credits. A spend whose window
  contained an excluded read threw away 684 of genuine
  pickups when the post-shop anchor landed (1,559 -> 875).

## The fixes

1. **Exact-grade single-recogniser acceptance**
   (mesopanel.rs). `MesoBox` now carries the finder's
   per-digit evidence (weakest digit score/lead, white-box
   flag). A read is exact-grade when the white-box check
   passed, the grouping grammar is valid (both finder
   passes validate it before a candidate exists), mean
   digit score >= 0.80 and weakest digit >= 0.65. Exact
   reads return `MesoRead::Exact` and skip the CNN
   agreement entirely; weaker reads keep the agreement
   path unchanged. Thresholds measured with
   examples/meso_grade_dump.rs over the whole corpus:
   - true panels: mean 0.819-0.884, weakest digit
     0.725-0.802 (all read correctly by the finder)
   - false candidates on closed-inventory frames
     ("7,000", "90,109", "4,000"): mean 0.661-0.767,
     weakest digit 0.515-0.550
   The bars sit between the two populations on both axes.
   (Min lead does NOT separate: true 0.031 vs false up to
   0.035 — the finder's own 0.02 lead floor stands, and the
   score bars carry the grade.)
2. **Single-sighting tracker confirmation for exact reads**
   (`MesoInventoryTracker::update_exact`): baseline on
   first sighting; any increase creditable; a decrease
   confirms at once when the drop is at most half the
   confirmed balance (the plausible-spend bound — Bruno's
   spend was 3.3%; a lost leading digit is an 80%+ drop and
   still takes the tiered path). Anything failing the
   consistency check falls back to the unchanged tiers.
3. **Panel cadence: every poll** (poll_with_pipeline). The
   4 s clock is gone from the pipeline path (the fallback
   region reader keeps its own). Cost control: the change
   gate re-presents a located box's result while its
   pixels are identical (a changed balance flips the
   digest the same poll), and full locates for the
   no-panel / weak-box cases retry at most once per
   PANEL_RELOCATE_MIN_INTERVAL_SECS (1 s), so an inventory
   opened mid-session is reflected within a second or two.
4. **Spend handling.** Any accepted drop now moves the
   tracker baseline by the same delta (the existing
   post-shop re-baseline rule, generalised), so gained()
   counts gains only; gained() also floors at 0. The
   ledger's re-baseline branch reconciles like a spend
   window: the feed sum stands, only the contaminated
   delta is set aside, rate_correction 0. meso_picked_up
   is monotonic except for the genuine feed over-credit
   correction (a non-negative delta smaller than the feed
   sum), which is unchanged.
5. **meso_note diagnostics.** PollOutcome carries a
   one-line account per poll (accepted on what evidence /
   awaiting a repeat sighting of X (seen Nx) / rejected:
   <reason> / shop window open / no read this poll), and
   the shell writes it into the poll diagnostics entry as
   `meso_note`. The next freeze explains itself in one
   look.

## Fixture (Bruno's exact scenario)

`meso_spend_never_poisons_picked_up_or_gained` (live.rs)
drives the real engine glue: baseline 455,999, feed
+1,036, feed +523 (picked up 1,559), spend reading
440,906, reading 442,003. Asserted after every step:
picked_up never steps down (0 -> 1,036 -> 1,559 -> 1,559
-> 2,656), gained never negative (0 throughout the spend,
1,097 after), every exact reading confirmed on ONE
sighting (before: two sightings minimum, behind a 4 s
clock, behind CNN vetoes — the minutes Bruno saw).
`meso_shop_spend_keeps_feed_credits` covers the shop
variant (the 1,559 -> 875 mechanism). Tracker-level pins:
`inventory_tracker_exact_grade_single_sighting`,
`inventory_tracker_spend_moves_baseline_on_plain_path`,
`meso_ledger_shop_window_keeps_feed_credits`. One
existing assertion changed honestly:
`meso_ledger_reconciles_through_handle_reading` now
expects gained() == 964 (gains only) instead of 924
(net of the spend) — the semantics Bruno asked for.

## Before / after

| Measure | Before | After |
| --- | --- | --- |
| Panel reader exact (corpus_eval, WGC) | 3/10, 7 rejected | 9/10, 1 rejected (the fade frame), 0 wrong |
| Panel reader exact (corpus_eval, v1) | 5/5 | 5/5, 0 wrong |
| Engine-confirmed balances (replay gate, WGC) | 0/10 exact | 10/10 exact, 0 wrong |
| Engine-confirmed (replay gate, legacy) | 0/1 | 1/1, 0 wrong |
| Confirmation latency, balance change | >= 2 sightings x 4 s clock + veto retries (minutes live) | 1 exact sighting at the next poll (~0.3 s at poll_ms 300) |
| Steady poll (perf bench, VM, live 0.3 s steps) | 12.04 ms / 4.0% of one core (panel at 4 s + forever-gate) | 24.05 ms / 8.0% (panel every poll; 261/276 polls change-gated, 15 full reads on the relocate throttle) |

Accepted-wrong is 0 on every gate. The perf delta is the
price of never letting a stale or weak locate pin the
reader; absolute ms are this VM's CPU, not BrunoPC's.

## Suites

cargo test 110 lib + 6 + 5 + 9 (was 105 lib; +5 new),
npm test 256/256, npm run check clean, npm run stress ok.
The shell crate cannot compile on this VM (known gdk-sys
limitation); its one change (the `meso_note` field in the
poll diagnostics JSON) is verified by full rustfmt parse,
and CI proves it at release time.
