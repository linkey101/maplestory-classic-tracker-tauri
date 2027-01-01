//! ExpTracker + LevelDetector + BadExpStatusGate, ported from the
//! Python app. EXP gained comes ONLY from the EXP bar through this
//! state machine; the pickup feed never adds EXP here.
//!
//! Percent is authoritative. The guards encode the live failures
//! in the Python docstrings: digit-confusion baselines (5 read as
//! "s"), bracket-glue totals, decimal shifts (914 -> 9,141), the
//! Dec 27, 2026 Lv 88 poison (badge boxes OCR'd as 88 over a Lv 16
//! character, +223,750 false credit), garbage baselines, death
//! drops, and snap-back of credited misreads. Every rule here has
//! a Python counterpart; do not soften one without changing both.

use crate::gate::ExpReading;
use crate::levelmath::{
    exp_level_sync_candidate, implied_exp_requirement,
    level_from_exp_percent, nearest_table_level,
};
use crate::exp_needed;
use std::collections::VecDeque;

fn table(level: Option<u32>) -> Option<i64> {
    level.and_then(exp_needed).map(|v| v as i64)
}

#[derive(Debug, Clone, Default)]
pub struct ExpUpdate {
    pub accepted: bool,
    pub delta: i64,
    pub event: bool,
    pub level_up: bool,
    pub rejected: String,
    pub death: Option<i64>,
    pub snapback: Option<i64>,
    pub relearn: bool,
    pub level_corrected: Option<u32>,
}

impl ExpUpdate {
    fn rejected(reason: &str) -> ExpUpdate {
        ExpUpdate { rejected: reason.into(), ..Default::default() }
    }
}

#[derive(Debug, Clone)]
pub struct ExpTracker {
    pub exp_needed_for_level: i64,
    pub max_delta_per_reading: i64,
    pub baseline_exp: Option<i64>,
    pub last_exp: Option<i64>,
    pub last_percent: Option<f64>,
    pub level: Option<u32>,
    pub baseline_level: Option<u32>,
    pub baseline_percent: Option<f64>,
    pub gained: i64,
    pub percent_gained: f64,
    pub events: u64,
    pub level_ups: u64,
    pub resyncs: u64,
    pending_exp: Option<i64>,
    pending_count: u32,
    pub estimated_exp_needed: Option<i64>,
    needed_samples: VecDeque<f64>,
    estimate_level: Option<u32>,
    pending_percent: Option<f64>,
    pending_percent_count: u32,
    recent_level_up: bool,
    percent_delta_total: f64,
    level_corrected_flag: bool,
    scan_level_up: bool,
    resync_anchor_exp: Option<i64>,
    wrong_level_pending: Option<(u32, u32, i64, i64)>, // (level, count, first, last)
    /// Percent-only level-up wrap awaiting a second consistent
    /// sighting before it may latch (Jan 1, 2027): (percent,
    /// sightings). A single percent-only reading must never
    /// flip the level or the latched percent.
    pending_wrap: Option<(f64, u32)>,
    pending_wrap_at: Option<f64>,
    session_started_at: Option<f64>,
    pub deaths: u64,
    pub death_loss: i64,
    pub misfits: u32,
    pub relearn_needed: bool,
    last_big_credit: Option<BigCredit>,
    pending_at: Option<f64>,
    pending_percent_at: Option<f64>,
    wrong_level_at: Option<f64>,
    snapback_pending: u32,
    last_now: Option<f64>,
}

#[derive(Debug, Clone)]
struct BigCredit {
    prev_exp: i64,
    after_exp: i64,
    credited: i64,
    prev_percent: Option<f64>,
    percent_total: Option<f64>,
    level: Option<u32>,
    at: Option<f64>,
    events: Option<u64>,
}

impl Default for ExpTracker {
    fn default() -> Self {
        ExpTracker {
            exp_needed_for_level: 0,
            max_delta_per_reading: 500_000,
            baseline_exp: None,
            last_exp: None,
            last_percent: None,
            level: None,
            baseline_level: None,
            baseline_percent: None,
            gained: 0,
            percent_gained: 0.0,
            events: 0,
            level_ups: 0,
            resyncs: 0,
            pending_exp: None,
            pending_count: 0,
            estimated_exp_needed: None,
            needed_samples: VecDeque::new(),
            estimate_level: None,
            pending_percent: None,
            pending_percent_count: 0,
            recent_level_up: false,
            percent_delta_total: 0.0,
            level_corrected_flag: false,
            scan_level_up: false,
            resync_anchor_exp: None,
            wrong_level_pending: None,
            pending_wrap: None,
            pending_wrap_at: None,
            session_started_at: None,
            deaths: 0,
            death_loss: 0,
            misfits: 0,
            relearn_needed: false,
            last_big_credit: None,
            pending_at: None,
            pending_percent_at: None,
            wrong_level_at: None,
            snapback_pending: 0,
            last_now: None,
        }
    }
}

impl ExpTracker {
    pub fn reset(&mut self) {
        let keep_needed = self.exp_needed_for_level;
        let keep_max = self.max_delta_per_reading;
        let keep_level = self.level;
        *self = ExpTracker { exp_needed_for_level: keep_needed,
                             max_delta_per_reading: keep_max, ..Default::default() };
        self.level = keep_level;
    }

    /// SELF-HEAL re-sync (Jan 1, 2027): force the tracker
    /// onto a reading the engine verified as part of a streak
    /// of mutually consistent reads contradicting current
    /// state. The transition contributes ZERO gain: baselines
    /// move to the reading so later gains are measured from
    /// here, and `gained` is left untouched.
    pub fn force_resync(&mut self, exp: i64, percent: f64, level: u32) {
        self.level = Some(level);
        self.baseline_exp = Some(exp);
        self.baseline_level = Some(level);
        self.baseline_percent = Some(percent);
        self.last_exp = Some(exp);
        self.last_percent = Some(percent);
        self.level_corrected_flag = true;
        self.pending_exp = None;
        self.pending_count = 0;
        self.pending_percent = None;
        self.pending_percent_count = 0;
        self.pending_wrap = None;
        self.pending_wrap_at = None;
        self.resync_anchor_exp = None;
        self.wrong_level_pending = None;
        self.wrong_level_at = None;
        self.last_big_credit = None;
        self.scan_level_up = false;
        self.clear_estimate(Some(level));
        self.resyncs += 1;
        // Keep the session percent total; with the corrected
        // flag set, percent_gained tracks the running total,
        // not the (now meaningless) endpoint difference.
        self.percent_gained = self.percent_delta_total;
    }

    fn expire_candidates(&mut self, now: Option<f64>) {
        let Some(now) = now else { return };
        self.last_now = Some(now);
        if self.pending_at.map_or(false, |at| now - at > 15.0) {
            self.pending_exp = None;
            self.pending_count = 0;
            self.pending_at = None;
        }
        if self.pending_percent_at.map_or(false, |at| now - at > 15.0) {
            self.pending_percent = None;
            self.pending_percent_count = 0;
            self.pending_percent_at = None;
        }
        if self.wrong_level_at.map_or(false, |at| now - at > 30.0) {
            self.wrong_level_pending = None;
            self.wrong_level_at = None;
        }
        if self.pending_wrap_at.map_or(false, |at| now - at > 15.0) {
            self.pending_wrap = None;
            self.pending_wrap_at = None;
        }
    }

    fn confirm(&mut self, exp: i64, needed: u32, percent: Option<f64>) -> bool {
        if percent.is_some()
            && self.percent_corroborates(exp, percent, None) == Some(false)
        {
            return false;
        }
        let cap = self.plausible_delta_cap();
        if let Some(p) = self.pending_exp {
            if p <= exp && exp <= p + cap {
                self.pending_count += 1;
                self.pending_exp = Some(exp);
            } else {
                self.pending_exp = Some(exp);
                self.pending_count = 1;
            }
        } else {
            self.pending_exp = Some(exp);
            self.pending_count = 1;
        }
        self.pending_at = self.last_now;
        if self.pending_count >= needed {
            self.pending_exp = None;
            self.pending_count = 0;
            self.pending_at = None;
            return true;
        }
        false
    }

    fn confirm_drop(&mut self, exp: i64, percent: Option<f64>) -> bool {
        self.confirm(exp, 2, percent)
    }

    pub fn effective_exp_needed(&self) -> i64 {
        if self.exp_needed_for_level != 0 {
            self.exp_needed_for_level
        } else if let Some(e) = self.estimated_exp_needed {
            e
        } else {
            table(self.level).unwrap_or(0)
        }
    }

    fn clear_estimate(&mut self, level: Option<u32>) {
        self.needed_samples.clear();
        self.estimated_exp_needed = None;
        self.estimate_level = level;
    }

    fn note_needed_sample(&mut self, exp: Option<i64>, percent: Option<f64>, level: Option<u32>) {
        if level.is_some() && self.estimate_level.is_some() && level != self.estimate_level {
            if let (Some(e), Some(last)) = (exp, self.last_exp) {
                if e < last {
                    return; // level-up pending: keep old estimate
                }
            }
            self.clear_estimate(level);
        } else if level.is_some() && self.estimate_level.is_none() {
            self.estimate_level = level;
        }
        let (Some(exp), Some(percent)) = (exp, percent) else { return };
        if percent < 2.0 || exp <= 0 {
            return;
        }
        let candidate = exp as f64 * 100.0 / percent;
        let table_v = table(level.or(self.level));
        if let Some(t) = table_v {
            let t = t as f64;
            if !(t / 4.0 <= candidate && candidate <= t * 4.0) {
                return;
            }
        }
        if let Some(est) = self.estimated_exp_needed {
            if (candidate - est as f64).abs() / est as f64 > 0.25 {
                return;
            }
        }
        self.needed_samples.push_back(candidate);
        while self.needed_samples.len() > 9 {
            self.needed_samples.pop_front();
        }
        let mut ordered: Vec<f64> = self.needed_samples.iter().copied().collect();
        ordered.sort_by(|a, b| a.partial_cmp(b).unwrap());
        self.estimated_exp_needed = Some(ordered[ordered.len() / 2] as i64);
    }

    fn endpoint_percent(&self) -> bool {
        self.baseline_level.is_some()
            && self.baseline_percent.is_some()
            && self.level.is_some()
            && self.last_percent.is_some()
    }

    fn recompute_percent_gained(&mut self) {
        if self.level_corrected_flag {
            self.percent_gained = self.percent_delta_total;
        } else if self.endpoint_percent() {
            self.percent_gained = ((self.level.unwrap() as f64
                - self.baseline_level.unwrap() as f64) * 100.0
                + self.last_percent.unwrap()
                - self.baseline_percent.unwrap())
            .max(0.0);
            self.level_ups = (self.level.unwrap() as i64
                - self.baseline_level.unwrap() as i64)
                .max(0) as u64;
        }
    }

    fn set_percent(&mut self, percent: Option<f64>, allow_wrap: bool) -> f64 {
        let Some(percent) = percent else { return 0.0 };
        if self.last_percent.is_none() {
            self.last_percent = Some(percent);
            if self.baseline_percent.is_none() && self.baseline_exp.is_some() {
                self.baseline_percent = Some(percent);
                self.baseline_level = self.level;
            }
            self.recompute_percent_gained();
            return 0.0;
        }
        let before = self.percent_gained;
        let last = self.last_percent.unwrap();
        let delta = percent - last;
        let wrap = delta < -50.0 && allow_wrap;
        if !wrap && (delta < -0.5 || delta > 10.0) {
            if let Some(p) = self.pending_percent {
                if p <= percent && percent <= p + 2.0 {
                    self.pending_percent_count += 1;
                    self.pending_percent = Some(percent);
                } else {
                    self.pending_percent = Some(percent);
                    self.pending_percent_count = 1;
                }
            } else {
                self.pending_percent = Some(percent);
                self.pending_percent_count = 1;
            }
            self.pending_percent_at = self.last_now;
            if self.pending_percent_count < (if delta > 10.0 { 3 } else { 2 }) {
                return 0.0;
            }
            self.pending_percent = None;
            self.pending_percent_count = 0;
        }
        self.last_percent = Some(percent);
        if wrap {
            let previous = percent - delta;
            self.percent_delta_total += (100.0 - previous) + percent;
        } else if delta > 0.0 {
            self.percent_delta_total += delta;
        }
        if self.endpoint_percent() || self.level_corrected_flag {
            self.recompute_percent_gained();
        } else {
            self.percent_gained = self.percent_delta_total;
        }
        (self.percent_gained - before).max(0.0)
    }

    fn add_percent_for_delta(&mut self, delta: i64, percent: Option<f64>, allow_wrap: bool) {
        let needed = self.effective_exp_needed();
        if needed != 0 && delta != 0 {
            self.percent_delta_total += delta as f64 * 100.0 / needed as f64;
        } else if let (Some(p), Some(last)) = (percent, self.last_percent) {
            let mut movement = p - last;
            if allow_wrap && movement < -50.0 {
                movement = (100.0 - last) + p;
            }
            if movement > 0.0 {
                self.percent_delta_total += movement;
            }
        }
        if percent.is_some() {
            self.last_percent = percent;
            self.pending_percent = None;
            self.pending_percent_count = 0;
        }
        if self.endpoint_percent() || self.level_corrected_flag {
            self.recompute_percent_gained();
        } else {
            self.percent_gained = self.percent_delta_total;
        }
    }

    /// Does percent agree with the EXP number? None when it cannot
    /// be checked. Python `_percent_corroborates`, incl. the
    /// wrong-level rescue (v0.4.8) and the v0.5.1 tightening.
    pub fn percent_corroborates(
        &self,
        exp: i64,
        percent: Option<f64>,
        level: Option<u32>,
    ) -> Option<bool> {
        let percent = percent?;
        if percent <= 0.0 {
            return Some(exp == 0);
        }
        if let Some(level) = level {
            let t = table(Some(level))?;
            let expected = percent * t as f64 / 100.0;
            return Some((exp as f64 - expected).abs()
                <= (t as f64 * 0.01).max(expected * 0.05).max(25.0));
        }
        let implied = implied_exp_requirement(Some(exp as f64), Some(percent));
        let nearest = nearest_table_level(implied);
        if let Some((lvl, _, ratio)) = nearest {
            if ratio <= 1.03 {
                match self.level {
                    None => {
                        if lvl <= 55 {
                            return Some(true);
                        }
                    }
                    Some(reference) => {
                        if (lvl as i64 - reference as i64).abs() <= 15 {
                            return Some(true);
                        }
                    }
                }
            }
        }
        let needed = if self.exp_needed_for_level != 0 {
            Some(self.exp_needed_for_level)
        } else {
            self.estimated_exp_needed
        };
        if let Some(needed) = needed {
            let expected = percent * needed as f64 / 100.0;
            return Some((exp as f64 - expected).abs()
                <= (needed as f64 * 0.01).max(expected * 0.05).max(25.0));
        }
        let t = table(self.level)?;
        let implied = implied.unwrap();
        let t = t as f64;
        Some((implied / t).max(t / implied) <= 1.25)
    }

    pub fn plausible_delta_cap(&self) -> i64 {
        let needed = self.effective_exp_needed();
        if needed != 0 {
            (needed as f64 * 0.02).max(500.0) as i64
        } else {
            500
        }
    }

    fn tight_corroborates(&self, exp: i64, percent: Option<f64>) -> bool {
        let implied = implied_exp_requirement(Some(exp as f64), percent);
        let needed = self.effective_exp_needed();
        let (Some(implied), true) = (implied, needed != 0) else { return false };
        (implied / needed as f64).max(needed as f64 / implied) <= 1.03
    }

    fn percent_movement_corroborates(&self, delta: i64, percent: Option<f64>) -> bool {
        let needed = self.effective_exp_needed();
        let (Some(p), Some(last)) = (percent, self.last_percent) else { return false };
        if needed == 0 {
            return false;
        }
        let expected = (p - last) * needed as f64 / 100.0;
        expected > 0.0
            && (delta as f64 - expected).abs()
                <= 50.0f64.max(needed as f64 * 0.02).max(expected * 0.10)
    }

    fn elapsed_gain_cap(&self, credited: i64, now: Option<f64>) -> i64 {
        let (Some(now), Some(started)) = (now, self.session_started_at) else {
            return credited;
        };
        let needed = self.effective_exp_needed() as f64;
        let allowance = 5000.0f64.max(needed * 0.25);
        let rate = 40_000.0f64.max(needed * 2.0);
        let elapsed_hours = ((now - started) / 3600.0).max(0.0);
        let ceiling = allowance + rate * elapsed_hours;
        let room = (ceiling - self.gained as f64) as i64;
        credited.min(room).max(0)
    }

    fn percentless_delta_cap(&self) -> i64 {
        let needed = self.effective_exp_needed();
        if needed != 0 {
            (needed as f64 * 0.05).max(300.0) as i64
        } else {
            300
        }
    }

    fn rescue_glued_exp(&self, exp: i64, percent: Option<f64>) -> i64 {
        if percent.is_none()
            || self.percent_corroborates(exp, percent, None) != Some(false)
        {
            return exp;
        }
        let mut variants: Vec<i64> = Vec::new();
        // Bracket-glue strips (1, 3, 31, 13) like the OCR parser.
        let digits = exp.to_string();
        for glue in ["31", "13", "1", "3"] {
            if digits.len() > glue.len() && digits.ends_with(glue) {
                if let Ok(v) = digits[..digits.len() - glue.len()].parse::<i64>() {
                    variants.push(v);
                }
            }
        }
        for v in [exp / 10, exp / 100] {
            if self.last_exp.map_or(true, |last| v > last) {
                variants.push(v);
            }
        }
        if exp >= 1000 && self.last_exp.is_some() {
            variants.extend([exp * 10 + 1, exp * 10 + 3, exp * 100 + 31, exp * 100 + 13]);
        }
        let needed = self.effective_exp_needed();
        let mut good: Vec<i64> = variants
            .into_iter()
            .filter(|&v| {
                v > 0 && self.tight_corroborates(v, percent) && (needed == 0 || v <= needed)
            })
            .collect();
        if let Some(last) = self.last_exp {
            let reach = self.plausible_delta_cap();
            good.retain(|v| (v - last).abs() <= reach);
        }
        if good.is_empty() {
            return exp;
        }
        if let Some(last) = self.last_exp {
            good.sort_by_key(|v| (v - last).abs());
        }
        good[0]
    }

    fn repair_percentless_exp(&self, exp: i64) -> i64 {
        if exp < 100 {
            return exp;
        }
        let candidate = exp / 10;
        let needed = self.effective_exp_needed();
        let cap = self.percentless_delta_cap();
        if needed != 0 && exp <= needed {
            return exp;
        }
        if let Some(anchor) = self.resync_anchor_exp {
            if exp <= anchor + cap {
                return exp;
            }
        }
        if let Some(last) = self.last_exp {
            if exp <= last + cap {
                return exp;
            }
            if last - cap <= candidate && candidate <= last + cap {
                return candidate;
            }
            return exp;
        }
        if needed != 0 && exp > needed && candidate <= needed {
            return candidate;
        }
        exp
    }

    fn note_level(&mut self, reading: &ExpReading, trusted: bool) -> bool {
        let Some(reading_level) = reading.level else { return false };
        let mut implied = implied_exp_requirement(
            reading.exp.map(|e| e as f64), reading.percent);
        if implied.is_none() {
            implied = implied_exp_requirement(
                self.last_exp.map(|e| e as f64), self.last_percent);
        }
        if !trusted && Some(reading_level) != self.level {
            let nearest = nearest_table_level(implied);
            let implied_level = nearest
                .filter(|n| n.2 <= 1.10)
                .map(|n| n.0);
            let plus_one = self.level.map_or(false, |cur| {
                reading_level == cur + 1
                    && !implied_level.map_or(false, |il| {
                        (reading_level as i64 - il as i64).abs() > 2
                    })
            });
            let correction = implied_level
                .map_or(false, |il| (reading_level as i64 - il as i64).abs() <= 1);
            if !(plus_one || correction) {
                return false;
            }
        }
        // LEVEL JUMP GUARD (Jan 1, 2027): an untrusted reading
        // may never raise the working level by more than one,
        // even when its implied level agrees (the "correction"
        // gate above). Far corrections belong to wrong-level
        // recovery (confident reads only) and the engine
        // self-heal, never to a single read.
        if !trusted {
            if let Some(cur) = self.level {
                if reading_level > cur + 1 {
                    return false;
                }
            }
        }
        if let (Some(im), Some(cur_level)) = (implied, self.level) {
            if reading_level != cur_level {
                let candidate_req = table(Some(reading_level));
                let current_req = table(Some(cur_level));
                if let (Some(cr), Some(ur)) = (candidate_req, current_req) {
                    let candidate_ratio = (im / cr as f64).max(cr as f64 / im);
                    let current_ratio = (im / ur as f64).max(ur as f64 / im);
                    if candidate_ratio > 1.25 && current_ratio <= 1.10 {
                        return false;
                    }
                    if (reading_level as i64) < (cur_level as i64) - 2
                        && candidate_ratio > 1.10
                    {
                        return false;
                    }
                }
            }
        }
        if self.level.is_none() {
            self.level = Some(reading_level);
            if self.baseline_exp.is_some() && self.baseline_level.is_none() {
                self.baseline_level = Some(reading_level);
            }
            self.recompute_percent_gained();
            return false;
        }
        if Some(reading_level) == self.level {
            return false;
        }
        let change = reading_level as i64 - self.level.unwrap() as i64;
        let genuine = change == 1
            && (self.recent_level_up
                || self.last_percent.map_or(false, |p| p >= 85.0)
                || reading.percent.map_or(false, |p| p <= 15.0));
        if genuine {
            self.scan_level_up = true;
            if reading.exp.is_none()
                || self.last_exp.is_none()
                || reading.exp.unwrap() >= self.last_exp.unwrap()
            {
                self.clear_estimate(Some(reading_level));
            }
        } else {
            self.scan_level_up = false;
            self.level_corrected_flag = true;
            if let Some(b) = self.baseline_level {
                self.baseline_level = Some((b as i64 + change) as u32);
            }
            self.clear_estimate(Some(reading_level));
        }
        self.level = Some(reading_level);
        self.recent_level_up = false;
        self.recompute_percent_gained();
        genuine
    }

    pub fn note_level_trusted(
        &mut self,
        level: Option<u32>,
        trusted: bool,
        exp: Option<i64>,
        percent: Option<f64>,
    ) -> bool {
        let reading = ExpReading { exp, percent, level, ..Default::default() };
        self.note_level(&reading, trusted)
    }

    fn wrong_level_recovery(&mut self, reading: &ExpReading, now: Option<f64>) -> Option<ExpUpdate> {
        let mut result = ExpUpdate::default();
        let (Some(level), Some(exp)) = (self.level, reading.exp) else {
            return None;
        };
        // Jan 1, 2027: a multi-level correction may only be
        // driven by a confident, percent-carrying reading (a
        // glyph read of the real bar). An unconfident or
        // percentless OCR candidate can no longer walk the
        // level; garbage pairs moving the stored level to
        // Lv 80 is exactly the failure this gate closes.
        if !reading.confident || reading.percent.is_none() {
            self.wrong_level_pending = None;
            return None;
        }
        let implied = implied_exp_requirement(Some(exp as f64), reading.percent)?;
        let nearest = nearest_table_level(Some(implied))?;
        if nearest.2 > 1.03 {
            self.wrong_level_pending = None;
            return None;
        }
        let (implied_level, implied_req, _) = nearest;
        let implied_req = implied_req as i64;
        if (implied_level as i64 - level as i64).abs() <= 15 {
            self.wrong_level_pending = None;
            return None;
        }
        let stored_req = table(Some(level));
        if let Some(sr) = stored_req {
            if exp > sr {
                let rescued = self.rescue_glued_exp(exp, reading.percent);
                if rescued != exp && rescued <= sr {
                    return None;
                }
                self.wrong_level_pending = None;
                result.rejected = "EXP over level requirement".into();
                return Some(result);
            }
        }
        if let Some(sr) = stored_req {
            if (implied / sr as f64).max(sr as f64 / implied) <= 1.25 {
                return None;
            }
        }
        if exp > (implied_req as f64 * 1.02) as i64 {
            return None;
        }
        if self.last_exp.is_none()
            && !(exp <= 50_000 && reading.percent.unwrap_or(0.0) <= 50.0)
        {
            return None;
        }
        let step_cap = 500i64;
        if let Some(last) = self.last_exp {
            if (exp - last).abs() > step_cap {
                self.wrong_level_pending = None;
                return None;
            }
        }
        let pending = match self.wrong_level_pending {
            Some((pl, count, first, last))
                if pl == implied_level
                    && last - step_cap <= exp
                    && exp <= last + step_cap =>
            {
                (implied_level, count + 1, first, exp)
            }
            _ => (implied_level, 1, exp, exp),
        };
        self.wrong_level_pending = Some(pending);
        self.wrong_level_at = now;
        if pending.1 < 3 {
            result.rejected = "level contradicts EXP percent".into();
            return Some(result);
        }
        // GAIN SANITY (Jan 1, 2027): the correcting read
        // contributes ZERO gain. A state transition is not a
        // kill; gains are measured only between consecutive
        // accepted readings at the corrected level, so the
        // re-baseline below sets last_exp to this read and
        // `gained` is left untouched. (The Python original
        // credited up to a 500 step here; on Jan 1 that class
        // of credit is part of how a poisoned session showed
        // 34,865 EXP gained in 12 minutes.)
        let credited = 0i64;
        self.level = Some(implied_level);
        self.level_corrected_flag = true;
        self.wrong_level_pending = None;
        self.clear_estimate(Some(implied_level));
        if self.baseline_exp.is_none() {
            self.baseline_exp = Some(exp);
            self.baseline_level = Some(implied_level);
            self.baseline_percent = reading.percent;
        }
        self.last_exp = Some(exp);
        self.last_percent = reading.percent;
        self.note_needed_sample(Some(exp), reading.percent, Some(implied_level));
        self.percent_gained = self.percent_delta_total;
        self.resyncs += 1;
        result.accepted = true;
        result.delta = credited;
        result.event = credited != 0;
        result.level_corrected = Some(implied_level);
        Some(result)
    }

    /// Candidate/confirmation entry (Python `ExpTracker.update`):
    /// snap-back undo and misfit counting wrap the core update.
    pub fn update(&mut self, reading: &ExpReading, now: Option<f64>) -> ExpUpdate {
        self.expire_candidates(now);
        if let (Some(credit), Some(exp), Some(last)) = (
            self.last_big_credit.clone(),
            reading.exp,
            self.last_exp,
        ) {
            let expired = match (now, credit.at) {
                (Some(n), Some(at)) => n - at > 60.0,
                _ => false,
            };
            if expired {
                self.last_big_credit = None;
                self.snapback_pending = 0;
            } else if exp < credit.after_exp
                && (exp - credit.prev_exp).abs() <= self.plausible_delta_cap()
                && credit.credited <= self.gained
            {
                let mut pct_ok = true;
                if let (Some(p), Some(pp)) = (reading.percent, credit.prev_percent) {
                    pct_ok = (p - pp).abs() <= 2.0;
                }
                if pct_ok
                    && self.percent_corroborates(exp, reading.percent, None) != Some(false)
                {
                    self.snapback_pending += 1;
                    if self.snapback_pending < 2 {
                        return ExpUpdate::rejected("snap-back confirming");
                    }
                    self.gained -= credit.credited;
                    if let Some(pt) = credit.percent_total {
                        self.percent_delta_total = pt;
                    }
                    if credit.level.is_some() {
                        self.level = credit.level;
                    }
                    if let Some(ev) = credit.events {
                        self.events = ev;
                    }
                    self.last_exp = Some(exp);
                    if reading.percent.is_some() {
                        self.last_percent = reading.percent;
                    }
                    self.last_big_credit = None;
                    self.snapback_pending = 0;
                    self.misfits = 0;
                    if self.endpoint_percent() || self.level_corrected_flag {
                        self.recompute_percent_gained();
                    } else {
                        self.percent_gained = self.percent_delta_total;
                    }
                    let mut r = ExpUpdate::default();
                    r.accepted = true;
                    r.delta = -credit.credited;
                    r.snapback = Some(credit.credited);
                    return r;
                }
                self.snapback_pending = 0;
            }
        }
        let before_exp = self.last_exp;
        let before_gained = self.gained;
        let before_percent = self.last_percent;
        let before_percent_total = self.percent_delta_total;
        let before_level = self.level;
        let before_events = self.events;
        let _ = before_gained;
        let mut result = self.update_impl(reading, now);
        if result.accepted {
            self.misfits = 0;
            let delta = result.delta;
            if delta > self.plausible_delta_cap()
                && before_exp.is_some()
                && self.last_exp.is_some()
            {
                self.last_big_credit = Some(BigCredit {
                    prev_exp: before_exp.unwrap(),
                    after_exp: self.last_exp.unwrap(),
                    credited: delta,
                    prev_percent: before_percent,
                    percent_total: Some(before_percent_total),
                    level: before_level,
                    at: now,
                    events: Some(before_events),
                });
                self.snapback_pending = 0;
            } else if delta != 0 {
                self.last_big_credit = None;
            }
        } else if result.rejected.contains("percent contradicts") {
            self.misfits += 1;
            if self.misfits >= 30 {
                self.relearn_needed = true;
                result.relearn = true;
                self.misfits = 0;
            }
        }
        result
    }

    fn update_impl(&mut self, reading: &ExpReading, now: Option<f64>) -> ExpUpdate {
        let mut result = ExpUpdate::default();
        if now.is_some() && self.session_started_at.is_none() {
            self.session_started_at = now;
        }
        let mut level_before = self.level;
        if self.level.is_none() {
            if let Some(exp) = reading.exp {
                if let Some(implied_level) = level_from_exp_percent(exp, reading.percent.unwrap_or(f64::NAN)) {
                    self.level = Some(implied_level);
                    level_before = Some(implied_level);
                }
            }
        }
        let genuine_level_up = self.note_level(reading, false);
        if let Some(recovery) = self.wrong_level_recovery(reading, now) {
            return recovery;
        }
        if genuine_level_up {
            result.level_up = true;
        }

        if reading.exp.is_some() {
            // An EXP-bearing read supersedes any pending
            // percent-only wrap sighting.
            self.pending_wrap = None;
            self.pending_wrap_at = None;
        }

        // Percent-only mode (game hides EXP totals over 1,000,000).
        if reading.exp.is_none() {
            if let Some(p) = reading.percent {
                if !(0.0..=100.0).contains(&p) {
                    result.rejected = "percent out of range".into();
                    return result;
                }
            }
            if self.baseline_percent.is_none() && reading.percent.is_some() {
                self.baseline_percent = reading.percent;
                self.baseline_level = self.level;
            }
            let wrap = self.last_percent.is_some()
                && reading.percent.is_some()
                && self.last_percent.unwrap() >= 85.0
                && reading.percent.unwrap() <= 15.0;
            if wrap {
                // PER-READ PERCENT AUTHORITY (Jan 1, 2027):
                // a percent-only wrap used to latch on ONE
                // reading — level +1, last_percent := the new
                // low percent, remainder credited. A single
                // stray low percent (the state flipped to 5.0
                // while the bar read 91-97%) then poisoned
                // every later true read, which "disagreed"
                // with the latched state and was rejected.
                // A wrap now needs two consistent sightings;
                // until then nothing latches: level, percent
                // and gains are all untouched.
                let p = reading.percent.unwrap();
                let sightings = match self.pending_wrap {
                    Some((pp, count)) if (p - pp).abs() <= 2.0 => count + 1,
                    _ => 1,
                };
                if sightings < 2 {
                    self.pending_wrap = Some((p, sightings));
                    self.pending_wrap_at = now;
                    result.rejected = "unconfirmed percent wrap".into();
                    return result;
                }
                self.pending_wrap = None;
                self.pending_wrap_at = None;
                let tail = 100.0 - self.last_percent.unwrap();
                let head = reading.percent.unwrap();
                let delta_percent = tail + head;
                self.pending_percent = None;
                self.pending_percent_count = 0;
                self.last_percent = reading.percent;
                self.percent_delta_total += delta_percent;
                if let Some(l) = self.level {
                    self.level = Some(l + 1);
                }
                self.level_ups += 1;
                let new_level = self.level;
                self.clear_estimate(new_level);
                if self.endpoint_percent() || self.level_corrected_flag {
                    self.recompute_percent_gained();
                } else {
                    self.percent_gained = self.percent_delta_total;
                }
                let needed = self.effective_exp_needed();
                let mut credited = if needed != 0 {
                    (needed as f64 * delta_percent / 100.0) as i64
                } else {
                    0
                };
                credited = credited.min(self.max_delta_per_reading);
                credited = self.elapsed_gain_cap(credited, now);
                if credited != 0 {
                    self.gained += credited;
                }
                self.events += 1;
                result.accepted = true;
                result.delta = credited;
                result.event = true;
                result.level_up = true;
                return result;
            }
            let delta_percent = self.set_percent(reading.percent, false);
            if delta_percent > 0.0 {
                result.accepted = true;
                result.event = true;
                self.events += 1;
                let needed = self.effective_exp_needed();
                if needed != 0 {
                    let mut credited = (needed as f64 * delta_percent / 100.0) as i64;
                    credited = credited.min(self.max_delta_per_reading);
                    credited = self.elapsed_gain_cap(credited, now);
                    result.delta = credited;
                    self.gained += credited;
                }
            } else if reading.percent.is_some() {
                result.accepted = true;
            }
            return result;
        }

        let mut exp = reading.exp.unwrap();
        if reading.percent.is_some() {
            exp = self.rescue_glued_exp(exp, reading.percent);
        } else {
            exp = self.repair_percentless_exp(exp);
        }
        let needed_now = self.effective_exp_needed();
        let implied_now = implied_exp_requirement(Some(exp as f64), reading.percent);
        let nearest_now = nearest_table_level(implied_now);
        let wrong_low_level = match nearest_now {
            Some((lvl, req, ratio)) => {
                ratio <= 1.03
                    && self.level.is_some()
                    && 0 < (lvl as i64 - self.level.unwrap() as i64).abs()
                    && (lvl as i64 - self.level.unwrap() as i64).abs() <= 15
                    && exp <= req as i64
            }
            None => false,
        };
        if needed_now != 0 && exp > needed_now && !wrong_low_level {
            result.rejected = "EXP over level requirement".into();
            return result;
        }
        if self.baseline_exp.is_none() || self.last_exp.is_none() {
            if self.percent_corroborates(exp, reading.percent, None) == Some(false) {
                result.rejected = "percent contradicts EXP number".into();
                return result;
            }
            self.baseline_exp = Some(exp);
            self.last_exp = Some(exp);
            self.baseline_level = self.level;
            self.baseline_percent = reading.percent;
            self.last_percent = reading.percent;
            self.note_needed_sample(Some(exp), reading.percent, reading.level);
            result.accepted = true;
            return result;
        }

        let last_exp = self.last_exp.unwrap();
        if exp == last_exp {
            self.pending_exp = None;
            self.pending_count = 0;
            if self.percent_corroborates(exp, reading.percent, None) == Some(false) {
                result.rejected = "percent contradicts EXP number".into();
            } else {
                self.note_needed_sample(Some(exp), reading.percent, reading.level);
                self.set_percent(reading.percent, false);
            }
            result.accepted = true;
            return result;
        }

        if exp > last_exp {
            if let Some(anchor) = self.resync_anchor_exp {
                if exp <= anchor {
                    if self.percent_corroborates(exp, reading.percent, None) == Some(false) {
                        result.rejected = "percent contradicts EXP number".into();
                        return result;
                    }
                    self.last_exp = Some(exp);
                    self.note_needed_sample(Some(exp), reading.percent, reading.level);
                    if reading.percent.is_some() {
                        self.last_percent = reading.percent;
                    }
                    result.accepted = true;
                    return result;
                }
            }
            let anchor = self.resync_anchor_exp.unwrap_or(last_exp);
            let delta = exp - anchor;
            let corroborates = self.percent_corroborates(exp, reading.percent, None);
            if corroborates == Some(false) {
                result.rejected = "percent contradicts EXP number".into();
                return result;
            }
            let mut cap = self.max_delta_per_reading.min(self.plausible_delta_cap());
            if reading.percent.is_none() {
                cap = cap.min(self.percentless_delta_cap());
            }
            let mut credited = delta;
            if delta > cap {
                let tight = self.tight_corroborates(exp, reading.percent);
                if tight && self.percent_movement_corroborates(delta, reading.percent) {
                    // percent movement proves the jump
                } else if tight {
                    if !self.confirm(exp, 2, reading.percent) {
                        result.rejected = format!("unconfirmed EXP jump +{}", crate::levelmath::fmt_int(delta));
                        return result;
                    }
                } else {
                    if !self.confirm(exp, 3, reading.percent) {
                        result.rejected = format!("implausible EXP jump +{}", crate::levelmath::fmt_int(delta));
                        return result;
                    }
                    credited = cap;
                    self.resyncs += 1;
                }
            }
            credited = self.elapsed_gain_cap(credited, now);
            self.pending_exp = None;
            self.pending_count = 0;
            self.scan_level_up = false;
            self.resync_anchor_exp = None;
            self.gained += credited;
            self.events += 1;
            self.last_exp = Some(exp);
            self.note_needed_sample(Some(exp), reading.percent, reading.level);
            self.add_percent_for_delta(credited, reading.percent, false);
            result.accepted = true;
            result.delta = credited;
            result.event = true;
            return result;
        }

        // EXP went down: level-up, death loss, or an OCR misread.
        let clean = self.percent_corroborates(exp, reading.percent, None) == Some(true);
        let last_implausible =
            self.percent_corroborates(last_exp, self.last_percent, None) == Some(false);
        let similar_percent = self.last_percent.is_some()
            && reading.percent.is_some()
            && (reading.percent.unwrap() - self.last_percent.unwrap()).abs() <= 5.0;
        let level_up_shape = self.last_percent.map_or(false, |p| p >= 85.0)
            && reading.percent.map_or(false, |p| p <= 15.0);
        let req_now = self.effective_exp_needed();
        let death_shape_pre = req_now != 0
            && (0.01 * req_now as f64) <= (last_exp - exp) as f64
            && (last_exp - exp) as f64 <= 0.15 * req_now as f64
            && clean;
        if clean
            && !level_up_shape
            && !death_shape_pre
            && (last_implausible
                || exp * 10 < last_exp
                || (self.gained == 0 && self.events == 0 && similar_percent))
        {
            if self.confirm_drop(exp, reading.percent) {
                if self.gained == 0 && self.events == 0 {
                    self.baseline_exp = Some(exp);
                    self.baseline_level = self.level;
                    self.baseline_percent = reading.percent;
                } else {
                    self.level_corrected_flag = true;
                }
                self.last_exp = Some(exp);
                self.last_percent = reading.percent;
                self.clear_estimate(reading.level);
                self.note_needed_sample(Some(exp), reading.percent, reading.level);
                self.resyncs += 1;
                result.accepted = true;
            } else {
                result.rejected = "possible garbage baseline".into();
            }
            return result;
        }

        let mut candidate_levels: Vec<u32> = Vec::new();
        for lvl in [reading.level, self.level, self.level.map(|l| l + 1)] {
            if let Some(l) = lvl {
                if !candidate_levels.contains(&l) {
                    candidate_levels.push(l);
                }
            }
        }
        let checks: Vec<Option<bool>> = candidate_levels
            .iter()
            .map(|&lvl| self.percent_corroborates(exp, reading.percent, Some(lvl)))
            .collect();
        let corroborates_next = if checks.iter().any(|c| *c == Some(true)) {
            Some(true)
        } else if !checks.is_empty() && checks.iter().all(|c| *c == Some(false)) {
            Some(false)
        } else {
            None
        };
        let strict_level_up = level_up_shape || genuine_level_up;
        if strict_level_up && corroborates_next != Some(false) {
            if !self.confirm_drop(exp, reading.percent) {
                result.rejected = "unconfirmed level-up drop".into();
                return result;
            }
            let needed = if self.last_percent.map_or(false, |p| p >= 50.0) {
                (last_exp as f64 * 100.0 / self.last_percent.unwrap()).round() as i64
            } else {
                self.effective_exp_needed()
            };
            let remainder = if needed != 0 { (needed - last_exp).max(0) } else { 0 };
            let mut delta = remainder + exp;
            let percent_proves_wrap = self.last_percent.map_or(false, |p| p >= 85.0)
                && reading.percent.map_or(false, |p| p <= 15.0)
                && (corroborates_next == Some(true)
                    || self.tight_corroborates(exp, reading.percent));
            if !percent_proves_wrap {
                delta = delta.min(self.plausible_delta_cap());
            }
            if delta > self.max_delta_per_reading {
                result.rejected = format!("implausible level-up delta +{}", crate::levelmath::fmt_int(delta));
                return result;
            }
            delta = self.elapsed_gain_cap(delta, now);
            self.gained += delta;
            self.events += 1;
            self.last_exp = Some(exp);
            if self.level.is_some()
                && (reading.level.is_none()
                    || (reading.level == level_before && !self.scan_level_up))
            {
                self.level = Some(self.level.unwrap() + 1);
            }
            self.scan_level_up = false;
            self.recent_level_up = true;
            self.resync_anchor_exp = None;
            self.level_ups += 1;
            let tail = if self.last_percent.is_some() {
                100.0 - self.last_percent.unwrap()
            } else if needed != 0 {
                remainder as f64 * 100.0 / needed as f64
            } else {
                0.0
            };
            let head = reading.percent.unwrap_or(0.0);
            self.percent_delta_total += tail.max(0.0) + head.max(0.0);
            let new_level = self.level;
            self.clear_estimate(new_level);
            self.note_needed_sample(Some(exp), reading.percent, new_level);
            if reading.percent.is_some() {
                self.last_percent = reading.percent;
                self.pending_percent = None;
                self.pending_percent_count = 0;
            }
            if self.endpoint_percent() || self.level_corrected_flag {
                self.recompute_percent_gained();
            } else {
                self.percent_gained = self.percent_delta_total;
            }
            result.accepted = true;
            result.delta = delta;
            result.event = true;
            result.level_up = true;
            return result;
        }

        if self.percent_corroborates(exp, reading.percent, None) == Some(false) {
            result.rejected = "percent contradicts EXP number".into();
            return result;
        }

        let needed_req = self.effective_exp_needed();
        let drop = last_exp - exp;
        let death_shape = needed_req != 0
            && (0.01 * needed_req as f64) <= drop as f64
            && drop as f64 <= 0.15 * needed_req as f64
            && self.percent_corroborates(exp, reading.percent, None) == Some(true);
        if self.confirm(exp, if death_shape { 2 } else { 3 }, reading.percent) {
            self.resync_anchor_exp = Some(last_exp.max(self.resync_anchor_exp.unwrap_or(0)));
            if death_shape {
                self.deaths += 1;
                self.death_loss += drop;
                result.death = Some(drop);
            }
            self.last_exp = Some(exp);
            self.resyncs += 1;
            self.set_percent(reading.percent, false);
            result.accepted = true;
        } else {
            result.rejected = "unconfirmed EXP drop".into();
        }
        result
    }
}

// ------------------------------------------------------------ LevelDetector

#[derive(Debug, Clone, Default)]
pub struct LevelChange {
    pub changed: bool,
    pub level: Option<u32>,
    pub previous: Option<u32>,
    pub accepted: bool,
    pub rejected: String,
    pub implied_level: Option<u32>,
}

/// Current character level from several signals, noise-proofed
/// (Python `LevelDetector`). EXP+percent is the primary source;
/// scanned candidates must repeat before they are believed, and
/// the v0.5.1 hard guard lets a scan only +1 or correct toward
/// the percent-implied level.
#[derive(Debug, Clone)]
pub struct LevelDetector {
    pub current: Option<u32>,
    pub last_known: Option<u32>,
    pub source: String,
    pending: Option<u32>,
    pending_count: u32,
    pending_at: Option<f64>,
}

impl Default for LevelDetector {
    fn default() -> Self {
        LevelDetector { current: None, last_known: None, source: String::new(),
                        pending: None, pending_count: 0, pending_at: None }
    }
}

impl LevelDetector {
    pub fn new(current: Option<u32>, last_known: Option<u32>) -> LevelDetector {
        let mut d = LevelDetector::default();
        if let Some(c) = current {
            if (1..=200).contains(&c) {
                d.current = Some(c);
                d.source = "settings".into();
            }
        }
        if let Some(k) = last_known {
            if (1..=200).contains(&k) {
                d.last_known = Some(k);
            }
        }
        d
    }

    pub fn reset_pending(&mut self) {
        self.pending = None;
        self.pending_count = 0;
        self.pending_at = None;
    }

    pub fn observe_implied(&mut self, exp: i64, percent: f64, now: Option<f64>) -> LevelChange {
        let mut result = LevelChange {
            level: self.current, previous: self.current, ..Default::default()
        };
        let candidate = exp_level_sync_candidate(exp, percent, self.current, self.last_known);
        let candidate = match candidate {
            None => {
                if level_from_exp_percent(exp, percent).is_some() {
                    result.rejected = "EXP level far below last known level".into();
                }
                return result;
            }
            Some(c) => c,
        };
        if Some(candidate) == self.current {
            self.last_known = Some(candidate);
            self.reset_pending();
            result.accepted = true;
            return result;
        }
        if self.current.is_none()
            || (candidate as i64) >= (self.current.unwrap() as i64) - 2
            || self.last_known.map_or(false, |k| (candidate as i64) >= (k as i64) - 2)
        {
            let previous = self.current;
            self.current = Some(candidate);
            self.last_known = Some(candidate);
            self.source = "EXP percent".into();
            self.reset_pending();
            result.changed = true;
            result.level = Some(candidate);
            result.previous = previous;
            result.accepted = true;
            return result;
        }
        if let (Some(n), Some(at)) = (now, self.pending_at) {
            if n - at > 30.0 {
                self.reset_pending();
            }
        }
        if self.pending == Some(candidate) {
            self.pending_count += 1;
        } else {
            self.pending = Some(candidate);
            self.pending_count = 1;
        }
        self.pending_at = now;
        if self.pending_count < 3 {
            return result;
        }
        let previous = self.current;
        self.current = Some(candidate);
        self.last_known = Some(candidate);
        self.source = "EXP percent".into();
        self.reset_pending();
        result.changed = true;
        result.level = Some(candidate);
        result.previous = previous;
        result.accepted = true;
        result
    }

    pub fn set_manual(&mut self, level: Option<u32>) -> LevelChange {
        let previous = self.current;
        self.current = level.filter(|l| (1..=200).contains(l));
        self.last_known = self.current;
        self.source = if self.current.is_some() { "settings".into() } else { String::new() };
        self.reset_pending();
        LevelChange {
            changed: self.current != previous,
            level: self.current,
            previous,
            accepted: true,
            ..Default::default()
        }
    }

    /// SELF-HEAL re-sync (Jan 1, 2027): force the working
    /// level onto the level implied by a streak of consistent
    /// readings, discarding any pending candidate. Also the
    /// CONFIG REPAIR path: last_known moves with it, so the
    /// shell persists the corrected level.
    pub fn force_sync(&mut self, level: u32, source: &str) -> LevelChange {
        let previous = self.current;
        self.current = Some(level);
        self.last_known = Some(level);
        self.source = source.into();
        self.reset_pending();
        LevelChange {
            changed: self.current != previous,
            level: self.current,
            previous,
            accepted: true,
            ..Default::default()
        }
    }

    fn needed(&self, candidate: u32) -> u32 {
        match self.current {
            None => 2,
            Some(cur) if candidate == cur + 1 => 2,
            _ => 3,
        }
    }

    pub fn observe(
        &mut self,
        candidate_in: Option<u32>,
        source: &str,
        exp: Option<i64>,
        percent: Option<f64>,
        now: Option<f64>,
    ) -> LevelChange {
        let mut result = LevelChange {
            level: self.current, previous: self.current, ..Default::default()
        };
        let Some(mut candidate) = candidate_in else { return result };
        if !(1..=200).contains(&candidate) {
            return result;
        }
        if let Some(known) = self.last_known {
            if (candidate as i64) < (known as i64) - 2 {
                self.reset_pending();
                result.rejected = "level far below last known level".into();
                return result;
            }
        }
        let implied = implied_exp_requirement(exp.map(|e| e as f64), percent);
        if let Some(im) = implied {
            let nearest = nearest_table_level(Some(im));
            let candidate_req = table(Some(candidate));
            let candidate_ratio = candidate_req.map_or(f64::INFINITY, |cr| {
                (im / cr as f64).max(cr as f64 / im)
            });
            if candidate_ratio > 1.25
                && nearest.map_or(false, |n| n.2 <= 1.06)
            {
                let mut recovered = None;
                for alt in [candidate + 10, candidate + 20, candidate + 30] {
                    if let Some(ar) = table(Some(alt)) {
                        if (im / ar as f64).max(ar as f64 / im) <= 1.06 {
                            recovered = Some(alt);
                            break;
                        }
                    }
                }
                match recovered {
                    None => {
                        self.reset_pending();
                        result.rejected = "level contradicts EXP percent".into();
                        result.implied_level = nearest.map(|n| n.0);
                        return result;
                    }
                    Some(rec) => {
                        candidate = rec;
                    }
                }
            }
            let candidate_req = table(Some(candidate));
            let candidate_ratio = candidate_req.map_or(f64::INFINITY, |cr| {
                (im / cr as f64).max(cr as f64 / im)
            });
            if let Some(cur) = self.current {
                if (candidate as i64) < (cur as i64) - 2 && candidate_ratio > 1.10 {
                    self.reset_pending();
                    result.rejected = "level drop contradicts EXP percent".into();
                    result.implied_level = nearest.map(|n| n.0);
                    return result;
                }
            }
        } else if let Some(cur) = self.current {
            if (candidate as i64 - cur as i64).abs() > 2 {
                self.reset_pending();
                result.rejected = "unproven level jump".into();
                return result;
            }
        }
        if let (Some(im), Some(cur)) = (implied, self.current) {
            if (candidate as i64 - cur as i64).abs() > 2 {
                let candidate_req = table(Some(candidate));
                if candidate_req.map_or(false, |cr| {
                    (im / cr as f64).max(cr as f64 / im) > 1.10
                }) {
                    self.reset_pending();
                    result.rejected = "level jump contradicts EXP percent".into();
                    result.implied_level = nearest_table_level(Some(im)).map(|n| n.0);
                    return result;
                }
            }
        }
        // LEVEL JUMP GUARD (Jan 1, 2027): the working level
        // may only ever change by +1 from a scan candidate.
        // A candidate further above the current level is
        // rejected outright, however percent-consistent it
        // looks; far corrections belong to the deliberate
        // repair/self-heal paths, never to per-read movement.
        // (The Jan 1, 2027 walk from Lv 18 to Lv 80 came
        // through repeated per-read level movement.)
        if let Some(cur) = self.current {
            if candidate > cur + 1 {
                self.reset_pending();
                result.rejected = "level jump guard".into();
                result.implied_level = nearest_table_level(implied).map(|n| n.0);
                return result;
            }
        }
        if Some(candidate) != self.current {
            let nearest = nearest_table_level(implied);
            let implied_level = nearest
                .filter(|n| n.2 <= 1.10)
                .map(|n| n.0);
            let plus_one = self.current.map_or(false, |cur| {
                candidate == cur + 1
                    && !implied_level.map_or(false, |il| {
                        (candidate as i64 - il as i64).abs() > 2
                    })
            });
            let correction = implied_level
                .map_or(false, |il| (candidate as i64 - il as i64).abs() <= 1);
            if !(plus_one || correction) {
                self.reset_pending();
                result.rejected = "level scan disagrees with EXP percent".into();
                result.implied_level = implied_level;
                return result;
            }
        }
        if Some(candidate) == self.current {
            self.reset_pending();
            result.accepted = true;
            return result;
        }
        if let (Some(n), Some(at)) = (now, self.pending_at) {
            if n - at > 30.0 {
                self.reset_pending();
            }
        }
        if self.pending == Some(candidate) {
            self.pending_count += 1;
        } else {
            self.pending = Some(candidate);
            self.pending_count = 1;
        }
        self.pending_at = now;
        if self.pending_count < self.needed(candidate) {
            return result;
        }
        let previous = self.current;
        self.current = Some(candidate);
        self.source = source.into();
        self.reset_pending();
        result.changed = true;
        result.level = Some(candidate);
        result.previous = previous;
        result.accepted = true;
        result
    }

    pub fn note_level_up(&mut self) -> LevelChange {
        let mut result = LevelChange {
            level: self.current, previous: self.current, ..Default::default()
        };
        let Some(cur) = self.current else { return result };
        if cur >= 200 {
            return result;
        }
        let previous = self.current;
        self.current = Some(cur + 1);
        self.source = "level-up".into();
        self.reset_pending();
        result.changed = true;
        result.level = self.current;
        result.previous = previous;
        result.accepted = true;
        result
    }
}

// ------------------------------------------------------------ BadExpStatusGate

/// When the "Bad EXP ignored" warning may show (v0.4.10): only
/// after >= 3 consecutive rejections, or > 10 s without an
/// accepted reading while running. An accepted reading clears it.
#[derive(Debug, Default, Clone)]
pub struct BadExpStatusGate {
    pub consecutive_rejections: u32,
    pub last_accepted_at: Option<f64>,
    pub showing: bool,
}

impl BadExpStatusGate {
    pub fn reset(&mut self) {
        *self = BadExpStatusGate::default();
    }

    pub fn observe(&mut self, accepted: bool, rejected: bool, now: f64, running: bool) -> bool {
        if accepted && !rejected {
            self.consecutive_rejections = 0;
            self.last_accepted_at = Some(now);
            self.showing = false;
            return false;
        }
        if rejected {
            self.consecutive_rejections += 1;
            let stale = running
                && self.last_accepted_at.map_or(false, |at| now - at > 10.0);
            self.showing = self.consecutive_rejections >= 3 || stale;
            return self.showing;
        }
        self.showing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(exp: i64, percent: f64, level: Option<u32>) -> ExpReading {
        ExpReading { exp: Some(exp), percent: Some(percent), level, ..Default::default() }
    }

    #[test]
    fn death_drop_anchor_and_reclimb() {
        // Python v0.6.0 suite scenario.
        let mut t = ExpTracker::default();
        t.level = Some(16);
        t.update(&reading(4000, 45.25, Some(16)), None);
        t.update(&reading(3600, 40.72, Some(16)), None);
        let r = t.update(&reading(3600, 40.72, Some(16)), None);
        assert_eq!(r.death, Some(400));
        assert_eq!(t.deaths, 1);
        assert_eq!(t.gained, 0); // loss reported, not deducted
        t.update(&reading(3700, 41.86, Some(16)), None);
        assert_eq!(t.gained, 0); // re-climb below anchor credits nothing
    }

    #[test]
    fn snapback_undoes_misread_jump() {
        let mut t = ExpTracker::default();
        t.level = Some(16);
        t.update(&reading(1000, 11.31, Some(16)), None);
        t.update(&reading(3000, 33.94, Some(16)), None);
        assert_eq!(t.gained, 2000);
        let r = t.update(&reading(1010, 11.43, Some(16)), None);
        assert!(r.snapback.is_none());
        assert_eq!(t.gained, 2000);
        let r = t.update(&reading(1010, 11.43, Some(16)), None);
        assert_eq!(r.snapback, Some(2000));
        assert_eq!(t.gained, 0);
    }

    #[test]
    fn misfit_relearn_flag() {
        let mut t = ExpTracker::default();
        t.level = Some(16);
        t.update(&reading(1000, 11.31, Some(16)), None);
        let mut last = ExpUpdate::default();
        for _ in 0..30 {
            last = t.update(&reading(6, 91.68, Some(16)), None);
        }
        assert!(last.relearn && t.relearn_needed);
    }

    #[test]
    fn lv88_poison_replay() {
        // Exact live replay Dec 27, 2026 (Python v0.5.1 suite):
        // level-up 15->16, LV scan tries 88, garbled 2238 [2.58%].
        let mut ld = LevelDetector::new(Some(15), None);
        let mut t = ExpTracker::default();
        t.level = Some(15);
        for (e, p) in [(6029, 85.52), (7041, 99.87), (17, 0.19),
                       (36, 0.41), (55, 0.62), (63, 0.77)] {
            let r = t.update(&reading(e, p, ld.current), None);
            if r.level_up {
                ld.note_level_up();
            }
        }
        assert_eq!(ld.current, Some(16));
        assert_eq!(t.level, Some(16));
        assert_eq!(t.gained, 1084);
        for _ in 0..3 {
            assert!(!ld.observe(Some(88), "LV scan (auto)", None, None, None).changed);
            assert!(!ld.observe(Some(88), "LV scan (auto)", Some(63), Some(0.77), None).changed);
        }
        assert_eq!(ld.current, Some(16));
        assert!(!t.note_level_trusted(Some(88), false, None, None));
        assert_eq!(t.level, Some(16));
        for (e, p) in [(37, 0.98), (100, 1.13), (119, 1.35), (138, 1.56),
                       (157, 1.78), (170, 1.92), (183, 2.07), (202, 2.29),
                       (215, 2.43), (2238, 2.58), (247, 2.79), (260, 2.94)] {
            t.update(&reading(e, p, ld.current), None);
        }
        assert_eq!(t.level, Some(16));
        assert_eq!(t.last_exp, Some(260));
        assert_eq!(t.gained, 1281); // not 224,834
    }

    #[test]
    fn wrong_level_recovery_from_poisoned_88() {
        // Python v0.5.1 suite: stored level 88 over a Lv 16
        // character; three percent-proven readings correct it.
        let mut t = ExpTracker::default();
        t.level = Some(88);
        t.baseline_exp = Some(63);
        t.last_exp = Some(63);
        t.baseline_percent = Some(0.77);
        t.last_percent = Some(0.77);
        t.baseline_level = Some(88);
        t.gained = 1084;
        let mut corrected = None;
        for (e, p) in [(100, 1.13), (119, 1.35), (138, 1.56),
                       (2238, 2.58), (247, 2.79)] {
            let r = t.update(&reading(e, p, Some(88)), None);
            if r.level_corrected.is_some() {
                corrected = r.level_corrected;
            }
        }
        assert_eq!(corrected, Some(16));
        assert_eq!(t.level, Some(16));
        // Jan 1, 2027 gain-sanity change: the correcting read
        // itself credits ZERO (was +75 = 138-63 in the Python
        // port). Gains after the correction are measured from
        // the corrected baseline 138: the 2238 garble rescues
        // to 223 (+85) and 247 follows (+24).
        assert_eq!(t.gained, 1084 + 0 + 85 + 24);
        assert_eq!(t.last_exp, Some(247));
    }

    #[test]
    fn wrong_level_recovery_needs_confident_percent_reads() {
        // Jan 1, 2027: the same poisoned-88 setup, but the
        // correcting readings are unconfident OCR candidates.
        // They must never drive a multi-level correction.
        let mut t = ExpTracker::default();
        t.level = Some(88);
        t.baseline_exp = Some(63);
        t.last_exp = Some(63);
        t.baseline_percent = Some(0.77);
        t.last_percent = Some(0.77);
        t.baseline_level = Some(88);
        t.gained = 1084;
        for (e, p) in [(100, 1.13), (119, 1.35), (138, 1.56)] {
            let mut r = reading(e, p, Some(88));
            r.confident = false;
            r.source = "ocr".into();
            let out = t.update(&r, None);
            assert!(out.level_corrected.is_none());
        }
        assert_eq!(t.level, Some(88));
        assert_eq!(t.gained, 1084);
        // Percentless readings are likewise barred.
        for e in [100, 119, 138] {
            let mut r = reading(e, 0.0, Some(88));
            r.percent = None;
            let out = t.update(&r, None);
            assert!(out.level_corrected.is_none());
        }
        assert_eq!(t.level, Some(88));
    }

    #[test]
    fn percent_only_wrap_needs_two_sightings() {
        // Jan 1, 2027: one stray percent-only low reading must
        // not latch a level-up wrap (the live state flipped to
        // 5.0% while the bar read 91-97%, and every true read
        // was then rejected against the poisoned latch).
        let mut t = ExpTracker::default();
        t.level = Some(18);
        t.update(&reading(12489, 91.05, Some(18)), None);
        assert_eq!(t.last_percent, Some(91.05));
        let mut stray = ExpReading::default();
        stray.percent = Some(5.0);
        stray.confident = true;
        stray.source = "render".into();
        let r1 = t.update(&stray, None);
        assert!(!r1.accepted);
        assert_eq!(t.level, Some(18));
        assert_eq!(t.last_percent, Some(91.05));
        assert_eq!(t.gained, 0);
        // A second consistent sighting is a genuine wrap:
        // level +1 and the boundary remainder credited.
        let r2 = t.update(&stray, None);
        assert!(r2.accepted && r2.level_up);
        assert_eq!(t.level, Some(19));
        assert_eq!(t.last_percent, Some(5.0));
        assert!(t.gained > 0);
    }

    #[test]
    fn detector_observe_jump_guard() {
        // Jan 1, 2027: a scan candidate more than one level
        // above the working level is rejected outright.
        let mut d = LevelDetector::new(Some(18), Some(18));
        // 6,173 at 29.72% implies a requirement of 20,770;
        // the nearest table level is 20 (needs 20,216).
        let out = d.observe(Some(20), "EXP bar", Some(6173), Some(29.72), None);
        assert!(!out.changed);
        assert_eq!(d.current, Some(18));
        assert!(out.rejected.contains("jump"), "got: {}", out.rejected);
    }

    #[test]
    fn over_requirement_rejected() {
        let mut t = ExpTracker::default();
        t.level = Some(16);
        assert_eq!(t.plausible_delta_cap(), 500);
        t.update(&reading(100, 1.13, Some(16)), Some(1000.0));
        let r = t.update(&reading(9500, 99.0, Some(16)), Some(1001.0));
        assert!(!r.accepted); // over Lv16 requirement 8,840
    }

    #[test]
    fn bad_exp_gate_timing() {
        let mut g = BadExpStatusGate::default();
        assert!(!g.observe(false, true, 0.0, true));
        assert!(!g.observe(false, true, 1.0, true));
        assert!(g.observe(false, true, 2.0, true));
        assert!(!g.observe(true, false, 3.0, true));
        assert_eq!(g.consecutive_rejections, 0);
    }
}
