//! Render-and-compare screen reading, ported from the Python app's
//! `reader_v2.py` (itself a clean reimplementation informed by
//! beanguri's Maple-Classic-Exp-Overlay technique, MIT).
//!
//! Pure pixel logic: no OS calls, no process memory, no input, and
//! deliberately no HP/MP regions anywhere. Readers return `None`
//! rather than guessing when a read is unclear. Rects are
//! [x1, y1, x2, y2] with x2/y2 exclusive; text is bright-on-dark.

use crate::{exp_needed, parse_pickup_line, validate_reading, Frame, Pickup};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashMap;

pub const DESIGN_W: f64 = 1024.0;
pub const DESIGN_H: f64 = 768.0;

// ---------------------------------------------------------------- geometry

pub fn ui_scale(window_h: u32) -> f64 {
    (window_h as f64 / DESIGN_H).max(1.0)
}

fn design_rect(rect: [f64; 4], win: [i32; 4]) -> [i32; 4] {
    let (w, h) = ((win[2] - win[0]) as f64, (win[3] - win[1]) as f64);
    let s = ui_scale(h as u32);
    let ox = (w - DESIGN_W * s) / 2.0;
    let oy = h - DESIGN_H * s;
    clamp(
        [
            (win[0] as f64 + ox + rect[0] * s).round() as i32,
            (win[1] as f64 + oy + rect[1] * s).round() as i32,
            (win[0] as f64 + ox + rect[2] * s).round() as i32,
            (win[1] as f64 + oy + rect[3] * s).round() as i32,
        ],
        win,
    )
}

fn clamp(r: [i32; 4], win: [i32; 4]) -> [i32; 4] {
    [
        r[0].clamp(win[0], win[2]),
        r[1].clamp(win[1], win[3]),
        r[2].clamp(win[0], win[2]),
        r[3].clamp(win[1], win[3]),
    ]
}

/// Predicted EXP / pickup regions for a game window rect, same
/// calibration as Python `predicted_regions` (Bruno's 1922x1232
/// window). The identity/status strip stops before the HP/MP
/// numbers, which this tracker never reads; no HP/MP region exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Regions {
    pub exp: [i32; 4],
    pub exp_search: [i32; 4],
    pub pickup: [i32; 4],
}

pub fn predicted_regions(win: [i32; 4]) -> Regions {
    Regions {
        exp: design_rect([540.0, 728.0, 690.0, 762.0], win),
        exp_search: design_rect([300.0, 680.0, 780.0, 768.0], win),
        // Pickup feed: the FIXED bottom-right box (see
        // pickup_fixed_rect for the layout evidence).
        pickup: pickup_fixed_rect(win),
    }
}

/// The pickup feed region: FIXED by layout, never searched
/// for, never discovered, never overridden by a stored region
/// (Bruno, Dec 31, 2026: "the pickup area is always fixed").
///
/// The feed is a floating text box at the bottom-right of the
/// game window, above the quickslot bar - "its always in that
/// red box", marked by Bruno on his full game screenshot. It
/// carries only pickup lines ("<Item> xN earned. (Category)",
/// "You have gained mesos (+N)"). Measured on his 1922x1240
/// capture at relative x 0.824-0.995, y 0.704-0.881, which in
/// design px (ui_scale of that capture) is: right edge ~6
/// from the window's right edge, left edge ~209 from it, top
/// ~227 above the window bottom, bottom ~91 above it (just
/// over the quickslot/status complex).
///
/// Two earlier anchors were wrong, both proven on his machine:
/// the pre-1.0.7 right-side world box (phantom mesos from
/// world art and quickslot counts) and the 1.0.7 chat-window
/// box (the bottom-centre All/Social panel only echoes some
/// pickup lines among player chat and system text; that echo
/// is where the Dec 31 session's Leaf/Lemon credits came
/// from - genuine pickups, read from the wrong window).
pub fn pickup_fixed_rect(win: [i32; 4]) -> [i32; 4] {
    let (w, h) = ((win[2] - win[0]) as f64, (win[3] - win[1]) as f64);
    let s = ui_scale(h as u32);
    clamp(
        [
            (win[0] as f64 + w - 209.0 * s).round() as i32,
            (win[1] as f64 + h - 227.0 * s).round() as i32,
            (win[0] as f64 + w - 6.0 * s).round() as i32,
            (win[1] as f64 + h - 91.0 * s).round() as i32,
        ],
        win,
    )
}

/// Strict game-window title check (Python v0.7.0): a browser tab or
/// our own tracker must never be adopted as the game window.
pub fn is_game_window_title(title: &str) -> bool {
    let t = title.trim().to_lowercase();
    if t.contains("tracker") || t.contains("overlay") {
        return false;
    }
    let Some(rest) = t.strip_prefix("maplestory") else { return false };
    let rest = rest
        .strip_prefix(" classic world")
        .or_else(|| rest.strip_prefix(" classic"))
        .unwrap_or(rest);
    let rest = rest.trim_start();
    rest.is_empty() || rest.starts_with(['-', '|', ':'])
}

// ------------------------------------------------------------------- frame

impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Frame> {
        (rgba.len() == (width * height * 4) as usize).then_some(Frame { width, height, rgba })
    }

    /// Crop an absolute rect given the window rect the frame came from.
    pub fn crop_abs(&self, rect: [i32; 4], win: [i32; 4]) -> Option<Frame> {
        let x1 = (rect[0] - win[0]).max(0) as u32;
        let y1 = (rect[1] - win[1]).max(0) as u32;
        let x2 = ((rect[2] - win[0]).max(0) as u32).min(self.width);
        let y2 = ((rect[3] - win[1]).max(0) as u32).min(self.height);
        if x2 <= x1 || y2 <= y1 {
            return None;
        }
        let (w, h) = (x2 - x1, y2 - y1);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in y1..y2 {
            let row = ((y * self.width + x1) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[row..row + (w * 4) as usize]);
        }
        Frame::new(w, h, rgba)
    }

    /// Brightest-channel grayscale (best contrast for white/grey text
    /// over coloured bars), as Python `_to_gray`.
    pub fn to_gray(&self) -> Gray {
        let px = self
            .rgba
            .chunks_exact(4)
            .map(|p| p[0].max(p[1]).max(p[2]))
            .collect();
        Gray { width: self.width, height: self.height, px }
    }
}

/// Non-black, non-blank frame check (v0.9.19): a black PrintWindow
/// surface must trigger the screen-grab fallback, not feed the
/// reader a void.
pub fn frame_is_usable(frame: &Frame) -> bool {
    if frame.width == 0 || frame.height == 0 {
        return false;
    }
    let step = (frame.width.max(frame.height) / 160).max(1);
    let mut vals = Vec::new();
    let mut y = 0;
    while y < frame.height {
        let mut x = 0;
        while x < frame.width {
            let i = ((y * frame.width + x) * 4) as usize;
            vals.push(frame.rgba[i].max(frame.rgba[i + 1]).max(frame.rgba[i + 2]) as f64);
            x += step;
        }
        y += step;
    }
    if vals.iter().cloned().fold(0.0f64, f64::max) < 12.0 {
        return false;
    }
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / vals.len() as f64 > 4.0
}

/// Cheap unchanged-frame fingerprint (64x32 box downscale).
/// The grid was 32x16 until 1.0.8: on the large pickup crop
/// a few new small text lines barely moved the averaged
/// cells, so the pickup part kept returning the CACHED
/// (pre-line, empty) event set while the small EXP crop's
/// hash flipped readily - the engine credited mesos in
/// bursts at save boundaries while the card sat at zero
/// (Bruno, Dec 31, 2026: "mesos still not registering, EXP
/// working great", with 300 mesos in that session's CSV).
/// 64x32 makes one new feed line flip several cells; the
/// line tracker dedupes the re-reads this causes.
pub fn frame_hash(frame: &Frame) -> u64 {
    let gray = frame.to_gray();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for oy in 0..32u32 {
        for ox in 0..64u32 {
            let (x1, x2) = (ox * gray.width / 64, ((ox + 1) * gray.width / 64).max(ox * gray.width / 64 + 1));
            let (y1, y2) = (oy * gray.height / 32, ((oy + 1) * gray.height / 32).max(oy * gray.height / 32 + 1));
            let mut sum = 0u64;
            let mut n = 0u64;
            for y in y1..y2.min(gray.height) {
                for x in x1..x2.min(gray.width) {
                    sum += gray.px[(y * gray.width + x) as usize] as u64;
                    n += 1;
                }
            }
            hash ^= if n > 0 { sum / n } else { 0 };
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash ^ ((frame.width as u64) << 32 | frame.height as u64)
}

// -------------------------------------------------------------------- gray

#[derive(Debug, Clone)]
pub struct Gray {
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

impl Gray {
    pub fn new(width: u32, height: u32, fill: u8) -> Gray {
        Gray { width, height, px: vec![fill; (width * height) as usize] }
    }
    fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            0
        } else {
            self.px[(y as u32 * self.width + x as u32) as usize]
        }
    }
    pub fn crop(&self, x1: i32, y1: i32, x2: i32, y2: i32) -> Gray {
        let (w, h) = ((x2 - x1).max(0) as u32, (y2 - y1).max(0) as u32);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in y1..y2 {
            for x in x1..x2 {
                px.push(self.get(x, y));
            }
        }
        Gray { width: w, height: h, px }
    }
    pub fn inverted(&self) -> Gray {
        Gray { width: self.width, height: self.height, px: self.px.iter().map(|v| 255 - v).collect() }
    }
    /// Bilinear resize (PIL-style centre mapping).
    /// PIL `Image.resize(..., BILINEAR)` compatible resampling:
    /// a triangle filter whose support widens by the downscale
    /// factor, applied as two passes with an 8-bit intermediate,
    /// exactly as PIL does for mode "L". (A naive 2x2 bilinear
    /// aliases thin features like the % rings, which is why this
    /// matters.)
    pub fn resize(&self, w: u32, h: u32) -> Gray {
        if w == self.width && h == self.height {
            return self.clone();
        }
        fn weights(in_size: u32, out_size: u32) -> Vec<Vec<(u32, f64)>> {
            let scale = in_size as f64 / out_size as f64;
            let filter_scale = scale.max(1.0);
            let support = filter_scale; // bilinear base support 1.0
            (0..out_size)
                .map(|i| {
                    let center = (i as f64 + 0.5) * scale;
                    let lo = ((center - support + 0.5) as i64).max(0) as u32;
                    let hi = ((center + support + 0.5) as i64).max(0) as u32;
                    let hi = hi.min(in_size);
                    let mut row: Vec<(u32, f64)> = Vec::new();
                    let mut total = 0.0;
                    for j in lo..hi {
                        let wgt =
                            1.0 - ((j as f64 + 0.5) - center).abs() / filter_scale;
                        if wgt > 0.0 {
                            row.push((j, wgt));
                            total += wgt;
                        }
                    }
                    if total > 0.0 {
                        for entry in row.iter_mut() {
                            entry.1 /= total;
                        }
                    }
                    row
                })
                .collect()
        }
        // Horizontal pass.
        let xw = weights(self.width, w);
        let mut mid = vec![0u8; (w * self.height) as usize];
        for y in 0..self.height {
            for (x, row) in xw.iter().enumerate() {
                let mut v = 0.0;
                for (j, wgt) in row {
                    v += self.px[(y * self.width + j) as usize] as f64 * wgt;
                }
                mid[(y * w + x as u32) as usize] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        // Vertical pass.
        let yw = weights(self.height, h);
        let mut px = vec![0u8; (w * h) as usize];
        for (y, row) in yw.iter().enumerate() {
            for x in 0..w {
                let mut v = 0.0;
                for (j, wgt) in row {
                    v += mid[(j * w + x) as usize] as f64 * wgt;
                }
                px[(y as u32 * w + x) as usize] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        Gray { width: w, height: h, px }
    }
}

// ------------------------------------------------------------------ glyphs
// 5x7, '#' = ink. Same hand-defined shapes as Python GLYPHS, plus
// pickup-amount punctuation. Digit shapes from Bruno's seed templates.

fn glyph_rows(ch: char) -> Option<[&'static str; 7]> {
    Some(match ch {
        '0' => [".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."],
        '1' => ["...#.", "..##.", ".#.#.", "...#.", "...#.", "...#.", "...#."],
        '2' => [".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"],
        '3' => [".###.", "#...#", "....#", "..##.", "....#", "#...#", ".###."],
        '4' => ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."],
        '5' => ["#####", "#....", "#....", ".###.", "....#", "#...#", ".###."],
        '6' => [".###.", "#....", "#....", "####.", "#...#", "#...#", ".###."],
        '7' => ["#####", "....#", "....#", "....#", "...#.", "..#..", "..#.."],
        '8' => [".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."],
        '9' => [".###.", "#...#", "#...#", ".####", "....#", "#...#", ".###."],
        ',' => [".....", ".....", ".....", ".....", ".....", "...##", ".##.."],
        '.' => [".....", ".....", ".....", ".....", ".....", ".....", ".###."],
        '[' => ["###..", "##...", "##...", "##...", "##...", "##...", "###.."],
        ']' => ["..###", "...##", "...##", "...##", "...##", "...##", "..###"],
        '%' => ["##..#", "#.#.#", "##.#.", "..#..", ".#.##", "#.#.#", "#..##"],
        'E' => ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
        'X' => ["#...#", ".#.#.", ".#.#.", "..#..", ".#.#.", ".#.#.", "#...#"],
        'P' => ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."],
        '(' => ["...##", "..#..", ".#...", ".#...", ".#...", "..#..", "...##"],
        ')' => ["##...", "..#..", "...#.", "...#.", "...#.", "..#..", "##..."],
        '+' => [".....", "..#..", "..#..", "#####", "..#..", "..#..", "....."],
        ' ' => ["....."; 7],
        _ => return None,
    })
}

const CHARSET: &str = "0123456789,.[]%EXP";

pub fn render_glyph(ch: char, scale: f64) -> Gray {
    let rows = glyph_rows(ch).unwrap_or(["....."; 7]);
    let mut base = Gray::new(5, 7, 0);
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            if c == '#' {
                base.px[y * 5 + x] = 255;
            }
        }
    }
    let w = (5.0 * scale).round().max(1.0) as u32;
    let h = (7.0 * scale).round().max(1.0) as u32;
    base.resize(w, h)
}

/// Render a line of glyphs (synthetic tests / diagnostics).
pub fn render_text(text: &str, scale: f64, spacing: f64) -> Gray {
    let h = (7.0 * scale).round().max(1.0) as u32;
    let advances: Vec<f64> = text
        .chars()
        .map(|ch| (if ch == ' ' { 3.0 } else { 5.0 + spacing }) * scale)
        .collect();
    let total: f64 = advances.iter().sum::<f64>() - if text.is_empty() { 0.0 } else { spacing * scale };
    let mut img = Gray::new(total.round().max(1.0) as u32, h, 0);
    let mut x = 0.0f64;
    for (ch, adv) in text.chars().zip(&advances) {
        if ch != ' ' {
            let g = render_glyph(ch, scale);
            let ox = x.round() as i32;
            for gy in 0..g.height as i32 {
                for gx in 0..g.width as i32 {
                    let (dx, dy) = (ox + gx, gy);
                    if dx >= 0 && dy >= 0 && dx < img.width as i32 && dy < img.height as i32 {
                        let i = (dy as u32 * img.width + dx as u32) as usize;
                        img.px[i] = img.px[i].max(g.px[(gy as u32 * g.width + gx as u32) as usize]);
                    }
                }
            }
        }
        x += adv;
    }
    img
}

/// The game's % is wider than a 5x7 cell: two rings and a long slash,
/// supersampled then reduced (Python `_drawn_percent`).
fn drawn_percent(w: u32, h: u32) -> Gray {
    let s = 4i32;
    let (bw, bh) = (w as i32 * s, h as i32 * s);
    let mut img = Gray::new(bw as u32, bh as u32, 0);
    let r = 0.17 * bh as f64;
    let t = (0.11 * bh as f64).round().max(1.0);
    // PIL converts the float geometry to integer coordinates
    // (truncation) before rasterizing; mirror that.
    let rings: Vec<(f64, f64, f64)> = [(0.27 * bw as f64, 0.20 * bh as f64), (0.73 * bw as f64, 0.80 * bh as f64)]
        .iter()
        .map(|(cx, cy)| {
            let (x1, y1) = ((cx - r) as i32, (cy - r) as i32);
            let (x2, y2) = ((cx + r) as i32, (cy + r) as i32);
            (
                (x1 + x2) as f64 / 2.0,
                (y1 + y2) as f64 / 2.0,
                (x2 - x1) as f64 / 2.0,
            )
        })
        .collect();
    for y in 0..bh {
        for x in 0..bw {
            // PIL ellipse outlines grow inward from the bbox
            // edge: the band is radii (r - t, r], not centred.
            let ring = rings.iter().any(|(cx, cy, rr)| {
                let d = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt();
                d <= *rr && d > *rr - t
            });
            // Distance to the slash segment (0.93w,0.03h)-(0.07w,0.97h),
            // endpoints truncated to integers as PIL does.
            let (ax, ay, bx, by) = (
                (0.93 * bw as f64) as i32 as f64,
                (0.03 * bh as f64) as i32 as f64,
                (0.07 * bw as f64) as i32 as f64,
                (0.97 * bh as f64) as i32 as f64,
            );
            let (dx, dy) = (bx - ax, by - ay);
            let u = ((x as f64 - ax) * dx + (y as f64 - ay) * dy) / (dx * dx + dy * dy);
            // PIL wide lines are polygons with flat caps at the
            // endpoints, not rounded ones.
            let slash = (0.0..=1.0).contains(&u)
                && ((x as f64 - (ax + u * dx)).powi(2) + (y as f64 - (ay + u * dy)).powi(2)).sqrt()
                    <= t / 2.0;
            if ring || slash {
                img.px[(y * bw + x) as usize] = 255;
            }
        }
    }
    img.resize(w, h)
}

fn stats(vals: &[u8]) -> (f64, f64) {
    let mean = vals.iter().map(|v| *v as f64).sum::<f64>() / vals.len().max(1) as f64;
    let norm = vals.iter().map(|v| (*v as f64 - mean).powi(2)).sum::<f64>().sqrt();
    (mean, norm)
}

pub fn correlate(a: &[u8], b: &[u8]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let (a, b) = (&a[..n], &b[..n]);
    let (ma, da) = stats(a);
    let (mb, db) = stats(b);
    if da == 0.0 || db == 0.0 {
        return if a == b { 1.0 } else { 0.0 };
    }
    let num: f64 = a.iter().zip(b).map(|(x, y)| *x as f64 * *y as f64).sum::<f64>() - n as f64 * ma * mb;
    (num / (da * db)).clamp(-1.0, 1.0)
}

// ------------------------------------------------------------- segmentation

fn thresholds(gray: &Gray) -> Vec<f64> {
    let mut hist = [0u64; 256];
    for v in &gray.px {
        hist[*v as usize] += 1;
    }
    let total = gray.px.len().max(1) as u64;
    let pct = |q: f64| {
        let (target, mut acc) = (q * total as f64, 0u64);
        for (i, c) in hist.iter().enumerate() {
            acc += c;
            if acc as f64 >= target {
                return i as f64;
            }
        }
        255.0
    };
    let (bg, ink) = (pct(0.25), pct(0.99));
    if ink - bg < 40.0 {
        return Vec::new();
    }
    [0.35, 0.50, 0.22].iter().map(|f| bg + f * (ink - bg)).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Comp {
    x1: i32,
    y1: i32,
    x2: i32, // inclusive
    y2: i32,
    area: u32,
}
impl Comp {
    fn w(&self) -> i32 { self.x2 - self.x1 + 1 }
    fn h(&self) -> i32 { self.y2 - self.y1 + 1 }
}

/// 8-connected bright components via run-length union-find (Python
/// v0.7.0). A mostly-bright frame is scenery, not text: bail out.
fn components(gray: &Gray, thr: f64) -> Vec<Comp> {
    let (w, h) = (gray.width as i32, gray.height as i32);
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let bright = gray.px.iter().filter(|v| **v as f64 > thr).count();
    if bright as f64 > 0.85 * (w * h) as f64 {
        return Vec::new();
    }
    let mut parent: Vec<usize> = Vec::new();
    let mut runs: Vec<(i32, i32, i32)> = Vec::new(); // y, x1, x2
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut prev: Vec<usize> = Vec::new();
    for y in 0..h {
        let row = &gray.px[(y * w) as usize..((y + 1) * w) as usize];
        let mut current = Vec::new();
        let mut x = 0;
        while x < w {
            if row[x as usize] as f64 > thr {
                let x1 = x;
                while x < w && row[x as usize] as f64 > thr {
                    x += 1;
                }
                let idx = runs.len();
                runs.push((y, x1, x - 1));
                parent.push(idx);
                current.push(idx);
            } else {
                x += 1;
            }
        }
        let mut j = 0;
        for &idx in &current {
            let (_, x1, x2) = runs[idx];
            while j < prev.len() && runs[prev[j]].2 < x1 - 1 {
                j += 1;
            }
            let mut k = j;
            while k < prev.len() && runs[prev[k]].1 <= x2 + 1 {
                let (a, b) = (find(&mut parent, idx), find(&mut parent, prev[k]));
                if a != b {
                    parent[a.max(b)] = a.min(b);
                }
                k += 1;
            }
        }
        prev = current;
    }
    let mut groups: HashMap<usize, Comp> = HashMap::new();
    let mut first: HashMap<usize, (i32, i32)> = HashMap::new();
    for (idx, &(y, x1, x2)) in runs.iter().enumerate() {
        let root = find(&mut parent, idx);
        first.entry(root).or_insert((y, x1));
        let g = groups.entry(root).or_insert(Comp { x1, y1: y, x2, y2: y, area: 0 });
        g.x1 = g.x1.min(x1);
        g.x2 = g.x2.max(x2);
        g.y2 = y;
        g.area += (x2 - x1 + 1) as u32;
    }
    let mut comps: Vec<(Comp, (i32, i32))> =
        groups.into_iter().map(|(r, c)| (c, first[&r])).collect();
    comps.sort_by_key(|(_, f)| *f);
    comps.into_iter().map(|(c, _)| c).collect()
}

fn merge_overlapping(comps: &[Comp], max_w: f64) -> Vec<Comp> {
    let mut comps: Vec<Comp> = comps.to_vec();
    comps.sort_by_key(|c| c.x1);
    loop {
        let mut merged = false;
        let mut out: Vec<Comp> = Vec::new();
        for c in comps {
            if let Some(o) = out.last_mut() {
                if c.x1 <= o.x2 && c.y1 <= o.y2 && o.y1 <= c.y2
                    && (c.x2.max(o.x2) - o.x1 + 1) as f64 <= max_w
                {
                    o.x2 = o.x2.max(c.x2);
                    o.y1 = o.y1.min(c.y1);
                    o.y2 = o.y2.max(c.y2);
                    o.area += c.area;
                    merged = true;
                    continue;
                }
            }
            out.push(c);
        }
        comps = out;
        if !merged {
            return comps;
        }
    }
}

type Variant = (u32, Vec<u8>, f64, f64); // width, pixels, mean, norm
thread_local! {
    static VARIANTS: RefCell<HashMap<(char, u32, u32, u8), Vec<Variant>>> =
        RefCell::new(HashMap::new());
}

/// Which extracted glyph set a classify call matches against.
/// The status-bar font, the inventory meso font and the LV
/// badge digits are three renderings of the same UI family at
/// different sizes/weights; each has its own exemplars in
/// `fontglyphs` (extracted from Bruno's real captures), with the
/// other sets and the hand-drawn shapes as fallbacks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GlyphFont {
    Status,
    Meso,
    Badge,
}

impl GlyphFont {
    fn key(self) -> u8 {
        match self {
            GlyphFont::Status => 0,
            GlyphFont::Meso => 1,
            GlyphFont::Badge => 2,
        }
    }

    fn exemplars(self) -> Vec<&'static crate::fontglyphs::GlyphTemplate> {
        let mut out: Vec<&'static crate::fontglyphs::GlyphTemplate> = Vec::new();
        let primary: &[crate::fontglyphs::GlyphTemplate] = match self {
            GlyphFont::Status => crate::fontglyphs::STATUS_GLYPHS,
            GlyphFont::Meso => crate::fontglyphs::MESO_GLYPHS,
            GlyphFont::Badge => crate::fontglyphs::BADGE_GLYPHS,
        };
        out.extend(primary.iter());
        if self != GlyphFont::Status {
            // Digits with no exemplar in this font (the meso
            // captures only ever showed 0, 2, 4, 6, 9) fall back
            // to the status-font exemplars, the closest match.
            out.extend(crate::fontglyphs::STATUS_GLYPHS.iter());
        }
        out
    }
}

/// Alternate glyph shapes kept as extra variants: '7' exists
/// in two shapes, the Classic World status-bar shape (primary,
/// stem stays right then diagonals late; Bruno's real crop
/// scores 0.94 against it, 0.62 against the old shape) and the
/// older shape the Python fixtures were rendered with (early
/// diagonal). Both stay in the variant set so neither source
/// regresses.
fn glyph_rows_alt(ch: char) -> Option<[&'static str; 7]> {
    Some(match ch {
        '7' => ["#####", "....#", "...#.", "..#..", "..#..", "..#..", "..#.."],
        _ => return None,
    })
}

pub fn render_glyph_alt(ch: char, scale: f64) -> Option<Gray> {
    let rows = glyph_rows_alt(ch)?;
    let mut base = Gray::new(5, 7, 0);
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            if c == '#' {
                base.px[y * 5 + x] = 255;
            }
        }
    }
    let w = (5.0 * scale).round().max(1.0) as u32;
    let h = (7.0 * scale).round().max(1.0) as u32;
    Some(base.resize(w, h))
}

fn glyph_variants_font(ch: char, w: u32, h: u32, font: GlyphFont) -> Vec<Variant> {
    VARIANTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let key = (ch, w, h, font.key());
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
        // Font-matched reader: glyphs extracted from Bruno's
        // real captures are the primary shapes; the hand-drawn
        // renders stay as fallbacks (the synthetic fixtures and
        // letters E/X/P still rely on them).
        let mut glyphs: Vec<Gray> = font
            .exemplars()
            .into_iter()
            .filter(|t| t.ch == ch)
            .map(|t| t.bitmap())
            .collect();
        glyphs.push(render_glyph(ch, h as f64 / 7.0));
        if let Some(alt) = render_glyph_alt(ch, h as f64 / 7.0) {
            glyphs.push(alt);
        }
        let mut variants: Vec<(u32, Gray)> = Vec::new();
        for glyph in &glyphs {
        variants.push((w, glyph.resize(w, h)));
        let nat_w = (glyph.width as f64 * h as f64 / glyph.height as f64)
            .round()
            .max(1.0) as u32;
        if nat_w != w {
            let mut canvas = Gray::new(w, h, 0);
            let sized = glyph.resize(nat_w, h);
            let ox = ((w as i32 - nat_w as i32) as f64 / 2.0).round() as i32;
            for y in 0..h as i32 {
                for x in 0..sized.width as i32 {
                    let dx = ox + x;
                    if dx >= 0 && dx < w as i32 {
                        canvas.px[(y as u32 * w + dx as u32) as usize] =
                            sized.px[(y as u32 * sized.width + x as u32) as usize];
                    }
                }
            }
            variants.push((w, canvas));
        }
        let cols: Vec<u32> = (0..glyph.width)
            .filter(|&x| (0..h).any(|y| {
                let gy = (y * glyph.height / h.max(1)).min(glyph.height - 1);
                glyph.px[(gy * glyph.width + x) as usize] > 30
            }))
            .collect();
        if let (Some(&first), Some(&last)) = (cols.first(), cols.last()) {
            let ink = glyph.crop(first as i32, 0, last as i32 + 1, glyph.height as i32);
            variants.push((w, ink.resize(w, h)));
            variants.push((w + 2, ink.resize(w + 2, h)));
        }
        }
        if ch == '%' {
            variants.push((w, drawn_percent(w, h)));
            variants.push((w + 2, drawn_percent(w + 2, h)));
        }
        let prepared: Vec<Variant> = variants
            .into_iter()
            .map(|(vw, img)| {
                let (mean, norm) = stats(&img.px);
                (vw, img.px, mean, norm)
            })
            .collect();
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert(key, prepared.clone());
        prepared
    })
}

/// Render-and-compare one component against each candidate glyph.
/// Returns (char, score, lead over runner-up).
fn classify(gray: &Gray, comp: &Comp, line_top: i32, line_bottom: i32, charset: &str) -> (char, f64, f64) {
    classify_font(gray, comp, line_top, line_bottom, charset, GlyphFont::Status, false)
}

/// Font-matched classify. With `search` on, an indecisive
/// straight alignment (best score under 0.92 or a lead under
/// 0.05) retries the close candidates at every placement
/// inside a background-padded canvas around the component and
/// the best-scoring alignment wins, so sub-pixel placement
/// variance cannot sink a read on its own. The search is only
/// used by the whole-strip reader and the meso/badge readers,
/// whose results are additionally gated by the percent maths
/// and the bar-fill cross-check; the legacy region reads keep
/// the straight alignment whose behaviour the parity fixtures
/// pin.
fn classify_font(
    gray: &Gray,
    comp: &Comp,
    line_top: i32,
    line_bottom: i32,
    charset: &str,
    font: GlyphFont,
    search: bool,
) -> (char, f64, f64) {
    let h = (line_bottom - line_top + 1) as u32;
    let w = comp.w() as u32;
    let score_all = |crops: &HashMap<u32, (Vec<u8>, f64, f64)>| -> Vec<(f64, char)> {
        let mut scores: Vec<(f64, char)> = Vec::new();
        for ch in charset.chars() {
            let mut best = -2.0f64;
            for (vw, vals, mean, norm) in glyph_variants_font(ch, w, h, font) {
                let Some((cvals, cmean, cnorm)) = crops.get(&vw) else {
                    continue;
                };
                let score = if norm == 0.0 || *cnorm == 0.0 {
                    if vals == *cvals { 1.0 } else { 0.0 }
                } else {
                    let dot: f64 =
                        cvals.iter().zip(&vals).map(|(a, b)| *a as f64 * *b as f64).sum();
                    (dot - vals.len() as f64 * cmean * mean) / (cnorm * norm)
                };
                best = best.max(score);
                if best >= 0.995 {
                    break;
                }
            }
            scores.push((best, ch));
        }
        scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        scores
    };
    let mut crops: HashMap<u32, (Vec<u8>, f64, f64)> = HashMap::new();
    for (vw, img) in [
        (w, gray.crop(comp.x1, line_top, comp.x2 + 1, line_bottom + 1)),
        (w + 2, gray.crop(comp.x1 - 1, line_top, comp.x2 + 2, line_bottom + 1)),
    ] {
        let (mean, norm) = stats(&img.px);
        crops.insert(vw, (img.px, mean, norm));
    }
    let mut scores = score_all(&crops);
    let (best0, _) = scores[0];
    let lead0 = if scores.len() > 1 { best0 - scores[1].0 } else { best0 };
    if search && (best0 < 0.92 || lead0 < 0.05) {
        // Positional search over a PADDED canvas: the comp crop
        // is padded with background (2 px each side, 1 px top
        // and bottom) and each close candidate's templates are
        // correlated at every placement inside the pad. The
        // comp's ink never leaves the window, so a placement
        // must account for all of it; shifting the crop itself
        // instead would let a wrong glyph win by pushing ink
        // out of frame. Only candidates within 0.15 of the
        // unshifted best are re-searched: the search resolves
        // ambiguity among near leaders, it does not re-rank
        // the whole charset.
        let pad = gray.crop(comp.x1 - 2, line_top - 1, comp.x2 + 3, line_bottom + 2);
        let (pw, ph) = (pad.width as i32, pad.height as i32);
        let close: Vec<char> = scores
            .iter()
            .filter(|(s, _)| best0 - s <= 0.15)
            .map(|(_, c)| *c)
            .collect();
        let mut merged: HashMap<char, f64> = scores.iter().map(|(s, c)| (*c, *s)).collect();
        for ch in close {
            let mut best = merged.get(&ch).copied().unwrap_or(-2.0);
            for (vw, vals, mean, norm) in glyph_variants_font(ch, w, h, font) {
                let vw_i = vw as i32;
                if vw_i > pw || h as i32 > ph {
                    continue;
                }
                for oy in 0..=(ph - h as i32) {
                    for ox in 0..=(pw - vw_i) {
                        let mut win: Vec<u8> = Vec::with_capacity((vw * h) as usize);
                        for y in 0..h as i32 {
                            let row = ((oy + y) * pw + ox) as usize;
                            win.extend_from_slice(&pad.px[row..row + vw as usize]);
                        }
                        let (cmean, cnorm) = stats(&win);
                        let score = if norm == 0.0 || cnorm == 0.0 {
                            if vals == win { 1.0 } else { 0.0 }
                        } else {
                            let dot: f64 =
                                win.iter().zip(&vals).map(|(a, b)| *a as f64 * *b as f64).sum();
                            (dot - vals.len() as f64 * cmean * mean) / (cnorm * norm)
                        };
                        best = best.max(score);
                    }
                }
                if best >= 0.995 {
                    break;
                }
            }
            merged.insert(ch, best);
        }
        scores = merged.into_iter().map(|(c, s)| (s, c)).collect();
        scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    }
    let (best, ch) = scores[0];
    let lead = if scores.len() > 1 { best - scores[1].0 } else { best };
    (ch, best, lead)
}

struct LineGroup {
    comps: Vec<Comp>,
    top: i32,
    bottom: i32,
    h: i32,
    cluster: Vec<Comp>,
}

fn median(mut vals: Vec<i32>) -> i32 {
    vals.sort_unstable();
    vals[vals.len() / 2]
}

/// Candidate text lines at one threshold: tall components clustered
/// by height (EXP digits win over the taller LV badge), split on
/// large x gaps, small bottom-aligned punctuation added back.
fn line_groups(gray: &Gray, thr: f64) -> Vec<LineGroup> {
    line_groups_mode(gray, thr, false)
}

/// `include_mid`: also admit mid-height components centred on the
/// line (the '+' in a pickup "(+24)" is shorter than the digits).
/// EXP reading keeps the strict Python behaviour.
fn line_groups_mode(gray: &Gray, thr: f64, include_mid: bool) -> Vec<LineGroup> {
    let comps: Vec<Comp> = components(gray, thr).into_iter().filter(|c| c.area >= 2).collect();
    let tall: Vec<Comp> = comps
        .iter()
        .cloned()
        .filter(|c| (5..=48).contains(&c.h()) && c.w() as f64 <= 2.0 * c.h() as f64 + 4.0
            && c.area as f64 <= 0.88 * (c.w() * c.h()) as f64)
        .collect();
    if tall.len() < 4 {
        return Vec::new();
    }
    let mut best_cluster: Vec<Comp> = Vec::new();
    for seed in &tall {
        let tol = (0.18 * seed.h() as f64).max(1.5);
        let cluster: Vec<Comp> =
            tall.iter().cloned().filter(|c| (c.h() - seed.h()).abs() as f64 <= tol).collect();
        if cluster.len() > best_cluster.len() {
            best_cluster = cluster;
        }
    }
    if best_cluster.len() < 4 {
        return Vec::new();
    }
    let line_h = median(best_cluster.iter().map(|c| c.h()).collect());
    let mut cluster = best_cluster.clone();
    cluster.sort_by_key(|c| c.x1);
    let mut groups: Vec<Vec<Comp>> = vec![vec![cluster[0]]];
    for c in &cluster[1..] {
        let cur = groups.last().unwrap();
        let gap = c.x1 - cur.iter().map(|k| k.x2).max().unwrap() - 1;
        let y_overlap = c.y1 <= cur.iter().map(|k| k.y2).max().unwrap()
            && cur.iter().map(|k| k.y1).min().unwrap() <= c.y2;
        if gap as f64 > 3.0 * line_h as f64 || !y_overlap {
            groups.push(vec![*c]);
        } else {
            groups.last_mut().unwrap().push(*c);
        }
    }
    let mut out = Vec::new();
    for group in groups {
        if group.len() < 4 {
            continue;
        }
        let top = median(group.iter().map(|c| c.y1).collect());
        let bottom = median(group.iter().map(|c| c.y2).collect());
        let h = bottom - top + 1;
        let gx1 = group.iter().map(|c| c.x1).min().unwrap();
        let gx2 = group.iter().map(|c| c.x2).max().unwrap();
        let small: Vec<Comp> = comps
            .iter()
            .cloned()
            .filter(|c| {
                !group.contains(c)
                    && (c.h() as f64 <= 0.5 * h as f64
                        || (include_mid && c.h() as f64 <= 0.9 * h as f64
                            && top <= (c.y1 + c.y2) / 2 && (c.y1 + c.y2) / 2 <= bottom))
                    && c.w() as f64 <= 0.75 * h as f64
                    && (gx1 as f64 - 0.5 * h as f64) <= (c.x1 + c.x2) as f64 / 2.0
                    && (c.x1 + c.x2) as f64 / 2.0 <= gx2 as f64 + 0.5 * h as f64
                    && bottom as f64 - 0.35 * h as f64 <= c.y2 as f64
                    && c.y2 as f64 <= bottom as f64 + 0.35 * h as f64
            })
            .collect();
        let mut merged = merge_overlapping(&[group, small].concat(), 1.8 * h as f64);
        merged.sort_by(|a, b| {
            ((a.x1 + a.x2) as f64 / 2.0).partial_cmp(&((b.x1 + b.x2) as f64 / 2.0)).unwrap()
        });
        out.push(LineGroup { comps: merged, top, bottom, h, cluster: best_cluster.clone() });
    }
    out
}

// --------------------------------------------------------------- EXP reader
// Acceptance thresholds verified on Bruno's fixture: glyph >= 0.80
// with lead >= 0.025, line mean >= 0.85, EXP label mean >= 0.80,
// tiny punctuation >= 0.60. Anything unclear returns None.

const MIN_SCORE: f64 = 0.80;
const MIN_PUNCT_SCORE: f64 = 0.60;
const MIN_LEAD: f64 = 0.025;
const MIN_LINE_SCORE: f64 = 0.85;
const MIN_LABEL_SCORE: f64 = 0.80;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpRead {
    pub exp: Option<u64>,
    pub percent: f64,
    pub score: f64,
    pub label_score: Option<f64>,
    pub text: String,
}

fn parse_group(gray: &Gray, group: &LineGroup) -> Option<ExpRead> {
    parse_group_search(gray, group, false)
}

fn parse_group_search(gray: &Gray, group: &LineGroup, search: bool) -> Option<ExpRead> {
    let mut classified: Vec<(char, f64, Comp)> = Vec::new();
    for comp in &group.comps {
        let (ch, score, lead) = classify_font(
            gray,
            comp,
            group.top,
            group.bottom,
            CHARSET,
            GlyphFont::Status,
            search,
        );
        // Structural characters ('[', ']', '%') get the
        // punctuation floor, like the shape-only bracket check
        // in find_exp_bar (0.55 there): at small glyph sizes
        // (~11 px, Bruno's Dec 31, 2026 capture) the game's
        // brackets and % correlate 0.70-0.79 against the 5x7
        // templates while every digit clears 0.80, and their
        // identity is proven by the full bracket pattern plus
        // the percent maths downstream, never by score alone.
        let floor = if matches!(ch, ',' | '.' | '[' | ']' | '%') {
            MIN_PUNCT_SCORE
        } else {
            MIN_SCORE
        };
        if score < floor || lead < MIN_LEAD {
            return None;
        }
        classified.push((ch, score, *comp));
    }
    let text: String = classified.iter().map(|(ch, _, _)| ch).collect();
    // ^(EXP\.?)?(\d[\d,]*)?\[(\d{1,3})\.(\d{2})%\]$
    let (label_len, rest) = if let Some(r) = text.strip_prefix("EXP.") {
        (4, r)
    } else if let Some(r) = text.strip_prefix("EXP") {
        (3, r)
    } else {
        (0, text.as_str())
    };
    let open = rest.find('[')?;
    let (exp_s, bracket) = rest.split_at(open);
    let inner = bracket.strip_prefix('[')?.strip_suffix("%]")?;
    let (pct_i, pct_f) = inner.split_once('.')?;
    if pct_i.is_empty() || pct_i.len() > 3 || pct_f.len() != 2
        || !pct_i.bytes().all(|b| b.is_ascii_digit())
        || !pct_f.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let percent = pct_i.parse::<f64>().ok()? + pct_f.parse::<f64>().ok()? / 100.0;
    if percent > 100.0 {
        return None;
    }
    let exp = if exp_s.is_empty() {
        None
    } else {
        if !exp_s.bytes().all(|b| b.is_ascii_digit() || b == b',')
            || !exp_s.as_bytes()[0].is_ascii_digit()
        {
            return None;
        }
        let parts: Vec<&str> = exp_s.split(',').collect();
        if parts.len() > 1
            && (!(1..=3).contains(&parts[0].len()) || parts[1..].iter().any(|p| p.len() != 3))
        {
            return None; // commas must be thousands separators
        }
        Some(exp_s.replace(',', "").parse::<u64>().ok()?)
    };
    let label_score = if label_len > 0 {
        let s = classified[..label_len].iter().map(|(_, s, _)| s).sum::<f64>() / label_len as f64;
        if s < MIN_LABEL_SCORE {
            return None;
        }
        Some(s)
    } else {
        // Lost-leading-digit guard: same-height components just left
        // of the group mean the read is unsafe.
        let gx1 = group.comps.iter().map(|c| c.x1).min().unwrap();
        for c in &group.cluster {
            if c.x2 < gx1
                && (gx1 - c.x2) as f64 <= 3.0 * group.h as f64
                && c.y1 <= group.bottom
                && group.top <= c.y2
            {
                return None;
            }
        }
        None
    };
    let score = classified.iter().map(|(_, s, _)| s).sum::<f64>() / classified.len() as f64;
    if score < MIN_LINE_SCORE {
        return None;
    }
    let mut pretty = text.clone();
    if label_len > 0 {
        pretty = format!("{} {}", &text[..label_len], &text[label_len..]);
    }
    if exp.is_some() {
        pretty = pretty.replacen('[', " [", 1);
    }
    Some(ExpRead { exp, percent: (percent * 100.0).round() / 100.0, score, label_score, text: pretty })
}

fn exp_attempts(frame: &Frame) -> Vec<Gray> {
    let mut gray = frame.to_gray();
    if gray.height > 400 {
        let y_off = (gray.height as f64 * 0.55) as i32;
        gray = gray.crop(0, y_off, gray.width as i32, gray.height as i32);
    }
    let mut sorted = gray.px.clone();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let mut out = vec![gray.clone()];
    if median > 170 {
        out.push(gray.inverted());
    }
    out
}

/// Read an EXP line by render-and-compare. Percent-only bars give
/// `exp: None`. `exp_needed` (current level requirement) rejects
/// over-requirement misreads, taking a decimal shift only when the
/// percent maths proves it.
pub fn read_exp_render(frame: &Frame, exp_needed: Option<u64>) -> Option<ExpRead> {
    let mut candidates: Vec<ExpRead> = Vec::new();
    for gray in exp_attempts(frame) {
        if candidates.first().map_or(false, |c| c.score >= 0.98) {
            break;
        }
        for thr in thresholds(&gray) {
            if candidates.first().map_or(false, |c| c.score >= 0.98) {
                break;
            }
            for group in line_groups(&gray, thr) {
                if let Some(result) = parse_group(&gray, &group) {
                    if result.score >= 0.98 {
                        candidates = vec![result];
                        break;
                    }
                    candidates.push(result);
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
    for mut result in candidates {
        if let (Some(needed), Some(exp)) = (exp_needed, result.exp) {
            if exp > needed {
                let shift = exp / 10;
                let implied = if shift > 0 && result.percent > 0.0 {
                    Some(shift as f64 * 100.0 / result.percent)
                } else {
                    None
                };
                match implied {
                    Some(im) if shift <= needed
                        && (im / needed as f64).max(needed as f64 / im) <= 1.03 =>
                    {
                        result.exp = Some(shift);
                    }
                    _ => continue,
                }
            }
        }
        if result.percent <= 100.0 {
            return Some(result);
        }
    }
    None
}

/// Bar-fill agreement tolerance, in percentage points. Measured
/// on Bruno's real captures (Jan 1, 2027): the colour method
/// landed within 0.75 points of the bracket percent on every
/// labelled frame and the grayscale method within 1.9 points;
/// 2.5 covers both with margin.
pub const BAR_TOLERANCE: f64 = 2.5;

/// One whole-strip read: the EXP line located by its label
/// inside the bottom status-bar strip, the EXP bar's fill
/// measured independently from the pixels below the line, and
/// the LV badge read as a cross-check only.
///
/// Acceptance (the font-matched reader's contract): the digit
/// reading must derive a level from EXP + bracket percent
/// under the percent-authoritative rules (or be rescued by the
/// known level's percent pinning), AND the bar fill must agree
/// with the bracket percent within [`BAR_TOLERANCE`]. The
/// badge value is reported for comparison and can never set,
/// override, or verify the level: `level` comes only from the
/// EXP derivation.
#[derive(Debug, Clone, PartialEq)]
pub struct StripReading {
    pub exp: Option<u64>,
    pub percent: Option<f64>,
    pub score: f64,
    /// EXP label evidence: the in-group label score when the
    /// label parsed with the line, else the whole-block label
    /// template correlation beside the line.
    pub label_score: f64,
    pub text: String,
    pub bar_percent: Option<f64>,
    pub level: Option<u32>,
    pub badge_level: Option<u32>,
    pub badge_score: f64,
    /// EXP line bbox [x1, y1, x2, y2] within the strip frame.
    pub line_rect: [i32; 4],
    pub accepted: bool,
    pub reason: String,
}

/// Score the "EXP." label block immediately left of a digit
/// group against the extracted label templates. The game
/// renders the label as one bold block whose letters merge,
/// so it is matched as a whole bitmap, never letter by
/// letter; the block is baseline-aligned with the digits and
/// 14-16 px tall at the digits' 11 px.
fn exp_label_score(gray: &Gray, group: &LineGroup) -> f64 {
    let gx1 = group.comps.iter().map(|c| c.x1).min().unwrap_or(0);
    let mut best = 0.0f64;
    for t in crate::fontglyphs::EXP_LABELS {
        let scale = group.h as f64 / 11.0;
        let lw = (t.w as f64 * scale).round() as i32;
        let lh = (t.h as f64 * scale).round() as i32;
        if lw <= 0 || lh <= 0 {
            continue;
        }
        let tmpl = t.bitmap().resize(lw as u32, lh as u32);
        let (tmean, tnorm) = stats(&tmpl.px);
        if tnorm == 0.0 {
            continue;
        }
        for gap in 1..=6 {
            let x2 = gx1 - gap;
            let x1 = x2 - lw;
            let y2 = group.bottom + 1;
            let y1 = y2 - lh;
            if x1 < 0 || y1 < 0 {
                continue;
            }
            let zone = gray.crop(x1, y1, x2, y2);
            if zone.width as i32 != lw || zone.height as i32 != lh {
                continue;
            }
            let (zmean, znorm) = stats(&zone.px);
            if znorm == 0.0 {
                continue;
            }
            let dot: f64 =
                zone.px.iter().zip(&tmpl.px).map(|(a, b)| *a as f64 * *b as f64).sum();
            let score = (dot - zone.px.len() as f64 * zmean * tmean) / (znorm * tnorm);
            best = best.max(score);
        }
    }
    best
}

pub fn read_status_strip(frame: &Frame, known_level: Option<u32>) -> Option<StripReading> {
    let gray = frame.to_gray();
    // Candidates: (read, rect, label score). A parse whose
    // label sits inside the group (the anchor-style fixtures)
    // carries its own label score; on Bruno's real captures the
    // label is a separate taller block, proven by
    // exp_label_score instead.
    let mut best: Option<(ExpRead, [i32; 4], f64)> = None;
    for thr in thresholds(&gray) {
        for group in line_groups(&gray, thr) {
            let Some(read) = parse_group_search(&gray, &group, true) else {
                continue;
            };
            let label = match read.label_score {
                Some(s) => s,
                None => exp_label_score(&gray, &group),
            };
            let rect = [
                group.comps.iter().map(|c| c.x1).min().unwrap_or(0),
                group.top,
                group.comps.iter().map(|c| c.x2 + 1).max().unwrap_or(0),
                group.bottom + 1,
            ];
            let better = match &best {
                None => true,
                Some((b, _, bl)) => {
                    (label >= 0.75, read.score) > (*bl >= 0.75, b.score)
                }
            };
            if better {
                best = Some((read, rect, label));
            }
        }
    }
    let (read, line_rect, label_score) = best?;
    let bar = exp_bar_fill(frame, line_rect);
    let (badge_level, badge_score) = read_badge(frame).map_or((None, 0.0), |(v, s)| (Some(v), s));
    let mut level = None;
    let mut exp_out = read.exp;
    let (accepted, reason) = if label_score < 0.75 {
        (false, "EXP label not located beside the line".to_string())
    } else {
        match read.exp {
        Some(exp) => {
            let pct = read.percent;
            let derived = crate::levelmath::level_from_exp_percent(exp as i64, pct)
                .map(|lv| (exp, lv))
                .or_else(|| {
                    known_level.and_then(|lv| {
                        crate::levelmath::percent_rescue(exp as i64, pct, lv)
                            .map(|fixed| (fixed as u64, lv))
                    })
                });
            match derived {
                None => (false, "EXP and percent do not agree on a level".to_string()),
                Some((fixed, lv)) => {
                    exp_out = Some(fixed);
                    level = Some(lv);
                    match bar {
                        None => (false, "EXP bar fill not measurable".to_string()),
                        Some(b) if (b - pct).abs() <= BAR_TOLERANCE => {
                            (true, "ok".to_string())
                        }
                        Some(b) => (
                            false,
                            format!("bar fill {b:.2}% disagrees with bracket {pct:.2}%"),
                        ),
                    }
                }
            }
        }
        _ => (false, "percent-only line".to_string()),
        }
    };
    Some(StripReading {
        exp: exp_out,
        percent: Some(read.percent),
        score: read.score,
        label_score,
        text: read.text,
        bar_percent: bar,
        level,
        badge_level,
        badge_score,
        line_rect,
        accepted,
        reason,
    })
}

/// Measure the EXP bar's fill proportion from the pixels below
/// the EXP text line. The bar is anchored to the line (never
/// found by a global colour scan: the strip holds other lime
/// UI). Colour frames classify fill vs track per pixel;
/// grayscale frames use the brightness step between fill and
/// track. Returns a percent 0..100, or None when no bar-shaped
/// run is found in the band.
pub fn exp_bar_fill(frame: &Frame, line: [i32; 4]) -> Option<f64> {
    let lh = (line[3] - line[1]).max(1) as f64;
    // The bar spans the full text width INCLUDING the EXP
    // label (about 3.2 digit-heights wide) even when `line`
    // starts at the first digit, so the band reaches that far
    // left of the line's left edge.
    let bx1 = (line[0] as f64 - 3.6 * lh).max(0.0) as i32;
    let bx2 = ((line[2] as f64 + 2.2 * lh) as i32).min(frame.width as i32);
    let by1 = ((line[3] as f64 + 0.2 * lh) as i32).max(0);
    let by2 = ((line[3] as f64 + 2.8 * lh) as i32).min(frame.height as i32);
    if bx2 - bx1 < 10 || by2 - by1 < 2 {
        return None;
    }
    let px = |x: i32, y: i32| -> (i32, i32, i32) {
        let i = ((y as u32 * frame.width + x as u32) * 4) as usize;
        (
            frame.rgba[i] as i32,
            frame.rgba[i + 1] as i32,
            frame.rgba[i + 2] as i32,
        )
    };
    // Colour or grayscale? Sample the band for channel spread.
    let mut colour = false;
    'sample: for y in (by1..by2).step_by(2) {
        for x in (bx1..bx2).step_by(7) {
            let (r, g, b) = px(x, y);
            if (r - g).abs() > 12 || (g - b).abs() > 12 {
                colour = true;
                break 'sample;
            }
        }
    }
    let gap = ((0.3 * lh) as i32).max(2);
    let min_run = (6.0 * lh) as i32;
    // Longest run of `mask` in row `y`, bridging gaps up to
    // `gap` px (anti-aliased seams between fill and track).
    let longest_run = |y: i32, mask: &dyn Fn(i32, i32) -> bool| -> Option<(i32, i32)> {
        let mut best: Option<(i32, i32)> = None;
        let mut start: Option<i32> = None;
        let mut last = 0;
        let mut gaps = 0;
        for x in bx1..bx2 {
            if mask(x, y) {
                if start.is_none() {
                    start = Some(x);
                }
                last = x;
                gaps = 0;
            } else if start.is_some() {
                gaps += 1;
                if gaps > gap {
                    let s = start.take().unwrap();
                    if best.map_or(true, |(a, b)| last + 1 - s > b - a) {
                        best = Some((s, last + 1));
                    }
                }
            }
        }
        if let Some(s) = start {
            if best.map_or(true, |(a, b)| last + 1 - s > b - a) {
                best = Some((s, last + 1));
            }
        }
        best
    };
    let mut fracs: Vec<f64> = Vec::new();
    if colour {
        let is_fill = |x: i32, y: i32| {
            let (r, g, b) = px(x, y);
            g - b > 60 && r - b > 40 && g > 140
        };
        let is_track = |x: i32, y: i32| {
            let (r, g, b) = px(x, y);
            (r - g).abs() <= 28 && (g - b).abs() <= 28 && (80..=250).contains(&r)
        };
        for y in by1..by2 {
            let Some((a, b)) = longest_run(y, &|x, yy| is_fill(x, yy) || is_track(x, yy)) else {
                continue;
            };
            if b - a < min_run {
                continue;
            }
            let fill = (a..b).filter(|&x| is_fill(x, y)).count();
            fracs.push(fill as f64 / (b - a) as f64);
        }
    } else {
        let val = |x: i32, y: i32| {
            let (r, g, b) = px(x, y);
            r.max(g).max(b)
        };
        for y in by1..by2 {
            let Some((a, b)) = longest_run(y, &|x, yy| (70..=250).contains(&val(x, yy))) else {
                continue;
            };
            if b - a < min_run {
                continue;
            }
            let n = (b - a) as usize;
            let sm: Vec<f64> = (0..n)
                .map(|i| {
                    let lo = i.saturating_sub(2);
                    let hi = (i + 2).min(n - 1);
                    (lo..=hi).map(|j| val(a + j as i32, y) as f64).sum::<f64>()
                        / (hi - lo + 1) as f64
                })
                .collect();
            if sm.is_empty() {
                continue;
            }
            let lo = (n as f64 * 0.06) as usize;
            let hi = (n as f64 * 0.97) as usize;
            let mut best_step = 0.0f64;
            let mut best_j = 0usize;
            for j in lo..hi.saturating_sub(6) {
                let step = sm[j] - sm[j + 6];
                if step > best_step {
                    best_step = step;
                    best_j = j;
                }
            }
            if best_step < 5.0 {
                continue;
            }
            fracs.push((best_j + 3) as f64 / n as f64);
        }
    }
    if fracs.is_empty() {
        return None;
    }
    fracs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(fracs[fracs.len() / 2] * 100.0)
}

/// Read the LV badge digits (white on orange boxes) as a
/// cross-check value. Returns (level, mean glyph score). The
/// badge is never a level source on its own; callers compare
/// it against the EXP-derived level.
pub fn read_badge(frame: &Frame) -> Option<(u32, f64)> {
    // Orange mask as a Gray image for the component labeller.
    let mut mask = Gray::new(frame.width, frame.height, 0);
    for y in 0..frame.height as i32 {
        for x in 0..frame.width as i32 {
            let i = ((y as u32 * frame.width + x as u32) * 4) as usize;
            let (r, g, b) = (
                frame.rgba[i] as i32,
                frame.rgba[i + 1] as i32,
                frame.rgba[i + 2] as i32,
            );
            if r > 150 && (60..=180).contains(&g) && b < 120 && r - b > 80 {
                mask.px[(y as u32 * frame.width + x as u32) as usize] = 255;
            }
        }
    }
    let mut boxes: Vec<Comp> = components(&mask, 0.5)
        .into_iter()
        .filter(|c| (12..=64).contains(&c.w()) && (8..=32).contains(&c.h()) && c.area >= 40)
        .collect();
    boxes.sort_by_key(|c| c.x1);
    // The badge is one or two adjacent orange boxes at the same
    // height; union the adjacent group with the most area.
    let mut badge: Option<Comp> = None;
    for c in &boxes {
        badge = Some(match badge {
            None => *c,
            Some(mut u) => {
                if (c.y1 - u.y1).abs() <= 4 && c.x1 - u.x2 <= 8 {
                    u.x1 = u.x1.min(c.x1);
                    u.y1 = u.y1.min(c.y1);
                    u.x2 = u.x2.max(c.x2);
                    u.y2 = u.y2.max(c.y2);
                    u.area += c.area;
                    u
                } else if c.area > u.area {
                    *c
                } else {
                    u
                }
            }
        });
    }
    let badge = badge?;
    // Whiteness image (min channel) inside the badge box: the
    // digits are white, the box is orange, the surround dark.
    let mut white = Gray::new(frame.width, frame.height, 0);
    for y in badge.y1.max(0)..=badge.y2.min(frame.height as i32 - 1) {
        for x in badge.x1.max(0)..=badge.x2.min(frame.width as i32 - 1) {
            let i = ((y as u32 * frame.width + x as u32) * 4) as usize;
            let m = (frame.rgba[i]).min(frame.rgba[i + 1]).min(frame.rgba[i + 2]);
            white.px[(y as u32 * frame.width + x as u32) as usize] = m;
        }
    }
    let mut digits: Vec<Comp> = components(&white, 127.0)
        .into_iter()
        .filter(|c| c.h() >= badge.h() * 2 / 5 && c.area >= 6 && c.w() <= badge.h())
        .collect();
    digits.sort_by_key(|c| c.x1);
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let top = digits.iter().map(|c| c.y1).min().unwrap();
    let bottom = digits.iter().map(|c| c.y2).max().unwrap();
    let mut text = String::new();
    let mut total = 0.0;
    for comp in &digits {
        let (ch, score, _) = classify_font(
            &white,
            comp,
            top,
            bottom,
            "0123456789",
            GlyphFont::Badge,
            true,
        );
        if score < 0.70 {
            return None;
        }
        total += score;
        text.push(ch);
    }
    let value: u32 = text.parse().ok()?;
    if !(1..=250).contains(&value) {
        return None;
    }
    Some((value, total / digits.len() as f64))
}

/// Render-and-compare the `(+NN)` amounts in a pickup-feed crop.
/// The feed font is not the status-bar glyph font, so this is a
/// cross-check for the OCR pickup lines, never the sole source:
/// amounts are returned only when every glyph clears the same
/// score/lead bar as EXP reading.
pub fn read_pickup_amounts(frame: &Frame) -> Vec<u64> {
    let gray = frame.to_gray();
    let mut amounts = Vec::new();
    for thr in thresholds(&gray) {
        for group in line_groups_mode(&gray, thr, true) {
            let mut text = String::new();
            let mut ok = true;
            for comp in &group.comps {
                let (ch, score, lead) =
                    classify(&gray, comp, group.top, group.bottom, "0123456789,()+");
                if score < MIN_SCORE || lead < MIN_LEAD {
                    ok = false;
                    break;
                }
                text.push(ch);
            }
            if ok {
                if let Some(start) = text.find("(+") {
                    if let Some(end) = text[start..].find(')') {
                        if let Ok(n) = text[start + 2..start + end].replace(',', "").parse::<u64>() {
                            if n < 10_000_000 && !amounts.contains(&n) {
                                amounts.push(n);
                            }
                        }
                    }
                }
            }
        }
        if !amounts.is_empty() {
            break;
        }
    }
    amounts
}

// ---------------------------------------------------------- shadow compare

/// Shadow-mode agreement bookkeeping. The shadow reader never feeds
/// the session; it is scored against the manual/Python feed and may
/// only be promoted at >= 98% agreement over >= 200 looks
/// (ARCHITECTURE.md parity gate).
#[derive(Debug, Clone, Default, Serialize)]
pub struct ShadowStats {
    pub looks: u64,
    pub exp_agree: u64,
    pub exp_disagree: u64,
    pub exp_no_read: u64,
    pub pickup_agree: u64,
    pub pickup_disagree: u64,
    pub pickup_no_read: u64,
}

impl ShadowStats {
    /// Score one manual EXP+percent entry against the latest shadow
    /// read. Agreement: same EXP, percent within 0.05.
    pub fn compare_exp(&mut self, manual_exp: u64, manual_percent: f64, shadow: Option<&ExpRead>) -> &'static str {
        self.looks += 1;
        match shadow {
            None => {
                self.exp_no_read += 1;
                "no-read"
            }
            Some(s) if s.exp == Some(manual_exp) && (s.percent - manual_percent).abs() <= 0.05 => {
                self.exp_agree += 1;
                "agree"
            }
            Some(_) => {
                self.exp_disagree += 1;
                "disagree"
            }
        }
    }

    /// Score one manual pickup line against the latest shadow lines.
    pub fn compare_pickup(&mut self, manual: &crate::Pickup, shadow: &[crate::Pickup]) -> &'static str {
        self.looks += 1;
        if shadow.is_empty() {
            self.pickup_no_read += 1;
            "no-read"
        } else if shadow.contains(manual) {
            self.pickup_agree += 1;
            "agree"
        } else {
            self.pickup_disagree += 1;
            "disagree"
        }
    }

    pub fn agreement_rate(&self) -> Option<f64> {
        let scored = self.exp_agree + self.exp_disagree + self.pickup_agree + self.pickup_disagree;
        (scored > 0).then(|| (self.exp_agree + self.pickup_agree) as f64 / scored as f64)
    }

    pub fn promotion_ready(&self) -> bool {
        self.looks >= 200 && self.agreement_rate().map_or(false, |r| r >= 0.98)
    }
}

/// One shadow look at a captured frame: predicted EXP region first,
/// wider search strip fallback, pickup OCR (injected) skipped when
/// the feed frame is unchanged. Pure given the frame + OCR closure,
/// so synthetic tests exercise the whole reading path. Observes
/// only; never feeds a session.
pub fn shadow_read_frame(
    frame: &Frame,
    win_rect: [i32; 4],
    known_level: Option<u32>,
    last_pickup_hash: &mut Option<u64>,
    ocr: &dyn Fn(&Frame) -> Vec<String>,
) -> (Option<ExpRead>, Option<String>, Vec<String>, Vec<Pickup>, Vec<u64>) {
    let regions = predicted_regions(win_rect);
    let needed = known_level.and_then(exp_needed);
    let mut exp = None;
    for rect in [regions.exp, regions.exp_search] {
        if let Some(crop) = frame.crop_abs(rect, win_rect) {
            exp = read_exp_render(&crop, needed);
            if exp.is_some() {
                break;
            }
        }
    }
    let exp_gate = exp.as_ref().map(|r| match r.exp {
        Some(e) => {
            let v = validate_reading(e, r.percent);
            if v.accepted {
                format!("ok Lv{}", v.level.unwrap_or(0))
            } else {
                format!("rejected: {}", v.reason)
            }
        }
        None => "percent-only".to_string(),
    });
    let (mut lines, mut pickups, mut amounts) = (Vec::new(), Vec::new(), Vec::new());
    if let Some(crop) = frame.crop_abs(regions.pickup, win_rect) {
        let hash = frame_hash(&crop);
        if *last_pickup_hash != Some(hash) {
            *last_pickup_hash = Some(hash);
            lines = ocr(&crop);
            pickups = lines.iter().filter_map(|l| parse_pickup_line(l)).collect();
            amounts = read_pickup_amounts(&crop);
        }
    }
    (exp, exp_gate, lines, pickups, amounts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_from_gray(gray: &Gray, pad: u32, bg: u8) -> Frame {
        let (w, h) = (gray.width + pad * 2, gray.height + pad * 2);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v = if x >= pad && y >= pad && x < pad + gray.width && y < pad + gray.height {
                    gray.px[((y - pad) * gray.width + (x - pad)) as usize]
                } else {
                    bg
                };
                let i = ((y * w + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        Frame::new(w, h, rgba).unwrap()
    }

    #[test]
    fn predicted_regions_match_python_calibration() {
        // Bruno's window 1922x1232 at (3195,2); known EXP region
        // [4214,1179,4424,1215] must sit inside the prediction.
        let r = predicted_regions([3195, 2, 3195 + 1922, 2 + 1232]);
        assert!(r.exp[0] <= 4214 && r.exp[1] <= 1179 && r.exp[2] >= 4424 && r.exp[3] >= 1215, "{r:?}");
        // Pickup = the FIXED bottom-right feed box (Bruno's
        // red box, Dec 31, 2026): right-aligned against the
        // window's right edge, bottom above the quickslot bar.
        // Fractions measured on his 1922x1240 capture:
        // x 0.824-0.995, y 0.704-0.881.
        let fx = |v: i32| (v - 3195) as f64 / 1922.0;
        let fy = |v: i32| (v - 2) as f64 / 1232.0;
        assert!((0.80..0.85).contains(&fx(r.pickup[0])), "{r:?}");
        assert!(fx(r.pickup[2]) > 0.98, "{r:?}");
        assert!((0.68..0.73).contains(&fy(r.pickup[1])), "{r:?}");
        assert!((0.86..0.90).contains(&fy(r.pickup[3])), "{r:?}");
        assert_eq!(r.pickup, pickup_fixed_rect([3195, 2, 3195 + 1922, 2 + 1232]));
    }

    #[test]
    fn pickup_region_is_fixed_against_stored_regions() {
        // A bogus stored discovered region and a manual
        // override must never move the feed: resolve always
        // lands on the design-derived fixed rect (Bruno,
        // Dec 31, 2026: the pickup area is always fixed).
        use std::collections::HashMap;
        let win = [3195, 2, 3195 + 1922, 2 + 1232];
        let fixed = pickup_fixed_rect(win);
        let mut manual = HashMap::new();
        manual.insert("pickup".to_string(), [0, 0, 400, 300]);
        let mut discovered = HashMap::new();
        discovered.insert("pickup".to_string(), [0.10, 0.10, 0.40, 0.40]);
        let keys = vec!["pickup".to_string()];
        for auto in [true, false] {
            let out = resolve_regions(&manual, &HashMap::new(), Some(win), auto, &keys, &discovered);
            assert_eq!(out.get("pickup"), Some(&fixed), "auto={auto}");
        }
        // Discovery offers no pickup candidates at all.
        assert!(!discovery_regions(win).contains_key("pickup"));
    }

    #[test]
    fn game_title_strict() {
        assert!(is_game_window_title("MapleStory Classic"));
        assert!(is_game_window_title("MapleStory Classic World"));
        assert!(is_game_window_title("MapleStory - Channel 1"));
        assert!(!is_game_window_title("MapleStory wiki - Brave"));
        assert!(!is_game_window_title("MapleStory Classic Tracker"));
        assert!(!is_game_window_title(""));
    }

    #[test]
    fn reads_synthetic_exp_line() {
        for (text, exp, pct) in [
            ("EXP 5,807 [52.60%]", 5_807, 52.60),
            ("EXP 2,513 [59.83%]", 2_513, 59.83),
            ("EXP 914 [10.34%]", 914, 10.34),
        ] {
            let img = render_text(text, 2.3, 1.0);
            let frame = frame_from_gray(&img, 8, 0);
            let read = read_exp_render(&frame, None).expect(text);
            assert_eq!(read.exp, Some(exp), "{text}");
            assert!((read.percent - pct).abs() < 0.005, "{text}: {}", read.percent);
            assert!(read.score >= 0.85);
        }
    }

    #[test]
    fn blank_and_scenery_read_nothing() {
        let blank = Frame::new(300, 60, vec![0u8; 300 * 60 * 4]).unwrap();
        assert!(read_exp_render(&blank, None).is_none());
        assert!(!frame_is_usable(&blank));
        // Bright scenery: mostly-white frame is not text.
        let mut rgba = vec![255u8; 300 * 60 * 4];
        for i in (0..rgba.len()).step_by(4) {
            rgba[i + 3] = 255;
        }
        let white = Frame::new(300, 60, rgba).unwrap();
        assert!(read_exp_render(&white, None).is_none());
    }

    #[test]
    fn over_requirement_decimal_shift_gate() {
        // 9,141 read at Lv16 (needs 8,840): percent maths for the
        // shift 914 must prove it or the read is dropped.
        let img = render_text("EXP 9,141 [10.34%]", 2.3, 1.0);
        let frame = frame_from_gray(&img, 8, 0);
        let read = read_exp_render(&frame, Some(8_840)).expect("shift proven");
        assert_eq!(read.exp, Some(914));
        let img = render_text("EXP 9,141 [52.60%]", 2.3, 1.0);
        let frame = frame_from_gray(&img, 8, 0);
        assert!(read_exp_render(&frame, Some(8_840)).is_none());
    }

    #[test]
    fn pickup_amount_render_compare() {
        let img = render_text("(+24)", 2.3, 1.0);
        let frame = frame_from_gray(&img, 8, 0);
        assert_eq!(read_pickup_amounts(&frame), vec![24]);
    }

    #[test]
    fn shadow_stats_gate() {
        let mut s = ShadowStats::default();
        let read = ExpRead { exp: Some(5_807), percent: 52.60, score: 0.97, label_score: None, text: String::new() };
        assert_eq!(s.compare_exp(5_807, 52.60, Some(&read)), "agree");
        assert_eq!(s.compare_exp(5_900, 53.45, Some(&read)), "disagree");
        assert_eq!(s.compare_exp(5_807, 52.60, None), "no-read");
        assert_eq!(s.agreement_rate(), Some(0.5));
        assert!(!s.promotion_ready());
        for _ in 0..250 {
            s.compare_exp(5_807, 52.60, Some(&read));
        }
        assert!(s.promotion_ready());
    }

    fn synthetic_window(exp_text: &str) -> (Frame, [i32; 4]) {
        let win = [3195, 2, 3195 + 1922, 2 + 1232];
        let regions = predicted_regions(win);
        let mut rgba = vec![0u8; 1922 * 1232 * 4];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[24, 28, 36, 255]);
        }
        let mut frame = Frame::new(1922, 1232, rgba).unwrap();
        let img = render_text(exp_text, 2.3, 1.0);
        let (ox, oy) = (regions.exp[0] - win[0] + 10, regions.exp[1] - win[1] + 10);
        for y in 0..img.height as i32 {
            for x in 0..img.width as i32 {
                let v = img.px[(y as u32 * img.width + x as u32) as usize];
                if v > 0 {
                    let i = (((oy + y) as u32 * 1922 + (ox + x) as u32) * 4) as usize;
                    frame.rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
                }
            }
        }
        (frame, win)
    }

    #[test]
    fn shadow_look_reads_exp_from_predicted_region() {
        let (frame, win) = synthetic_window("EXP 5,807 [52.60%]");
        let mut hash = None;
        let (exp, gate, ..) = shadow_read_frame(&frame, win, Some(17), &mut hash, &|_| Vec::new());
        let exp = exp.expect("EXP read");
        assert_eq!(exp.exp, Some(5_807));
        assert!((exp.percent - 52.60).abs() < 0.005);
        assert_eq!(gate.as_deref(), Some("ok Lv17"));
    }

    #[test]
    fn unchanged_pickup_feed_skips_ocr() {
        let (frame, win) = synthetic_window("EXP 5,807 [52.60%]");
        let mut hash = None;
        let calls = std::cell::Cell::new(0);
        let ocr = |_: &Frame| {
            calls.set(calls.get() + 1);
            vec!["You have gained mesos (+24)".to_string()]
        };
        let (_, _, lines, pickups, _) = shadow_read_frame(&frame, win, Some(17), &mut hash, &ocr);
        assert_eq!(lines.len(), 1);
        assert_eq!(pickups, vec![Pickup::Meso { qty: 24 }]);
        let (_, _, lines2, _, _) = shadow_read_frame(&frame, win, Some(17), &mut hash, &ocr);
        assert!(lines2.is_empty(), "second identical frame must skip OCR");
        assert_eq!(calls.get(), 1);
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
    fn bruno_real_exp_crop_reads_5138() {
        // Bruno's real Dec 31, 2026 debug crop: the status bar
        // reads "EXP 5.138 [37.46%]" (dot thousands separator)
        // at Lv 18. Before the rework the render reader
        // returned None on this crop: the game's '7' shape
        // mismatched the hand template (0.617) and the
        // brackets/% sat under the digit floor at ~11 px
        // glyph height.
        let frame = load_pgm_fixture("bruno-exp.pgm");
        let read = read_exp_render(&frame, crate::exp_needed(18))
            .expect("Bruno's real EXP crop must read");
        assert_eq!(read.exp, Some(5138), "{read:?}");
        assert!((read.percent - 37.46).abs() < 0.005, "{read:?}");
        let search = load_pgm_fixture("bruno-exp-search.pgm");
        let read = read_exp_render(&search, crate::exp_needed(18))
            .expect("Bruno's real status-bar crop must read");
        assert_eq!(read.exp, Some(5138), "{read:?}");
        assert!((read.percent - 37.46).abs() < 0.005, "{read:?}");
    }

    #[test]
    fn bruno_real_meso_search_finds_filled_box() {
        // Bruno's real meso_search crop with the inventory
        // open: "2,026 MESOS" in a filled light panel. The
        // outline-only scan returned (None, false) on it.
        let frame = load_pgm_fixture("bruno-meso-search.pgm");
        let (found, excluded) = meso_scan(&frame, None);
        assert!(!excluded);
        let found = found.expect("filled-box meso must be found");
        assert_eq!(found.value, 2026, "{found:?}");
    }

    #[test]
    fn frame_hash_stable_and_sensitive() {
        let a = frame_from_gray(&render_text("EXP 914 [10.34%]", 2.0, 1.0), 4, 0);
        let b = frame_from_gray(&render_text("EXP 915 [10.35%]", 2.0, 1.0), 4, 0);
        assert_eq!(frame_hash(&a), frame_hash(&a.clone()));
        assert_ne!(frame_hash(&a), frame_hash(&b));
    }
}

// ------------------------------------------------ Phase 5 additions
// Full region prediction/discovery/resolution, the EXP bracket
// locator and the inventory meso scanner, ported from reader_v2.py
// for the Auto scan. The party region is deliberately absent:
// party-size detection is trimmed from the Tauri build.

/// Local crop helper (frame coordinates, not absolute).
pub fn frame_from(frame: &Frame, x: usize, y: usize, w: usize, h: usize) -> Frame {
    let (x2, y2) = ((x + w).min(frame.width as usize), (y + h).min(frame.height as usize));
    let (w2, h2) = (x2.saturating_sub(x), y2.saturating_sub(y));
    let mut rgba = Vec::with_capacity(w2 * h2 * 4);
    for row in y..y2 {
        let start = (row * frame.width as usize + x) * 4;
        rgba.extend_from_slice(&frame.rgba[start..start + w2 * 4]);
    }
    Frame { width: w2 as u32, height: h2 as u32, rgba }
}

pub fn frame_from_rgba(width: usize, height: usize, rgba: Vec<u8>) -> Frame {
    Frame { width: width as u32, height: height as u32, rgba }
}

/// All predicted regions (Python `predicted_regions`, party
/// omitted by the trim).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FullRegions {
    pub exp: [i32; 4],
    pub exp_search: [i32; 4],
    pub level_strip: [i32; 4],
    pub pickup: [i32; 4],
    pub minimap: [i32; 4],
    pub meso_search: [i32; 4],
    pub identity: [i32; 4],
    pub status_search: [i32; 4],
}

impl FullRegions {
    pub fn to_map(&self) -> std::collections::BTreeMap<String, [i32; 4]> {
        let mut m = std::collections::BTreeMap::new();
        m.insert("exp".into(), self.exp);
        m.insert("exp_search".into(), self.exp_search);
        m.insert("level_strip".into(), self.level_strip);
        m.insert("pickup".into(), self.pickup);
        m.insert("minimap".into(), self.minimap);
        m.insert("meso_search".into(), self.meso_search);
        m.insert("identity".into(), self.identity);
        m.insert("status_search".into(), self.status_search);
        m
    }
}

pub fn predicted_regions_full(win: [i32; 4]) -> FullRegions {
    let (w, h) = ((win[2] - win[0]) as f64, (win[3] - win[1]) as f64);
    let s = ui_scale(h as u32);
    let rel = |x1: f64, y1: f64, x2: f64, y2: f64| {
        clamp(
            [
                (win[0] as f64 + x1).round() as i32,
                (win[1] as f64 + y1).round() as i32,
                (win[0] as f64 + x2).round() as i32,
                (win[1] as f64 + y2).round() as i32,
            ],
            win,
        )
    };
    FullRegions {
        exp: design_rect([540.0, 728.0, 690.0, 762.0], win),
        exp_search: design_rect([300.0, 680.0, 780.0, 768.0], win),
        level_strip: design_rect([495.0, 718.0, 565.0, 766.0], win),
        // Pickup feed: the FIXED bottom-right box, derived
        // from the window edges (see pickup_fixed_rect).
        pickup: pickup_fixed_rect(win),
        minimap: rel(0.0, 0.0, 220.0 * s, 185.0 * s),
        meso_search: rel(0.0, h - 165.0 * s, (0.60 * w).max(430.0 * s), h),
        identity: rel(28.0 * s, h - 52.0 * s, 190.0 * s, h - 2.0 * s),
        status_search: rel(0.0, h - 58.0 * s, 205.0 * s, h),
    }
}

/// Candidate search areas for Auto scan discovery (Python
/// `discovery_regions`, party omitted by the trim).
pub fn discovery_regions(
    win: [i32; 4],
) -> std::collections::BTreeMap<String, Vec<[i32; 4]>> {
    let (w, h) = ((win[2] - win[0]) as f64, (win[3] - win[1]) as f64);
    let s = ui_scale(h as u32);
    let base = predicted_regions_full(win);
    let rel = |x1: f64, y1: f64, x2: f64, y2: f64| {
        clamp(
            [
                (win[0] as f64 + x1).round() as i32,
                (win[1] as f64 + y1).round() as i32,
                (win[0] as f64 + x2).round() as i32,
                (win[1] as f64 + y2).round() as i32,
            ],
            win,
        )
    };
    let raw: Vec<(&str, Vec<[i32; 4]>)> = vec![
        ("exp", vec![base.exp, base.exp_search, rel(0.0, h - 95.0 * s, w, h)]),
        ("level", vec![base.identity, base.status_search, base.level_strip]),
        ("identity", vec![base.identity, base.status_search]),
        // No "pickup" entry at all: the feed region is FIXED
        // (pickup_fixed_rect) and removed from auto-scan
        // entirely - no search, no widening candidates, and no
        // discovered pickup region is ever stored (Bruno,
        // Dec 31, 2026).
        (
            "minimap",
            vec![
                base.minimap,
                rel(0.0, 0.0, 310.0 * s, 240.0 * s),
                rel(0.0, 0.0, w * 0.34, h * 0.32),
            ],
        ),
        (
            "meso",
            vec![base.meso_search, rel(0.0, h * 0.42, w, h), win],
        ),
    ];
    let mut out = std::collections::BTreeMap::new();
    for (key, rects) in raw {
        let mut seen: Vec<[i32; 4]> = Vec::new();
        for rect in rects {
            if rect[2] - rect[0] >= 24 && rect[3] - rect[1] >= 12 && !seen.contains(&rect) {
                seen.push(rect);
            }
        }
        out.insert(key.to_string(), seen);
    }
    out
}

/// Absolute rect -> fractions of the window (Python
/// `region_to_relative`).
pub fn region_to_relative(region: [i32; 4], win: [i32; 4]) -> [f64; 4] {
    let (w, h) = ((win[2] - win[0]) as f64, (win[3] - win[1]) as f64);
    [
        (region[0] - win[0]) as f64 / w,
        (region[1] - win[1]) as f64 / h,
        (region[2] - win[0]) as f64 / w,
        (region[3] - win[1]) as f64 / h,
    ]
}

/// Fractions of the window -> absolute rect (Python
/// `region_from_relative`, banker's rounding like Python).
pub fn region_from_relative(rel: [f64; 4], win: [i32; 4]) -> [i32; 4] {
    let (w, h) = ((win[2] - win[0]) as f64, (win[3] - win[1]) as f64);
    [
        crate::levelmath::py_round(win[0] as f64 + rel[0] * w) as i32,
        crate::levelmath::py_round(win[1] as f64 + rel[1] * h) as i32,
        crate::levelmath::py_round(win[0] as f64 + rel[2] * w) as i32,
        crate::levelmath::py_round(win[1] as f64 + rel[3] * h) as i32,
    ]
}

/// Decide the effective regions (Python `resolve_regions`):
/// predicted base, discovered regions win, manual override keys
/// win over both. Exception (Dec 31, 2026): "pickup" is always
/// the fixed layout rect when the window is known.
pub fn resolve_regions(
    manual: &std::collections::HashMap<String, [i32; 4]>,
    relative: &std::collections::HashMap<String, [f64; 4]>,
    window: Option<[i32; 4]>,
    auto: bool,
    manual_override_keys: &[String],
    discovered_relative: &std::collections::HashMap<String, [f64; 4]>,
) -> std::collections::BTreeMap<String, [i32; 4]> {
    let mut out: std::collections::BTreeMap<String, [i32; 4]> = Default::default();
    if auto {
        if let Some(win) = window {
            out = predicted_regions_full(win).to_map();
            for (key, rel) in discovered_relative {
                out.insert(key.clone(), region_from_relative(*rel, win));
            }
            for key in manual_override_keys {
                if let Some(rect) = manual.get(key) {
                    out.insert(key.clone(), *rect);
                } else if let Some(rel) = relative.get(key) {
                    out.insert(key.clone(), region_from_relative(*rel, win));
                }
            }
            for (key, rect) in manual {
                out.entry(key.clone()).or_insert(*rect);
            }
            for (key, rel) in relative {
                out.entry(key.clone())
                    .or_insert_with(|| region_from_relative(*rel, win));
            }
            // The pickup feed is FIXED (pickup_fixed_rect):
            // discovered, manual and relative "pickup" entries
            // never win, in either mode, whenever the window is
            // known.
            out.insert("pickup".into(), pickup_fixed_rect(win));
            return out;
        }
    }
    for (k, v) in manual {
        out.insert(k.clone(), *v);
    }
    if let Some(win) = window {
        for (key, rel) in relative {
            out.entry(key.clone())
                .or_insert_with(|| region_from_relative(*rel, win));
        }
        out.insert("pickup".into(), pickup_fixed_rect(win));
    }
    out
}

fn exp_attempts_off(frame: &Frame) -> Vec<(Gray, i32)> {
    let mut gray = frame.to_gray();
    let mut y_off = 0i32;
    if gray.height > 400 {
        y_off = (gray.height as f64 * 0.55) as i32;
        gray = gray.crop(0, y_off, gray.width as i32, gray.height as i32);
    }
    let mut out = vec![(gray.clone(), y_off)];
    // Histogram median, as Python `_exp_attempts`.
    let mut hist = [0usize; 256];
    for v in &gray.px {
        hist[*v as usize] += 1;
    }
    let total: usize = hist.iter().sum();
    let (mut acc, mut median) = (0usize, 0usize);
    for (i, c) in hist.iter().enumerate() {
        acc += c;
        if acc as f64 >= total as f64 / 2.0 {
            median = i;
            break;
        }
    }
    if median > 170 {
        out.push((gray.inverted(), y_off));
    }
    out
}

/// Locate the EXP bracket block [ ... % ] by shape (Python
/// `find_exp_bar`). Returns (x1, y1, x2, y2) exclusive.
pub fn find_exp_bar(frame: &Frame) -> Option<(i32, i32, i32, i32)> {
    for (gray, y_off) in exp_attempts_off(frame) {
        for thr in thresholds(&gray) {
            for group in line_groups(&gray, thr) {
                if parse_group(&gray, &group).is_some() {
                    let mut brackets: Vec<&Comp> = Vec::new();
                    for comp in &group.comps {
                        let (ch, _, _) = classify(&gray, comp, group.top, group.bottom, CHARSET);
                        if ch == '[' || ch == ']' {
                            brackets.push(comp);
                        }
                    }
                    if !brackets.is_empty() {
                        let x1 = brackets.iter().map(|c| c.x1).min().unwrap();
                        let x2 = brackets.iter().map(|c| c.x2).max().unwrap();
                        return Some((x1, group.top + y_off, x2 + 1, group.bottom + 1 + y_off));
                    }
                }
                // Shape-only fallback: brackets + % present even
                // if a digit was unclear.
                let mut chars: Vec<(char, f64, Comp)> = Vec::new();
                for comp in &group.comps {
                    let (ch, score, _) = classify(&gray, comp, group.top, group.bottom, CHARSET);
                    chars.push((ch, score, *comp));
                }
                let text: String = chars.iter().map(|(ch, _, _)| ch).collect();
                let bytes: Vec<char> = text.chars().collect();
                if let (Some(i), Some(j)) = (
                    bytes.iter().position(|c| *c == '['),
                    bytes.iter().rposition(|c| *c == ']'),
                ) {
                    if i < j
                        && bytes[i..j].contains(&'%')
                        && chars.iter().all(|(ch, s, _)| {
                            !matches!(ch, '[' | ']' | '%') || *s >= 0.55
                        })
                    {
                        return Some((
                            chars[i].2.x1,
                            group.top + y_off,
                            chars[j].2.x2 + 1,
                            group.bottom + 1 + y_off,
                        ));
                    }
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MesoBox {
    pub bbox: [i32; 4],
    pub value: i64,
    /// Mean per-digit classification score of the amount.
    pub score: f64,
    /// Weakest single DIGIT score in the amount (separators
    /// excluded: their evidence is the grouping grammar, not
    /// the score). Part of the exact-grade evidence the
    /// panel reader grades on (mesopanel.rs).
    pub min_score: f64,
    /// Weakest single DIGIT lead over its runner-up class.
    pub min_lead: f64,
    /// True when the box came from the filled-panel pass
    /// and passed its white-box check (the digit rows above
    /// and below the amount are solid panel white). The
    /// outline pass never sets this.
    pub white_box: bool,
}

fn read_digits_inside(gray: &Gray, frame: &Comp, comps: &[Comp]) -> Option<(i64, f64, f64, f64)> {
    let inside: Vec<&Comp> = comps
        .iter()
        .filter(|c| {
            frame.x1 < c.x1 && c.x2 < frame.x2 && frame.y1 < c.y1 && c.y2 < frame.y2
                && c.h() >= 5 && (c.w() as f64) <= 2.0 * c.h() as f64 + 4.0 && c.area >= 2
        })
        .collect();
    let max_h = inside.iter().map(|c| c.h()).max().unwrap_or(0);
    let tall: Vec<Comp> = inside
        .iter()
        .filter(|c| c.h() as f64 >= 0.6 * max_h as f64)
        .map(|c| **c)
        .collect();
    if tall.is_empty() {
        return None;
    }
    let top = median(tall.iter().map(|c| c.y1).collect());
    let bottom = median(tall.iter().map(|c| c.y2).collect());
    let h = bottom - top + 1;
    let small: Vec<Comp> = inside
        .iter()
        .filter(|c| {
            !tall.contains(c)
                && (c.h() as f64) <= 0.5 * h as f64
                && (bottom as f64 - 0.35 * h as f64) <= c.y2 as f64
                && (c.y2 as f64) <= bottom as f64 + 0.35 * h as f64
        })
        .map(|c| **c)
        .collect();
    let mut merged = merge_overlapping(&[tall, small].concat(), 1.8 * h as f64);
    merged.sort_by(|a, b| {
        ((a.x1 + a.x2) as f64 / 2.0).partial_cmp(&((b.x1 + b.x2) as f64 / 2.0)).unwrap()
    });
    let mut chars = String::new();
    let mut scores = Vec::new();
    let mut min_score = f64::INFINITY;
    let mut min_lead = f64::INFINITY;
    for comp in &merged {
        let (ch, score, lead) = classify(gray, comp, top, bottom, "0123456789,");
        let floor = if ch == ',' { MIN_PUNCT_SCORE } else { MIN_SCORE };
        if score < floor || lead < MIN_LEAD {
            return None;
        }
        chars.push(ch);
        scores.push(score);
        if ch.is_ascii_digit() {
            min_score = min_score.min(score);
            min_lead = min_lead.min(lead);
        }
    }
    let bytes = chars.as_bytes();
    if bytes.is_empty()
        || !bytes[0].is_ascii_digit()
        || !bytes.iter().all(|b| b.is_ascii_digit() || *b == b',')
    {
        return None;
    }
    let parts: Vec<&str> = chars.split(',').collect();
    if parts.len() > 1
        && (!(1..=3).contains(&parts[0].len()) || parts[1..].iter().any(|p| p.len() != 3))
    {
        return None;
    }
    let value: i64 = chars.replace(',', "").parse().ok()?;
    Some((
        value,
        scores.iter().sum::<f64>() / scores.len() as f64,
        min_score,
        min_lead,
    ))
}

/// Filled-box meso finder (Dec 31, 2026 rework): Classic
/// World's inventory meso display is a FILLED light panel with
/// DARK digits ("2,026" beside a coin icon at the bottom of
/// the inventory window; there is no text label in the crop),
/// the inverse of the thin bright outline the Python
/// `meso_scan` hunts, so that scan can never see it (proven on
/// Bruno's real meso_search crop: (None, false) while 2,026
/// sits plainly inside the area). This pass inverts the image
/// (dark digits become bright-on-dark, the reader's native
/// convention) and looks for a digit line that sits in a
/// bright panel strip. Panel context + exact thousands
/// grouping + the caller's consensus/veto rules keep scenery
/// digits from qualifying.
/// Row-aware line grouping for the filled meso scan. The
/// shared `line_groups_mode` splits lines in a single
/// left-to-right pass that only ever compares a component
/// against the MOST RECENT group: on a full frame, a
/// same-height component from another row whose x falls
/// between two digits steals the "last group" slot, the next
/// digit then fails the y-overlap test against that foreign
/// group, and a real text line shatters into fragments (on
/// Bruno's real panels the amount lost its leading digit at
/// one threshold and split 3+3 at another, so the finder
/// never saw the full line). That single-pass behaviour is
/// Python parity for the cropped-strip readers and stays;
/// the panel finder, which scans the whole frame, assigns
/// each component to the existing row it actually aligns
/// with (y-overlap against the row's median band, smallest
/// x gap, capped at 3 row heights) or starts a new row.
/// Small bottom-aligned companions (the thousands comma)
/// are added back exactly as in `line_groups_mode`.
fn meso_line_groups(gray: &Gray, thr: f64) -> Vec<LineGroup> {
    let comps: Vec<Comp> = components(gray, thr).into_iter().filter(|c| c.area >= 2).collect();
    let mut tall: Vec<Comp> = comps
        .iter()
        .cloned()
        .filter(|c| (5..=48).contains(&c.h()) && c.w() as f64 <= 2.0 * c.h() as f64 + 4.0
            && c.area as f64 <= 0.88 * (c.w() * c.h()) as f64)
        .collect();
    tall.sort_by_key(|c| c.x1);
    let mut rows: Vec<Vec<Comp>> = Vec::new();
    for c in &tall {
        let mut best: Option<usize> = None;
        let mut best_gap = i32::MAX;
        for (i, row) in rows.iter().enumerate() {
            let top = median(row.iter().map(|k| k.y1).collect());
            let bottom = median(row.iter().map(|k| k.y2).collect());
            if c.y1 > bottom || top > c.y2 {
                continue;
            }
            let row_h = bottom - top + 1;
            let right = row.iter().map(|k| k.x2).max().unwrap();
            let gap = c.x1 - right - 1;
            if gap as f64 > 3.0 * row_h as f64 {
                continue;
            }
            if gap < best_gap {
                best_gap = gap;
                best = Some(i);
            }
        }
        match best {
            Some(i) => rows[i].push(*c),
            None => rows.push(vec![*c]),
        }
    }
    let mut out = Vec::new();
    for group in rows {
        if group.len() < 4 {
            continue;
        }
        let top = median(group.iter().map(|c| c.y1).collect());
        let bottom = median(group.iter().map(|c| c.y2).collect());
        let h = bottom - top + 1;
        let gx1 = group.iter().map(|c| c.x1).min().unwrap();
        let gx2 = group.iter().map(|c| c.x2).max().unwrap();
        let small: Vec<Comp> = comps
            .iter()
            .cloned()
            .filter(|c| {
                !group.contains(c)
                    && (c.h() as f64 <= 0.5 * h as f64
                        || (c.h() as f64 <= 0.9 * h as f64
                            && top <= (c.y1 + c.y2) / 2 && (c.y1 + c.y2) / 2 <= bottom))
                    && c.w() as f64 <= 0.75 * h as f64
                    && (gx1 as f64 - 0.5 * h as f64) <= (c.x1 + c.x2) as f64 / 2.0
                    && (c.x1 + c.x2) as f64 / 2.0 <= gx2 as f64 + 0.5 * h as f64
                    && bottom as f64 - 0.35 * h as f64 <= c.y2 as f64
                    && c.y2 as f64 <= bottom as f64 + 0.35 * h as f64
            })
            .collect();
        let mut merged = merge_overlapping(&[group.clone(), small].concat(), 1.8 * h as f64);
        merged.sort_by(|a, b| {
            ((a.x1 + a.x2) as f64 / 2.0).partial_cmp(&((b.x1 + b.x2) as f64 / 2.0)).unwrap()
        });
        out.push(LineGroup { comps: merged, top, bottom, h, cluster: group });
    }
    out.sort_by_key(|g| g.comps.iter().map(|c| c.x1).min().unwrap_or(0));
    out
}

fn meso_scan_filled(gray: &Gray) -> Option<MesoBox> {
    let inv = gray.inverted();
    // Candidates are collected across all thresholds and
    // the highest-scoring one wins, rather than the first
    // in scan order: bright scenery text (the minimap
    // header) can pass every gate on some frames and would
    // otherwise pre-empt the real panel by position. The
    // real panels score 0.82+ against the meso exemplars;
    // the scenery candidates seen in the corpus score
    // 0.70-0.79. The panel reader's two-recogniser
    // agreement remains the final arbiter either way.
    let mut best: Option<MesoBox> = None;
    for thr in thresholds(&inv) {
        for group in meso_line_groups(&inv, thr) {
            // Classify the line's digit PREFIX on the inverted
            // image: the amount leads, the MESOS label follows
            // and is not digit-classifiable, so the first
            // failing component ends the amount (the grouping,
            // panel and label checks below validate the prefix).
            let mut chars = String::new();
            let mut scores: Vec<f64> = Vec::new();
            let mut min_score = f64::INFINITY;
            let mut min_lead = f64::INFINITY;
            let mut amount_comps: Vec<Comp> = Vec::new();
            for comp in &group.comps {
                // Font-matched: the amount classifies against
                // the extracted meso-font exemplars (with the
                // status font as fallback for digits the meso
                // captures never showed), plus the positional
                // search.
                let (ch, score, lead) = classify_font(
                    &inv,
                    comp,
                    group.top,
                    group.bottom,
                    "0123456789,.",
                    GlyphFont::Meso,
                    true,
                );
                // A full-height component cannot be a
                // thousands separator: the real comma is a
                // short baseline glyph (~half the line
                // height), while the meso '1' is a narrow
                // full-height stroke that correlates with
                // the '.' template under the positional
                // search (Bruno's 483,321 panel: the final
                // '1' read as '.' at 0.860 and the trailing
                // separator invalidated the grouping). A
                // full-height "separator" of digit-plausible
                // width (>= 3 px; 1-2 px slivers are letter
                // strokes and decorations, e.g. the minimap
                // header, and keep their separator read) is
                // re-classified against digits only.
                let (ch, score, lead) = if (ch == ',' || ch == '.')
                    && comp.h() as f64 >= 0.8 * group.h as f64
                    && comp.w() >= 3
                {
                    classify_font(
                        &inv,
                        comp,
                        group.top,
                        group.bottom,
                        "0123456789",
                        GlyphFont::Meso,
                        true,
                    )
                } else {
                    (ch, score, lead)
                };
                // The inventory font is a thin serif face,
                // not the status-bar font: against the old
                // status-bar templates every digit classified
                // correctly but only at 0.53-0.67 (leads
                // 0.07-0.12), far under the status-bar floor.
                // The extracted meso exemplars score far
                // higher; the low floors stay as the safety
                // net for digits with no meso exemplar, where
                // the evidence is the combination: correct top
                // choices with lead, exact thousands grouping,
                // the light-panel context, and (in live use)
                // the inventory-delta sanity of the MesoLedger.
                // The lead floor is 0.02, not 0.04: the meso
                // font has no true '8' exemplar (status-font
                // fallback), and on Bruno's real 483,455 panel
                // the '8' classifies correctly at 0.725 with a
                // lead of only 0.031 — a hard 0.04 floor broke
                // the prefix on a line every other digit
                // cleared easily. A near-tie under 0.02 still
                // breaks, and no value leaves this finder on
                // its own say-so: the panel reader only
                // accepts when the independent CNN read of
                // the same box agrees digit for digit.
                let floor = if ch == ',' || ch == '.' { 0.45 } else { 0.50 };
                if score < floor || lead < 0.02 {
                    break;
                }
                chars.push(ch);
                scores.push(score);
                if ch.is_ascii_digit() {
                    min_score = min_score.min(score);
                    min_lead = min_lead.min(lead);
                }
                amount_comps.push(*comp);
            }
            if chars.is_empty() || amount_comps.is_empty() {
                continue;
            }
            // The amount must START the line's digit run and use
            // proper thousands grouping (',' or '.' separators,
            // as the Classic client renders both).
            let normalized: String = chars.chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').collect();
            let digit_count = normalized.chars().filter(|c| c.is_ascii_digit()).count();
            if digit_count < 3 || !normalized.as_bytes()[0].is_ascii_digit() {
                continue;
            }
            let parts: Vec<&str> = normalized.split([',', '.']).collect();
            if parts.len() > 1
                && (!(1..=3).contains(&parts[0].len()) || parts[1..].iter().any(|p| p.len() != 3))
            {
                continue;
            }
            let value: i64 = normalized.replace([',', '.'], "").parse().ok()?;
            if !(1..10_000_000).contains(&value) {
                continue;
            }
            let mean_score = scores.iter().sum::<f64>() / scores.len() as f64;
            if mean_score < 0.55 {
                continue;
            }
            let gx1 = amount_comps.iter().map(|c| c.x1).min().unwrap();
            let gx2 = amount_comps.iter().map(|c| c.x2).max().unwrap();
            // Light panel check on the ORIGINAL image: the
            // expanded neighbourhood of the digit line must be
            // predominantly bright (the filled inventory panel),
            // not dark game world.
            let (px1, py1) = ((gx1 - group.h).max(0), (group.top - group.h).max(0));
            let (px2, py2) = (
                (gx2 + 1 + group.h).min(gray.width as i32),
                (group.bottom + 1 + group.h).min(gray.height as i32),
            );
            let (mut bright, mut total) = (0u64, 0u64);
            for y in py1..py2 {
                for x in px1..px2 {
                    total += 1;
                    if gray.get(x, y) > 150 {
                        bright += 1;
                    }
                }
            }
            if total == 0 || (bright as f64) < 0.55 * (total as f64) {
                continue;
            }
            // White-box check: the amount sits inside a
            // white rectangle, so the rows just above
            // (top - 2) and just below (bottom + 3) the digit
            // line, across the digit span, are solid white
            // box interior. This is the evidence that
            // separates the real panel from other dark text
            // on merely light backgrounds: the quest helper's
            // parchment measures 0.65 white on those rows
            // (its "30 / 30" progress lines otherwise read
            // as a plausible grouped amount), while every
            // real panel in the corpus measures 0.95+. A row
            // off the frame edge reads black and rejects,
            // which is the safe direction for a clipped
            // panel. There is no text label to find: Bruno's
            // real crop shows a coin icon and the amount
            // only.
            let mut white_box = true;
            for row_y in [(group.top - 2), group.bottom + 3] {
                let (mut rb, mut rt) = (0u64, 0u64);
                for x in gx1..gx2 + 1 {
                    rt += 1;
                    if gray.get(x, row_y) > 230 {
                        rb += 1;
                    }
                }
                if rt == 0 || (rb as f64) < 0.90 * (rt as f64) {
                    white_box = false;
                    break;
                }
            }
            if !white_box {
                continue;
            }
            let candidate = MesoBox {
                bbox: [gx1, group.top, gx2 + 1, group.bottom + 1],
                value,
                score: mean_score,
                min_score,
                min_lead,
                // This candidate only exists because the
                // white-box check above passed.
                white_box: true,
            };
            if best.map(|b| candidate.score > b.score).unwrap_or(true) {
                best = Some(candidate);
            }
        }
    }
    best
}

/// One meso scan pass (Python `meso_scan`): (box, money-window
/// excluded). `accept` may veto a readable box (the status-strip
/// veto); vetoed frames are skipped and the search continues.
/// When the outline hunt finds nothing, the filled-box pass
/// (Classic World's inventory display) runs on the full-res
/// image before giving up.
pub fn meso_scan(
    frame: &Frame,
    accept: Option<&dyn Fn([i32; 4]) -> bool>,
) -> (Option<MesoBox>, bool) {
    let full_gray = frame.to_gray();
    let mut gray = full_gray.clone();
    let mut scale = 1i32;
    if gray.width > 700 {
        scale = 2;
        gray = gray.resize(gray.width / 2, gray.height / 2);
    }
    for thr in thresholds(&gray) {
        let comps = components(&gray, thr);
        let mut frames: Vec<Comp> = comps
            .iter()
            .cloned()
            .filter(|c| {
                c.w() >= 40 && (8..=80).contains(&c.h())
                    && (c.area as f64) <= 0.40 * (c.w() * c.h()) as f64
            })
            .collect();
        frames.sort_by_key(|c| c.w() * c.h());
        for fr in frames.iter().take(8) {
            let Some((value, score, min_score, min_lead)) =
                read_digits_inside(&gray, fr, &comps)
            else {
                continue;
            };
            let bbox = [
                fr.x1 * scale,
                fr.y1 * scale,
                (fr.x2 + 1) * scale,
                (fr.y2 + 1) * scale,
            ];
            if let Some(accept) = accept {
                if !accept(bbox) {
                    continue;
                }
            }
            let excluded = comps.iter().any(|f| {
                (f.w() as f64) >= 0.40 * gray.width as f64
                    && (f.h() as f64) >= 0.30 * gray.height as f64
                    && f.x1 < fr.x1 && fr.x2 < f.x2 && f.y1 < fr.y1 && fr.y2 < f.y2
            });
            return (
                Some(MesoBox {
                    bbox,
                    value,
                    score,
                    min_score,
                    min_lead,
                    // The outline pass has no white-box
                    // evidence; its reads never grade exact.
                    white_box: false,
                }),
                excluded,
            );
        }
    }
    // Filled-box fallback (inventory display, full-res).
    if let Some(found) = meso_scan_filled(&full_gray) {
        if let Some(accept) = accept {
            if !accept(found.bbox) {
                return (None, false);
            }
        }
        return (Some(found), false);
    }
    (None, false)
}

/// Find a framed meso box and read the number inside it (Python
/// `find_meso_box`).
pub fn find_meso_box(frame: &Frame) -> Option<MesoBox> {
    meso_scan(frame, None).0
}

/// Conservative shop/trade/storage detection (Python
/// `detect_money_window`).
pub fn detect_money_window(frame: &Frame) -> bool {
    meso_scan(frame, None).1
}


