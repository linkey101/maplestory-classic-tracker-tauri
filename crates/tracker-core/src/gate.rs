//! ConfirmationGate and ShadowReader, ported from the Python app's
//! `v2_logic.py` (itself a clean reimplementation informed by
//! beanguri's overlay technique, MIT — see that file's header).
//!
//! ConfirmationGate is the only place that decides whether a
//! candidate EXP reading counts at the gate level: small gains
//! count at once; anything surprising (a jump over 15% of the
//! level, a death-sized drop, a level-up shape) must be seen twice
//! in agreement; a return to the value before an accepted jump
//! undoes that jump (snap-back); percent contradictions are
//! misfits, and 30 in a row mean the assumed level is wrong.
//!
//! ShadowReader runs a new reader beside the established one,
//! noting agreement only, until it has earned promotion at
//! >= 98% agreement over >= 200 looks (the Phase 5 promotion
//! gate, unchanged). It guards itself: too slow or too
//! error-prone and it switches itself off; after promotion it
//! keeps revalidating and demotes on collapse.
//!
//! 1.0.2 note: in the live engine the ShadowPromoter is now a
//! diagnostics recorder only. The render-and-compare reader
//! drives the session from the first poll (the Python model);
//! the promoter's agreement stats ride the snapshot/debug
//! output but never gate which reading is used. The class and
//! its gate maths are unchanged for the shadow-mode comparison
//! in the shell (shadow.rs) and for these unit tests.

use serde::Serialize;
use std::collections::BTreeMap;

// ------------------------------------------------------------ ExpReading

/// One EXP reading from any reader path (Python `ExpReading`).
/// Render/template reads are confident; OCR reads are candidates
/// the confirmation flow must see agree before they count alone.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpReading {
    pub exp: Option<i64>,
    pub percent: Option<f64>,
    pub level: Option<u32>,
    pub raw: String,
    pub confident: bool,
    pub source: String,
    pub score: f64,
}

impl Default for ExpReading {
    fn default() -> Self {
        ExpReading { exp: None, percent: None, level: None, raw: String::new(),
                     confident: true, source: String::new(), score: 0.0 }
    }
}

impl ExpReading {
    pub fn new(exp: Option<i64>, percent: Option<f64>) -> ExpReading {
        ExpReading { exp, percent, ..Default::default() }
    }
}

// ------------------------------------------------------- ConfirmationGate

#[derive(Debug, Clone, Serialize)]
pub struct GateResult {
    pub action: String,
    pub delta: i64,
    pub loss: i64,
    pub reason: String,
    pub confirmations: u32,
}

impl GateResult {
    fn new(action: &str, delta: i64, loss: i64, reason: String, confirmations: u32) -> GateResult {
        GateResult { action: action.into(), delta, loss, reason, confirmations }
    }
}

#[derive(Debug, Clone)]
struct Pending {
    kind: String,
    exp: f64,
    percent: Option<f64>,
    level: Option<u32>,
    count: u32,
}

#[derive(Debug, Clone)]
struct Jump {
    pre_exp: f64,
    pre_percent: Option<f64>,
    pre_level: Option<u32>,
    credited: i64,
    at: Option<f64>,
    confirm: u32,
}

#[derive(Debug)]
pub struct ConfirmationGate {
    pub last_exp: Option<f64>,
    pub last_percent: Option<f64>,
    pub last_level: Option<u32>,
    pub misfits: u32,
    pub deaths: u32,
    pub death_loss: i64,
    pending: Option<Pending>,
    jump: Option<Jump>,
    pub last_now: Option<f64>,
}

impl Default for ConfirmationGate {
    fn default() -> Self {
        ConfirmationGate {
            last_exp: None, last_percent: None, last_level: None,
            misfits: 0, deaths: 0, death_loss: 0,
            pending: None, jump: None, last_now: None,
        }
    }
}

impl ConfirmationGate {
    pub const BIG_FRACTION: f64 = 0.15;
    pub const DEATH_MIN_FRACTION: f64 = 0.01;
    pub const MISFIT_RATIO: f64 = 1.25;
    pub const MISFIT_LIMIT: u32 = 30;
    pub const AGREE_FRACTION: f64 = 0.02;

    fn table_req(level: Option<u32>) -> Option<f64> {
        level.and_then(crate::exp_needed).map(|v| v as f64)
    }

    fn implied_req(exp: Option<f64>, percent: Option<f64>) -> Option<f64> {
        let (exp, percent) = (exp?, percent?);
        if percent <= 0.0 || exp <= 0.0 {
            return None;
        }
        Some(exp / (percent / 100.0))
    }

    fn req(&self, level: Option<u32>, exp: f64, percent: Option<f64>) -> Option<f64> {
        Self::table_req(level)
            .or_else(|| Self::implied_req(self.last_exp, self.last_percent))
            .or_else(|| Self::implied_req(Some(exp), percent))
    }

    fn accept_baseline(&mut self, exp: f64, percent: Option<f64>, level: Option<u32>) {
        self.last_exp = Some(exp);
        if percent.is_some() {
            self.last_percent = percent;
        }
        if level.is_some() {
            self.last_level = level;
        }
        self.pending = None;
    }

    fn agree_tol(req: Option<f64>, reference_exp: Option<f64>) -> f64 {
        match req {
            Some(r) => 5.0f64.max(Self::AGREE_FRACTION * r),
            None => 5.0f64.max(0.02 * reference_exp.unwrap_or(0.0).abs()),
        }
    }

    fn is_level_up_shape(&self, exp: f64, percent: Option<f64>, level: Option<u32>) -> bool {
        if self.last_exp.is_none() {
            return false;
        }
        if let (Some(lp), Some(p)) = (self.last_percent, percent) {
            if lp >= 85.0 && p <= 15.0 && exp < self.last_exp.unwrap() {
                return true;
            }
        }
        if let (Some(l), Some(ll)) = (level, self.last_level) {
            if l == ll + 1 {
                return true;
            }
        }
        false
    }

    fn gain_cap(req: Option<f64>) -> f64 {
        match req {
            Some(r) => 500.0f64.max(0.02 * r),
            None => 500.0,
        }
    }

    fn contradicts(&self, exp: f64, percent: Option<f64>, level: Option<u32>) -> bool {
        let table_req = Self::table_req(level);
        if let Some(tr) = table_req {
            if exp > tr {
                let implied = Self::implied_req(Some(exp), percent);
                let mut excused = false;
                if let Some(im) = implied {
                    let base = level.unwrap_or(1) as i64;
                    for cand in base.saturating_sub(15).max(1)..=(base + 15) {
                        if let Some(cr) = Self::table_req(Some(cand as u32)) {
                            if exp <= cr && (im / cr).max(cr / im) <= 1.03 {
                                excused = true;
                                break;
                            }
                        }
                    }
                }
                if !excused {
                    return true;
                }
            }
        }
        let implied = Self::implied_req(Some(exp), percent);
        if let (Some(im), Some(p)) = (implied, percent) {
            if p >= 0.5 {
                let mut reqs: Vec<f64> = Vec::new();
                for l in [level, level.and_then(|v| v.checked_sub(1)),
                          level.map(|v| v + 1), self.last_level,
                          self.last_level.map(|v| v + 1)] {
                    if let Some(r) = Self::table_req(l) {
                        reqs.push(r);
                    }
                }
                let ratio_limit = if p <= 2.0 { 1.6 } else if p <= 5.0 { 1.25 } else { Self::MISFIT_RATIO };
                if !reqs.is_empty()
                    && reqs.iter().all(|r| (im / r).max(r / im) > ratio_limit)
                {
                    return true;
                }
            }
        }
        false
    }

    fn pending_agrees(&self, exp: f64, percent: Option<f64>, level: Option<u32>, req: Option<f64>) -> bool {
        let p = self.pending.as_ref().unwrap();
        let cap = Self::gain_cap(req);
        let tol = Self::agree_tol(req, Some(p.exp));
        if !(p.exp - tol <= exp && exp <= p.exp + cap) {
            return false;
        }
        if let (Some(pct), Some(pp)) = (percent, p.percent) {
            if let Some(r) = req {
                let expected_pct = pp + (exp - p.exp) * 100.0 / r;
                if (pct - expected_pct).abs() > 2.0 {
                    return false;
                }
            } else if (pct - pp).abs() > 2.0 {
                return false;
            }
        }
        if let (Some(l), Some(pl)) = (level, p.level) {
            if p.kind == "level_up" {
                if l != pl && l != pl + 1 {
                    return false;
                }
            } else if l != pl {
                return false;
            }
        }
        true
    }

    fn hold(&mut self, kind: &str, exp: f64, percent: Option<f64>, level: Option<u32>, reason: &str) -> GateResult {
        self.pending = Some(Pending { kind: kind.into(), exp, percent, level, count: 1 });
        GateResult::new("hold", 0, 0, reason.into(), 1)
    }

    fn finalize_pending(&mut self, exp: f64, percent: Option<f64>, level: Option<u32>, req: Option<f64>) -> GateResult {
        let pending = self.pending.clone().unwrap();
        let kind = pending.kind.as_str();
        let confirmations = pending.count + 1;
        let prev_exp = self.last_exp.unwrap_or(0.0);
        let prev_pct = self.last_percent;
        let prev_level = self.last_level;
        match kind {
            "death" => {
                let loss = (prev_exp - exp).max(0.0) as i64;
                self.deaths += 1;
                self.death_loss += loss;
                self.jump = None;
                self.accept_baseline(exp, percent, level);
                GateResult::new("death", 0, loss,
                    "confirmed death drop; loss reported, not deducted".into(), confirmations)
            }
            "level_up" => {
                let req_prev = Self::table_req(prev_level)
                    .or_else(|| Self::implied_req(Some(prev_exp), prev_pct));
                let remaining = req_prev.map_or(0.0, |r| (r - prev_exp).max(0.0));
                let mut delta = remaining + exp;
                let implied = Self::implied_req(Some(exp), percent);
                let new_req = Self::table_req(level).or(req);
                let proves = prev_pct.map_or(false, |pp| pp >= 85.0)
                    && percent.map_or(false, |p| p <= 15.0)
                    && implied.is_some() && new_req.is_some()
                    && (implied.unwrap() / new_req.unwrap())
                        .max(new_req.unwrap() / implied.unwrap()) <= 1.25;
                if !proves {
                    delta = delta.min(Self::gain_cap(req_prev.or(req)));
                }
                let credited = delta as i64;
                self.jump = Some(Jump { pre_exp: prev_exp, pre_percent: prev_pct,
                                        pre_level: prev_level, credited,
                                        at: self.last_now, confirm: 0 });
                self.accept_baseline(exp, percent, level);
                GateResult::new("level_up", credited, 0, "confirmed level up".into(), confirmations)
            }
            "big_jump" => {
                let mut delta = exp - prev_exp;
                let mut proved = false;
                if let (Some(r), Some(p), Some(pp)) = (req, percent, prev_pct) {
                    let expected = (p - pp) * r / 100.0;
                    proved = expected > 0.0
                        && (delta - expected).abs() <= 50.0f64.max(0.02 * r).max(0.10 * expected);
                }
                if !proved {
                    delta = delta.min(Self::gain_cap(req));
                }
                let credited = delta as i64;
                self.jump = Some(Jump { pre_exp: prev_exp, pre_percent: prev_pct,
                                        pre_level: prev_level, credited,
                                        at: self.last_now, confirm: 0 });
                self.accept_baseline(exp, percent, level);
                GateResult::new("accept", credited, 0, "confirmed big jump".into(), confirmations)
            }
            "big_drop" => {
                let loss = (prev_exp - exp).max(0.0) as i64;
                self.jump = None;
                self.accept_baseline(exp, percent, level);
                GateResult::new("accept", 0, loss,
                    "confirmed large drop; baseline reset, not counted".into(), confirmations)
            }
            "level_change" => {
                self.jump = None;
                self.accept_baseline(exp, percent, level);
                GateResult::new("accept", 0, 0,
                    "confirmed level change; baseline reset".into(), confirmations)
            }
            _ => {
                // small_drop: a tiny confirmed correction.
                let delta = (exp - prev_exp) as i64;
                self.accept_baseline(exp, percent, level);
                GateResult::new("accept", delta, 0, "confirmed small drop".into(), confirmations)
            }
        }
    }

    pub fn reset(&mut self) {
        *self = ConfirmationGate::default();
    }

    /// SELF-HEAL re-sync (Jan 1, 2027): re-baseline the gate
    /// onto a verified reading, dropping every pending
    /// candidate, so post-heal reads are judged fresh.
    pub fn resync(&mut self, exp: f64, percent: f64, level: u32) {
        self.last_exp = Some(exp);
        self.last_percent = Some(percent);
        self.last_level = Some(level);
        self.pending = None;
        self.jump = None;
    }

    /// Feed one candidate reading; returns the decision. Python:
    /// `ConfirmationGate.observe(exp, percent, level, confident, now)`.
    pub fn observe(
        &mut self,
        exp_in: f64,
        percent_in: Option<f64>,
        level: Option<u32>,
        confident: bool,
        now: Option<f64>,
    ) -> GateResult {
        if now.is_some() {
            self.last_now = now;
        }
        if !exp_in.is_finite() {
            return GateResult::new("hold", 0, 0, "no EXP value".into(), 0);
        }
        let percent = percent_in.filter(|p| p.is_finite());
        let exp = exp_in;
        if exp < 0.0 || percent.map_or(false, |p| !(0.0..=100.5).contains(&p)) {
            return GateResult::new("hold", 0, 0, "reading out of range".into(), 0);
        }
        if !confident {
            let count = self.pending.as_ref().map_or(0, |p| p.count);
            return GateResult::new("hold", 0, 0, "not confident".into(), count);
        }
        let level_up_shape = self.is_level_up_shape(exp, percent, level);

        if self.contradicts(exp, percent, level) {
            self.pending = None;
            self.misfits += 1;
            return GateResult::new(
                "hold", 0, 0,
                format!("EXP over level requirement or percent contradicts EXP table (misfit {})", self.misfits),
                self.misfits);
        }

        let table_req = Self::table_req(level);
        let implied = Self::implied_req(Some(exp), percent);
        if let (Some(tr), Some(im), Some(p)) = (table_req, implied, percent) {
            if p >= 5.0 && !level_up_shape {
                let ratio = (im / tr).max(tr / im);
                if ratio > Self::MISFIT_RATIO {
                    self.misfits += 1;
                    if self.misfits >= Self::MISFIT_LIMIT {
                        let streak = self.misfits;
                        self.misfits = 0;
                        self.jump = None;
                        self.accept_baseline(exp, percent, None);
                        self.last_level = None;
                        return GateResult::new(
                            "relearn", 0, 0,
                            format!("{streak} consecutive misfits; level or requirement is wrong, relearn"),
                            streak);
                    }
                    return GateResult::new(
                        "hold", 0, 0,
                        format!("percent contradicts EXP table (misfit {})", self.misfits),
                        self.misfits);
                }
            }
        }
        self.misfits = 0;

        let req = self.req(level, exp, percent);

        if self.last_exp.is_none() {
            self.accept_baseline(exp, percent, level);
            return GateResult::new("accept", 0, 0, "baseline".into(), 1);
        }

        // Snap-back: back near the value before an accepted jump.
        if let Some(jump) = self.jump.clone() {
            let tol = Self::agree_tol(req, Some(jump.pre_exp));
            let expired = match (jump.at, now) {
                (Some(at), Some(n)) => n - at > 60.0,
                _ => false,
            };
            if expired {
                self.jump = None;
            } else if (exp - jump.pre_exp).abs() <= tol
                && self.last_exp.unwrap() - exp > tol
            {
                let mut pct_ok = true;
                if let (Some(p), Some(pp)) = (percent, jump.pre_percent) {
                    pct_ok = (p - pp).abs() <= 2.0;
                }
                if pct_ok {
                    let confirm = jump.confirm + 1;
                    if confirm < 2 {
                        if let Some(j) = self.jump.as_mut() {
                            j.confirm = confirm;
                        }
                        return GateResult::new("hold", 0, 0, "snap-back confirming".into(), confirm);
                    }
                    let credited = jump.credited;
                    let pre_level = jump.pre_level;
                    self.jump = None;
                    self.accept_baseline(exp, percent, if level.is_none() { pre_level } else { level });
                    return GateResult::new("snapback", -credited, 0,
                        "returned to pre-jump value; jump undone".into(), 2);
                }
                if let Some(j) = self.jump.as_mut() {
                    j.confirm = 0;
                }
            }
        }

        if self.pending.is_some() {
            if self.pending_agrees(exp, percent, level, req) {
                return self.finalize_pending(exp, percent, level, req);
            }
            self.pending = None;
        }

        if level_up_shape {
            return self.hold("level_up", exp, percent, level, "level-up shape; awaiting confirmation");
        }
        if let (Some(l), Some(ll)) = (level, self.last_level) {
            if l != ll {
                return self.hold("level_change", exp, percent, level,
                    "unexpected level change; awaiting confirmation");
            }
        }

        let delta = exp - self.last_exp.unwrap();
        let big = match req {
            Some(r) => Self::BIG_FRACTION * r,
            None => 1000.0f64.max(0.5 * self.last_exp.unwrap().abs()),
        };
        if delta > big {
            return self.hold("big_jump", exp, percent, level, "big jump; awaiting confirmation");
        }
        if delta < 0.0 {
            let drop = -delta;
            let death_min = req.map(|r| Self::DEATH_MIN_FRACTION * r);
            if let Some(dm) = death_min {
                if dm <= drop && drop <= big {
                    return self.hold("death", exp, percent, level, "death-sized drop; awaiting confirmation");
                }
            }
            if drop > big {
                return self.hold("big_drop", exp, percent, level, "large drop; awaiting confirmation");
            }
            return self.hold("small_drop", exp, percent, level, "small drop; awaiting confirmation");
        }

        self.accept_baseline(exp, percent, level);
        GateResult::new("accept", delta as i64, 0, "normal gain".into(), 1)
    }
}

// ------------------------------------------------------------ ShadowReader

/// A reading pair for shadow comparison: (exp, percent), either
/// side possibly percent-only / missing.
pub type ReadingPair = (Option<i64>, Option<f64>);

#[derive(Debug, Clone, Serialize)]
pub struct ShadowPromoterStats {
    pub looks: u64,
    pub agreements: u64,
    pub disagreements: u64,
    pub errors: u64,
    pub agreement_rate: f64,
    pub avg_ms: f64,
    pub disabled: bool,
    pub promoted: bool,
}

/// Port of v2_logic.ShadowReader: runs the render reader beside
/// the established reader, noting agreement only, until it earns
/// promotion at >= 98% agreement over >= 200 looks. Errors count
/// against promotion. After promotion it keeps revalidating the
/// last 50 outcomes; a collapse below 95% over >= 20 recent looks,
/// or the error/CPU guards tripping, demotes it back to shadow.
#[derive(Debug)]
pub struct ShadowPromoter {
    pub promote_looks: u64,
    pub promote_agreement: f64,
    pub looks: u64,
    pub agreements: u64,
    pub disagreements: u64,
    pub errors: u64,
    pub skipped: u64,
    pub disabled: bool,
    pub disabled_reason: String,
    consecutive_errors: u32,
    elapsed_total: f64,
    elapsed_count: u64,
    promoted_latch: bool,
    recent: Vec<bool>,
}

impl Default for ShadowPromoter {
    fn default() -> Self {
        ShadowPromoter::new(200, 0.98)
    }
}

impl ShadowPromoter {
    pub const CPU_LIMIT_MS: f64 = 250.0;
    pub const CPU_MIN_LOOKS: u64 = 20;
    pub const ERROR_LIMIT: u32 = 5;

    pub fn new(promote_looks: u64, promote_agreement: f64) -> ShadowPromoter {
        ShadowPromoter {
            promote_looks, promote_agreement,
            looks: 0, agreements: 0, disagreements: 0, errors: 0, skipped: 0,
            disabled: false, disabled_reason: String::new(),
            consecutive_errors: 0, elapsed_total: 0.0, elapsed_count: 0,
            promoted_latch: false, recent: Vec::new(),
        }
    }

    fn agree(old: Option<&ReadingPair>, new: Option<&ReadingPair>) -> bool {
        match (old, new) {
            (None, None) => true,
            (Some((oe, op)), Some((ne, np))) => {
                if oe != ne {
                    return false;
                }
                match (op, np) {
                    (None, None) => true,
                    (Some(a), Some(b)) => (a - b).abs() <= 0.011 + 1e-9,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Record one comparison. Returns Some(agreed) or None when the
    /// look errored or the reader is disabled.
    pub fn observe(
        &mut self,
        old: Option<&ReadingPair>,
        new: Option<&ReadingPair>,
        elapsed_ms: Option<f64>,
        error: bool,
    ) -> Option<bool> {
        if self.disabled {
            self.skipped += 1;
            return None;
        }
        self.looks += 1;
        if let Some(ms) = elapsed_ms {
            self.elapsed_total += ms;
            self.elapsed_count += 1;
        }
        let result;
        if error {
            self.errors += 1;
            self.consecutive_errors += 1;
            self.recent.push(false);
            result = None;
            if self.consecutive_errors >= Self::ERROR_LIMIT {
                self.disabled = true;
                self.disabled_reason = format!("{} consecutive errors", self.consecutive_errors);
            }
        } else {
            self.consecutive_errors = 0;
            let agreed = Self::agree(old, new);
            self.recent.push(agreed);
            if agreed {
                self.agreements += 1;
            } else {
                self.disagreements += 1;
            }
            result = Some(agreed);
        }
        if !self.disabled
            && self.looks >= Self::CPU_MIN_LOOKS
            && self.elapsed_count > 0
            && self.elapsed_total / self.elapsed_count as f64 > Self::CPU_LIMIT_MS
        {
            self.disabled = true;
            self.disabled_reason = format!("average look over {} ms", Self::CPU_LIMIT_MS as i64);
        }
        if self.recent.len() > 50 {
            let excess = self.recent.len() - 50;
            self.recent.drain(..excess);
        }
        if self.promoted_latch {
            let recent_rate = if self.recent.is_empty() {
                1.0
            } else {
                self.recent.iter().filter(|r| **r).count() as f64 / self.recent.len() as f64
            };
            if self.disabled || (self.recent.len() >= 20 && recent_rate < 0.95) {
                self.promoted_latch = false;
                self.looks = 0;
                self.agreements = 0;
                self.disagreements = 0;
                self.errors = 0;
                self.recent.clear();
            }
        } else if !self.disabled
            && self.looks >= self.promote_looks
            && self.agreement_rate() >= self.promote_agreement
        {
            self.promoted_latch = true;
        }
        result
    }

    /// Error-aware agreement: errors count against promotion.
    pub fn agreement_rate(&self) -> f64 {
        let decided = self.agreements + self.disagreements + self.errors;
        if decided == 0 {
            0.0
        } else {
            self.agreements as f64 / decided as f64
        }
    }

    pub fn avg_ms(&self) -> f64 {
        if self.elapsed_count == 0 {
            0.0
        } else {
            self.elapsed_total / self.elapsed_count as f64
        }
    }

    pub fn promoted(&self) -> bool {
        !self.disabled
            && (self.promoted_latch
                || (self.looks >= self.promote_looks
                    && self.agreement_rate() >= self.promote_agreement))
    }

    pub fn stats(&self) -> ShadowPromoterStats {
        ShadowPromoterStats {
            looks: self.looks,
            agreements: self.agreements,
            disagreements: self.disagreements,
            errors: self.errors,
            agreement_rate: self.agreement_rate(),
            avg_ms: self.avg_ms(),
            disabled: self.disabled,
            promoted: self.promoted(),
        }
    }

    pub fn reset(&mut self) {
        *self = ShadowPromoter::new(self.promote_looks, self.promote_agreement);
    }
}

/// Per-part status text map (v2_logic.PartStatus trimmed to the
/// bookkeeping the live engine needs): each reader part fails
/// independently; the status line names the failing part.
#[derive(Debug, Default)]
pub struct PartStatus {
    pub parts: BTreeMap<String, (bool, String)>,
}

impl PartStatus {
    pub fn set_ok(&mut self, part: &str) {
        self.parts.insert(part.into(), (true, String::new()));
    }
    pub fn set_error(&mut self, part: &str, error: &str) {
        self.parts.insert(part.into(), (false, error.into()));
    }
    /// Drop a part's entry entirely, back to never-reported
    /// (distinct from set_ok, which would add a "part ok"
    /// entry the status text never carried for that part).
    pub fn clear(&mut self, part: &str) {
        self.parts.remove(part);
    }
    pub fn status_text(&self) -> String {
        self.parts
            .iter()
            .map(|(k, (ok, detail))| {
                if *ok {
                    format!("{k} ok")
                } else {
                    format!("{k}: {detail}")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_python_scenarios() {
        // v0.6.0 Python suite: baseline accept, unconfident hold.
        let mut g = ConfirmationGate::default();
        assert_eq!(g.observe(1000.0, Some(11.31), Some(16), true, None).action, "accept");
        assert_eq!(g.observe(1010.0, Some(11.43), Some(16), false, None).action, "hold");
    }

    #[test]
    fn gate_death_and_snapback() {
        // Big jump confirmed, then a return to the pre-jump value
        // undoes it (mirrors ExpTracker snapback expectations).
        let mut g = ConfirmationGate::default();
        g.observe(1000.0, Some(11.31), Some(16), true, None);
        let r = g.observe(3000.0, Some(33.94), Some(16), true, None);
        assert_eq!(r.action, "hold"); // big jump awaits confirmation
        let r = g.observe(3000.0, Some(33.94), Some(16), true, None);
        assert_eq!(r.action, "accept");
        assert_eq!(r.delta, 2000);
        let r = g.observe(1010.0, Some(11.43), Some(16), true, None);
        assert_eq!(r.action, "hold"); // snap-back confirming
        let r = g.observe(1010.0, Some(11.43), Some(16), true, None);
        assert_eq!(r.action, "snapback");
        assert_eq!(r.delta, -2000);
    }

    #[test]
    fn promoter_gate_unchanged() {
        // >= 98% over >= 200 looks (v2_logic defaults), CPU guard.
        let pair: ReadingPair = (Some(100), Some(1.0));
        let mut s = ShadowPromoter::new(3, 0.98);
        for _ in 0..3 {
            s.observe(Some(&pair), Some(&pair), Some(10.0), false);
        }
        assert!(s.stats().promoted);
        let mut s2 = ShadowPromoter::default();
        for _ in 0..25 {
            s2.observe(Some(&pair), Some(&pair), Some(400.0), false);
        }
        assert!(s2.stats().disabled);
        // 199 perfect looks are NOT enough; errors count against.
        let mut s3 = ShadowPromoter::default();
        for _ in 0..199 {
            s3.observe(Some(&pair), Some(&pair), Some(5.0), false);
        }
        assert!(!s3.promoted());
        s3.observe(Some(&pair), Some(&pair), Some(5.0), false);
        assert!(s3.promoted());
        let mut s4 = ShadowPromoter::default();
        for _ in 0..200 {
            s4.observe(Some(&pair), Some(&pair), Some(5.0), false);
        }
        for _ in 0..5 {
            s4.observe(Some(&pair), None, Some(5.0), false);
        }
        // Recent window: 45/50 = 90% < 95% -> demoted.
        assert!(!s4.promoted());
    }
}
