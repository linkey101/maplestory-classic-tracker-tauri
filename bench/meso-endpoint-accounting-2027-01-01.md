# Meso endpoint accounting — 2027-01-01

Structural fix for the v1.0.16 phantom-meso incident. No version
bump; this lands in the next release.

## The incident

Bruno, verbatim: "it shouldnt be saying I picked up 905229 mesos
when It sees I only have 452292 mesos in my inventory".

His live v1.0.16 diagnostics log shows the cascade:

1. A garbage panel read of **228** against a confirmed ~450,786
   balance confirmed "after repeat sightings". 228 is not a
   leading-digit miss of 450,786 (450,786 mod 10^k is
   6/86/786/50,786), so the v1.0.16 refusal did not cover it, and
   the tiered path confirmed it because deterministic garbage
   repeats identically.
2. The −450,558 delta was booked as a "spend", re-baselining the
   tracker to 228.
3. Reads flip-flopped 228 → 10,001 → 228, each accepted on one
   exact-grade sighting against the poisoned baseline.
4. When the true 451,029 landed, the +450,801 delta credited,
   and the feed cap's sustain-release released ~448k more
   (picked_up 455,796 → 903,915 in 4 s): against a poisoned
   baseline, the true balance looks like a sustained fortune.
5. Session ends at picked_up **905,229** vs balance **452,292**,
   feed_total **779**.

Root cause, structurally: picked_up was a sum of credited deltas.
Every guard decided individual deltas; nothing ever checked the
total against the two numbers that bound it — the balance at
session start and the balance now.

## The invariant

At every moment:

```
picked_up <= (current confirmed balance − session start balance)
             + total confirmed spends
```

and the authoritative picked_up IS that figure:

```
picked_up = max(0, current_balance − start_balance + confirmed_spends)
```

Every meso picked up either still sits in the balance or was
verifiably spent. There is no other source of truth, so there is
nothing else to credit from. Deltas are never credited; they are
only ever reconciled.

## Design

### MesoLedger (rewritten, pickup.rs)

- **start_balance**: set by the session's first confirmed
  reading. Because feed pickups can land before that reading,
  it anchors as the implied session-start balance
  (`first_reading − feed_total`, floored at 0): pre-anchor feed
  was already inside the first reading. Mid-session
  re-anchoring does not exist outside the spend/shop machinery
  below, and none of it is silent (every path emits a
  discrepancy record or a rate correction).
- **settled**: the latest confirmed balance. It moves on EVERY
  confirmed reading, including drops — a pending spend is
  already implicit in the settled balance, so the derived
  figure is continuous across a spend's confirmation.
- **derived()** = `max(0, settled − start_balance +
  confirmed_spends)`.
- **total(feed_total)** = derived + the feed's provisional lead
  since the last settle (`feed_total − feed_at_settle`, floored
  at 0). Between readings the feed may lead the display; the
  moment a confirmed reading lands, the total reconciles TO the
  derived figure — downward included. That downward step is the
  ceiling binding, and `AnchorOutcome.ceiling_bound` reports it.
- **Rates** derive from the same figure: the engine's rate
  window receives `rate_correction = total_after − total_before`
  at each anchor, exactly as before, but the totals are now
  endpoint figures.

### Confirmed spends (pending-spend episodes)

A balance decrease opens a **pending spend** instead of booking
anything:

- It confirms only when the lower balance **sustains**: at least
  3 readings in the dropped region spanning at least 5 s.
- The confirmed amount is **feed-implied**, the same measure the
  shop path always used: `(balance_before + feed_since) −
  lowest_reading`. The derived figure does not move at
  confirmation; the spend total absorbs the drop.
- If the balance **returns** to the settled region first, the
  episode was a misread: no spend, no credit, baseline restored.
  A large episode's return is audited as the ± pair
  (spend_window), exactly like the old phantom-pair audit.
- **Shop/trade context** (an excluded reading during the
  episode) confirms the spend at the next reading — the faster
  path. A shop-window anchor with no episode pending keeps the
  old behaviour: spends confirm at once (feed-implied), and a
  balance increase across a shop window is a sale, which shifts
  start_balance instead of crediting pickups.
- A **rise that reverses** inside the 60 s reversal window
  settles back spend-free: a phantom elevation's fall is not a
  spend (booking it would keep the phantom in the derived
  figure forever). An overshoot below the rise's origin settles
  at the origin and pends from there.
- **Wild drops** (swing beyond ~50% of the settled balance)
  pend as wild and confirm ONLY through shop context. Sustain
  alone never confirms them, at any length.

### Tracker guards (MesoInventoryTracker)

- **Wild-swing refusal (new)**: a candidate whose swing from
  the confirmed balance is at least 10,000 AND beyond half the
  balance is refused outright on BOTH the exact and tiered
  paths — no repeat-sighting confirmation, ever — unless a
  shop/trade window is pending, in which case it takes the
  suspect sustain path (8 sightings spanning 20 s). This closes
  the exact path's wild-INCREASE hole as well as the drop side
  that admitted 228. The v1.0.16 leading-digit-miss refusal is
  unchanged and checked first.
- **Flip-flop mark (new)**: two DIFFERENT wild suspects against
  the same confirmed balance mark the panel unreadable
  (`panel_unreadable()`). The mark clears when a
  history-consistent read returns (the confirmed balance itself
  or anything inside the wild envelope). The engine's note
  names the state while it lasts.
- Ordinary candidates keep the existing tiers untouched.

## Fate of the old mechanisms

| Mechanism | Fate |
|---|---|
| Delta crediting (feed-capped) | **Abolished.** Deltas are never credited. picked_up is the derived endpoint figure; the feed only leads provisionally between readings. |
| Sustain-release of held credits | **Abolished.** There is no held credit and no release path. A confirmed jump settles into the derived figure at once; a phantom jump is prevented by the tracker's wild refusal and undone spend-free by the rise-reversal rule. |
| Reversal guard / reversal watch | **Replaced.** The ledger's ReversalWatch is gone. Its job is done by (a) pending-spend episodes (a drop that returns is a misread, never a spend) and (b) the rise-reversal rule (a rise that returns inside 60 s settles back spend-free). The tracker's own reversal re-baseline inside its accept logic is unchanged. |
| Feed cap (FEED_CREDIT_MARGIN) | **Demoted.** No longer a crediting cap. The constant remains only as the classifier for "feed-implausible" (large) drops in discrepancy reporting. |
| Leading-digit-miss refusal | **Kept**, verbatim. |
| Exact-grade single-sighting | **Kept** for history-consistent reads; wild shapes now delegate to the guarded path on both directions. |

## Fixtures

New incident replay
(`live::tests::meso_garbage_storm_never_exceeds_the_endpoint_ceiling`):
the exact v1.0.16 sequence — start 450,786; feed +200; 228 ×16
across both paths (all refused, note says "wildly out of line");
10,001 then 228 (flip-flop mark set, note says "flip-flopping");
panel-not-found stretch with feed to 382; true 451,029 lands and
picked_up reconciles DOWN 382 → **243** with the note "held at
the inventory-supported total"; small gains to 452,292 with
feed_total 779. Ends at picked_up **1,506** =
452,292 − 450,786, confirmed spends **0**, no discrepancy with
|delta| > 1,000 ever logged. The old code ended this sequence
at 905,229.

Kept intent, same numbers:

- **964-credit Bruno sequence** (ledger unit): 2,026 → 2,940 →
  2,900 → 2,950 still ends at 964. Under endpoint accounting the
  40-meso dip pends and the return inside the window confirms
  it as a spend (implied 2,940 − 2,900), which is what makes
  the derived figure reach 964.
- **Phantom-400k pair** (ledger unit + engine fixture):
  unchanged. No credit; the pair audits as ±400,000
  spend_window; totals stay at the feed-driven 168/210.
- **455,999 spend scenario** (engine fixture): picked_up
  monotonic 0 → 1,036 → 1,559 through the spend, ends honest at
  2,656, gained ends 1,097. One honest change: the fixture now
  drives two extra sustain readings (t=8, t=11) after the drop,
  because under endpoint accounting a spend CONFIRMS on sustain
  (here: feed-implied 16,652 at the 5 s span), not on the drop
  sighting. picked_up does not move at confirmation — the point
  of the design.

Re-derived expectations (old numbers were delta-accumulation
artefacts):

- **Feed-implausible jump** (was: held at feed+2,500, then
  sustain-released to 400,000): now settles to the endpoints'
  400,000 at once. The interim "held" total no longer exists;
  phantom-jump protection moved to the tracker refusal and the
  rise-reversal rule, where it cannot be poisoned by a bad
  baseline.
- **Held credit cancelled by reversal** (was: interim total
  2,668 forever): now the rise-reversal test — the elevation
  shows 400,000 while it stands, and the fall back inside the
  window returns the total to the endpoints' figure (0 over
  start) with **no spend recorded**. The old test's permanent
  2,668 was feed+cap residue of a jump the endpoints refuted.
- **Reversal watch expires** (was: expired pair takes the
  capped delta path, total 2,668): now the drop pends, never
  sustains (one sighting), and the return resolves it as a
  misread episode; total stays 168, spends 0.
- **Exact-grade tracker test tail** (was: a >50% drop "still
  confirms on the repeat sighting"): re-derived — the wild drop
  is refused on every repeat on both paths, and confirms only
  via a shop window plus the suspect sustain (8 sightings /
  20 s), re-baselining without touching gained.

New unit coverage: wild refusal + flip-flop at tracker level;
pending-spend sustain/confirm continuity; wild drop needing
shop context at ledger level; ceiling bind on feed overshoot
(`ceiling_bound` + rate correction −4,000 on a 5,000 feed lead
against a 1,000 endpoint gain).

## Accepted trade-off (the deadlock corner)

A genuine balance drop beyond ~50% with NO shop/trade window —
dropping a huge meso pile on the ground, or handing mesos over
outside a trade — is indistinguishable from the incident's
garbage. It now can never confirm at either level until a
shop/trade context intervenes or readings return to a
history-consistent value; until then picked_up stays at the old
balance's derived figure and the note keeps naming the refusal.
This is deliberate: that shape is exactly how 905,229 happened,
and a stuck total is recoverable (one shop visit unsticks it),
while a phantom total was not.

## meso_note additions

- Accepted + ceiling bound: "…; held at the
  inventory-supported total".
- Wild refusal: "rejected: {v} is wildly out of line with the
  confirmed balance {last} — repeat sightings alone cannot
  confirm it".
- Flip-flop: "rejected: panel readings are flip-flopping
  between incompatible values — waiting for a consistent read".
- Post-shop suspects keep the "awaiting sustained repeats"
  wording.

## Verification

- tracker-core cargo test: **146 passing** (126 lib + 6 phase5
  + 5 phase6 + 9 proof), 0 failed.
- npm test: **262/262**. npm run check: clean. npm run stress:
  ok (286 checks, no failures).
- Corpus replay gate (v1 + v2-wgc): **accepted-wrong 0**;
  MESOS exact 10/10 (wgc) and 1/1 (legacy), same accept/reject
  profile as before the round.
- No shell (src-tauri) changes were needed: the shell only
  reads `meso_picked_up()`, `gained()` and `last`, whose
  meanings the invariant now guarantees.
