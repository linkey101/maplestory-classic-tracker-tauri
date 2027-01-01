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

use crate::autoscan::{
    meso_region_acceptable, read_exp_image, read_pickup_image, render_reading, OcrProvider,
};
use crate::exp_tracker::{BadExpStatusGate, ExpTracker, ExpUpdate, LevelDetector};
use crate::gate::{ConfirmationGate, ExpReading, ReadingPair, ShadowPromoter};
use crate::levelmath::exp_level_sync_candidate;
use crate::ocr_parse::{parse_level_text, parse_meso_text};
use crate::pickup::{
    FrameLineTracker, KnownItems, MesoDiscrepancy, MesoInventoryTracker, MesoLedger, PickupEvent,
    PickupTotals,
};
use crate::autoscan::MapSessionTracker;
use crate::detector::{DetectorMonster, MonsterDetector};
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

/// Python `capped_kill_increment`.
pub fn capped_kill_increment(delta_exp: f64, monster_exp: f64) -> f64 {
    if delta_exp <= 0.0 {
        return 0.0;
    }
    if monster_exp <= 0.0 {
        return 1.0;
    }
    (delta_exp / monster_exp).min(20.0)
}

// ------------------------------------------------------------ RateWindow

/// Rolling totals for the last 5 and 15 minutes (Python
/// `RateWindow`).
#[derive(Debug, Default)]
pub struct RateWindow {
    pub events: VecDeque<(f64, f64, f64, f64)>, // (time, exp, meso, kills)
}

impl RateWindow {
    pub fn reset(&mut self) {
        self.events.clear();
    }

    pub fn add(&mut self, now: f64, exp: f64, meso: f64, kills: f64) {
        if exp != 0.0 || meso != 0.0 || kills != 0.0 {
            self.events.push_back((now, exp, meso, kills));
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

    pub fn totals(&mut self, now: f64, window_seconds: f64) -> (f64, f64, f64) {
        self.prune(now);
        let (mut exp, mut meso, mut kills) = (0.0, 0.0, 0.0);
        for (when, e, m, k) in &self.events {
            if now - when <= window_seconds {
                exp += e;
                meso += m;
                kills += k;
            }
        }
        (exp, meso, kills)
    }

    pub fn rates_per_hour(&mut self, now: f64, window_seconds: f64) -> (f64, f64, f64) {
        let (exp, meso, kills) = self.totals(now, window_seconds);
        let span = if let Some(front) = self.events.front() {
            window_seconds.min((now - front.0).max(60.0))
        } else {
            window_seconds
        };
        let per_hour = |v: f64| if span > 0.0 { (v * 3600.0 / span).max(0.0) } else { 0.0 };
        (per_hour(exp), per_hour(meso), per_hour(kills))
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
    pub monster_exp: f64,
    pub kill_mode: String,
    pub auto_detect: bool,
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
            monster_exp: 0.0,
            kill_mode: String::new(),
            auto_detect: true,
        }
    }
}

// ------------------------------------------------------------ outcomes

#[derive(Debug, Default, Clone)]
pub struct PollOutcome {
    pub exp_raw: String,
    pub exp_accepted: bool,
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
    pub detector: MonsterDetector,
    /// The config's saved monster, restored at engine start
    /// by the shell (set_manual_monster). Kept so a session
    /// reset can restore the same starting state. Whether it
    /// also latches the detector depends on auto-detect: see
    /// set_manual_monster.
    pub seeded_monster: Option<(String, f64)>,
    /// Smallest confirmed monster EXP that has divided an
    /// accepted gain this session: the plausibility
    /// ceiling's divisor in kill_count.
    kill_floor_exp: Option<f64>,
    /// Monster name the detector last applied (Python
    /// apply_detection writes it into the monster field).
    pub detected_name: Option<String>,
    pub history: SessionHistory,
    pub capped_kills: f64,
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
            detector: MonsterDetector::new(Vec::new()),
            detected_name: None,
            seeded_monster: None,
            kill_floor_exp: None,
            history: SessionHistory::default(),
            capped_kills: 0.0,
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

    /// Give the detector its monster database (shell loads
    /// monsters.json at live start).
    pub fn set_detector_monsters(&mut self, monsters: Vec<DetectorMonster>) {
        self.detector.monsters = monsters;
    }

    /// The shell restores the config's saved monster here at
    /// engine start (Python startup did the same). What that
    /// restore means depends on the auto-detect setting:
    ///
    /// - Auto-detect OFF: the saved monster is the monster,
    ///   full stop — it latches the detector's manual
    ///   override exactly as before.
    /// - Auto-detect ON: the saved monster is only a SEED. It
    ///   sets the kill divisor until detection confirms the
    ///   real monster, but it must NOT latch the detector.
    ///   The latch was the Jan 1, 2027 detection failure:
    ///   Bruno's saved "Ribbon Pig" (19 EXP) latched every
    ///   session, `MonsterDetector::evaluate` short-circuits
    ///   to the manual verdict whenever a manual override is
    ///   set, so feed votes could never produce a detection
    ///   and every session sat on "Ribbon Pig · manual" while
    ///   he killed Green Mushrooms and Jr. Neckis. Python's
    ///   escape hatch (toggling detection off and back on
    ///   cleared the latch, and its monster fields were
    ///   editable) was never ported; the Tauri UI has no
    ///   monster field at all, so the latch had no exit.
    pub fn set_manual_monster(&mut self, name: &str, exp: f64) {
        if exp <= 0.0 {
            self.clear_manual_monster();
            return;
        }
        let name = name.trim().to_string();
        self.seeded_monster = Some((name.clone(), exp));
        if self.settings.auto_detect {
            self.settings.monster_exp = exp;
        } else {
            self.detector.set_manual(&name, exp);
            self.settings.monster_exp = exp;
            self.detected_name = Some(name);
        }
    }

    pub fn clear_manual_monster(&mut self) {
        self.detector.clear_manual();
        self.seeded_monster = None;
        // A divisor a confirmed detection put in force
        // belongs to the detector, not to the cleared manual
        // restore; anything else the restore set goes.
        let detection_owns = matches!(
            self.detector.detection.state.as_str(),
            "detected" | "mixed"
        );
        if !detection_owns {
            self.settings.monster_exp = 0.0;
            self.detected_name = None;
        }
    }

    /// Python `apply_detection`: a detected/mixed verdict
    /// writes the monster EXP (and name) the kill maths uses.
    /// Manual override wins; detection off changes nothing.
    fn apply_detection(&mut self) {
        if !self.settings.auto_detect {
            return;
        }
        let detection = self.detector.detection.clone();
        if detection.state != "detected" && detection.state != "mixed" {
            return;
        }
        if detection.effective_exp <= 0.0 {
            return;
        }
        self.settings.monster_exp = detection.effective_exp;
        self.detected_name = Some(if detection.state == "detected" {
            detection
                .monster
                .map(|m| m.name)
                .unwrap_or_default()
        } else {
            let names: Vec<String> =
                detection.monsters.iter().map(|(m, _)| m.name.clone()).collect();
            format!("{} (mixed)", names.join(" + "))
        });
    }

    /// Python refresh_stats history sampling: while running
    /// with at least a minute of active time, sample the
    /// preferred rolling rate (15 min, else 5 min, else the
    /// whole-session rate) for the chart.
    pub fn sample_history(&mut self, now: f64, running: bool) {
        if !running || self.active_seconds < 60.0 {
            return;
        }
        let (exp_15, meso_15, _) = self.rate_window.rates_per_hour(now, 900.0);
        let (exp_5, meso_5, _) = self.rate_window.rates_per_hour(now, 300.0);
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
    /// rates, history and detector observations clear; the
    /// detector's manual override survives, like Python.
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
        self.detector.reset();
        self.capped_kills = 0.0;
        self.kill_floor_exp = None;
        self.active_seconds = 0.0;
        self.last_activity_at = None;
        self.detected_name = None;
        if self.detector.manual_override() {
            self.settings.monster_exp = self.detector.manual_exp;
            self.detected_name = Some(self.detector.manual_name.clone());
        } else if self.settings.auto_detect {
            // Seed restore: the saved monster divides kills
            // again until detection confirms a new one.
            if let Some((_, exp)) = &self.seeded_monster {
                self.settings.monster_exp = *exp;
            }
        }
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

    /// Kills for one accepted EXP gain, divided by the
    /// monster EXP in force at the moment the gain lands
    /// (the confirmed monster: a detection verdict, the
    /// auto-detect seed, or the manual latch). No confirmed
    /// monster, no kills: the count is derived ONLY from
    /// accepted gains divided by a confirmed divisor. (The
    /// Python-era fallback counted one kill per EXP event
    /// when the divisor was unknown, and kill_count then
    /// recomputed the whole session at whatever divisor was
    /// current — a monster switch, or a stale saved monster,
    /// rescaled every past kill. Together those produced the
    /// Jan 1, 2027 inflation: ~220 kills shown for a session
    /// whose real count was a fraction of that.)
    fn kill_increment(&self, delta_exp: f64) -> f64 {
        if delta_exp <= 0.0 || self.settings.monster_exp <= 0.0 {
            return 0.0;
        }
        (delta_exp / self.settings.monster_exp).min(20.0)
    }

    /// Session kills. The default mode is the incremental
    /// ledger (capped_kills): each accepted gain contributed
    /// delta / the divisor in force at that moment, so gains
    /// are never counted across re-syncs (a re-sync credits
    /// zero gain, hence zero kills), a level-up transition
    /// contributes its one accepted delta exactly once, and
    /// a later monster switch never rescales earlier kills.
    /// The plausibility ceiling binds the total to what the
    /// session's accepted EXP gain allows at the smallest
    /// confirmed divisor used this session.
    pub fn kill_count(&self) -> f64 {
        let mode = self.settings.kill_mode.as_str();
        let kills = if mode == "EXP gain events" {
            self.exp_tracker.events as f64
        } else if mode == "Pickup EXP lines" {
            self.totals.exp_events as f64
        } else {
            let ceiling = match self.kill_floor_exp {
                Some(floor) if floor > 0.0 => {
                    self.exp_tracker.gained as f64 / floor
                }
                _ => 0.0,
            };
            self.capped_kills.min(ceiling)
        };
        kills.max(0.0)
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
        known_items: &KnownItems,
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
        let (events, raw) = read_pickup_image(ocr, &image, known_items);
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
        meso: (Option<i64>, String, bool),
        level_part: (Option<u32>, String, String),
        map_name: Option<String>,
        now: f64,
        running: bool,
        outcome: &mut PollOutcome,
    ) {
        let (meso_value, meso_raw, meso_excluded) = meso;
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
        // EXP-derived level is surfaced as a part error so it
        // stays visible, never silently applied. (The Jan 1
        // failure: a badge-only read "verified" Lv 2 for a
        // Lv 18 character because the badge candidate fed the
        // same observe loop as the EXP-derived candidates.)
        if let (Some(badge), Some(current)) = (level_value, self.level_detector.current) {
            if badge != current {
                outcome.part_errors.push((
                    "level".into(),
                    format!("badge reads Lv {badge}, EXP says Lv {current}"),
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
        outcome.exp_delta = result.delta;
        outcome.exp_event = result.event;
        outcome.level_up = result.level_up;
        outcome.death = result.death;
        outcome.relearn = result.relearn;
        if let Some(credited) = result.snapback {
            outcome.snapback = Some(credited);
            let kill_delta = self.kill_increment(credited as f64);
            self.capped_kills = (self.capped_kills - kill_delta).max(0.0);
            self.rate_window.add(now, -credited as f64, 0.0, -kill_delta);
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
        if result.event && result.delta != 0 {
            // Python handle_reading: bar deltas cross-check
            // the feed for the detector.
            self.detector.observe_bar_delta(result.delta);
        }
        if result.event {
            self.last_activity_at = Some(now);
            let kill_delta = self.kill_increment(result.delta as f64);
            if kill_delta > 0.0 {
                // The divisor that just divided a real gain
                // is a confirmed divisor: it can only lower
                // the plausibility ceiling's floor.
                let divisor = self.settings.monster_exp;
                self.kill_floor_exp = Some(
                    self.kill_floor_exp.map_or(divisor, |f| f.min(divisor)),
                );
            }
            self.capped_kills += kill_delta;
            if result.delta != 0 {
                self.rate_window.add(now, result.delta as f64, 0.0, kill_delta);
            } else if kill_delta != 0.0 {
                self.rate_window.add(now, 0.0, 0.0, kill_delta);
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
                self.rate_window.add(now, 0.0, event.amount as f64, 0.0);
            }
            // Detector votes (Python handle_reading): EXP lines
            // vote, item drops break ties; adjustments never do.
            if !event.is_adjustment {
                if event.kind == "exp" {
                    self.detector.observe_exp_gain(event.amount);
                } else if event.kind == "item" {
                    self.detector.observe_item(&event.name);
                }
            }
        }
        self.apply_detection();
        self.detector.player_level = self.level_detector.current.map(|l| l as i64);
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
            self.meso_tracker.update(None, true);
        }
        if let Some(value) = meso_value {
            let prev_last = self.meso_tracker.last;
            let accepted = self.meso_tracker.update(Some(value), meso_excluded);
            outcome.meso_accepted = accepted;
            if accepted && self.meso_tracker.last.is_some() {
                self.picked_at_meso_read = Some(self.meso_picked_up());
            }
            if self.meso_tracker.last != prev_last {
                if let Some(last) = self.meso_tracker.last {
                    let anchor = self.meso_ledger.on_anchor(
                        last,
                        self.totals.meso_total,
                        self.meso_tracker.excluded_reads,
                    );
                    if anchor.rate_correction != 0 {
                        self.rate_window
                            .add(now, 0.0, anchor.rate_correction as f64, 0.0);
                        self.last_activity_at = Some(now);
                    }
                    if let Some(discrepancy) = anchor.discrepancy {
                        outcome.meso_discrepancies.push(discrepancy);
                    }
                }
            }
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
        known_items: &KnownItems,
        known_maps: &[String],
        now: f64,
        running: bool,
    ) -> PollOutcome {
        let mut outcome = PollOutcome::default();
        outcome.read_path = "fallback".to_string();
        let (exp, exp_cached) =
            self.read_exp_part(frame, window, regions, manual, templates, ocr, now, &mut outcome);
        let (events, pickup_raw, pickup_unchanged) =
            self.read_pickup_part(frame, window, regions, manual, ocr, known_items, &mut outcome);
        let mut meso = (None, String::new(), false);
        if self.settings.auto_meso
            && now - *self.clocks.get("meso").unwrap_or(&0.0) >= 4.0
        {
            self.clocks.insert("meso".into(), now);
            meso = self.read_meso_part(frame, window, regions, manual, templates, ocr, &mut outcome);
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

    /// Shared poll tail: apply part errors, then the
    /// read-health bookkeeping (the status line must say when
    /// EXP is not reading instead of claiming the screen is
    /// being read). Used by both the fallback poll and the
    /// pipeline poll so the two paths can never drift apart
    /// in how a poll is judged.
    fn finish_poll(&mut self, outcome: &mut PollOutcome, exp_has_value: bool, now: f64, running: bool) {
        for (part, err) in &outcome.part_errors {
            self.part_status.set_error(part, err);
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
        known_items: &KnownItems,
        known_maps: &[String],
        now: f64,
        running: bool,
    ) -> PollOutcome {
        if self.pipeline_cnn.is_none() && !self.pipeline_cnn_failed {
            match crate::cnn::DigitCnn::embedded() {
                Ok(cnn) => self.pipeline_cnn = Some(cnn),
                Err(_) => self.pipeline_cnn_failed = true,
            }
        }
        let anchor = if self.pipeline_cnn.is_some() {
            crate::anchor::find_anchor(frame)
        } else {
            None
        };
        let Some(anchor) = anchor else {
            if self.pipeline_cnn.is_some() {
                self.anchor_miss_streak += 1;
            }
            let mut outcome = self.poll(
                frame, window, regions, manual, templates, ocr, known_items, known_maps, now,
                running,
            );
            outcome.read_path = "fallback".to_string();
            outcome.anchor_miss_streak = self.anchor_miss_streak;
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
        let (exp, exp_cached) = self.pipeline_exp_part(frame, &rois, &cnn);
        let (events, pickup_raw, pickup_unchanged) =
            self.pipeline_feed_part(frame, &rois, ocr, known_items);
        let mut meso = (None, String::new(), false);
        if self.settings.auto_meso && now - *self.clocks.get("meso").unwrap_or(&0.0) >= 4.0 {
            self.clocks.insert("meso".into(), now);
            meso = crate::pipeline::read_mesos_panel(frame, &cnn);
            if let Some(value) = meso.0 {
                self.last_raw.insert("meso".into(), format!("{value} (panel)"));
            }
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
        known_items: &KnownItems,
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
        let (events, raw) = crate::pipeline::read_feed(&image, ocr, known_items);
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
    fn clamp_and_kills() {
        assert_eq!(clamp_poll_ms(0), 700);
        assert_eq!(clamp_poll_ms(100), 300);
        assert_eq!(clamp_poll_ms(700), 700);
        assert_eq!(capped_kill_increment(24.0, 12.0), 2.0);
        assert_eq!(capped_kill_increment(10.0, 0.0), 1.0);
        assert_eq!(capped_kill_increment(0.0, 12.0), 0.0);
        assert_eq!(capped_kill_increment(1000.0, 12.0), 20.0);
    }

    #[test]
    fn rate_window_rates() {
        let mut w = RateWindow::default();
        w.add(100.0, 600.0, 300.0, 10.0);
        let (e, m, k) = w.totals(110.0, 300.0);
        assert_eq!((e, m, k), (600.0, 300.0, 10.0));
        let (re, _, _) = w.rates_per_hour(110.0, 300.0);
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
        settings.monster_exp = 12.0;
        let mut engine = LiveEngine::new(settings, &[]);
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let frame = exp_frame("EXP 100 [1.13%]", 255);
        let (regions, window) = exp_regions(&frame);
        let manual = HashMap::new();
        let out = engine.poll(&frame, window, &regions, &manual, &mut templates,
                              &NoOcr, &known, &[], 1000.0, true);
        assert!(out.part_errors.is_empty(), "{:?}", out.part_errors);
        assert_eq!(engine.exp_tracker.last_exp, Some(100));
        // Second frame: +24 EXP (two Slime kills at 12 EXP).
        let frame2 = exp_frame("EXP 124 [1.40%]", 255);
        let out2 = engine.poll(&frame2, window, &regions, &manual, &mut templates,
                               &NoOcr, &known, &[], 1000.7, true);
        assert!(out2.exp_accepted, "second read must accept");
        assert_eq!(engine.exp_tracker.gained, 24);
        assert_eq!(engine.kill_count(), 2.0);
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
        engine.settings.monster_exp = 12.0;
        assert!(!engine.settings.shadow_promoted);
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let ocr = FixedOcr("EXP 100 [1.13%]");
        let frame = exp_frame("EXP 100 [1.13%]", 255);
        let (regions, window) = exp_regions(&frame);
        let manual = HashMap::new();
        engine.poll(&frame, window, &regions, &manual, &mut templates,
                    &ocr, &known, &[], 2000.0, true);
        assert_eq!(engine.exp_tracker.last_exp, Some(100));
        let frame2 = exp_frame("EXP 124 [1.40%]", 255);
        let out = engine.poll(&frame2, window, &regions, &manual, &mut templates,
                              &ocr, &known, &[], 2000.7, true);
        assert!(out.exp_accepted, "second read must accept without any promotion");
        assert_eq!(engine.exp_tracker.gained, 24);
        assert_eq!(engine.kill_count(), 2.0);
    }

    #[test]
    fn promoter_is_diagnostics_only_and_never_gates() {
        // The fallback chain DISAGREES with the render reader
        // on every look (OCR stub reads a different EXP). The
        // promoter records the disagreement, but the session
        // still follows the render reader exactly — agreement
        // can no longer starve the display.
        let mut engine = LiveEngine::default();
        engine.settings.monster_exp = 12.0;
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let ocr = FixedOcr("EXP 999 [11.28%]");
        let frame_a = exp_frame("EXP 100 [1.13%]", 255);
        let frame_b = exp_frame("EXP 100 [1.13%]", 254);
        let (regions, window) = exp_regions(&frame_a);
        let manual = HashMap::new();
        let mut now = 3000.0;
        for i in 0..8 {
            let frame = if i % 2 == 0 { &frame_a } else { &frame_b };
            engine.poll(frame, window, &regions, &manual, &mut templates,
                        &ocr, &known, &[], now, true);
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
        let known = KnownItems::new(&[]);
        let (regions, window) = exp_regions(&frame);
        let manual = HashMap::new();
        let out = engine.poll(&frame, window, &regions, &manual, &mut templates,
                              &NoOcr, &known, &[], 5000.0, true);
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
                        &ocr, &known, &[], now, true);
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
        let known = KnownItems::new(&[]);
        let mut regions = BTreeMap::new();
        regions.insert("pickup".to_string(),
                       [0, 0, frame.width as i32, frame.height as i32]);
        let window = [0, 0, frame.width as i32, frame.height as i32];
        let manual = HashMap::new();
        let mut now = 7000.0;
        for _ in 0..5 {
            engine.poll(&frame, window, &regions, &manual, &mut templates,
                        &ocr, &known, &[], now, true);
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
        let known = KnownItems::new(&[]);
        let blank = Frame::new(310, 43, vec![0u8; 310 * 43 * 4]).unwrap();
        let (regions, window) = exp_regions(&blank);
        let manual = HashMap::new();
        engine.poll(&blank, window, &regions, &manual, &mut templates,
                    &NoOcr, &known, &[], 8000.0, true);
        assert!(!engine.part_status.status_text().contains("not reading"));
        let out = engine.poll(&blank, window, &regions, &manual, &mut templates,
                              &NoOcr, &known, &[], 8006.0, true);
        assert!(engine.part_status.status_text().contains("not reading"),
                "{}", engine.part_status.status_text());
        assert!(out.part_errors.iter().any(|(p, _)| p == "exp"));
    }

    struct FeedOcr {
        calls: std::sync::Mutex<usize>,
    }
    impl OcrProvider for FeedOcr {
        fn texts(&self, _frame: &Frame, psm: u8, _max: usize) -> Vec<String> {
            if psm != 6 {
                return Vec::new();
            }
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            // The feed grows by one Slime EXP line per poll.
            let lines = (*calls).min(3);
            vec![(0..lines)
                .map(|_| "You received EXP (+12)".to_string())
                .collect::<Vec<_>>()
                .join("\n")]
        }
    }

    #[test]
    fn detector_detects_slime_from_live_feed() {
        // Phase 6 wiring: credited pickup EXP lines vote in
        // the MonsterDetector; after 3 consistent kills the
        // verdict applies (monster EXP drives kill maths).
        let settings = LiveSettings::default();
        let mut engine = LiveEngine::new(settings, &[]);
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/public/data/monsters.json"
        ))
        .expect("monsters.json");
        engine.set_detector_monsters(
            crate::detector::DetectorMonster::list_from_monsters_json(&text),
        );
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let ocr = FeedOcr { calls: std::sync::Mutex::new(0) };
        let mut frame = exp_frame("EXP 100 [1.13%]", 255);
        let (mut regions, window) = exp_regions(&frame);
        regions.insert("pickup".to_string(), [0, 0, 40, 20]);
        let manual = HashMap::new();
        let mut now = 3000.0;
        for i in 0..16 {
            // Flip a pickup-corner pixel so the frame hash
            // changes and the feed is re-read each poll. The
            // feed grows to 3 lines in the first polls, then
            // holds still so the line tracker's confirmation
            // window (2 frames) can credit each occurrence.
            frame.rgba[(i % 40) * 4] = 200 + (i % 50) as u8;
            engine.poll(&frame, window, &regions, &manual, &mut templates,
                        &ocr, &known, &[], now, true);
            now += 0.7;
        }
        let detection = &engine.detector.detection;
        assert_eq!(detection.state, "detected", "{}", detection.message);
        assert_eq!(
            detection.monster.as_ref().map(|m| m.name.as_str()),
            Some("Slime")
        );
        assert_eq!(engine.settings.monster_exp, 12.0);
        assert_eq!(engine.detected_name.as_deref(), Some("Slime"));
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
        // (the post-Setup preview) accumulate EXP gained,
        // mesos and drops through the SAME engine machinery a
        // session uses, so the cards never sit at zero while
        // Bruno is visibly gaining. Nothing here starts the
        // session clock (tick is the worker's job, and the
        // preview worker never calls it), and nothing is
        // written anywhere - the engine is simply dropped.
        let mut settings = LiveSettings::default();
        settings.monster_exp = 12.0;
        let mut engine = LiveEngine::new(settings, &[]);
        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let ocr = FeedTextOcr(
            "Orange Mushroom Cap x1 earned. (Etc)\nYou have gained mesos (+19)",
        );
        let manual = HashMap::new();

        let frame = exp_frame("EXP 100 [1.13%]", 255);
        let (mut regions, window) = exp_regions(&frame);
        regions.insert("pickup".to_string(), [0, 0, 40, 20]);
        engine.poll(&frame, window, &regions, &manual, &mut templates,
                    &ocr, &known, &[], 1000.0, false);
        assert_eq!(engine.exp_tracker.last_exp, Some(100));
        // First poll already: the feed's item and meso line
        // are credited (the meso display must move within a
        // poll or two, not at a save boundary).
        assert_eq!(engine.totals.items.get("Orange Mushroom Cap"), Some(&1));
        assert_eq!(engine.totals.meso_total, 19);
        assert_eq!(engine.meso_picked_up(), 19);

        // EXP rises; the same physical feed lines are re-read
        // (corner pixel flipped so the hash changes) and must
        // NOT credit twice.
        let mut frame2 = exp_frame("EXP 124 [1.40%]", 255);
        frame2.rgba[4] = 200;
        engine.poll(&frame2, window, &regions, &manual, &mut templates,
                    &ocr, &known, &[], 1000.7, false);
        assert_eq!(engine.exp_tracker.gained, 24, "preview counts EXP gained");
        assert_eq!(engine.kill_count(), 2.0);
        assert_eq!(engine.totals.meso_total, 19, "one physical line, one credit");
        assert_eq!(engine.totals.items.get("Orange Mushroom Cap"), Some(&1));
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
            (None, String::new(), false),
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
            (None, String::new(), false),
            (Some(18), "18".to_string(), "LV badge (auto)".to_string()),
            None,
            1.0,
            true,
            &mut outcome2,
        );
        assert_eq!(engine.level_detector.current, Some(18));
        assert!(outcome2.part_errors.is_empty(), "{:?}", outcome2.part_errors);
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
            (None, String::new(), false),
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
            let known = KnownItems::new(&[]);
            let (regions, window) = exp_regions(&blank);
            let manual = HashMap::new();
            let mut now = 500.0;
            for _ in 0..4 {
                engine.poll(&blank, window, &regions, &manual, &mut templates,
                            &ocr, &known, &[], now, true);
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
        // (detector, tracker, last known) with zero gain.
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
            (None, String::new(), false),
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
                (None, String::new(), false),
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

    struct FeedOcr26 {
        calls: std::sync::Mutex<usize>,
    }
    impl OcrProvider for FeedOcr26 {
        fn texts(&self, _frame: &Frame, psm: u8, _max: usize) -> Vec<String> {
            if psm != 6 {
                return Vec::new();
            }
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            // The feed grows by one Green Mushroom EXP line
            // per poll.
            let lines = (*calls).min(3);
            vec![(0..lines)
                .map(|_| "You received EXP (+26)".to_string())
                .collect::<Vec<_>>()
                .join("\n")]
        }
    }

    #[test]
    fn saved_monster_seeds_but_detection_still_fires() {
        // Jan 1, 2027 (MONSTER AUTO-DETECT): the config's
        // saved monster ("Ribbon Pig", 19 EXP) used to latch
        // the detector's manual override at every engine
        // start, so with auto-detect ON the verdict could
        // never leave "manual": Bruno's sessions sat on
        // "Ribbon Pig · manual" while he killed Green
        // Mushrooms. The saved monster is now a seed — it
        // divides kills until the feed votes confirm the
        // monster actually being killed.
        let settings = LiveSettings::default(); // auto_detect on
        let mut engine = LiveEngine::new(settings, &[]);
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/public/data/monsters.json"
        ))
        .expect("monsters.json");
        engine.set_detector_monsters(
            crate::detector::DetectorMonster::list_from_monsters_json(&text),
        );
        engine.set_manual_monster("Ribbon Pig", 19.0);
        assert!(!engine.detector.manual_override());
        assert_ne!(engine.detector.detection.state, "manual");
        assert_eq!(engine.settings.monster_exp, 19.0, "seed divides until detection");
        assert_eq!(engine.detected_name, None);

        let mut templates = TemplateMap::new();
        let known = KnownItems::new(&[]);
        let ocr = FeedOcr26 { calls: std::sync::Mutex::new(0) };
        let mut frame = exp_frame("EXP 100 [1.13%]", 255);
        let (mut regions, window) = exp_regions(&frame);
        regions.insert("pickup".to_string(), [0, 0, 40, 20]);
        let manual = HashMap::new();
        let mut now = 3000.0;
        for i in 0..16 {
            frame.rgba[(i % 40) * 4] = 200 + (i % 50) as u8;
            engine.poll(&frame, window, &regions, &manual, &mut templates,
                        &ocr, &known, &[], now, true);
            now += 0.7;
        }
        let detection = &engine.detector.detection;
        assert_eq!(detection.state, "detected", "{}", detection.message);
        assert_eq!(
            detection.monster.as_ref().map(|m| m.name.as_str()),
            Some("Green Mushroom")
        );
        assert_eq!(engine.settings.monster_exp, 26.0);
        assert_eq!(engine.detected_name.as_deref(), Some("Green Mushroom"));
    }

    #[test]
    fn saved_monster_latches_when_auto_detect_off() {
        // With detection off the saved monster is the
        // monster: the manual latch is the correct behaviour
        // there, unchanged.
        let mut settings = LiveSettings::default();
        settings.auto_detect = false;
        let mut engine = LiveEngine::new(settings, &[]);
        engine.set_manual_monster("Ribbon Pig", 19.0);
        assert!(engine.detector.manual_override());
        assert_eq!(engine.detector.detection.state, "manual");
        assert_eq!(engine.settings.monster_exp, 19.0);
        assert_eq!(engine.detected_name.as_deref(), Some("Ribbon Pig"));
    }

    #[test]
    fn jan1_replay_kills_stay_sane() {
        // Item-6 companion (KILL COUNTER): the Jan 1 session
        // shape with the confirmed monster (Green Mushroom,
        // 26 EXP) dividing. Kills accrue per accepted gain at
        // the divisor in force; the poison attempts (stray
        // percent, garble candidates) are not gains and add
        // no kills; the level-up contributes its one accepted
        // delta once. The old recomputation would have shown
        // gained / 19 (the stale saved monster) ≈ 82, and the
        // poisoned original showed ~220.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        engine.exp_tracker.level = Some(18);
        engine.settings.monster_exp = 26.0;
        drive_strip(&mut engine, 12489, 91.05, 1000.0);
        drive_strip(&mut engine, 12600, 91.86, 1000.7);
        drive_strip(&mut engine, 13500, 98.43, 1005.6);
        assert_eq!(engine.exp_tracker.gained, 1011);
        let kills_before_poison = engine.kill_count();
        assert!(kills_before_poison > 0.0);
        // Poison attempts: none of these is an accepted gain.
        let mut stray = ExpReading::default();
        stray.percent = Some(5.0);
        stray.confident = true;
        stray.source = "render".into();
        let mut out = PollOutcome::default();
        engine.handle_reading(
            &stray, false, Vec::new(), "", false,
            (None, String::new(), false),
            (None, String::new(), String::new()),
            None, 1006.0, true, &mut out,
        );
        let mut now = 1006.7;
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
                (None, String::new(), false),
                (None, String::new(), String::new()),
                None, now, true, &mut o,
            );
            now += 0.7;
        }
        assert_eq!(engine.kill_count(), kills_before_poison,
                   "no gain, no kills");
        // The real level-up and the climb after it.
        drive_strip(&mut engine, 150, 0.90, 1010.0);
        drive_strip(&mut engine, 150, 0.90, 1010.7);
        drive_strip(&mut engine, 334, 2.00, 1011.4);
        assert_eq!(engine.exp_tracker.gained, 1560);
        let kills = engine.kill_count();
        // True kills: 1,560 EXP of Green Mushrooms = 60. The
        // per-event cap trims the sparse-poll replay (the
        // +900 jump lands as one poll delta), so the ledger
        // lands under the truth — never over it.
        assert!(kills <= 60.0, "kills {kills} exceed the true 60");
        assert!(kills > 40.0, "kills {kills} implausibly low");
        assert!(kills < 1560.0 / 19.0, "stale-divisor rescale is back");
    }

    #[test]
    fn kill_count_never_rescales_on_monster_switch() {
        // Gains land under one confirmed monster, then the
        // confirmed monster switches: earlier kills keep the
        // divisor they landed under; only new gains divide
        // by the new one. (The Python v0.7.0 recomputation
        // rescaled the whole session at the new divisor.)
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        engine.exp_tracker.level = Some(18);
        engine.settings.monster_exp = 26.0; // Green Mushroom
        drive_strip(&mut engine, 1000, 7.29, 2000.0);
        drive_strip(&mut engine, 1520, 11.08, 2000.7); // +520 = 20 kills
        assert_eq!(engine.kill_count(), 20.0);
        engine.settings.monster_exp = 12.0; // Slime confirmed
        drive_strip(&mut engine, 1760, 12.83, 2001.4); // +240 = 20 kills
        assert_eq!(engine.exp_tracker.gained, 760);
        assert_eq!(engine.kill_count(), 40.0,
                   "recompute at the new divisor would show 63.3");
    }

    #[test]
    fn kills_need_a_confirmed_monster() {
        // No confirmed monster EXP: gains still count as EXP,
        // but kills stay at zero instead of falling back to
        // one kill per EXP event.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        engine.exp_tracker.level = Some(18);
        assert_eq!(engine.settings.monster_exp, 0.0);
        drive_strip(&mut engine, 1000, 7.29, 3000.0);
        drive_strip(&mut engine, 1520, 11.08, 3000.7);
        assert_eq!(engine.exp_tracker.gained, 520);
        assert_eq!(engine.kill_count(), 0.0);
    }

    #[test]
    fn kill_ceiling_binds_a_corrupt_ledger() {
        // Plausibility ceiling: even if the accrued ledger
        // were corrupted upward, the displayed count cannot
        // exceed the session's accepted gain divided by the
        // smallest confirmed divisor used.
        let mut engine = LiveEngine::default();
        engine.level_detector.current = Some(18);
        engine.level_detector.last_known = Some(18);
        engine.exp_tracker.level = Some(18);
        engine.settings.monster_exp = 26.0;
        drive_strip(&mut engine, 1000, 7.29, 4000.0);
        drive_strip(&mut engine, 1520, 11.08, 4000.7);
        engine.capped_kills = 500.0; // corrupt on purpose
        assert_eq!(engine.kill_count(), 20.0, "520 gained / 26 = 20");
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
                (Some(value), String::new(), false),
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
        // The banked figure keeps its own meaning (net).
        assert_eq!(engine.meso_tracker.gained(), 924);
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
        let known = KnownItems::new(&[]);
        let frame = fixture_frame("jan1-strip.rgba", 1922, 130);
        let window = [0, 0, 1922, 130];
        let regions = BTreeMap::new();
        let manual = HashMap::new();
        let mut outcome = None;
        for i in 0..3 {
            let out = engine.poll_with_pipeline(
                &frame, window, &regions, &manual, &mut templates, &NoOcr, &known, &[],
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
        let known = KnownItems::new(&[]);
        let frame = Frame::new(800, 600, vec![0u8; 800 * 600 * 4]).unwrap();
        let window = [0, 0, 800, 600];
        let regions = BTreeMap::new();
        let manual = HashMap::new();
        for i in 0..ANCHOR_MISS_SURFACE {
            let out = engine.poll_with_pipeline(
                &frame, window, &regions, &manual, &mut templates, &NoOcr, &known, &[],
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
