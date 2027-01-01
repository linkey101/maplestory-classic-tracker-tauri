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
//! The template is a crop of Bruno's real Jan 1, 2027 screenshot
//! (1922x1232 window), stored in `assets/anchor-buttons.rgba`
//! (420x51 RGBA; the PNG beside it is the same crop for humans).
//! Reference offsets below are measured on that same screenshot,
//! so they are exact at scale 1.0 and rigid under the scale the
//! anchor reports. Single-resolution caveat: the corpus holds
//! exactly one real full frame, so multi-size behaviour is
//! validated by construction (scale search) and awaits the
//! recorder corpus from BrunoPC for certification.

use crate::reader::Gray;

/// Template dimensions (assets/anchor-buttons.rgba).
pub const TEMPLATE_W: u32 = 420;
pub const TEMPLATE_H: u32 = 51;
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
    /// Reference offsets measured on the Jan 1, 2027 screenshot
    /// (cluster top-left = origin, reference scale 1.0):
    /// EXP line [1024,1182]-[1268,1202] vs cluster [1222,1178];
    /// LV badge digits box [390,1185]-[460,1222].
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
            exp_line: rect(-222.0, 2.0, -30.0, 26.0),
            badge: rect(-832.0, 7.0, -762.0, 44.0),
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
        // screenshot; the cluster sits at its bottom, x = 1222 in
        // full-frame coords, y = 1178 - 1102 = 76 in strip coords.
        let frame = fixture_rgba("jan1-strip.rgba");
        let anchor = find_anchor(&frame).expect("cluster found in the Jan 1 strip");
        assert!((anchor.x - 1222).abs() <= 3, "x = {}", anchor.x);
        assert!((anchor.y - 76).abs() <= 3, "y = {}", anchor.y);
        assert!((anchor.scale - 1.0).abs() < 0.01, "scale = {}", anchor.scale);
        let rois = anchor.rois(frame.width, frame.height);
        // EXP line in strip coords: full [1000,1180]-[1292,1204]
        // minus the strip's 1102 top offset.
        assert!((rois.exp_line[0] - 1000).abs() <= 4, "exp x1 {:?}", rois.exp_line);
        assert!((rois.exp_line[1] - 78).abs() <= 4, "exp y1 {:?}", rois.exp_line);
    }

    #[test]
    fn anchor_absent_in_synthetic_text_window() {
        // anchor-window.rgba is rendered text on a plain
        // background: no button cluster exists in it, and the
        // anchor must say so rather than invent a location.
        let frame = fixture_rgba("anchor-window.rgba");
        assert!(find_anchor(&frame).is_none());
    }
}
