//! Button-cluster anchor localisation — programme stage 3
//! (research report 2027-01-01, §3/§4 and §7 step 3).
//!
//! The MSClassic method: the CASH SHOP / MENU / SHORT CUT button
//! cluster is a fixed landmark of the bottom status bar. Find it
//! once (template match over a small scale set, in the bottom-right
//! zone where it must live), derive the UI scale from the found
//! size, and derive every other region of interest from the anchor
//! by fixed reference offsets. No region discovery, no saved
//! regions, no Setup: if the anchor is not found, the reader
//! reports the bar as not visible instead of guessing.
//!
//! The template is the CASH SHOP + MENU pair only, cropped from
//! Bruno's legacy-recording frame-000934 (Jan 1, 2027), stored in
//! `assets/anchor-buttons.rgba` (277x43 RGBA; the PNG beside it is
//! the same crop for humans). The pair, not the full trio: measured
//! Jan 1, 2027, the SHORT CUT button's rendering differs between
//! capture sources (its sheet icon anti-aliases differently in the
//! WGC recording than in the PrintWindow/legacy frames — per-button
//! NCC 1.000 for CASH SHOP and MENU across both sources, 0.41 for
//! SHORT CUT), and a whole-trio template scored 0.43-0.67 on the
//! WGC frame, under any sane threshold, while the pair scores
//! 1.000 on both sources. ROI reference offsets are measured from
//! the pair's top-left, which sits at [1237,1182] in frame-000934
//! and [1230,1182] in the WGC frame — the same UI at the same
//! scale, 7-8 px apart because the legacy window is 14 px wider.
//! Single-resolution caveat stands: multi-size behaviour is
//! validated by construction (scale search) and awaits the
//! recorder corpus from BrunoPC for certification.

use crate::reader::Gray;

/// Template dimensions (assets/anchor-buttons.rgba): the
/// CASH SHOP + MENU pair, buttons only (no frame border).
pub const TEMPLATE_W: u32 = 277;
pub const TEMPLATE_H: u32 = 43;
static TEMPLATE_RGBA: &[u8] = include_bytes!("../assets/anchor-buttons.rgba");

/// Scales tried, finest first. The game renders this UI at a
/// fixed pixel size at both window sizes Bruno has used, so 1.0
/// is the expected hit; the set exists for UI-size variants.
const SCALES: [f64; 5] = [1.0, 0.9, 1.1, 0.8, 1.25];

/// Minimum refined NCC score for an anchor to be accepted.
/// (BetterGI's default template threshold is 0.8; the cluster is
/// large and distinctive, and the harness reports real scores so
/// this can be revisited with corpus evidence.)
pub const ACCEPT_SCORE: f64 = 0.75;

#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    /// Cluster top-left in frame pixels.
    pub x: i32,
    pub y: i32,
    /// UI scale implied by the found cluster size (1.0 = native).
    pub scale: f64,
    /// Refined NCC score of the accepted match.
    pub score: f64,
}

/// Regions of interest derived from an anchor, in frame pixels,
/// as [x1, y1, x2, y2].
#[derive(Debug, Clone, Copy)]
pub struct Rois {
    pub exp_line: [i32; 4],
    pub badge: [i32; 4],
    /// Bottom strip fed to the whole-strip reader (full width).
    pub bar_strip: [i32; 4],
    /// Fixed pickup feed box (Bruno's marked box, window-relative;
    /// not anchor-derived because it hugs the window's right edge).
    pub feed: [i32; 4],
}

fn template_gray() -> Gray {
    // Same conversion as Frame::to_gray (brightest channel), so
    // template and frame live in the same pixel space.
    let mut px = Vec::with_capacity((TEMPLATE_W * TEMPLATE_H) as usize);
    for chunk in TEMPLATE_RGBA.chunks_exact(4) {
        px.push(chunk[0].max(chunk[1]).max(chunk[2]));
    }
    Gray {
        width: TEMPLATE_W,
        height: TEMPLATE_H,
        px,
    }
}

/// Pearson (NCC) score of the template-sized patch of `img` at
/// (x, y) against `tpl`. Both must be the same size.
fn ncc_at(img: &Gray, tpl: &Gray, x: u32, y: u32) -> f64 {
    let (w, h) = (tpl.width as usize, tpl.height as usize);
    let iw = img.width as usize;
    let mut sum_a = 0.0f64;
    let mut sum_b = 0.0f64;
    let n = (w * h) as f64;
    for row in 0..h {
        let a_off = (y as usize + row) * iw + x as usize;
        let b_off = row * w;
        for col in 0..w {
            sum_a += img.px[a_off + col] as f64;
            sum_b += tpl.px[b_off + col] as f64;
        }
    }
    let (mean_a, mean_b) = (sum_a / n, sum_b / n);
    let (mut cov, mut var_a, mut var_b) = (0.0f64, 0.0f64, 0.0f64);
    for row in 0..h {
        let a_off = (y as usize + row) * iw + x as usize;
        let b_off = row * w;
        for col in 0..w {
            let da = img.px[a_off + col] as f64 - mean_a;
            let db = tpl.px[b_off + col] as f64 - mean_b;
            cov += da * db;
            var_a += da * da;
            var_b += db * db;
        }
    }
    if var_a <= 0.0 || var_b <= 0.0 {
        return 0.0;
    }
    cov / (var_a.sqrt() * var_b.sqrt())
}

/// Find the button cluster in a full game frame. Searches only
/// the bottom-right zone (the cluster cannot be anywhere else),
/// coarse-to-fine: a 4x-downscaled pass picks the neighbourhood
/// per scale, a full-resolution pass refines it.
pub fn find_anchor(frame: &crate::Frame) -> Option<Anchor> {
    let gray = frame.to_gray();
    let tpl_full = template_gray();
    // Search zone: right 62% of the width; vertically the band
    // that can contain the cluster's top edge — the bottom 20% of
    // a full frame, but never less than ~1.6 template heights (a
    // bottom-strip frame is mostly bar).
    let zone_x = (gray.width as f64 * 0.38) as u32;
    let zone_h = ((gray.height as f64 * 0.20) as u32).max(TEMPLATE_H * 8 / 5);
    let zone_y = gray.height.saturating_sub(zone_h);
    let mut best: Option<Anchor> = None;
    for scale in SCALES {
        let tw = ((TEMPLATE_W as f64 * scale).round() as u32).max(8);
        let th = ((TEMPLATE_H as f64 * scale).round() as u32).max(4);
        if gray.width <= tw || gray.height <= th {
            continue;
        }
        let tpl = if (scale - 1.0).abs() < f64::EPSILON {
            tpl_full.clone()
        } else {
            tpl_full.resize(tw, th)
        };
        // Coarse pass on a 4x-downscaled zone + template.
        let coarse = coarse_locate(&gray, &tpl, zone_x, zone_y);
        let Some((cx, cy)) = coarse else { continue };
        // Refine at full resolution around the coarse hit.
        let (mut bx, mut by, mut bs) = (cx, cy, f64::MIN);
        let x_lo = cx.saturating_sub(10);
        let y_lo = cy.saturating_sub(10);
        let x_hi = (cx + 10).min(gray.width - tw);
        let y_hi = (cy + 10).min(gray.height - th);
        for yy in y_lo..=y_hi {
            for xx in x_lo..=x_hi {
                let s = ncc_at(&gray, &tpl, xx, yy);
                if s > bs {
                    bs = s;
                    bx = xx;
                    by = yy;
                }
            }
        }
        if bs >= ACCEPT_SCORE && best.map(|b| bs > b.score).unwrap_or(true) {
            best = Some(Anchor {
                x: bx as i32,
                y: by as i32,
                scale,
                score: bs,
            });
        }
    }
    best
}

/// How far around a cached anchor position the local
/// verification searches, in frame pixels (Jan 1, 2027
/// performance round). The cluster is window-relative: it
/// moves only when the window resizes (a size change bypasses
/// the cache entirely) or the UI scale changes (verification
/// at the old scale fails and the caller runs the full
/// search). The radius only has to absorb capture jitter.
pub const VERIFY_RADIUS: i32 = 6;

/// Verify a cached anchor against a new frame: a local NCC
/// search at the cached scale within ±VERIFY_RADIUS px of the
/// cached position. Returns the refined anchor when the best
/// local score clears the same ACCEPT_SCORE the full search
/// demands; None when the cluster is not there any more (the
/// caller then runs the full search, in the same poll — a
/// stale cache can never delay or falsify a reading).
pub fn verify_anchor(frame: &crate::Frame, cached: &Anchor) -> Option<Anchor> {
    let gray = frame.to_gray();
    let tw = ((TEMPLATE_W as f64 * cached.scale).round() as u32).max(8);
    let th = ((TEMPLATE_H as f64 * cached.scale).round() as u32).max(4);
    if gray.width <= tw || gray.height <= th {
        return None;
    }
    let tpl_full = template_gray();
    let tpl = if (cached.scale - 1.0).abs() < f64::EPSILON {
        tpl_full
    } else {
        tpl_full.resize(tw, th)
    };
    let x_lo = (cached.x - VERIFY_RADIUS).max(0);
    let y_lo = (cached.y - VERIFY_RADIUS).max(0);
    let x_hi = (cached.x + VERIFY_RADIUS).min((gray.width - tw) as i32);
    let y_hi = (cached.y + VERIFY_RADIUS).min((gray.height - th) as i32);
    if x_hi < x_lo || y_hi < y_lo {
        return None;
    }
    let (mut bx, mut by, mut bs) = (0u32, 0u32, f64::MIN);
    for yy in y_lo..=y_hi {
        for xx in x_lo..=x_hi {
            let s = ncc_at(&gray, &tpl, xx as u32, yy as u32);
            if s > bs {
                bs = s;
                bx = xx as u32;
                by = yy as u32;
            }
        }
    }
    if bs >= ACCEPT_SCORE {
        Some(Anchor {
            x: bx as i32,
            y: by as i32,
            scale: cached.scale,
            score: bs,
        })
    } else {
        None
    }
}

/// Downscale-by-4 search: returns the full-resolution top-left of
/// the best coarse match, or None when nothing in the zone scores
/// above a low pre-filter bar (0.45 — the refine pass decides).
fn coarse_locate(img: &Gray, tpl: &Gray, zone_x: u32, zone_y: u32) -> Option<(u32, u32)> {
    let f = 4u32;
    let small_tpl = tpl.resize((tpl.width / f).max(4), (tpl.height / f).max(3));
    // Crop the zone, then downscale it the same way.
    let zone = img.crop(
        zone_x as i32,
        zone_y as i32,
        img.width as i32,
        img.height as i32,
    );
    let small_zone = zone.resize(zone.width / f, zone.height / f);
    if small_zone.width <= small_tpl.width || small_zone.height <= small_tpl.height {
        return None;
    }
    let (mut bs, mut bx, mut by) = (f64::MIN, 0u32, 0u32);
    let max_x = small_zone.width - small_tpl.width;
    let max_y = small_zone.height - small_tpl.height;
    for yy in 0..=max_y {
        for xx in 0..=max_x {
            let s = ncc_at(&small_zone, &small_tpl, xx, yy);
            if s > bs {
                bs = s;
                bx = xx;
                by = yy;
            }
        }
    }
    if bs < 0.45 {
        return None;
    }
    Some((zone_x + bx * f, zone_y + by * f))
}

impl Anchor {
    /// Derive every region of interest from this anchor.
    /// Reference offsets measured from the pair's top-left
    /// ([1237,1182] in legacy frame-000934, [1230,1182] in the
    /// WGC frame-000051; reference scale 1.0): EXP line
    /// [1000,1180]-[1292,1204] and LV badge digits box
    /// [390,1185]-[460,1222] in frame-000934 coords.
    pub fn rois(&self, frame_w: u32, frame_h: u32) -> Rois {
        let s = self.scale;
        let (ax, ay) = (self.x as f64, self.y as f64);
        let rect = |x1: f64, y1: f64, x2: f64, y2: f64| -> [i32; 4] {
            [
                (ax + x1 * s).round() as i32,
                (ay + y1 * s).round() as i32,
                (ax + x2 * s).round() as i32,
                (ay + y2 * s).round() as i32,
            ]
        };
        Rois {
            // Generous on the left (includes the EXP label
            // block; the line reader trims unreadable edge
            // glyphs) but stops before the button cluster
            // itself: the percent text ends ~40 px left of it.
            // In frame-000934 coords (pair at [1237,1182]):
            // [1000,1180]-[1292,1204].
            exp_line: rect(-237.0, -2.0, 55.0, 22.0),
            badge: rect(-847.0, 3.0, -777.0, 40.0),
            bar_strip: [
                0,
                (ay - 76.0 * s).round() as i32,
                frame_w as i32,
                frame_h as i32,
            ],
            feed: crate::reader::pickup_fixed_rect([0, 0, frame_w as i32, frame_h as i32]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;
    use std::path::PathBuf;

    fn fixture_rgba(name: &str) -> Frame {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/fixtures");
        path.push(name);
        let raw = std::fs::read(&path).expect("fixture readable");
        let (w, h) = match name {
            "jan1-strip.rgba" => (1922, 130),
            "anchor-window.rgba" => (1600, 1000),
            _ => panic!("no dims for {name}"),
        };
        Frame::new(w, h, raw).expect("fixture frame")
    }

    #[test]
    fn anchor_found_in_jan1_strip() {
        // The strip is the bottom 130 rows of the Jan 1 full
        // screenshot; the pair sits at its bottom, x = 1230 in
        // full-frame coords (the strip is from the same source
        // as the WGC frame: pair top-left [1230,1182]), y =
        // 1182 - 1102 = 80 in strip coords.
        let frame = fixture_rgba("jan1-strip.rgba");
        let anchor = find_anchor(&frame).expect("cluster found in the Jan 1 strip");
        assert!((anchor.x - 1230).abs() <= 3, "x = {}", anchor.x);
        assert!((anchor.y - 80).abs() <= 3, "y = {}", anchor.y);
        assert!((anchor.scale - 1.0).abs() < 0.01, "scale = {}", anchor.scale);
        let rois = anchor.rois(frame.width, frame.height);
        // EXP line in strip coords: full [993,1180]-[1285,1204]
        // (pair-relative offsets from the [1230,1182] pair)
        // minus the strip's 1102 top offset.
        assert!((rois.exp_line[0] - 993).abs() <= 4, "exp x1 {:?}", rois.exp_line);
        assert!((rois.exp_line[1] - 78).abs() <= 4, "exp y1 {:?}", rois.exp_line);
    }

    #[test]
    fn verify_anchor_confirms_and_rejects() {
        // The cached position from the full search verifies
        // against the same frame (possibly refined by a px),
        // and a position far from the cluster does not.
        let frame = fixture_rgba("jan1-strip.rgba");
        let found = find_anchor(&frame).expect("cluster found");
        let verified = verify_anchor(&frame, &found).expect("cached anchor verifies");
        assert!((verified.x - found.x).abs() <= VERIFY_RADIUS);
        assert!((verified.y - found.y).abs() <= VERIFY_RADIUS);
        assert!(verified.score >= ACCEPT_SCORE);
        let stray = Anchor {
            x: 40,
            y: 10,
            scale: 1.0,
            score: 0.0,
        };
        assert!(verify_anchor(&frame, &stray).is_none());
    }

    #[test]
    fn anchor_absent_in_synthetic_text_window() {
        // anchor-window.rgba is rendered text on a plain
        // background: no button cluster exists in it, and the
        // anchor must say so rather than invent a location.
        let frame = fixture_rgba("anchor-window.rgba");
        assert!(find_anchor(&frame).is_none());
    }

    #[test]
    fn live_cluster_variant_scores_above_threshold() {
        // anchor-live-cluster.rgba: the CASH SHOP + MENU pair
        // cropped from Bruno's WGC recording frame (corpus
        // v2-wgc frame-000051, pair at [1230,1182], 277x43).
        // The pair renders pixel-identically across the legacy
        // and WGC capture sources (per-button NCC 1.000,
        // measured Jan 1, 2027), unlike the SHORT CUT button,
        // which is why the template is the pair. The best NCC
        // of the template against this crop must clear
        // ACCEPT_SCORE by a wide margin; if a future UI variant
        // drops it, this test names it before Bruno hits it
        // live.
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/fixtures/anchor-live-cluster.rgba");
        let raw = std::fs::read(&path).expect("live cluster fixture");
        let frame = Frame::new(277, 43, raw).expect("frame");
        let gray = frame.to_gray();
        let tpl = template_gray();
        assert_eq!((tpl.width, tpl.height), (gray.width, gray.height));
        let score = ncc_at(&gray, &tpl, 0, 0);
        assert!(
            score >= ACCEPT_SCORE,
            "live pair variant NCC {score:.3} below ACCEPT_SCORE {ACCEPT_SCORE}"
        );
    }
}
