//! The live engine: poll loop + reading handling, ported from
//! the Python app's `worker_loop`, `_read_*_part` methods and
//! `handle_reading`.
//!
//! Driving model (1.0.2, matching the Python app): the
//! render-and-compare reader is the primary reader and drives
//! the session from the very first poll, exactly as in Python.
//! The template/OCR chain is the fallback for frames the
//! render reader cannot read. Per-read validation (the
//! confirmation gate, candidate agreement, ExpTracker vetoes)
//! is unchanged.
//!
//! History: Phase 5 originally drove the session from the
//! template/OCR chain until a shadow promoter earned promotion
//! (>= 98% agreement over >= 200 looks). On a fresh install
//! (seed templates only) the fallback chain is weak, agreement
//! stayed low, promotion never landed, and the user saw a dead
//! tracker while the engine logged sessions (Bruno, Dec 30,
//! 2026). The promoter is kept as a diagnostics recorder only:
//! it still observes agreement on sampled polls and its stats
//! ride the snapshot/debug output, but it never gates which
//! reading drives the session. The separate shadow mode
//! (shadow.rs) remains available and unchanged.
//!
//! Session mutation happens ONLY from validated reads: EXP
//! comes from the EXP bar through ExpTracker; pickup EXP lines
//! never add session EXP; inventory mesos reconcile through
//! MesoInventoryTracker + the divergence rule. No HP/MP region
//! is ever read. No game input, no process memory.
//!
//! Jan 1, 2027 (Bruno's call, after v1.0.12): session drop
//! tracking, the monster detector, the saved-monster
//! seed/latch and kill accounting were removed. With no
//! detector and no selector there is no honest EXP divisor,
//! so kills went with them. The pickup feed is still read,
//! for MESO lines only — the MesoLedger cross-check is their
//! one remaining consumer; item lines are not parsed on the
//! live paths at all. The Finder and its drop tables are
//! untouched (they never ran through this engine).

use crate::autoscan::{
    meso_region_acceptable, read_exp_image, read_meso_feed_image, render_reading, OcrProvider,
};
use crate::exp_tracker::{BadExpStatusGate, ExpTracker, ExpUpdate, LevelDetector};
use crate::gate::{ConfirmationGate, ExpReading, ReadingPair, ShadowPromoter};
use crate::levelmath::exp_level_sync_candidate;
use crate::ocr_parse::{parse_level_text, parse_meso_text};
use crate::pickup::{
    FrameLineTracker, MesoAcceptKind, MesoDiscrepancy, MesoInventoryTracker, MesoLedger,
    PickupEvent, PickupTotals,
};
use crate::autoscan::MapSessionTracker;
use crate::session::SessionHistory;
use crate::reader::{find_exp_bar, frame_from, frame_hash, meso_scan};
use crate::Frame;
use crate::templates::{learn_digit_templates, template_level_from_strip, template_number_reading, TemplateMap};
use std::collections::{BTreeMap, HashMap, VecDeque};

pub const MIN_POLL_MS: u64 = 300;

/// Consecutive anchor-miss polls before the miss is
/// surfaced on the status line (at the default cadence
/// this is a few seconds: a transient occlusion should not
/// cry wolf, a sustained one must not stay silent).
pub const ANCHOR_MISS_SURFACE: u32 = 5;

/// While no inventory panel is located, full panel locates
/// retry at most this often (seconds of engine time). The
/// panel stage itself runs every poll; this only throttles
/// the expensive whole-frame scan on the no-panel path.
pub const PANEL_RELOCATE_MIN_INTERVAL_SECS: f64 = 1.0;

/// Prefix of the badge cross-check note (handle_reading):
/// the one "level" part error that is pure cross-check
/// noise while EXP is healthy. Shared by the push site and
/// finish_poll's suppression so the two can never drift.
const BADGE_DISAGREE_PREFIX: &str = "badge reads Lv ";

/// Python `clamp_poll_ms`.
pub fn clamp_poll_ms(value: i64) -> u64 {
    let poll = value.clamp(0, 60_000);
    if poll != 0 {
        (poll as u64).max(MIN_POLL_MS)
    } else {
        700
    }
}

fn per_hour_i64(amount: i64, seconds: f64) -> f64 {
    if seconds > 0.0 {
        amount as f64 * 3600.0 / seconds
    } else {
        0.0
    }
}

// ------------------------------------------------------------ RateWindow

/// Rolling totals for the last 5 and 15 minutes (Python
/// `RateWindow`, minus its kills component: kill accounting
/// was removed Jan 1, 2027, so events carry EXP and mesos
/// only).
#[derive(Debug, Default)]
pub struct RateWindow {
    pub events: VecDeque<(f64, f64, f64)>, // (time, exp, meso)
}

impl RateWindow {
    pub fn reset(&mut self) {
        self.events.clear();
    }

    pub fn add(&mut self, now: f64, exp: f64, meso: f64) {
        if exp != 0.0 || meso != 0.0 {
            self.events.push_back((now, exp, meso));
        }
        self.prune(now);
    }

    fn prune(&mut self, now: f64) {
        while let Some(front) = self.events.front() {
            if now - front.0 > 3600.0 {
                self.events.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn totals(&mut self, now: f64, window_seconds: f64) -> (f64, f64) {
        self.prune(now);
        let (mut exp, mut meso) = (0.0, 0.0);
        for (when, e, m) in &self.events {
            if now - when <= window_seconds {
                exp += e;
                meso += m;
            }
        }
        (exp, meso)
    }

    pub fn rates_per_hour(&mut self, now: f64, window_seconds: f64) -> (f64, f64) {
        let (exp, meso) = self.totals(now, window_seconds);
        let span = if let Some(front) = self.events.front() {
            window_seconds.min((now - front.0).max(60.0))
        } else {
            window_seconds
        };
        let per_hour = |v: f64| if span > 0.0 { (v * 3600.0 / span).max(0.0) } else { 0.0 };
        (per_hour(exp), per_hour(meso))
    }
}

// ------------------------------------------------------------ settings

#[derive(Debug, Clone)]
pub struct LiveSettings {
    pub poll_ms: u64,
    pub idle_timeout: f64,
    pub auto_meso: bool,
    pub auto_regions: bool,
    /// Run the diagnostics comparison (fallback chain vs
    /// render reader) on sampled polls. Display path only;
    /// never gates the session (1.0.2).
    pub reader_shadow: bool,
    /// Legacy config key, kept for file compatibility. Before
    /// 1.0.2 it latched the promotion gate; the render reader
    /// now drives from the start, so nothing reads it.
    pub shadow_promoted: bool,
}

impl Default for LiveSettings {
    fn default() -> Self {
        LiveSettings {
            poll_ms: 700,
            idle_timeout: 60.0,
            auto_meso: true,
            auto_regions: true,
            reader_shadow: true,
            shadow_promoted: false,
        }
    }
}

// ------------------------------------------------------------ outcomes

#[derive(Debug, Default, Clone)]
pub struct PollOutcome {
    pub exp_raw: String,
    pub exp_accepted: bool,
    /// Whether THIS poll's EXP reading was confident. Paired
    /// with exp_accepted it keys the badge cross-check
    /// suppression in finish_poll: a confident, accepted EXP
    /// read outranks the badge outright.
    pub exp_confident: bool,
    pub exp_delta: i64,
    pub exp_event: bool,
    pub level_up: bool,
    pub level_changed: bool,
    pub level_corrected: Option<u32>,
    pub death: Option<i64>,
    pub snapback: Option<i64>,
    pub relearn: bool,
    pub bad_exp_warning: bool,
    pub credited_events: Vec<PickupEvent>,
    pub meso_accepted: bool,
    /// One-line account of this poll's inventory-meso read:
    /// accepted (and on what evidence), awaiting a repeat
    /// sighting, or the rejection reason. The shell writes
    /// it into the poll diagnostics entry as `meso_note`
    /// (Jan 1, 2027 meso latency round: a frozen balance
    /// used to take a log investigation to explain; now the
    /// reason rides every heartbeat).
    pub meso_note: String,
    /// Inventory-delta vs feed disagreements reconciled this
    /// poll (MesoLedger); the shell writes them to the
    /// diagnostics log so meso accuracy is auditable.
    pub meso_discrepancies: Vec<MesoDiscrepancy>,
    /// The current reading's own bracket percent (never the
    /// engine's latched state). The diagnostics heartbeat
    /// logs this as `percent`; the state value rides along
    /// separately as `state_percent` so the two can never be
    /// confused again (Jan 1, 2027: the heartbeat showed the
    /// latched 5.0 while the raw strip text read 91-97%).
    pub exp_percent: Option<f64>,
    /// Set when the self-heal re-synced engine state to a
    /// streak of mutually consistent readings: (level, exp,
    /// percent). The transition contributes zero gain; the
    /// shell logs it and persists the corrected level.
    pub state_resync: Option<(u32, i64, f64)>,
    pub map_changed: Option<(Option<String>, String, bool)>,
    /// Legacy promotion edges: never set since 1.0.2 (the
    /// promoter is diagnostics-only; see the module docs).
    /// Kept so the shell's outcome handling stays total.
    pub promoted_now: bool,
    pub demoted: bool,
    pub shadow_slow_off: bool,
    pub templates_learned: usize,
    pub render_ms: f64,
    pub part_errors: Vec<(String, String)>,
    /// Which reader produced this poll's reading: "pipeline"
    /// (the anchor + CNN path) or "fallback" (the retired
    /// region/strip chain, used when the button anchor is not
    /// in frame). The shell logs it on every diagnostics entry
    /// so a silent path switch can never hide (Jan 1, 2027:
    /// the capture-backend switch failed silently for a whole
    /// day because nothing recorded which path was live).
    pub read_path: String,
    /// The anchor's NCC score when the pipeline path ran.
    pub anchor_score: Option<f64>,
    /// Consecutive anchor-miss polls up to and including
    /// this one (0 on a pipeline poll).
    pub anchor_miss_streak: u32,
    /// Per-stage timings for this poll (Jan 1, 2027
    /// performance round): the shell logs them throttled
    /// into reader-diagnostics.jsonl next to the read path,
    /// so a slow stage can never hide behind a vague
    /// "values update slowly" again. On the fallback path
    /// only anchor_ms (the failed lookup) and total_ms are
    /// meaningful; the stage fields stay 0.
    pub timings: PollTimings,
}

/// Per-stage wall times of one pipeline poll, in
/// milliseconds. `panel_ran` distinguishes "the panel stage
/// did not run this poll" (auto-meso off; panel_ms = 0)
/// from a panel stage that genuinely cost ~0 (the change
/// gate re-presented the last read). Since the meso latency
/// round the panel stage runs on EVERY pipeline poll — the
/// change gate and the unlocated-relocate throttle inside
/// it are what keep that cheap.
#[derive(Debug, Default, Clone, Copy)]
pub struct PollTimings {
    pub anchor_ms: f64,
    pub exp_ms: f64,
    pub feed_ms: f64,
    pub panel_ms: f64,
    pub panel_ran: bool,
    pub total_ms: f64,
}

/// Exact pixel digest of a meso amount box (FNV-1a over the
/// box's gray pixels), for the panel change gate. Unlike
/// `frame_hash`'s coarse box average — tuned for feed lines —
/// this flips on ANY pixel change, so a single changed digit
/// always re-runs the full panel read in the same tick. The
/// box is small (~120x14 px), so the exact pass is cheap.
/// None when the box falls outside the frame.
fn panel_box_digest(frame: &Frame, bbox: [i32; 4]) -> Option<u64> {
    let gray = frame.to_gray();
    let crop = gray.crop(bbox[0], bbox[1], bbox[2], bbox[3]);
    if crop.width == 0 || crop.height == 0 {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &p in &crop.px {
        hash ^= p as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some(hash ^ (((crop.width as u64) << 32) | crop.height as u64))
}

// ------------------------------------------------------------ the engine

/// Self-heal streak state (Jan 1, 2027): consecutive
/// trustworthy readings that agree with each other but not
/// with engine state.
#[derive(Debug, Clone, Copy)]
struct HealStreak {
    level: u32,
    last_exp: i64,
    count: u32,
}

pub struct LiveEngine {
    pub settings: LiveSettings,
    pub exp_tracker: ExpTracker,
    pub level_detector: LevelDetector,
    pub confirm_gate: ConfirmationGate,
    pub promoter: ShadowPromoter,
    pub promoted: bool,
    pub line_tracker: FrameLineTracker,
    pub totals: PickupTotals,
    pub meso_tracker: MesoInventoryTracker,
    /// Inventory-delta meso accounting with feed cross-check
    /// (Bruno's design, Dec 31, 2026); the displayed MESOS
    /// PICKED UP total comes from here, not from either
    /// source alone. See pickup::MesoLedger.
    pub meso_ledger: MesoLedger,
    pub map_tracker: MapSessionTracker,
    pub bad_gate: BadExpStatusGate,
    pub rate_window: RateWindow,
    pub history: SessionHistory,
    pub last_activity_at: Option<f64>,
    pub active_seconds: f64,
    // worker state
    poll_count: u64,
    render_failures: u32,
    last_bar_find_at: f64,
    shadow_slow: u32,
    frame_hashes: HashMap<String, u64>,
    last_exp_reading: Option<ExpReading>,
    last_pickup_events: Vec<PickupEvent>,
    last_pickup_raw: String,
    last_meso_reading: (Option<i64>, String, bool),
    candidate_pending: Option<(i64, Option<f64>, f64)>,
    /// Self-heal streak: trustworthy readings consistent
    /// with each other but not with engine state; three in a
    /// row re-sync the state to the readings (Jan 1, 2027).
    heal_streak: Option<HealStreak>,
    /// The wired pipeline reader (Jan 1, 2027): the CNN is
    /// built lazily on the first pipeline poll; a build
    /// failure marks the pipeline unavailable and every poll
    /// takes the fallback path, stated in the outcome.
    pipeline_cnn: Option<crate::cnn::DigitCnn>,
    pipeline_cnn_failed: bool,
    /// Last pipeline EXP reading, re-presented (cached) when
    /// the EXP line's pixels have not changed.
    pipeline_last_exp: Option<ExpReading>,
    /// Consecutive polls where the button anchor was not
    /// found and the fallback path ran.
    pub anchor_miss_streak: u32,
    /// Anchor cache (Jan 1, 2027 performance round): the
    /// last found button cluster, verified per poll with a
    /// small local search instead of the full multi-scale
    /// scan (~150 ms per poll on the bench corpus). The
    /// cached frame size keys the cache: a resize bypasses
    /// verification and runs the full search directly.
    anchor_cache: Option<crate::anchor::Anchor>,
    anchor_cache_dims: (u32, u32),
    /// Panel change gate (Jan 1, 2027 performance round):
    /// the last located meso amount box, an exact pixel
    /// digest of its crop, and the last full panel result
    /// (value, raw, excluded, exact-grade). While the box's
    /// pixels are unchanged the amount is unchanged, so the
    /// per-poll panel stage re-presents the last result
    /// instead of paying the whole-frame locate scan
    /// (~560 ms on the bench corpus) again.
    panel_box: Option<[i32; 4]>,
    panel_box_hash: Option<u64>,
    panel_last: Option<(Option<i64>, String, bool, bool)>,
    /// Whether the located panel box carried panel-shaped
    /// evidence at locate time (mesopanel): a rejected read
    /// on a panel-shaped box is a real panel and gates on
    /// pixels alone; a weaker box may be scenery and its
    /// gate expires on the relocate throttle.
    panel_box_strong: bool,
    /// When the last full panel LOCATE ran (engine time).
    /// While no panel is located, locates retry at most
    /// once per PANEL_RELOCATE_MIN_INTERVAL_SECS: the
    /// whole-frame scan is the one panel cost the change
    /// gate cannot absorb, and an open inventory is
    /// reflected within a second anyway.
    panel_locate_at: f64,
    map_votes: Vec<String>,
    picked_at_meso_read: Option<i64>,
    level_scan_failures: u32,
    /// When EXP last produced any value; read-health
    /// surfacing (status line + diagnostics) keys off it.
    exp_value_at: Option<f64>,
    exp_unreadable_since: Option<f64>,
    clocks: HashMap<String, f64>,
    last_tick_at: Option<f64>,
    pub last_crops: HashMap<String, Frame>,
    pub last_raw: HashMap<String, String>,
    pub remembered_spots: HashMap<String, [i32; 4]>,
    pub part_status: crate::gate::PartStatus,
}

impl Default for LiveEngine {
    fn default() -> Self {
        LiveEngine::new(LiveSettings::default(), &[])
    }
}

/// True for the badge cross-check note (see handle_reading):
/// the one "level" part error that is pure cross-check noise
/// while EXP is healthy. finish_poll uses it to keep the note
/// in the diagnostics record but out of the user-facing part
/// status.
fn is_badge_disagreement(part: &str, detail: &str) -> bool {
    part == "level" && detail.starts_with(BADGE_DISAGREE_PREFIX)
}

impl LiveEngine {
    pub fn new(settings: LiveSettings, towns: &[String]) -> LiveEngine {
        // 1.0.2: the render reader is the driving reader from
        // the start (the Python model), so `promoted` is a
        // constant true kept for snapshot compatibility; the
        // promoter's agreement stats are diagnostics only.
        let promoted = true;
        LiveEngine {
            settings,
            exp_tracker: ExpTracker::default(),
            level_detector: LevelDetector::default(),
            confirm_gate: ConfirmationGate::default(),
            promoter: ShadowPromoter::default(),
            promoted,
            line_tracker: FrameLineTracker::default(),
            totals: PickupTotals::default(),
            meso_tracker: MesoInventoryTracker::default(),
            meso_ledger: MesoLedger::default(),
            map_tracker: MapSessionTracker::new(towns),
            bad_gate: BadExpStatusGate::default(),
            rate_window: RateWindow::default(),
            history: SessionHistory::default(),
            last_activity_at: None,
            active_seconds: 0.0,
            poll_count: 0,
            render_failures: 0,
            last_bar_find_at: 0.0,
            shadow_slow: 0,
            frame_hashes: HashMap::new(),
            last_exp_reading: None,
            last_pickup_events: Vec::new(),
            last_pickup_raw: String::new(),
            last_meso_reading: (None, String::new(), false),
            candidate_pending: None,
            pipeline_cnn: None,
            pipeline_cnn_failed: false,
            pipeline_last_exp: None,
            anchor_miss_streak: 0,
            anchor_cache: None,
            anchor_cache_dims: (0, 0),
            panel_box: None,
            panel_box_hash: None,
            panel_last: None,
            panel_box_strong: false,
            panel_locate_at: 0.0,
            heal_streak: None,
            map_votes: Vec::new(),
            picked_at_meso_read: None,
            level_scan_failures: 0,
            exp_value_at: None,
            exp_unreadable_since: None,
            clocks: HashMap::new(),
            last_tick_at: None,
            last_crops: HashMap::new(),
            last_raw: HashMap::new(),
            remembered_spots: HashMap::new(),
            part_status: crate::gate::PartStatus::default(),
        }
    }

    /// Python refresh_stats history sampling: while running
    /// with at least a minute of active time, sample the
    /// preferred rolling rate (15 min, else 5 min, else the
    /// whole-session rate) for the chart.
    pub fn sample_history(&mut self, now: f64, running: bool) {
        if !running || self.active_seconds < 60.0 {
            return;
        }
        let (exp_15, meso_15) = self.rate_window.rates_per_hour(now, 900.0);
        let (exp_5, meso_5) = self.rate_window.rates_per_hour(now, 300.0);
        let exp_rate = if exp_15 != 0.0 {
            exp_15
        } else if exp_5 != 0.0 {
            exp_5
        } else {
            per_hour_i64(self.exp_tracker.gained, self.active_seconds)
        };
        let meso_amount = crate::session::meso_source(
            self.meso_picked_up(),
            self.meso_tracker.gained(),
        )
        .0;
        let meso_rate = if meso_15 != 0.0 {
            meso_15
        } else if meso_5 != 0.0 {
            meso_5
        } else {
            per_hour_i64(meso_amount, self.active_seconds)
        };
        self.history.add(self.active_seconds, exp_rate, meso_rate, false);
    }

    /// Reset the session (Python reset_session): trackers,
    /// rates and history clear.
    pub fn reset_session(&mut self) {
        self.exp_tracker = ExpTracker::default();
        self.confirm_gate = ConfirmationGate::default();
        self.line_tracker = FrameLineTracker::default();
        self.totals = PickupTotals::default();
        self.meso_tracker = MesoInventoryTracker::default();
        self.meso_ledger.reset();
        self.map_tracker.reset();
        self.rate_window.reset();
        self.history.reset();
        self.active_seconds = 0.0;
        self.last_activity_at = None;
    }

    /// Session active-time accrual (Python `ui_tick` idle rule):
    /// time counts only while activity is within idle_timeout.
    pub fn tick(&mut self, now: f64, running: bool) {
        let dt = match self.last_tick_at {
            Some(last) => (now - last).clamp(0.0, 2.0),
            None => 0.0,
        };
        self.last_tick_at = Some(now);
        if running {
            if let Some(activity) = self.last_activity_at {
                if now - activity <= self.settings.idle_timeout {
                    self.active_seconds = (self.active_seconds + dt).max(0.0);
                }
            }
        }
    }

    /// The displayed MESOS PICKED UP total: the ledger's
    /// committed inventory-delta windows plus the current
    /// window's provisional feed credits (Bruno's design,
    /// Dec 31, 2026). The feed series alone is
    /// `totals.meso_total`; the inventory net alone is
    /// `meso_tracker.gained()` (the "banked" figure).
    pub fn meso_picked_up(&self) -> i64 {
        self.meso_ledger.total(self.totals.meso_total)
    }

    fn crop(frame: &Frame, window: [i32; 4], region: [i32; 4]) -> Option<Frame> {
        let x1 = (region[0] - window[0]).max(0);
        let y1 = (region[1] - window[1]).max(0);
        let x2 = (region[2] - window[0]).min(frame.width as i32);
        let y2 = (region[3] - window[1]).min(frame.height as i32);
        if x2 <= x1 || y2 <= y1 {
            return None;
        }
        Some(frame_from(frame, x1 as usize, y1 as usize, (x2 - x1) as usize, (y2 - y1) as usize))
    }

    // ------------------------------------------------ parts

    fn read_exp_part(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        manual: &HashMap<String, [i32; 4]>,
        templates: &mut TemplateMap,
        ocr: &dyn OcrProvider,
        now: f64,
        outcome: &mut PollOutcome,
    ) -> (ExpReading, bool) {
        // (reading, exp_cached)
        // Python returns a default reading silently when a part
        // has no usable region; it is not a part failure.
        let region = regions.get("exp").copied().or_else(|| manual.get("exp").copied());
        let Some(region) = region else {
            // No configured EXP region: the whole-strip read
            // needs no region and is the only source.
            if let Some(reading) = self.strip_reading(frame, window) {
                self.last_exp_reading = Some(reading.clone());
                return (reading, false);
            }
            return (ExpReading { confident: false, ..Default::default() }, false);
        };
        let Some(image) = Self::crop(frame, window, region) else {
            return (ExpReading { confident: false, ..Default::default() }, false);
        };
        self.last_crops.insert("exp".into(), image.clone());
        self.poll_count += 1;
        let digest = frame_hash(&image);
        if self.frame_hashes.get("exp") == Some(&digest) && self.last_exp_reading.is_some() {
            return (self.last_exp_reading.clone().unwrap(), true);
        }
        self.frame_hashes.insert("exp".into(), digest);
        // Font-matched whole-strip read (Jan 1, 2027): the
        // bottom status-bar strip is taken from the window on
        // every changed frame, the EXP line is located by its
        // label inside the strip, and the reading is used only
        // when the digits, the bracket percent and the bar
        // fill all agree (reader::read_status_strip). A strip
        // read that is not accepted falls through to the
        // region chain below, unchanged.
        if let Some(reading) = self.strip_reading(frame, window) {
            self.last_exp_reading = Some(reading.clone());
            return (reading, false);
        }
        let started = std::time::Instant::now();
        let level = self.level_detector.current;
        let mut render = render_reading(&image, level);
        if render.is_none() {
            self.render_failures += 1;
        } else {
            self.render_failures = 0;
        }
        if render.is_none() && self.render_failures >= 3 && now - self.last_bar_find_at >= 10.0 {
            if let Some(search_region) = regions.get("exp_search") {
                self.last_bar_find_at = now;
                if let Some(search) = Self::crop(frame, window, *search_region) {
                    self.last_crops.insert("exp_search".into(), search.clone());
                    if let Some(bbox) = find_exp_bar(&search) {
                        let pad = 30;
                        let cx1 = (bbox.0 - pad).max(0);
                        let cy1 = (bbox.1 - pad).max(0);
                        let cx2 = (bbox.2 + pad).min(search.width as i32);
                        let cy2 = (bbox.3 + pad).min(search.height as i32);
                        if cx2 > cx1 && cy2 > cy1 {
                            let crop = frame_from(
                                &search,
                                cx1 as usize,
                                cy1 as usize,
                                (cx2 - cx1) as usize,
                                (cy2 - cy1) as usize,
                            );
                            render = render_reading(&crop, level);
                            if render.is_some() {
                                let key = format!("{}x{}", window[2] - window[0], window[3] - window[1]);
                                self.remembered_spots.insert(
                                    key,
                                    [
                                        search_region[0] + bbox.0,
                                        search_region[1] + bbox.1,
                                        search_region[0] + bbox.2,
                                        search_region[1] + bbox.3,
                                    ],
                                );
                            }
                        }
                    }
                }
            }
        }
        let render_ms = started.elapsed().as_secs_f64() * 1000.0;
        outcome.render_ms = render_ms;
        let shadow_on = self.settings.reader_shadow;
        if render_ms > 150.0 {
            self.shadow_slow += 1;
            if self.shadow_slow >= 5 && shadow_on {
                outcome.shadow_slow_off = true;
            }
        } else if render_ms < 60.0 {
            self.shadow_slow = 0;
        }
        // The render reader drives whenever it reads the bar
        // (1.0.2, the Python model). On sampled polls the
        // fallback chain also runs and the promoter records
        // agreement as diagnostics only; its verdict never
        // changes which reading is used.
        if let Some(reading) = render {
            if shadow_on && self.poll_count % 4 == 0 {
                let (old, learned) = read_exp_image(&image, templates, level, ocr);
                outcome.templates_learned += learned;
                let old_key: Option<ReadingPair> =
                    if old.exp.is_some() || old.percent.is_some() {
                        Some((old.exp, old.percent))
                    } else {
                        None
                    };
                let new_key: Option<ReadingPair> = Some((reading.exp, reading.percent));
                self.promoter.observe(
                    old_key.as_ref(),
                    new_key.as_ref(),
                    Some(render_ms),
                    false,
                );
            }
            self.last_exp_reading = Some(reading.clone());
            return (reading, false);
        }
        // Fallback: the template/OCR chain, with the manual
        // region retry, exactly as before.
        let (mut old, learned) = read_exp_image(&image, templates, level, ocr);
        outcome.templates_learned += learned;
        if old.exp.is_none() {
            if let Some(manual_region) = manual.get("exp") {
                if *manual_region != region {
                    if let Some(manual_image) = Self::crop(frame, window, *manual_region) {
                        let (manual_reading, learned2) =
                            read_exp_image(&manual_image, templates, level, ocr);
                        outcome.templates_learned += learned2;
                        old = manual_reading;
                    }
                }
            }
        }
        self.last_exp_reading = Some(old.clone());
        (old, false)
    }

    /// The whole-strip EXP read for one poll, or None when the
    /// strip read is not accepted (line not located, percent
    /// maths disagreeing, or the bar fill disagreeing). On
    /// acceptance the strip crop becomes the "exp" debug crop:
    /// it is what was actually read.
    fn strip_reading(&mut self, frame: &Frame, window: [i32; 4]) -> Option<ExpReading> {
        let win_h = window[3] - window[1];
        if win_h < 96 {
            return None;
        }
        let strip_h = ((win_h as f64 * 0.10).round() as i32).clamp(48, win_h);
        let strip_rect = [window[0], window[3] - strip_h, window[2], window[3]];
        let image = Self::crop(frame, window, strip_rect)?;
        let known = self.level_detector.current;
        let s = crate::reader::read_status_strip(&image, known)?;
        if !s.accepted {
            return None;
        }
        self.last_crops.insert("exp".into(), image);
        let raw = match (s.exp, s.percent) {
            (Some(e), Some(p)) => format!(
                "EXP {} [{}%] (strip)",
                crate::levelmath::fmt_int(e as i64),
                format!("{p:.2}")
            ),
            _ => s.text.clone(),
        };
        Some(ExpReading {
            exp: s.exp.map(|v| v as i64),
            percent: s.percent,
            level: None,
            raw,
            confident: true,
            source: "status strip".into(),
            score: s.score,
        })
    }

    fn read_pickup_part(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        _manual: &HashMap<String, [i32; 4]>,
        ocr: &dyn OcrProvider,
        outcome: &mut PollOutcome,
    ) -> (Vec<PickupEvent>, String, bool) {
        // The pickup region is FIXED (reader::pickup_fixed_rect,
        // forced by resolve_regions whenever the window is
        // known): no manual fallback may move it.
        let region = regions.get("pickup").copied();
        let Some(region) = region else {
            return (Vec::new(), String::new(), false);
        };
        let Some(image) = Self::crop(frame, window, region) else {
            return (Vec::new(), String::new(), false);
        };
        self.last_crops.insert("pickup".into(), image.clone());
        let digest = frame_hash(&image);
        if self.frame_hashes.get("pickup") == Some(&digest) {
            return (self.last_pickup_events.clone(), self.last_pickup_raw.clone(), true);
        }
        self.frame_hashes.insert("pickup".into(), digest);
        // Meso lines only (Jan 1, 2027 removal): the feed's
        // remaining job is the MesoLedger cross-check.
        let (events, raw) = read_meso_feed_image(ocr, &image);
        self.last_pickup_events = events.clone();
        self.last_pickup_raw = raw.clone();
        (events, raw, false)
    }

    fn read_meso_region(
        &mut self,
        image: &Frame,
        templates: &mut TemplateMap,
        ocr: &dyn OcrProvider,
        outcome: &mut PollOutcome,
    ) -> (Option<i64>, String) {
        let (templated, _) = template_number_reading(image, templates, 12);
        if let Some(value) = templated {
            return (Some(value), format!("{value} (template)"));
        }
        let mut best_value: Option<i64> = None;
        let mut best_raw = String::new();
        for text in ocr.texts(image, 7, usize::MAX) {
            let value = parse_meso_text(&text);
            match value {
                Some(v) if best_value.map_or(true, |b| v > b) => {
                    best_value = Some(v);
                    best_raw = text;
                }
                _ => {
                    if best_raw.is_empty() {
                        best_raw = text;
                    }
                }
            }
        }
        if let Some(value) = best_value {
            outcome.templates_learned +=
                learn_digit_templates(templates, image, &value.to_string(), 10);
        }
        (best_value, best_raw)
    }

    fn read_meso_part(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        manual: &HashMap<String, [i32; 4]>,
        templates: &mut TemplateMap,
        ocr: &dyn OcrProvider,
        outcome: &mut PollOutcome,
    ) -> (Option<i64>, String, bool) {
        if let (Some(manual_region), false) = (manual.get("meso"), self.settings.auto_regions) {
            let manual_region = *manual_region;
            if let Some(image) = Self::crop(frame, window, manual_region) {
                let (value, raw) = self.read_meso_region(&image, templates, ocr, outcome);
                self.last_meso_reading = (value, raw.clone(), false);
                return (value, raw, false);
            }
            return (None, String::new(), false);
        }
        let search_region = regions.get("meso_search").copied().or_else(|| regions.get("meso").copied());
        if let Some(search_region) = search_region {
            let Some(image) = Self::crop(frame, window, search_region) else {
                return (None, String::new(), false);
            };
            self.last_crops.insert("meso".into(), image.clone());
            let digest = frame_hash(&image);
            if self.frame_hashes.get("meso") == Some(&digest) {
                return self.last_meso_reading.clone();
            }
            self.frame_hashes.insert("meso".into(), digest);
            let (found, excluded) = meso_scan(&image, Some(&|bbox: [i32; 4]| {
                meso_region_acceptable(
                    [bbox[0] + search_region[0], bbox[1] + search_region[1],
                     bbox[2] + search_region[0], bbox[3] + search_region[1]],
                    window,
                )
            }));
            let result = if let Some(found) = found {
                (Some(found.value), "meso box (auto)".to_string(), excluded)
            } else if let Some(manual_region) = regions.get("meso") {
                let manual_region = *manual_region;
                match Self::crop(frame, window, manual_region) {
                    Some(manual_image) => {
                        let (value, raw) =
                            self.read_meso_region(&manual_image, templates, ocr, outcome);
                        (value, raw, excluded)
                    }
                    None => (None, String::new(), excluded),
                }
            } else {
                (None, String::new(), excluded)
            };
            self.last_meso_reading = result.clone();
            return result;
        }
        if let Some(manual_region) = regions.get("meso") {
            let manual_region = *manual_region;
            if let Some(image) = Self::crop(frame, window, manual_region) {
                let (value, raw) = self.read_meso_region(&image, templates, ocr, outcome);
                self.last_meso_reading = (value, raw.clone(), false);
                return (value, raw, false);
            }
        }
        (None, String::new(), false)
    }

    fn read_map_part(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        ocr: &dyn OcrProvider,
        known_maps: &[String],
    ) -> Option<String> {
        let region = regions.get("minimap").copied()?;
        let image = Self::crop(frame, window, region)?;
        self.last_crops.insert("minimap".into(), image.clone());
        let digest = frame_hash(&image);
        if self.frame_hashes.get("minimap") == Some(&digest) {
            return None;
        }
        self.frame_hashes.insert("minimap".into(), digest);
        let mut votes: Vec<String> = Vec::new();
        for text in ocr.texts(&image, 6, 2) {
            for line in text.lines().take(6) {
                let (name, score) = crate::autoscan::snap_map_name(line, known_maps, 0.72);
                if let Some(name) = name {
                    if score >= 0.72 {
                        votes.push(name);
                    }
                }
            }
        }
        if votes.is_empty() {
            return None;
        }
        // Most-voted name; ties go to the earliest first vote.
        let mut best: Option<&String> = None;
        let mut best_count = 0usize;
        for v in &votes {
            let count = votes.iter().filter(|x| *x == v).count();
            if count > best_count {
                best_count = count;
                best = Some(v);
            }
        }
        let best = best.unwrap().clone();
        if best_count >= 2 {
            self.map_votes.clear();
            return Some(best);
        }
        self.map_votes.push(best.clone());
        if self.map_votes.len() > 3 {
            let excess = self.map_votes.len() - 3;
            self.map_votes.drain(..excess);
        }
        if self.map_votes.iter().filter(|v| **v == best).count() >= 2 {
            self.map_votes.clear();
            return Some(best);
        }
        None
    }

    fn read_level_part(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        manual: &HashMap<String, [i32; 4]>,
        templates: &mut TemplateMap,
        ocr: &dyn OcrProvider,
    ) -> (Option<u32>, String, String) {
        // (value, raw, source)
        if let Some(manual_region) = manual.get("level") {
            let manual_region = *manual_region;
            if let Some(image) = Self::crop(frame, window, manual_region) {
                let (value, raw) = read_level_image(&image, templates, ocr);
                return (value, raw, "level region".to_string());
            }
            return (None, String::new(), "level region".to_string());
        }
        let strip_region = regions.get("level_strip").copied().or_else(|| {
            let exp_region = regions.get("exp").copied().or_else(|| manual.get("exp").copied());
            exp_region.and_then(derive_level_strip)
        });
        let Some(strip) = strip_region else {
            return (None, String::new(), "LV badge (auto)".to_string());
        };
        let Some(image) = Self::crop(frame, window, strip) else {
            return (None, String::new(), "LV badge (auto)".to_string());
        };
        if let Some((badge, raw)) = template_level_from_strip(&image, templates) {
            return (Some(badge), raw, "LV badge (auto)".to_string());
        }
        let mut best_raw = String::new();
        for psm in [6u8, 11] {
            for text in ocr.texts(&image, psm, usize::MAX) {
                if best_raw.is_empty() {
                    best_raw = text.clone();
                }
                if let Some(level) = strip_level(&text) {
                    return (Some(level), text, "LV badge (auto)".to_string());
                }
            }
        }
        (None, best_raw, "LV badge (auto)".to_string())
    }

    fn read_level_region(
        &mut self,
        image: &Frame,
        templates: &TemplateMap,
        ocr: &dyn OcrProvider,
    ) -> Vec<(Option<u32>, String)> {
        vec![read_level_image(image, templates, ocr)]
    }

    // ------------------------------------------------ level plumbing

    fn apply_level_change(
        &mut self,
        changed: bool,
        level: Option<u32>,
        source: &str,
        exp: Option<i64>,
        percent: Option<f64>,
    ) -> bool {
        if !changed {
            return false;
        }
        let Some(level) = level else { return false };
        self.level_detector.current = Some(level);
        if source == "EXP percent" || source == "settings" {
            self.level_detector.last_known = Some(level);
        }
        self.exp_tracker.note_level_trusted(level.into(), source == "settings", exp, percent);
        self.exp_tracker.level = Some(level);
        true
    }

    /// Python `_sync_level_from_exp`. Returns True when the level
    /// changed anywhere.
    fn sync_level_from_exp(&mut self, exp: i64, percent: f64) -> bool {
        let candidate = exp_level_sync_candidate(
            exp,
            percent,
            self.level_detector.current,
            self.level_detector.last_known,
        );
        let Some(candidate) = candidate else { return false };
        let stale = candidate != self.level_detector.current.unwrap_or(0)
            || self.exp_tracker.level != Some(candidate);
        if !stale {
            self.level_detector.last_known = Some(candidate);
            return false;
        }
        let previous = self.level_detector.current;
        self.level_detector.current = Some(candidate);
        self.level_detector.source = "EXP percent".into();
        self.level_detector.reset_pending();
        let _ = previous;
        self.apply_level_change(true, Some(candidate), "EXP percent", Some(exp), Some(percent))
    }

    // ------------------------------------------------ handle_reading

    #[allow(clippy::too_many_arguments)]
    fn handle_reading(
        &mut self,
        exp_in: &ExpReading,
        exp_cached: bool,
        events: Vec<PickupEvent>,
        pickup_raw: &str,
        pickup_unchanged: bool,
        meso: (Option<i64>, String, bool, bool),
        level_part: (Option<u32>, String, String),
        map_name: Option<String>,
        now: f64,
        running: bool,
        outcome: &mut PollOutcome,
    ) {
        let (meso_value, meso_raw, meso_excluded, meso_exact) = meso;
        // Kept for the end-of-poll diagnostics note: meso_raw
        // itself moves into last_raw below.
        let meso_raw_note = meso_raw.clone();
        let (level_value, level_raw, level_source) = level_part;
        self.last_raw.insert("exp".into(), exp_in.raw.clone());
        if !pickup_raw.is_empty() {
            self.last_raw.insert("pickup".into(), pickup_raw.to_string());
        }
        if !meso_raw.is_empty() {
            self.last_raw.insert("meso".into(), meso_raw);
        }
        if !level_raw.is_empty() {
            self.last_raw.insert("level".into(), level_raw.clone());
        }
        if let Some(name) = &map_name {
            let change = self.map_tracker.observe(Some(name), now, 0, 0);
            if change.changed {
                outcome.map_changed = Some((
                    change.previous.clone(),
                    name.clone(),
                    change.is_town,
                ));
            }
        }
        if level_source == "LV badge (auto)" && level_value.is_none() && !level_raw.is_empty() {
            self.level_scan_failures += 1;
        } else if level_value.is_some() {
            self.level_scan_failures = 0;
        }

        let mut level_changed = false;
        if !exp_cached && exp_in.exp.is_some() && exp_in.percent.is_some() {
            level_changed |=
                self.sync_level_from_exp(exp_in.exp.unwrap(), exp_in.percent.unwrap());
        }
        // The LV badge / level-region read is a cross-check
        // only (Jan 1, 2027): it can never set, override, or
        // verify the level. A disagreement with the
        // EXP-derived level is recorded as a part error so
        // the diagnostics log keeps it verbatim, never
        // silently applied. (The Jan 1 failure: a badge-only
        // read "verified" Lv 2 for a Lv 18 character because
        // the badge candidate fed the same observe loop as
        // the EXP-derived candidates.) Whether the note also
        // reaches the user-facing part status is finish_poll's
        // call: while the poll's EXP read is confident and
        // accepted it stays diagnostics-only (the badge
        // templates only ever had real exemplars for digits
        // 1 and 8, so the cross-check misreads constantly
        // without ever being right against EXP).
        if let (Some(badge), Some(current)) = (level_value, self.level_detector.current) {
            if badge != current {
                outcome.part_errors.push((
                    "level".into(),
                    format!("{BADGE_DISAGREE_PREFIX}{badge}, EXP says Lv {current}"),
                ));
            }
        }
        for (candidate, source) in [(exp_in.level, "EXP bar")] {
            if let Some(candidate) = candidate {
                let change = self.level_detector.observe(
                    Some(candidate),
                    source,
                    exp_in.exp,
                    exp_in.percent,
                    Some(now),
                );
                if change.changed {
                    level_changed |= self.apply_level_change(
                        true,
                        change.level,
                        source,
                        exp_in.exp,
                        exp_in.percent,
                    );
                }
            }
        }
        let exp = ExpReading {
            exp: exp_in.exp,
            percent: exp_in.percent,
            level: self.level_detector.current,
            raw: exp_in.raw.clone(),
            confident: exp_in.confident,
            source: exp_in.source.clone(),
            score: exp_in.score,
        };
        // PER-READ PERCENT AUTHORITY (Jan 1, 2027): the
        // heartbeat reports THIS reading's own bracket
        // percent, never the engine's latched state percent.
        outcome.exp_percent = exp.percent;

        let mut gate_hold = false;
        if !exp_cached && exp.confident && exp.exp.is_some() {
            let gate = self.confirm_gate.observe(
                exp.exp.unwrap() as f64,
                exp.percent,
                self.level_detector.current,
                true,
                Some(now),
            );
            gate_hold = gate.action == "hold"
                && (gate.reason.contains("contradict")
                    || gate.reason.contains("misfit")
                    || gate.reason.contains("out of range"));
        }
        // A cached re-presentation of an UNCONFIRMED candidate
        // is the second look Python gets by re-reading the
        // frame every poll: it must be able to complete the
        // candidate confirmation. Before this fix the cached
        // flag vetoed every repeat, so on a static EXP bar
        // (idle character) the candidate expired unconfirmed
        // forever and no EXP ever landed (Bruno, Dec 31,
        // 2026). Confident cached readings stay vetoed: they
        // carry no new information.
        let cached_block = exp_cached && exp.confident;
        let mut candidate_hold = gate_hold || cached_block;
        if !exp.confident && exp.exp.is_some() {
            let pending = self.candidate_pending;
            let pending = match pending {
                Some((_, _, at)) if now - at > 15.0 => None,
                other => other,
            };
            let agrees = pending.map_or(false, |(pexp, _, _)| {
                exp.exp.unwrap() == pexp
                    || (0 < exp.exp.unwrap() - pexp
                        && exp.exp.unwrap() - pexp <= self.exp_tracker.plausible_delta_cap())
            });
            self.candidate_pending = Some((exp.exp.unwrap(), exp.percent, now));
            candidate_hold = candidate_hold || !agrees;
        } else if exp.confident && !exp_cached {
            self.candidate_pending = None;
        }
        let result: ExpUpdate = if candidate_hold {
            let mut r = ExpUpdate::default();
            r.rejected = if cached_block { "cached frame".into() } else { "unconfirmed candidate".into() };
            r
        } else {
            self.exp_tracker.update(&exp, Some(now))
        };
        outcome.exp_accepted = result.accepted;
        outcome.exp_confident = exp.confident;
        outcome.exp_delta = result.delta;
        outcome.exp_event = result.event;
        outcome.level_up = result.level_up;
        outcome.death = result.death;
        outcome.relearn = result.relearn;
        if let Some(credited) = result.snapback {
            outcome.snapback = Some(credited);
            self.rate_window.add(now, -(credited as f64), 0.0);
        }
        if running {
            outcome.bad_exp_warning = self.bad_gate.observe(
                result.accepted,
                !result.rejected.is_empty(),
                now,
                running,
            );
        }
        if let Some(corrected) = result.level_corrected {
            outcome.level_corrected = Some(corrected);
            let far_below = self
                .level_detector
                .last_known
                .map_or(false, |known| (corrected as i64) < (known as i64) - 2);
            if !far_below {
                level_changed |= self.apply_level_change(
                    true,
                    Some(corrected),
                    "EXP percent",
                    exp.exp,
                    exp.percent,
                );
            }
        }
        if (result.accepted || result.level_corrected.is_some())
            && self.exp_tracker.last_exp.is_some()
            && self.exp_tracker.last_percent.is_some()
        {
            level_changed |= self.sync_level_from_exp(
                self.exp_tracker.last_exp.unwrap(),
                self.exp_tracker.last_percent.unwrap(),
            );
        }
        if result.event {
            self.last_activity_at = Some(now);
            if result.delta != 0 {
                self.rate_window.add(now, result.delta as f64, 0.0);
            }
            if result.level_up && !level_changed {
                let change = self.level_detector.note_level_up();
                if change.changed {
                    self.apply_level_change(true, change.level, "level up", None, None);
                }
            }
        }
        // SELF-HEAL (Jan 1, 2027): when engine state goes bad
        // first, true readings get rejected forever for
        // disagreeing with it (the Lv 80 poison: state latched
        // garbage, every true 91-97% read was refused). A
        // streak of three trustworthy readings that agree
        // with EACH OTHER (same strict implied level, EXP
        // non-decreasing within a plausible step) but not
        // with state distrusts the state instead: re-sync to
        // the readings with zero gain credited. Cached
        // re-presentations never count (no new information),
        // and neither do OCR-sourced readings whose raw text
        // is not a well-formed EXP line.
        {
            let trustworthy = !exp_cached
                && exp.confident
                && exp.exp.is_some()
                && exp.percent.is_some()
                && (exp.source != "ocr"
                    || crate::ocr_parse::exp_line_well_formed(&exp.raw));
            let implied = if trustworthy {
                crate::levelmath::level_from_exp_percent(
                    exp.exp.unwrap(),
                    exp.percent.unwrap(),
                )
            } else {
                None
            };
            match implied {
                Some(implied_level) => {
                    let state_disagrees = !result.accepted
                        || self.level_detector.current != Some(implied_level)
                        || self.exp_tracker.level != Some(implied_level);
                    if state_disagrees {
                        let cap = self.exp_tracker.plausible_delta_cap();
                        let count = match self.heal_streak {
                            Some(s)
                                if s.level == implied_level
                                    && exp.exp.unwrap() >= s.last_exp
                                    && exp.exp.unwrap() - s.last_exp <= cap =>
                            {
                                s.count + 1
                            }
                            _ => 1,
                        };
                        self.heal_streak = Some(HealStreak {
                            level: implied_level,
                            last_exp: exp.exp.unwrap(),
                            count,
                        });
                        if count >= 3 {
                            let (e, p) =
                                (exp.exp.unwrap(), exp.percent.unwrap());
                            self.exp_tracker.force_resync(e, p, implied_level);
                            self.confirm_gate.resync(e as f64, p, implied_level);
                            self.candidate_pending = None;
                            self.heal_streak = None;
                            level_changed |= self.apply_level_change(
                                true,
                                Some(implied_level),
                                "EXP percent",
                                Some(e),
                                Some(p),
                            );
                            outcome.level_corrected = Some(implied_level);
                            outcome.state_resync = Some((implied_level, e, p));
                        }
                    } else {
                        self.heal_streak = None;
                    }
                }
                None => {
                    if result.accepted {
                        self.heal_streak = None;
                    }
                }
            }
        }
        outcome.level_changed = level_changed;

        // Pickup categories stay strictly apart; EXP gained
        // comes solely from the EXP bar tracker above.
        let credited = if pickup_unchanged {
            self.line_tracker.touch_unchanged(&events, now)
        } else {
            self.line_tracker.update(&events, Some(now), false)
        };
        for event in &credited {
            self.last_activity_at = Some(now);
            self.totals.apply(event);
            if event.kind == "meso" {
                self.rate_window.add(now, 0.0, event.amount as f64);
            }
        }
        outcome.credited_events = credited;
        outcome.exp_raw = exp.raw.clone();

        if self.map_tracker.current_map.is_some() {
            let current = self.map_tracker.current_map.clone().unwrap();
            self.map_tracker.observe(Some(&current), now, result.delta, 0);
        }
        // Inventory mesos (Bruno's design, Dec 31, 2026):
        // excluded (shop/trade) reads register with the
        // tracker so its next accepted reading re-baselines
        // instead of counting a sale as pickups; accepted
        // readings anchor MesoLedger windows, which reconcile
        // the inventory delta against the feed sum for the
        // same window (see pickup::MesoLedger). This replaces
        // the old inventory_rate_delta rate path: rates now
        // follow the ledger through its anchor corrections,
        // and the feed's provisional credits land in the rate
        // window when they are credited above.
        if meso_excluded {
            self.meso_tracker.update(None, true, now);
        }
        let mut meso_ceiling_bound = false;
        if let Some(value) = meso_value {
            // Exact-grade panel reads confirm on a single
            // ledger-consistent sighting; everything else
            // keeps the tiered repeat-sighting path (and the
            // phantom guards inside the tracker arbitrate
            // the shapes neither path may confirm).
            let accepted = if meso_exact {
                self.meso_tracker.update_exact(Some(value), meso_excluded, now)
            } else {
                self.meso_tracker.update(Some(value), meso_excluded, now)
            };
            outcome.meso_accepted = accepted;
            if accepted && self.meso_tracker.last.is_some() {
                self.picked_at_meso_read = Some(self.meso_picked_up());
                // The ledger hears EVERY accepted reading,
                // not only changes: the endpoint total is
                // recomputed there from the settled balance
                // each time, and pending spends confirm or
                // resolve on repeat readings, which only
                // unchanged-anchor calls can observe.
                if let Some(last) = self.meso_tracker.last {
                    let anchor = self.meso_ledger.on_anchor(
                        last,
                        self.totals.meso_total,
                        self.meso_tracker.excluded_reads,
                        now,
                    );
                    meso_ceiling_bound = anchor.ceiling_bound;
                    if anchor.rate_correction != 0 {
                        self.rate_window
                            .add(now, 0.0, anchor.rate_correction as f64);
                        self.last_activity_at = Some(now);
                    }
                    if let Some(discrepancy) = anchor.discrepancy {
                        outcome.meso_discrepancies.push(discrepancy);
                    }
                }
            }
        }
        outcome.meso_note = self.meso_note(
            meso_value,
            &meso_raw_note,
            meso_excluded,
            meso_exact,
            outcome.meso_accepted,
            meso_ceiling_bound,
        );
    }

    /// The one-line meso account for the poll diagnostics
    /// (PollOutcome::meso_note): what the inventory read did
    /// this poll and, when it did not land, why not — the
    /// rejection reason or the confirmation state, never
    /// silence.
    fn meso_note(
        &self,
        value: Option<i64>,
        raw: &str,
        excluded: bool,
        exact: bool,
        accepted: bool,
        ceiling_bound: bool,
    ) -> String {
        if !self.settings.auto_meso {
            return "auto meso off".to_string();
        }
        if excluded {
            return "shop or trade window open - inventory readings paused".to_string();
        }
        match value {
            Some(v) if accepted => {
                // The wording follows the tracker's own
                // account of HOW the read was accepted, so
                // a tiered confirmation can never again be
                // misreported as a single exact sighting
                // (the Jan 1, 2027 phantom's note did
                // exactly that).
                let mut note = match self.meso_tracker.accept_kind() {
                    MesoAcceptKind::SingleExact => {
                        format!("accepted {v} on one exact-grade sighting")
                    }
                    MesoAcceptKind::Tiered => {
                        format!("accepted {v} after repeat sightings")
                    }
                    MesoAcceptKind::Suspect => {
                        format!("accepted {v} after sustained repeats")
                    }
                    MesoAcceptKind::Unchanged if exact => {
                        format!("accepted {v} on one exact-grade sighting")
                    }
                    _ => format!("accepted {v}"),
                };
                if ceiling_bound {
                    // The endpoint ceiling bound on this
                    // anchor: the picked-up total was pulled
                    // down to what the inventory endpoints
                    // support (spec item 7 — one look at the
                    // next incident).
                    note.push_str("; held at the inventory-supported total");
                }
                note
            }
            Some(v) => {
                if self.meso_tracker.panel_unreadable() {
                    return format!(
                        "rejected: panel readings are flip-flopping between incompatible values - waiting for a consistent read; read {v} unconfirmed"
                    );
                }
                if let Some((pending, count, miss)) =
                    self.meso_tracker.suspect_pending()
                {
                    if pending == v && miss {
                        let confirmed = self.meso_tracker.last.unwrap_or(0);
                        return format!(
                            "rejected: looks like a missed leading digit of {confirmed}"
                        );
                    }
                    if pending == v {
                        if self.meso_tracker.rebaseline_pending() {
                            return format!(
                                "awaiting sustained repeats of {pending} (seen {count}x); read {v} unconfirmed"
                            );
                        }
                        let confirmed = self.meso_tracker.last.unwrap_or(0);
                        return format!(
                            "rejected: {v} is wildly out of line with the confirmed balance {confirmed} - repeat sightings alone cannot confirm it; read {v} unconfirmed (suspect seen {count}x)"
                        );
                    }
                }
                match self.meso_tracker.confirmation_pending() {
                    Some((pending, count)) => format!(
                        "awaiting a repeat sighting of {pending} (seen {count}x); read {v} unconfirmed"
                    ),
                    None => format!("read {v} unconfirmed"),
                }
            }
            None if !raw.is_empty() => {
                let reason: String = raw.chars().take(80).collect();
                format!("rejected: {reason}")
            }
            None => "no inventory read this poll".to_string(),
        }
    }

    /// One poll (Python `worker_loop` body): EXP + pickup every
    /// poll, meso every 4 s, map every 5 s, LV badge every 30 s.
    #[allow(clippy::too_many_arguments)]
    pub fn poll(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        manual: &HashMap<String, [i32; 4]>,
        templates: &mut TemplateMap,
        ocr: &dyn OcrProvider,
        known_maps: &[String],
        now: f64,
        running: bool,
    ) -> PollOutcome {
        let mut outcome = PollOutcome::default();
        outcome.read_path = "fallback".to_string();
        let (exp, exp_cached) =
            self.read_exp_part(frame, window, regions, manual, templates, ocr, now, &mut outcome);
        let (events, pickup_raw, pickup_unchanged) =
            self.read_pickup_part(frame, window, regions, manual, ocr, &mut outcome);
        let mut meso = (None, String::new(), false, false);
        if self.settings.auto_meso
            && now - *self.clocks.get("meso").unwrap_or(&0.0) >= 4.0
        {
            self.clocks.insert("meso".into(), now);
            let (value, raw, excluded) =
                self.read_meso_part(frame, window, regions, manual, templates, ocr, &mut outcome);
            // The fallback region reader has no exact-grade
            // evidence; its reads confirm on the tiered path.
            meso = (value, raw, excluded, false);
        }
        let mut map_name = None;
        if now - *self.clocks.get("map").unwrap_or(&0.0) >= 5.0 {
            self.clocks.insert("map".into(), now);
            map_name = self.read_map_part(frame, window, regions, ocr, known_maps);
        }
        let mut level_part = (None, String::new(), "level region".to_string());
        if now - *self.clocks.get("level").unwrap_or(&0.0) >= 30.0 {
            self.clocks.insert("level".into(), now);
            level_part = self.read_level_part(frame, window, regions, manual, templates, ocr);
        }
        let exp_has_value = exp.exp.is_some();
        self.handle_reading(
            &exp,
            exp_cached,
            events,
            &pickup_raw,
            pickup_unchanged,
            meso,
            level_part,
            map_name,
            now,
            running,
            &mut outcome,
        );
        self.finish_poll(&mut outcome, exp_has_value, now, running);
        outcome
    }

    /// Pipeline panel part. Runs on EVERY poll since the
    /// meso latency round (it used to fire on a 4 s clock,
    /// one of the two reasons the confirmed balance lagged
    /// minutes behind the feed): two gates keep that cheap.
    /// The change gate (Jan 1, 2027 performance round): the
    /// whole-frame locate scan cost ~560 ms per run on the
    /// bench corpus, but while the last located amount box
    /// is pixel-identical in this frame, the read's outcome
    /// is identical too (the readers are deterministic), so
    /// the last full result is re-presented; any pixel
    /// difference runs the full located read in the same
    /// tick, so a changed balance is never delayed. One
    /// refinement the replay gate forced: the gate trusts a
    /// located box indefinitely only when it produced a
    /// VALUE (that box is certainly the panel). A located-
    /// and-REJECTED box may be scenery the finder mistook
    /// for a panel while the inventory was closed — pinning
    /// it forever would blind the reader to the real panel
    /// opening elsewhere (the corpus replay sat on a closed-
    /// inventory frame's scenery candidate while the real
    /// panels went unread). Rejected boxes with WEAK
    /// evidence therefore expire after
    /// PANEL_RELOCATE_MIN_INTERVAL_SECS and re-locate,
    /// exactly like the no-panel path; a rejected box with
    /// panel-shaped evidence (a real panel the second
    /// recogniser vetoed) keeps the pixel gate, since its
    /// balance change flips the digest on its own. While NO
    /// panel is located, full locates retry at most once per
    /// interval and the last result is re-presented between
    /// them — an inventory opened mid-session is picked up
    /// within a second, and a closed one costs one scan a
    /// second instead of one per poll.
    fn pipeline_panel_part(
        &mut self,
        frame: &Frame,
        cnn: &crate::cnn::DigitCnn,
        now: f64,
    ) -> (Option<i64>, String, bool, bool) {
        if let (Some(bbox), Some(digest)) = (self.panel_box, self.panel_box_hash) {
            if panel_box_digest(frame, bbox) == Some(digest) {
                if let Some(last) = &self.panel_last {
                    // A valued result gates on pixels alone,
                    // and so does a rejected one on a
                    // panel-shaped box (a real panel the
                    // second recogniser vetoed: its balance
                    // change flips the digest the same poll).
                    // A rejected WEAK box may be scenery: its
                    // gate also needs the locate to still be
                    // fresh, so the real panel opening
                    // elsewhere is found within the interval.
                    if last.0.is_some()
                        || self.panel_box_strong
                        || now - self.panel_locate_at < PANEL_RELOCATE_MIN_INTERVAL_SECS
                    {
                        return last.clone();
                    }
                }
            }
        } else if self.panel_box.is_none()
            && now - self.panel_locate_at < PANEL_RELOCATE_MIN_INTERVAL_SECS
        {
            if let Some(last) = &self.panel_last {
                return last.clone();
            }
        }
        self.panel_locate_at = now;
        let ((value, raw, excluded), bbox, exact, panel_shaped) =
            crate::pipeline::read_mesos_panel_located(frame, cnn);
        let result = (value, raw, excluded, exact);
        match bbox {
            Some(bbox) => {
                self.panel_box = Some(bbox);
                self.panel_box_hash = panel_box_digest(frame, bbox);
                self.panel_box_strong = panel_shaped;
            }
            None => {
                self.panel_box = None;
                self.panel_box_hash = None;
                self.panel_box_strong = false;
            }
        }
        self.panel_last = Some(result.clone());
        result
    }

    /// Shared poll tail: apply part errors, then the
    /// read-health bookkeeping (the status line must say when
    /// EXP is not reading instead of claiming the screen is
    /// being read). Used by both the fallback poll and the
    /// pipeline poll so the two paths can never drift apart
    /// in how a poll is judged.
    fn finish_poll(&mut self, outcome: &mut PollOutcome, exp_has_value: bool, now: f64, running: bool) {
        // BADGE CROSS-CHECK SUPPRESSION (Jan 1, 2027, from
        // v1.0.12 live play): the badge templates only ever
        // had real exemplars for digits 1 and 8, so the
        // cross-check misreads on most polls ("badge reads
        // Lv 88, EXP says Lv 19") while EXP overrules it
        // every time and no number is ever affected. When
        // this poll actually read an EXP value, the reading
        // is confident, AND it is the value the engine
        // accepted, the disagreement is diagnostics evidence
        // only: it stays in outcome.part_errors (the shell
        // logs it verbatim) but never reaches the user-facing
        // part status, and a badge error latched by an
        // earlier poll whose EXP was not healthy clears
        // instead of sticking for the rest of the session.
        // When EXP itself is not reading, the badge note
        // surfaces exactly as before. (All three conditions:
        // a value-less update reports accepted as a no-op and
        // ExpReading::default() carries confident=true, so
        // neither half alone is a safe key.)
        let exp_healthy = exp_has_value && outcome.exp_accepted && outcome.exp_confident;
        for (part, err) in &outcome.part_errors {
            if exp_healthy && is_badge_disagreement(part, err) {
                continue;
            }
            self.part_status.set_error(part, err);
        }
        if exp_healthy {
            let stale_badge = matches!(
                self.part_status.parts.get("level"),
                Some((false, detail)) if is_badge_disagreement("level", detail)
            );
            if stale_badge {
                self.part_status.clear("level");
            }
        }
        // Read health (Dec 31, 2026 rework): five seconds of
        // value-less polls while running flips the exp part
        // to an error the shell/frontend surface in plain
        // language; any value restores it. Preview polls (not
        // running) only record the value time.
        if exp_has_value {
            self.exp_value_at = Some(now);
            self.exp_unreadable_since = None;
            self.part_status.set_ok("exp");
        } else if running {
            if self.exp_unreadable_since.is_none() {
                self.exp_unreadable_since = Some(now);
            }
            if now - self.exp_unreadable_since.unwrap() >= 5.0 {
                self.part_status.set_error("exp", "not reading - try Setup again");
                outcome
                    .part_errors
                    .push(("exp".into(), "not reading - try Setup again".into()));
            }
        }
    }

    // ------------------------------------------------ pipeline poll

    /// One poll through the researched pipeline (Jan 1, 2027):
    /// anchor localisation derives every region from the
    /// frame itself — no stored regions are consulted for
    /// EXP, mesos or the feed — the CNN digit reader reads
    /// the EXP line, the panel reader reads inventory mesos,
    /// and the feed is read from its fixed box. The results
    /// feed the SAME handle_reading as the fallback poll, so
    /// the poison guards, self-heal, MesoLedger and session
    /// accounting apply unchanged. (The map part still reads
    /// the resolved minimap region: the minimap is not an
    /// anchor-derived region and its reading is unchanged.)
    ///
    /// When the button anchor is not in frame, this poll
    /// falls back to the retired region/strip chain whole
    /// (poll()) and says so in the outcome; a sustained miss
    /// streak surfaces on the status line.
    #[allow(clippy::too_many_arguments)]
    pub fn poll_with_pipeline(
        &mut self,
        frame: &Frame,
        window: [i32; 4],
        regions: &BTreeMap<String, [i32; 4]>,
        manual: &HashMap<String, [i32; 4]>,
        templates: &mut TemplateMap,
        ocr: &dyn OcrProvider,
        known_maps: &[String],
        now: f64,
        running: bool,
    ) -> PollOutcome {
        let poll_started = std::time::Instant::now();
        let mut timings = PollTimings::default();
        if self.pipeline_cnn.is_none() && !self.pipeline_cnn_failed {
            match crate::cnn::DigitCnn::embedded() {
                Ok(cnn) => self.pipeline_cnn = Some(cnn),
                Err(_) => self.pipeline_cnn_failed = true,
            }
        }
        // Anchor (Jan 1, 2027 performance round): the full
        // multi-scale search cost ~150 ms per poll on the
        // bench corpus. The cluster only moves with the
        // window, so a cached anchor is verified with a
        // small local search; a failed verify (or a frame
        // size change) runs the full search in the SAME
        // poll, so a moved window costs one full search,
        // never a stale or missed reading.
        let anchor_started = std::time::Instant::now();
        let anchor = if self.pipeline_cnn.is_some() {
            let dims = (frame.width, frame.height);
            let found = match self.anchor_cache {
                Some(cached) if self.anchor_cache_dims == dims => {
                    crate::anchor::verify_anchor(frame, &cached)
                        .or_else(|| crate::anchor::find_anchor(frame))
                }
                _ => crate::anchor::find_anchor(frame),
            };
            if let Some(found) = found {
                self.anchor_cache = Some(found);
                self.anchor_cache_dims = dims;
            }
            found
        } else {
            None
        };
        timings.anchor_ms = anchor_started.elapsed().as_secs_f64() * 1000.0;
        let Some(anchor) = anchor else {
            if self.pipeline_cnn.is_some() {
                self.anchor_miss_streak += 1;
            }
            let mut outcome = self.poll(
                frame, window, regions, manual, templates, ocr, known_maps, now,
                running,
            );
            outcome.read_path = "fallback".to_string();
            outcome.anchor_miss_streak = self.anchor_miss_streak;
            timings.total_ms = poll_started.elapsed().as_secs_f64() * 1000.0;
            outcome.timings = timings;
            if self.anchor_miss_streak >= ANCHOR_MISS_SURFACE {
                self.part_status.set_error(
                    "anchor",
                    "status bar buttons not found - using the backup reader",
                );
            }
            return outcome;
        };
        self.anchor_miss_streak = 0;
        self.part_status.set_ok("anchor");
        // The CNN is taken out for the reads so the part
        // readers can borrow the engine mutably; it goes
        // straight back afterwards.
        let cnn = self.pipeline_cnn.take().expect("cnn present");
        let rois = anchor.rois(frame.width, frame.height);
        let stage = std::time::Instant::now();
        let (exp, exp_cached) = self.pipeline_exp_part(frame, &rois, &cnn);
        timings.exp_ms = stage.elapsed().as_secs_f64() * 1000.0;
        let stage = std::time::Instant::now();
        let (events, pickup_raw, pickup_unchanged) =
            self.pipeline_feed_part(frame, &rois, ocr);
        timings.feed_ms = stage.elapsed().as_secs_f64() * 1000.0;
        // Panel stage on EVERY poll (meso latency round):
        // the old 4 s clock here, multiplied by the
        // two-sighting confirmation and the CNN veto
        // retries, is what let the confirmed balance freeze
        // for minutes while the feed climbed. The change
        // gate + relocate throttle inside the panel part
        // keep the per-poll cost at the digest check in the
        // steady state.
        let mut meso = (None, String::new(), false, false);
        if self.settings.auto_meso {
            timings.panel_ran = true;
            let stage = std::time::Instant::now();
            meso = self.pipeline_panel_part(frame, &cnn, now);
            timings.panel_ms = stage.elapsed().as_secs_f64() * 1000.0;
        }
        let mut map_name = None;
        if now - *self.clocks.get("map").unwrap_or(&0.0) >= 5.0 {
            self.clocks.insert("map".into(), now);
            map_name = self.read_map_part(frame, window, regions, ocr, known_maps);
        }
        let badge = crate::pipeline::read_badge(frame, &rois, &cnn);
        let level_part = (
            badge,
            badge.map(|b| format!("LV {b} (pipeline badge)")).unwrap_or_default(),
            "LV badge (pipeline)".to_string(),
        );
        self.pipeline_cnn = Some(cnn);
        let mut outcome = PollOutcome::default();
        outcome.read_path = "pipeline".to_string();
        outcome.anchor_score = Some(anchor.score);
        let exp_has_value = exp.exp.is_some();
        self.handle_reading(
            &exp,
            exp_cached,
            events,
            &pickup_raw,
            pickup_unchanged,
            meso,
            level_part,
            map_name,
            now,
            running,
            &mut outcome,
        );
        self.finish_poll(&mut outcome, exp_has_value, now, running);
        timings.total_ms = poll_started.elapsed().as_secs_f64() * 1000.0;
        outcome.timings = timings;
        outcome
    }

    /// Pipeline EXP part: CNN line read on the anchor ROI,
    /// hash-gated like the region reader (an unchanged line
    /// re-presents the last reading as cached). The reading
    /// is confident only when the weakest glyph clears the
    /// pipeline floor; below it, the engine's candidate
    /// confirmation decides.
    fn pipeline_exp_part(
        &mut self,
        frame: &Frame,
        rois: &crate::anchor::Rois,
        cnn: &crate::cnn::DigitCnn,
    ) -> (ExpReading, bool) {
        let gray = frame.to_gray();
        let crop = gray.crop(rois.exp_line[0], rois.exp_line[1], rois.exp_line[2], rois.exp_line[3]);
        if crop.width == 0 || crop.height == 0 {
            return (ExpReading { confident: false, ..Default::default() }, false);
        }
        let crop_frame = crate::pipeline::gray_frame(&crop);
        self.last_crops.insert("exp".into(), crop_frame.clone());
        let digest = frame_hash(&crop_frame);
        if self.frame_hashes.get("exp_pipeline") == Some(&digest) {
            if let Some(reading) = &self.pipeline_last_exp {
                return (reading.clone(), true);
            }
        }
        self.frame_hashes.insert("exp_pipeline".into(), digest);
        let reading = match crate::pipeline::read_exp(frame, rois, cnn) {
            Some(read) => ExpReading {
                exp: Some(read.exp as i64),
                percent: Some(read.percent),
                level: Some(read.level),
                raw: read.raw,
                confident: read.confidence >= crate::pipeline::EXP_CONFIDENT_FLOOR,
                source: "pipeline".into(),
                score: read.confidence,
            },
            None => ExpReading { confident: false, ..Default::default() },
        };
        self.pipeline_last_exp = Some(reading.clone());
        (reading, false)
    }

    /// Pipeline feed part: the fixed feed box from the
    /// anchor ROIs, hash-gated exactly like the fallback
    /// feed reader (an unchanged box re-presents the last
    /// events so the line tracker sees no phantom repeats).
    fn pipeline_feed_part(
        &mut self,
        frame: &Frame,
        rois: &crate::anchor::Rois,
        ocr: &dyn OcrProvider,
    ) -> (Vec<PickupEvent>, String, bool) {
        let [x1, y1, x2, y2] = rois.feed;
        if x2 <= x1 || y2 <= y1 {
            return (Vec::new(), String::new(), false);
        }
        let image = frame_from(
            frame,
            x1.max(0) as usize,
            y1.max(0) as usize,
            (x2 - x1) as usize,
            (y2 - y1) as usize,
        );
        self.last_crops.insert("pickup".into(), image.clone());
        let digest = frame_hash(&image);
        if self.frame_hashes.get("pickup") == Some(&digest) {
            return (
                self.last_pickup_events.clone(),
                self.last_pickup_raw.clone(),
                true,
            );
        }
        self.frame_hashes.insert("pickup".into(), digest);
        let (events, raw) = crate::pipeline::read_feed(&image, ocr);
        self.last_pickup_events = events.clone();
        self.last_pickup_raw = raw.clone();
        (events, raw, false)
    }
}

/// THE unified level read for a level-region crop: badge
/// template, then the bare number templates, then strict OCR.
/// The live path reads the manual level region through this
/// chain, and since 1.0.8 the Auto scan verifies level through
/// exactly the same chain. Before that, the scan's fallback
/// used only the badge template + an "LV"-prefixed OCR parse,
/// so Bruno's tight digits-only manual region (58x26 px, no
/// "LV" text in the crop) failed every scan while the live
/// read - which has the number-template step - read his Lv 18
/// fine: every 1.0.7 scan logged level "unreadable · manual
/// kept" next to a header showing the true level.
pub fn read_level_image(
    image: &Frame,
    templates: &TemplateMap,
    ocr: &dyn OcrProvider,
) -> (Option<u32>, String) {
    if let Some((badge, raw)) = template_level_from_strip(image, templates) {
        return (Some(badge), raw);
    }
    let (templated, _) = template_number_reading(image, templates, 3);
    if let Some(value) = templated {
        if (1..=100).contains(&value) {
            return (Some(value as u32), format!("LV {value} (template)"));
        }
    }
    let mut best_raw = String::new();
    for text in ocr.texts(image, 7, usize::MAX) {
        if let Some(level) = parse_level_text(&text, true) {
            return (Some(level), text);
        }
        if best_raw.is_empty() {
            best_raw = text;
        }
    }
    (None, best_raw)
}

/// Python `_strip_level`: LV-prefixed level, Classic cap 100.
fn strip_level(text: &str) -> Option<u32> {
    parse_level_text(text, false).filter(|l| *l <= 100)
}

/// Python `derive_level_strip`: strip left of the EXP region.
pub fn derive_level_strip(exp_region: [i32; 4]) -> Option<[i32; 4]> {
    let (x1, y1, x2, y2) = (exp_region[0], exp_region[1], exp_region[2], exp_region[3]);
    if x2 <= x1 || y2 <= y1 {
        return None;
    }
    let strip = [(x1 - 1050).max(0), y1, x1, y2];
    if strip[2] - strip[0] < 200 {
        return None;
    }
    Some(strip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoscan::NoOcr;
    use crate::reader::render_text;

    fn frame_from_gray(gray: &crate::reader::Gray, bright: u8) -> Frame {
        let mut rgba = Vec::with_capacity((gray.width * gray.height * 4) as usize);
        for v in &gray.px {
            let scaled = (*v as u16 * bright as u16 / 255) as u8;
            rgba.extend_from_slice(&[scaled, scaled, scaled, 255]);
        }
        Frame { width: gray.width, height: gray.height, rgba }
    }

    #[test]
    fn clamp_poll_ms_bounds() {
        assert_eq!(clamp_poll_ms(0), 700);
        assert_eq!(clamp_poll_ms(100), 300);
        assert_eq!(clamp_poll_ms(700), 700);
    }

    #[test]
    fn rate_window_rates() {
        let mut w = RateWindow::default();
        w.add(100.0, 600.0, 300.0);
        let (e, m) = w.totals(110.0, 300.0);
        assert_eq!((e, m), (600.0, 300.0));
        let (re, _) = w.rates_per_hour(110.0, 300.0);
        // span = min(300, max(60, 10)) = 60 -> 600 * 60 = 36000/h
        assert_eq!(re, 36000.0);
    }

    fn exp_frame(text: &str, bright: u8) -> Frame {
        let line = render_text(text, 2.0, 1.0);
        frame_from_gray(&line, bright)
    }

    fn exp_regions(frame: &Frame) -> (BTreeMap<String, [i32; 4]>, [i32; 4]) {
        let mut regions = BTreeMap::new();
        regions.insert(
            "exp".to_string(),
            [0, 0, frame.width as i32, frame.height as i32],
        );
        (regions, [0, 0, frame.width as i32, frame.height as i32])
    }

    #[test]
    fn live_poll_credits_exp_from_render() {
        // Default settings, fresh install: the render reader
        // drives from the first poll (1.0.2). EXP is credited
        // from the bar only, through the full gate/tracker path.
        let mut settings = LiveSettings::default();
        let mut engine = LiveEngine::new(settings, &[]);
        let mut templates = TemplateMap::new();
        let frame = exp_frame("EXP 100 [1.13%]", 255);
        let (regions, window) = exp_regions(&frame);
        let manual = HashMap::new();
        let out = engine.poll(&frame, window, &regions, &manual, &mut templates,
                              &NoOcr, &[], 1000.0, true);
        assert!(out.part_errors.is_empty(), "{:?}", out.part_errors);
        assert_eq!(engine.exp_tracker.last_exp, Some(100));
        // Second frame: +24 EXP.
        let frame2 = exp_frame("EXP 124 [1.40%]", 255);
        let out2 = engine.poll(&frame2, window, &regions, &manual, &mut templates,
                               &NoOcr, &[], 1000.7, true);
        assert!(out2.exp_accepted, "second read must accept");
        assert_eq!(engine.exp_tracker.gained, 24);
    }

    struct FixedOcr(&'static str);
    impl OcrProvider for FixedOcr {
        fn texts(&self, _frame: &Frame, _psm: u8, _max_variants: usize) -> Vec<String> {
            vec![self.0.to_string()]
        }
    }

    #[test]
    fn render_reader_drives_from_the_first_poll() {
        // Regression test for the Dec 30, 2026 dead-display bug:
        // default settings (shadow_promoted false, seed
        // templates only) must still credit EXP immediately,
        // because the render reader drives from the start. The
        // OCR stub stands in for Tesseract (absent on this
        // Linux box); its output is parsed by the same
        // Python-verified parse_exp_text.
        let mut engine = LiveEngine::default();
        assert!(!engine.settings.shadow_promoted);
        let mut templates = TemplateMap::new();
        let ocr = FixedOcr("EXP 100 [1.13%]");
        let frame = exp_frame("EXP 100 [1.13%]", 255);
        let (regions, window) = exp_regions(&frame);
        let manual = HashMap::new();
        engine.poll(&frame, window, &regions, &manual, &mut templates,
                    &ocr, &[], 2000.0, true);
        assert_eq!(engine.exp_tracker.last_exp, Some(100));
        let frame2 = exp_frame("EXP 124 [1.40%]", 255);
        let out = engine.poll(&frame2, window, &regions, &manual, &mut templates,
                              &ocr, &[], 2000.7, true);
        assert!(out.exp_accepted, "second read must accept without any promotion");
        assert_eq!(engine.exp_tracker.gained, 24);
    }

    #[test]
    fn promoter_is_diagnostics_only_and_never_gates() {
        // The fallback chain DISAGREES with the render reader
        // on every look (OCR stub reads a different EXP). The
        // promoter records the disagreement, but the session
        // still follows the render reader exactly — agreement
        // can no longer starve the display.
        let mut engine = LiveEngine::default();
        let mut templates = TemplateMap::new();
        let ocr = FixedOcr("EXP 999 [11.28%]");
        let frame_a = exp_frame("EXP 100 [1.13%]", 255);
        let frame_b = exp_frame("EXP 100 [1.13%]", 254);
        let (regions, window) = exp_regions(&frame_a);
        let manual = HashMap::new();
        let mut now = 3000.0;
        for i in 0..8 {
            let frame = if i % 2 == 0 { &frame_a } else { &frame_b };
            engine.poll(frame, window, &regions, &manual, &mut templates,
                        &ocr, &[], now, true);
            now += 0.7;
        }
        assert_eq!(engine.exp_tracker.last_exp, Some(100),
                   "render reader drives even when the fallback chain disagrees");
        let stats = engine.promoter.stats();
        assert!(stats.looks > 0, "promoter still records diagnostic looks");
        assert!(stats.disagreements > 0, "the disagreement is recorded, not acted on");
        assert!(engine.promoted, "promoted is a constant true since 1.0.2");
    }

    fn load_pgm_fixture(name: &str) -> Frame {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let data = std::fs::read(&path).expect(&path);
        let mut idx = 0usize;
        let mut tokens: Vec<String> = Vec::new();
        while tokens.len() < 4 {
            while idx < data.len() && (data[idx] as char).is_whitespace() {
                idx += 1;
            }
            if idx < data.len() && data[idx] == b'#' {
                while idx < data.len() && data[idx] != b'\n' {
                    idx += 1;
                }
                continue;
            }
            let start = idx;
            while idx < data.len() && !(data[idx] as char).is_whitespace() {
                idx += 1;
            }
            tokens.push(String::from_utf8_lossy(&data[start..idx]).to_string());
        }
        idx += 1;
        let (w, h): (u32, u32) = (tokens[1].parse().unwrap(), tokens[2].parse().unwrap());
        let px = &data[idx..idx + (w * h) as usize];
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for v in px {
            rgba.extend_from_slice(&[*v, *v, *v, 255]);
        }
        Frame { width: w, height: h, rgba }
    }

    #[test]
    fn one_read_path_bruno_crops_agree() {
        // ONE READ PATH guarantee (Dec 31, 2026 rework): the
        // unified reader and the live worker accept the SAME
        // value from Bruno's real crops, through both the
        // render route and the OCR+rescue route.
        let frame = load_pgm_fixture("bruno-exp.pgm");
        let mut templates = TemplateMap::new();
        let (reading, _) = crate::autoscan::read_exp_unified(
            &frame, &mut templates, Some(18), &NoOcr);
        assert_eq!(reading.exp, Some(5138), "{reading:?}");
        assert!(reading.confident);

        // Live worker on the same crop (whole frame as the EXP
        // region): the identical value lands in the tracker.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        let mut templates = TemplateMap::new();
        let (regions, window) = exp_regions(&frame);
        let manual = HashMap::new();
        let out = engine.poll(&frame, window, &regions, &manual, &mut templates,
                              &NoOcr, &[], 5000.0, true);
        assert!(out.exp_accepted, "live poll must accept the unified value");
        assert_eq!(engine.exp_tracker.last_exp, Some(5138));

        // OCR+rescue route: a blank frame the render reader
        // cannot read, with Bruno's exact debug OCR text
        // (5,133 at 37.46%, the 8 read as 3). Both the unified
        // reader and repeated live polls on the STATIC frame
        // must land 5,138: the rescue corrects the digit, and
        // the cached re-presentation completes confirmation
        // instead of starving it.
        let blank = Frame::new(310, 43, vec![0u8; 310 * 43 * 4]).unwrap();
        let ocr = FixedOcr("12/7021 EXP S.133137.46%1");
        let mut templates = TemplateMap::new();
        let (reading, _) = crate::autoscan::read_exp_unified(
            &blank, &mut templates, Some(18), &ocr);
        assert_eq!(reading.exp, Some(5138), "{reading:?}");
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        let mut templates = TemplateMap::new();
        let (regions, window) = exp_regions(&blank);
        let mut now = 6000.0;
        for _ in 0..4 {
            engine.poll(&blank, window, &regions, &manual, &mut templates,
                        &ocr, &[], now, true);
            now += 0.3;
        }
        assert_eq!(engine.exp_tracker.last_exp, Some(5138),
                   "static-frame polls must not starve the rescued read");
    }

    #[test]
    fn world_crop_pickup_credits_nothing_live() {
        // Bruno's negative fixture through the whole engine:
        // the pickup region over game world, OCR stub returning
        // his exact debug garble, several polls: zero mesos.
        let frame = load_pgm_fixture("bruno-pickup-world.pgm");
        let garble = "\"4\na\na) le\nwe\"\nfs\nCieew \"S\n4) aS\nAf\ninma,\ni=\n{ A i]\n() Synergy® & £435) NoFlutfGivent J\nha oP an\nee\nAS\nx3\n21)\nLO\n";
        let ocr = FixedOcr(garble);
        let mut engine = LiveEngine::default();
        let mut templates = TemplateMap::new();
        let mut regions = BTreeMap::new();
        regions.insert("pickup".to_string(),
                       [0, 0, frame.width as i32, frame.height as i32]);
        let window = [0, 0, frame.width as i32, frame.height as i32];
        let manual = HashMap::new();
        let mut now = 7000.0;
        for _ in 0..5 {
            engine.poll(&frame, window, &regions, &manual, &mut templates,
                        &ocr, &[], now, true);
            now += 0.3;
        }
        assert_eq!(engine.totals.meso_total, 0);
        assert_eq!(engine.totals.exp_total, 0);
    }

    #[test]
    fn exp_health_flips_part_status_after_five_seconds() {
        // No EXP value for >= 5 s of live running: the exp
        // part status must say so in plain language.
        let mut engine = LiveEngine::default();
        let mut templates = TemplateMap::new();
        let blank = Frame::new(310, 43, vec![0u8; 310 * 43 * 4]).unwrap();
        let (regions, window) = exp_regions(&blank);
        let manual = HashMap::new();
        engine.poll(&blank, window, &regions, &manual, &mut templates,
                    &NoOcr, &[], 8000.0, true);
        assert!(!engine.part_status.status_text().contains("not reading"));
        let out = engine.poll(&blank, window, &regions, &manual, &mut templates,
                              &NoOcr, &[], 8006.0, true);
        assert!(engine.part_status.status_text().contains("not reading"),
                "{}", engine.part_status.status_text());
        assert!(out.part_errors.iter().any(|(p, _)| p == "exp"));
    }



    #[test]
    fn idle_tick_only_counts_active_time() {
        let mut engine = LiveEngine::default();
        engine.last_activity_at = Some(100.0);
        engine.tick(100.0, true);
        engine.tick(101.0, true);
        assert_eq!(engine.active_seconds, 1.0);
        // Long past the idle timeout: no accrual.
        engine.tick(200.0, true);
        engine.tick(201.0, true);
        assert_eq!(engine.active_seconds, 1.0);
    }

    struct FeedTextOcr(&'static str);
    impl OcrProvider for FeedTextOcr {
        fn texts(&self, _frame: &Frame, psm: u8, _max_variants: usize) -> Vec<String> {
            match psm {
                6 | 11 => vec![self.0.to_string()],
                _ => Vec::new(),
            }
        }
    }

    #[test]
    fn preview_polls_count_without_a_session() {
        // 1.0.8 preview counting: polls with running = false
        // (the post-Setup preview) accumulate EXP gained and
        // mesos through the SAME engine machinery a session
        // uses, so the cards never sit at zero while Bruno is
        // visibly gaining. Nothing here starts the session
        // clock (tick is the worker's job, and the preview
        // worker never calls it), and nothing is written
        // anywhere - the engine is simply dropped. The feed
        // text below also carries an item line: since the
        // Jan 1, 2027 removal the feed is parsed for meso
        // lines only, so it must credit nothing (the
        // parse-level proof is pickup's meso-only test).
        let mut settings = LiveSettings::default();
        let mut engine = LiveEngine::new(settings, &[]);
        let mut templates = TemplateMap::new();
        let ocr = FeedTextOcr(
            "Orange Mushroom Cap x1 earned. (Etc)\nYou have gained mesos (+19)",
        );
        let manual = HashMap::new();

        let frame = exp_frame("EXP 100 [1.13%]", 255);
        let (mut regions, window) = exp_regions(&frame);
        regions.insert("pickup".to_string(), [0, 0, 40, 20]);
        engine.poll(&frame, window, &regions, &manual, &mut templates,
                    &ocr, &[], 1000.0, false);
        assert_eq!(engine.exp_tracker.last_exp, Some(100));
        // First poll already: the feed's meso line is
        // credited (the meso display must move within a poll
        // or two, not at a save boundary).
        assert_eq!(engine.totals.meso_total, 19);
        assert_eq!(engine.meso_picked_up(), 19);

        // EXP rises; the same physical feed lines are re-read
        // (corner pixel flipped so the hash changes) and must
        // NOT credit twice.
        let mut frame2 = exp_frame("EXP 124 [1.40%]", 255);
        frame2.rgba[4] = 200;
        engine.poll(&frame2, window, &regions, &manual, &mut templates,
                    &ocr, &[], 1000.7, false);
        assert_eq!(engine.exp_tracker.gained, 24, "preview counts EXP gained");
        assert_eq!(engine.totals.meso_total, 19, "one physical line, one credit");
        assert_eq!(engine.meso_picked_up(), 19);
        assert_eq!(engine.active_seconds, 0.0, "preview never runs the session clock");
    }

    #[test]
    fn badge_read_never_sets_or_verifies_level() {
        // The Jan 1, 2027 "Lv 2" hole, closed by construction:
        // a badge/level-region read that disagrees with the
        // EXP-derived level is a cross-check note only. It
        // must not move level_detector.current, must not set
        // last_known, and the disagreement must surface as a
        // part error.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        let exp = ExpReading::default();
        let mut outcome = PollOutcome::default();
        engine.handle_reading(
            &exp,
            false,
            Vec::new(),
            "",
            false,
            (None, String::new(), false, false),
            (Some(2), "2".to_string(), "LV badge (auto)".to_string()),
            None,
            0.0,
            true,
            &mut outcome,
        );
        assert_eq!(engine.level_detector.current, Some(18));
        assert_eq!(engine.level_detector.last_known, Some(18));
        assert!(
            outcome
                .part_errors
                .iter()
                .any(|(p, e)| p == "level" && e.contains("Lv 2") && e.contains("Lv 18")),
            "{:?}",
            outcome.part_errors
        );
        // An agreeing badge is silent and also changes nothing.
        let mut outcome2 = PollOutcome::default();
        engine.handle_reading(
            &exp,
            false,
            Vec::new(),
            "",
            false,
            (None, String::new(), false, false),
            (Some(18), "18".to_string(), "LV badge (auto)".to_string()),
            None,
            1.0,
            true,
            &mut outcome2,
        );
        assert_eq!(engine.level_detector.current, Some(18));
        assert!(outcome2.part_errors.is_empty(), "{:?}", outcome2.part_errors);
    }

    #[test]
    fn badge_disagreement_hidden_from_status_while_exp_healthy() {
        // v1.0.12 live play: the badge templates only ever
        // had real exemplars for digits 1 and 8, so the
        // cross-check misreads on most polls ("badge reads
        // Lv 88, EXP says Lv 19") while EXP overrules it
        // every time. The disagreement must stay in
        // outcome.part_errors (the diagnostics log records
        // it verbatim) but never reach the user-facing part
        // status while the poll's EXP read is confident and
        // accepted; an EXP-less poll still surfaces it, and
        // a badge error latched by such a poll clears on the
        // next healthy one instead of sticking all session.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(19);
        engine.level_detector.last_known = Some(19);
        engine.exp_tracker.level = Some(19);

        // Poll 1: EXP not reading (the production shape of a
        // value-less read: explicitly unconfident), badge
        // disagrees. The note surfaces exactly as always.
        let mut out1 = PollOutcome::default();
        engine.handle_reading(
            &ExpReading { confident: false, ..Default::default() },
            false,
            Vec::new(),
            "",
            false,
            (None, String::new(), false, false),
            (Some(88), "88".to_string(), "LV badge (auto)".to_string()),
            None,
            2000.0,
            true,
            &mut out1,
        );
        assert!(!out1.exp_confident);
        engine.finish_poll(&mut out1, false, 2000.0, true);
        assert!(
            out1.part_errors
                .iter()
                .any(|(p, e)| p == "level" && e.contains("Lv 88")),
            "{:?}",
            out1.part_errors
        );
        assert!(
            engine
                .part_status
                .status_text()
                .contains("badge reads Lv 88, EXP says Lv 19"),
            "{}",
            engine.part_status.status_text()
        );

        // Poll 2: a confident EXP read the engine accepts,
        // with the same disagreeing badge. Diagnostics keep
        // the entry; the status text must not mention the
        // badge at all, and poll 1's latched error clears.
        // (Lv 19 needs 16,680: 500 @ 3.00%.)
        let reading = ExpReading {
            exp: Some(500),
            percent: Some(3.00),
            level: None,
            raw: "EXP 500 [3.00%] (strip)".into(),
            confident: true,
            source: "status strip".into(),
            score: 0.0,
        };
        let mut out2 = PollOutcome::default();
        engine.handle_reading(
            &reading,
            false,
            Vec::new(),
            "",
            false,
            (None, String::new(), false, false),
            (Some(88), "88".to_string(), "LV badge (auto)".to_string()),
            None,
            2000.7,
            true,
            &mut out2,
        );
        assert!(out2.exp_confident && out2.exp_accepted, "{out2:?}");
        engine.finish_poll(&mut out2, true, 2000.7, true);
        assert!(
            out2.part_errors
                .iter()
                .any(|(p, e)| p == "level" && e.contains("Lv 88")),
            "diagnostics evidence lost: {:?}",
            out2.part_errors
        );
        let status = engine.part_status.status_text();
        assert!(!status.contains("badge"), "status: {status}");
        assert!(!status.contains("level:"), "status: {status}");
        assert_eq!(engine.level_detector.current, Some(19));
    }

    /// Drive one confident status-strip reading through the
    /// engine glue (the shape glyph reads take in production).
    fn drive_strip(engine: &mut LiveEngine, exp: i64, percent: f64, now: f64) -> PollOutcome {
        let reading = ExpReading {
            exp: Some(exp),
            percent: Some(percent),
            level: None,
            raw: format!("EXP {exp} [{percent:.2}%] (strip)"),
            confident: true,
            source: "status strip".into(),
            score: 0.0,
        };
        let mut outcome = PollOutcome::default();
        engine.handle_reading(
            &reading,
            false,
            Vec::new(),
            "",
            false,
            (None, String::new(), false, false),
            (None, String::new(), String::new()),
            None,
            now,
            true,
            &mut outcome,
        );
        outcome
    }

    #[test]
    fn ocr_garble_never_becomes_an_exp_candidate() {
        // Jan 1, 2027 regression (OCR FALLBACK VETO): the two
        // real garble strings the fallback token scan turned
        // into EXP 4284 and EXP 105. Neither contains a
        // well-formed EXP line, so the unified reader must
        // produce nothing from them, and repeated live polls
        // on an unreadable frame must land nothing.
        for garble in [
            "Pie 42B4/ JOH) PAP 14.65 /7| 4S BBS)",
            "hier soa 7) PAP 10S bss)",
        ] {
            let blank = Frame::new(310, 43, vec![0u8; 310 * 43 * 4]).unwrap();
            let ocr = FixedOcr(garble);
            let mut templates = TemplateMap::new();
            let (reading, _) =
                crate::autoscan::read_exp_unified(&blank, &mut templates, Some(18), &ocr);
            assert_eq!(reading.exp, None, "garble: {garble}");
            assert_eq!(reading.percent, None, "garble: {garble}");

            let mut engine = LiveEngine::default();
            let mut templates = TemplateMap::new();
                let (regions, window) = exp_regions(&blank);
            let manual = HashMap::new();
            let mut now = 500.0;
            for _ in 0..4 {
                engine.poll(&blank, window, &regions, &manual, &mut templates,
                            &ocr, &[], now, true);
                now += 0.7;
            }
            assert_eq!(engine.exp_tracker.last_exp, None, "garble: {garble}");
            assert_eq!(engine.exp_tracker.gained, 0);
            assert_eq!(engine.exp_tracker.level, None);
        }
    }

    #[test]
    fn poisoned_state_self_heals_to_true_readings() {
        // Jan 1, 2027 poison (SELF-HEAL + CONFIG REPAIR):
        // engine state sits at Lv 80 with garbage anchors
        // while the character is Lv 19. The true readings are
        // rejected for contradicting the state, but they agree
        // with each other — three in a row re-sync the state
        // (tracker, last known) with zero gain.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(80);
        engine.level_detector.last_known = Some(80);
        engine.exp_tracker.level = Some(80);
        engine.exp_tracker.baseline_exp = Some(1745);
        engine.exp_tracker.last_exp = Some(1745);
        engine.exp_tracker.baseline_percent = Some(5.0);
        engine.exp_tracker.last_percent = Some(5.0);
        engine.exp_tracker.baseline_level = Some(80);
        // Lv 19 needs 16,680: 334 @ 2.00%, 400 @ 2.40%, 470 @ 2.82%.
        let o1 = drive_strip(&mut engine, 334, 2.00, 100.0);
        assert!(o1.state_resync.is_none());
        let o2 = drive_strip(&mut engine, 400, 2.40, 100.7);
        assert!(o2.state_resync.is_none());
        let o3 = drive_strip(&mut engine, 470, 2.82, 101.4);
        assert_eq!(o3.state_resync, Some((19, 470, 2.82)));
        assert_eq!(o3.level_corrected, Some(19));
        assert_eq!(engine.level_detector.current, Some(19));
        assert_eq!(engine.level_detector.last_known, Some(19));
        assert_eq!(engine.exp_tracker.level, Some(19));
        assert_eq!(engine.exp_tracker.last_exp, Some(470));
        assert_eq!(engine.exp_tracker.last_percent, Some(2.82));
        assert_eq!(engine.exp_tracker.gained, 0, "re-sync credits zero gain");
        // The next true read is accepted normally again, and
        // the outcome carries the reading's own percent.
        let o4 = drive_strip(&mut engine, 500, 3.00, 102.1);
        assert!(o4.exp_accepted);
        assert_eq!(o4.exp_percent, Some(3.00));
        assert_eq!(engine.exp_tracker.gained, 30);
    }

    #[test]
    fn jan1_replay_true_numbers_win() {
        // Item-6 fixture: replay the shape of Jan 1, 2027 —
        // healthy climb, a percent-only poison attempt, the
        // garble candidates the old fallback produced, then
        // the real level-up. Final level, current EXP and
        // gained EXP must be the TRUE ones (the live session
        // showed Lv 80 and +34,865).
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        engine.exp_tracker.level = Some(18);
        // Healthy climb at Lv 18 (needs 13,716).
        drive_strip(&mut engine, 12489, 91.05, 1000.0);
        drive_strip(&mut engine, 12600, 91.86, 1000.7);
        assert_eq!(engine.exp_tracker.gained, 111);
        // Poison attempt 1: one percent-only 5.0% read (the
        // latch that flipped state on Jan 1). Nothing latches.
        let mut stray = ExpReading::default();
        stray.percent = Some(5.0);
        stray.confident = true;
        stray.source = "render".into();
        let mut out = PollOutcome::default();
        engine.handle_reading(
            &stray, false, Vec::new(), "", false,
            (None, String::new(), false, false),
            (None, String::new(), String::new()),
            None, 1001.4, true, &mut out,
        );
        assert_eq!(engine.exp_tracker.level, Some(18));
        assert_eq!(engine.exp_tracker.last_percent, Some(91.86));
        assert_eq!(engine.exp_tracker.gained, 111);
        // Poison attempt 2: the percentless garble candidates
        // (4284 / 105, unconfident OCR) the pre-veto fallback
        // produced, driven twice each — the old flow accepted
        // agreeing candidates. Level and gains must not move.
        let mut now = 1002.1;
        for g in [4284, 4284, 105, 105] {
            let garble = ExpReading {
                exp: Some(g),
                percent: None,
                level: None,
                raw: "garble".into(),
                confident: false,
                source: "ocr".into(),
                score: 0.0,
            };
            let mut o = PollOutcome::default();
            engine.handle_reading(
                &garble, false, Vec::new(), "", false,
                (None, String::new(), false, false),
                (None, String::new(), String::new()),
                None, now, true, &mut o,
            );
            now += 0.7;
        }
        assert_eq!(engine.exp_tracker.level, Some(18));
        assert_eq!(engine.exp_tracker.last_exp, Some(12600));
        assert_eq!(engine.exp_tracker.gained, 111);
        // The climb resumes and the real level-up lands.
        drive_strip(&mut engine, 13500, 98.43, 1005.6);
        assert_eq!(engine.exp_tracker.gained, 1011);
        drive_strip(&mut engine, 150, 0.90, 1006.3);
        drive_strip(&mut engine, 150, 0.90, 1007.0);
        drive_strip(&mut engine, 334, 2.00, 1007.7);
        assert_eq!(engine.level_detector.current, Some(19));
        assert_eq!(engine.exp_tracker.level, Some(19));
        assert_eq!(engine.exp_tracker.last_exp, Some(334));
        // 111 + 900 climb, +365 level-up credit, +184 after
        // the level-up. No poison transition contributed
        // anything. (The level-up credit is 365, not the
        // table-exact 366: the tracker derives the boundary
        // remainder from the displayed percent — 13,500 at
        // 98.43% implies a 13,715 requirement — the Python
        // port's long-standing rounding, not poison.)
        assert_eq!(engine.exp_tracker.gained, 1560);
    }








    #[test]
    fn meso_ledger_reconciles_through_handle_reading() {
        // Bruno's inventory sequence through the whole engine
        // glue (tracker tiers + ledger anchors): 2,026 ->
        // 2,940 -> 2,900 (spend) -> 2,950 picks up exactly
        // 964, with a discrepancy logged at every anchor where
        // the (silent) feed and the delta disagree.
        let mut engine = LiveEngine::default();
        let exp = ExpReading::default();
        let mut outcome = PollOutcome::default();
        let mut drive = |engine: &mut LiveEngine, value: i64, now: f64, outcome: &mut PollOutcome| {
            engine.handle_reading(
                &exp,
                false,
                Vec::new(),
                "",
                false,
                (Some(value), String::new(), false, false),
                (None, String::new(), "level region".to_string()),
                None,
                now,
                true,
                outcome,
            );
        };
        drive(&mut engine, 2026, 0.0, &mut outcome);
        drive(&mut engine, 2026, 4.0, &mut outcome);
        assert_eq!(engine.meso_tracker.last, Some(2026));
        assert_eq!(engine.meso_picked_up(), 0, "first reading is a baseline");
        drive(&mut engine, 2940, 8.0, &mut outcome);
        drive(&mut engine, 2940, 12.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 914);
        drive(&mut engine, 2900, 16.0, &mut outcome);
        drive(&mut engine, 2900, 20.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 914, "the spend never counts");
        drive(&mut engine, 2950, 24.0, &mut outcome);
        drive(&mut engine, 2950, 28.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 964);
        assert_eq!(outcome.meso_discrepancies.len(), 3);
        assert_eq!(outcome.meso_discrepancies[0].delta, 914);
        assert!(outcome.meso_discrepancies[1].spend_window);
        assert_eq!(outcome.meso_discrepancies[2].delta, 50);
        // The banked figure counts gains only: the spend
        // moved the baseline with it (meso latency round),
        // so gained() is the full 964 picked up, not the
        // net-of-spend 924 it used to report.
        assert_eq!(engine.meso_tracker.gained(), 964);
    }

    fn drive_meso(
        engine: &mut LiveEngine,
        events: Vec<PickupEvent>,
        meso: (Option<i64>, String, bool, bool),
        now: f64,
        outcome: &mut PollOutcome,
    ) {
        let exp = ExpReading::default();
        engine.handle_reading(
            &exp,
            false,
            events,
            "",
            false,
            meso,
            (None, String::new(), "level region".to_string()),
            None,
            now,
            true,
            outcome,
        );
    }

    fn meso_event(amount: i64) -> PickupEvent {
        let mut ev = PickupEvent::new("meso", amount);
        ev.raw = format!("You have gained mesos (+{amount})");
        ev.confidence = 0.9;
        ev
    }

    fn no_meso() -> (Option<i64>, String, bool, bool) {
        (None, String::new(), false, false)
    }

    fn assert_meso_healthy(engine: &LiveEngine, peak: &mut i64) {
        let picked = engine.meso_picked_up();
        assert!(picked >= *peak, "picked_up stepped down: {picked} < {peak}");
        *peak = picked;
        assert!(
            engine.meso_tracker.gained() >= 0,
            "gained went negative: {}",
            engine.meso_tracker.gained()
        );
    }

    #[test]
    fn meso_spend_never_poisons_picked_up_or_gained() {
        // Bruno's Jan 1, 2027 live slice, replayed exactly:
        // balance 455,999; feed credits 1,036 then 523 more
        // (picked up peaks at 1,559); a 15,093 spend drops
        // the balance to 440,906; the next reading lands at
        // 442,003. Before the meso latency fix this froze
        // inventory_mesos for minutes (two-sighting tiers x
        // the 4 s panel clock x CNN vetoes), sat
        // inventory_gained at -14,831 for the rest of the
        // session, and stepped meso_picked_up DOWN when a
        // reading finally landed. Assert after EVERY step:
        // picked_up never steps down, gained never goes
        // negative, and each exact-grade reading confirms on
        // ONE sighting.
        let mut engine = LiveEngine::default();
        let mut outcome = PollOutcome::default();
        let exact = |v: i64| (Some(v), String::new(), false, true);
        let mut peak = 0i64;
        // Baseline: one exact sighting confirms it.
        drive_meso(&mut engine, Vec::new(), exact(455_999), 0.0, &mut outcome);
        assert_eq!(
            engine.meso_tracker.last,
            Some(455_999),
            "baseline after ONE exact sighting"
        );
        assert_eq!(engine.meso_picked_up(), 0);
        assert_eq!(
            outcome.meso_note, "accepted 455999 on one exact-grade sighting",
            "the diagnostics note names the evidence"
        );
        assert_meso_healthy(&engine, &mut peak);
        // Feed credits land promptly (provisional).
        drive_meso(&mut engine, vec![meso_event(1036)], no_meso(), 1.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 1_036);
        assert_meso_healthy(&engine, &mut peak);
        drive_meso(&mut engine, vec![meso_event(523)], no_meso(), 5.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 1_559);
        assert_meso_healthy(&engine, &mut peak);
        // The spend: one exact sighting of 440,906 confirms
        // it at the tracker; the baseline moves with it. In
        // the endpoint ledger the drop is a PENDING spend
        // until the lower balance sustains (readings
        // spanning 5 s) — picked_up is undisturbed either
        // way, because the settled balance carries the drop
        // implicitly.
        drive_meso(&mut engine, Vec::new(), exact(440_906), 6.0, &mut outcome);
        assert_eq!(
            engine.meso_tracker.last,
            Some(440_906),
            "spend confirmed on ONE exact sighting"
        );
        assert_eq!(engine.meso_picked_up(), 1_559, "the spend never counts");
        assert_eq!(engine.meso_tracker.gained(), 0, "a spend is not negative gain");
        assert_eq!(engine.meso_ledger.confirmed_spends(), 0, "the spend is still pending");
        assert_meso_healthy(&engine, &mut peak);
        // The lower balance sustains: two more readings
        // spanning 5 s confirm the spend in the ledger
        // (feed-implied 16,652), and the derived figure
        // does not move — the confirmation only names what
        // the endpoints already said.
        drive_meso(&mut engine, Vec::new(), exact(440_906), 8.0, &mut outcome);
        drive_meso(&mut engine, Vec::new(), exact(440_906), 11.0, &mut outcome);
        assert_eq!(engine.meso_ledger.confirmed_spends(), 16_652);
        assert_eq!(engine.meso_picked_up(), 1_559, "confirmation is continuous");
        assert_meso_healthy(&engine, &mut peak);
        // Farming resumes: 442,003 confirms on one sighting;
        // the endpoint delta (1,097) covers the gains since
        // the spend, credited once.
        drive_meso(&mut engine, Vec::new(), exact(442_003), 12.0, &mut outcome);
        assert_eq!(engine.meso_tracker.last, Some(442_003));
        assert_eq!(engine.meso_picked_up(), 1_559 + 1_097);
        assert_eq!(engine.meso_tracker.gained(), 1_097);
        assert_meso_healthy(&engine, &mut peak);
        // The spend window was audited as a spend.
        assert!(
            outcome
                .meso_discrepancies
                .iter()
                .any(|d| d.spend_window && d.delta == -15_093),
            "discrepancies: {:?}",
            outcome.meso_discrepancies
        );
        // Diagnostics notes for the two failure shapes: a
        // rejected read names its reason, an unconfirmed one
        // names the confirmation state.
        drive_meso(
            &mut engine,
            Vec::new(),
            (None, "readers disagree".to_string(), false, false),
            8.0,
            &mut outcome,
        );
        assert_eq!(outcome.meso_note, "rejected: readers disagree");
        drive_meso(
            &mut engine,
            Vec::new(),
            (Some(500_000), String::new(), false, false),
            9.0,
            &mut outcome,
        );
        assert_eq!(
            outcome.meso_note,
            "awaiting a repeat sighting of 500000 (seen 1x); read 500000 unconfirmed"
        );
    }

    #[test]
    fn meso_shop_spend_keeps_feed_credits() {
        // The other half of Bruno's slice: the spend happens
        // in a shop, so an excluded read intervenes and the
        // post-shop anchor re-baselines. The re-baseline used
        // to DISCARD the window's feed credits — the live
        // step-down from 1,559 to 875. Now the feed sum
        // stands and the total never steps down.
        let mut engine = LiveEngine::default();
        let mut outcome = PollOutcome::default();
        let exact = |v: i64| (Some(v), String::new(), false, true);
        drive_meso(&mut engine, Vec::new(), exact(455_999), 0.0, &mut outcome);
        drive_meso(&mut engine, vec![meso_event(1036)], no_meso(), 1.0, &mut outcome);
        drive_meso(
            &mut engine,
            Vec::new(),
            (None, "shop or trade window open".to_string(), true, false),
            2.0,
            &mut outcome,
        );
        assert_eq!(
            outcome.meso_note,
            "shop or trade window open - inventory readings paused"
        );
        drive_meso(&mut engine, vec![meso_event(523)], no_meso(), 5.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 1_559);
        drive_meso(&mut engine, Vec::new(), exact(440_906), 6.0, &mut outcome);
        assert_eq!(engine.meso_tracker.last, Some(440_906));
        assert_eq!(
            engine.meso_picked_up(),
            1_559,
            "re-baseline must not discard feed credits"
        );
        assert_eq!(engine.meso_tracker.gained(), 0);
    }

    #[test]
    fn meso_phantom_leading_digit_miss_never_credits() {
        // Bruno's Jan 1, 2027 v1.0.15 live incident, replayed
        // exactly: confirmed balance 447,335, feed total 168,
        // picked up at its honest 210 — then the finder drops
        // the leading '4' and reads 47,335, exact-grade. The
        // old code refused the single sighting but let the
        // tiered fallback confirm the identical misread
        // within seconds, logged a -400,000 "spend", and
        // credited the +400,000 return as a pickup
        // (meso_picked_up jumped to 400,210). Assert after
        // every step: the miss never confirms, picked up
        // never moves, gained never credits the phantom, and
        // the note names the guard.
        let mut engine = LiveEngine::default();
        let mut outcome = PollOutcome::default();
        let exact = |v: i64| (Some(v), String::new(), false, true);
        // Feed credits land before the first anchor
        // (provisional, as live).
        drive_meso(
            &mut engine,
            vec![meso_event(100), meso_event(68)],
            no_meso(),
            0.0,
            &mut outcome,
        );
        assert_eq!(engine.meso_picked_up(), 168);
        // The true balance confirms on one exact sighting.
        drive_meso(&mut engine, Vec::new(), exact(447_335), 1.0, &mut outcome);
        assert_eq!(engine.meso_tracker.last, Some(447_335));
        assert_eq!(outcome.meso_note, "accepted 447335 on one exact-grade sighting");
        // A little more feed: the honest total is 210.
        drive_meso(&mut engine, vec![meso_event(42)], no_meso(), 2.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 210);
        assert_eq!(engine.meso_tracker.gained(), 0);
        // The phantom read: refused, and the note says why.
        drive_meso(&mut engine, Vec::new(), exact(47_335), 3.0, &mut outcome);
        assert!(!outcome.meso_accepted);
        assert_eq!(
            outcome.meso_note,
            "rejected: looks like a missed leading digit of 447335"
        );
        assert_eq!(engine.meso_tracker.last, Some(447_335));
        assert_eq!(engine.meso_picked_up(), 210);
        // It repeats identically for a while (a deterministic
        // misread does): refused every time, on both the
        // exact path and, mixed in, the plain tiered path.
        for i in 0..10 {
            let meso = if i % 2 == 0 {
                exact(47_335)
            } else {
                (Some(47_335), String::new(), false, false)
            };
            drive_meso(&mut engine, Vec::new(), meso, 4.0 + i as f64, &mut outcome);
            assert!(!outcome.meso_accepted, "sighting {i} confirmed the miss");
            assert_eq!(engine.meso_tracker.last, Some(447_335));
            assert_eq!(engine.meso_picked_up(), 210);
            assert_eq!(engine.meso_tracker.gained(), 0);
        }
        // The true balance is read again: nothing to
        // reconcile, no windfall, and no ±400,000 swing was
        // ever logged as a discrepancy.
        drive_meso(&mut engine, Vec::new(), exact(447_335), 30.0, &mut outcome);
        assert_eq!(engine.meso_tracker.last, Some(447_335));
        assert_eq!(engine.meso_picked_up(), 210);
        assert_eq!(engine.meso_tracker.gained(), 0);
        assert!(
            outcome
                .meso_discrepancies
                .iter()
                .all(|d| d.delta.abs() < 400_000),
            "discrepancies: {:?}",
            outcome.meso_discrepancies
        );
    }

    #[test]
    fn meso_garbage_storm_never_exceeds_the_endpoint_ceiling() {
        // Bruno's Jan 1, 2027 v1.0.16 live incident, replayed
        // from his diagnostics log: confirmed balance
        // ~450,786; a garbage panel read of 228 confirmed
        // "after repeat sightings" (it is NOT a leading-digit
        // miss of 450,786, so the v1.0.16 refusal missed it);
        // a -450,558 "spend" re-baselined the tracker to 228;
        // reads flip-flopped 228 -> 10,001 -> 228; when the
        // true 451,029 landed, the +450,801 delta credited
        // and the feed cap's sustain-release released ~448k
        // more. The session ended at picked_up 905,229
        // against a balance of 452,292 and a feed total of
        // 779. Bruno, verbatim: "it shouldnt be saying I
        // picked up 905229 mesos when It sees I only have
        // 452292 mesos in my inventory".
        //
        // Under endpoint accounting the invariant is
        // structural: picked_up <= (confirmed balance -
        // session start balance) + confirmed spends, with
        // the feed allowed to lead only provisionally
        // between confirmed readings. This replay asserts
        // the concrete figure after EVERY step.
        let mut engine = LiveEngine::default();
        let mut outcome = PollOutcome::default();
        let exact = |v: i64| (Some(v), String::new(), false, true);
        let tiered = |v: i64| (Some(v), String::new(), false, false);
        // Session start: the first confirmed reading
        // anchors the start balance.
        drive_meso(&mut engine, Vec::new(), exact(450_786), 0.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 0);
        assert_eq!(engine.meso_ledger.start_balance(), Some(450_786));
        // Honest feed pickups lead provisionally.
        drive_meso(
            &mut engine,
            vec![meso_event(120), meso_event(80)],
            no_meso(),
            1.0,
            &mut outcome,
        );
        assert_eq!(engine.meso_picked_up(), 200);
        // The garbage storm: 228 on both paths, repeatedly.
        // Deterministic garbage repeats identically — the
        // old tiers confirmed it on the 8th sighting. Now
        // every sighting is refused as a wild swing.
        for i in 0..8 {
            let now = 2.0 + i as f64 * 2.0;
            drive_meso(&mut engine, Vec::new(), exact(228), now, &mut outcome);
            assert!(!outcome.meso_accepted, "exact 228 confirmed at {now}");
            assert!(
                outcome.meso_note.contains("wildly out of line"),
                "note at {now}: {}",
                outcome.meso_note
            );
            drive_meso(&mut engine, Vec::new(), tiered(228), now + 1.0, &mut outcome);
            assert!(!outcome.meso_accepted, "tiered 228 confirmed at {now}");
            assert_eq!(engine.meso_tracker.last, Some(450_786));
            assert_eq!(engine.meso_picked_up(), 200);
            assert_eq!(engine.meso_tracker.gained(), 0);
        }
        // The flip-flop: a second incompatible garbage
        // value appears, then the first one again. The
        // panel is marked unreadable; still nothing
        // confirms, and no spend is recorded.
        drive_meso(&mut engine, Vec::new(), exact(10_001), 42.0, &mut outcome);
        assert!(!outcome.meso_accepted);
        assert!(engine.meso_tracker.panel_unreadable());
        assert!(
            outcome.meso_note.contains("flip-flopping"),
            "note: {}",
            outcome.meso_note
        );
        drive_meso(&mut engine, Vec::new(), tiered(228), 44.0, &mut outcome);
        assert!(!outcome.meso_accepted);
        assert_eq!(engine.meso_tracker.last, Some(450_786));
        assert_eq!(engine.meso_picked_up(), 200);
        assert_eq!(engine.meso_ledger.confirmed_spends(), 0);
        // A panel-not-found stretch; the feed keeps
        // crediting small honest pickups (provisional).
        drive_meso(&mut engine, vec![meso_event(100)], no_meso(), 50.0, &mut outcome);
        drive_meso(&mut engine, vec![meso_event(82)], no_meso(), 60.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 382);
        // The true balance returns. The endpoint figure is
        // 451,029 - 450,786 = 243: the provisional feed
        // lead (382) reconciles DOWN to it, the ceiling
        // binds, and the note says so.
        drive_meso(&mut engine, Vec::new(), exact(451_029), 101.0, &mut outcome);
        assert!(outcome.meso_accepted);
        assert!(!engine.meso_tracker.panel_unreadable());
        assert_eq!(engine.meso_picked_up(), 243);
        assert!(
            outcome.meso_note.contains("held at the inventory-supported total"),
            "note: {}",
            outcome.meso_note
        );
        // Small true gains to the session's end balance,
        // feed total 779 in all. picked_up ends at the
        // honest derived figure: 452,292 - 450,786 = 1,506,
        // with zero confirmed spends — not 905,229.
        drive_meso(&mut engine, vec![meso_event(50)], no_meso(), 103.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 293);
        drive_meso(&mut engine, Vec::new(), exact(451_500), 106.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 714);
        drive_meso(&mut engine, vec![meso_event(200)], no_meso(), 110.0, &mut outcome);
        drive_meso(&mut engine, vec![meso_event(147)], no_meso(), 115.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 1_061);
        drive_meso(&mut engine, Vec::new(), exact(452_292), 121.0, &mut outcome);
        assert_eq!(engine.meso_picked_up(), 1_506);
        assert_eq!(engine.meso_ledger.confirmed_spends(), 0);
        assert_eq!(engine.meso_ledger.derived(), 1_506);
        assert!(
            outcome
                .meso_discrepancies
                .iter()
                .all(|d| d.delta.abs() <= 1_000),
            "no phantom swing was ever logged: {:?}",
            outcome.meso_discrepancies
        );
    }

    #[test]
    fn read_level_image_reads_digits_only_crop() {
        // The unified level read on a tight digits-only crop -
        // the exact shape of Bruno's manual level region
        // (58x26, no "LV" text) that the pre-1.0.8 scan could
        // not read. Template leg: learn the digits from the
        // crop (the engine's auto-learn), then read them back.
        let img = render_text("18", 2.0, 1.0);
        let frame = frame_from_gray(&img, 255);
        let mut templates = TemplateMap::new();
        let learned = learn_digit_templates(&mut templates, &frame, "18", 10);
        assert!(learned > 0, "digits learned from the crop");
        let (value, raw) = read_level_image(&frame, &templates, &NoOcr);
        assert_eq!(value, Some(18), "raw: {raw}");
        // OCR leg: strict bare-number parse, same chain.
        let blank = Frame::new(58, 26, vec![0u8; 58 * 26 * 4]).unwrap();
        let (value, _) = read_level_image(&blank, &TemplateMap::new(), &FixedOcr("18"));
        assert_eq!(value, Some(18));
    }

    fn fixture_frame(name: &str, w: u32, h: u32) -> Frame {
        let mut path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/fixtures");
        path.push(name);
        let raw = std::fs::read(&path).expect("fixture readable");
        Frame::new(w, h, raw).expect("fixture frame")
    }

    #[test]
    fn pipeline_poll_reads_the_jan1_strip_end_to_end() {
        // The wired pipeline on a real frame: the anchor is
        // found, the CNN reads the EXP line, and the engine
        // lands the true value (6,173 @ 45.01%, Lv 18)
        // through the unchanged gate/tracker path.
        let mut engine = LiveEngine::default();
        let mut templates = TemplateMap::new();
        let frame = fixture_frame("jan1-strip.rgba", 1922, 130);
        let window = [0, 0, 1922, 130];
        let regions = BTreeMap::new();
        let manual = HashMap::new();
        let mut outcome = None;
        for i in 0..3 {
            let out = engine.poll_with_pipeline(
                &frame, window, &regions, &manual, &mut templates, &NoOcr, &[],
                3000.0 + i as f64 * 0.7, true,
            );
            assert_eq!(out.read_path, "pipeline");
            assert!(out.anchor_score.unwrap_or(0.0) >= crate::anchor::ACCEPT_SCORE);
            outcome = Some(out);
        }
        let _ = outcome;
        assert_eq!(engine.exp_tracker.last_exp, Some(6173));
        assert_eq!(engine.level_detector.current, Some(18));
        assert_eq!(engine.anchor_miss_streak, 0);
    }

    #[test]
    fn anchor_miss_falls_back_and_surfaces_when_sustained() {
        // A frame with no button cluster: every poll takes
        // the fallback path and says so; after the surface
        // threshold the status line names the backup reader
        // in plain language.
        let mut engine = LiveEngine::default();
        let mut templates = TemplateMap::new();
        let frame = Frame::new(800, 600, vec![0u8; 800 * 600 * 4]).unwrap();
        let window = [0, 0, 800, 600];
        let regions = BTreeMap::new();
        let manual = HashMap::new();
        for i in 0..ANCHOR_MISS_SURFACE {
            let out = engine.poll_with_pipeline(
                &frame, window, &regions, &manual, &mut templates, &NoOcr, &[],
                4000.0 + i as f64 * 0.7, true,
            );
            assert_eq!(out.read_path, "fallback");
            assert_eq!(out.anchor_miss_streak, i + 1);
            assert!(out.anchor_score.is_none());
        }
        let status = engine.part_status.status_text();
        assert!(
            status.contains("status bar buttons not found - using the backup reader"),
            "status: {status}"
        );
    }
}
