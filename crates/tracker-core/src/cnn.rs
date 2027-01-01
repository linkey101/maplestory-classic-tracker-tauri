//! Tiny digit CNN inference — programme stage 4 (research
//! report 2027-01-01, §2c and §7 step 4).
//!
//! Pure-Rust forward pass for the fixed miniature architecture
//! trained offline on synthetic composites of Bruno's extracted
//! glyphs (scripts/cnn/). No ML runtime dependency: the model is
//! ~25k f32 weights in the documented MSCN1 container, loaded
//! from `assets/digit-cnn.bin` (embedded) or a file.
//!
//! Architecture (fixed by the training spec, mirrored in
//! scripts/cnn/README.md):
//!   input 1x16x16 (bright text on dark, cell rule below)
//!   conv1: 8 filters 3x3 pad 1 -> ReLU -> maxpool 2x2   (8x8x8)
//!   conv2: 16 filters 3x3 pad 1 -> ReLU -> maxpool 2x2 (16x4x4)
//!   fc1: 256 -> 64, ReLU
//!   fc2: 64 -> classes (17: 0-9 . , [ ] % + other)
//!
//! Cell rule (the training side renders identically): the glyph
//! bitmap is scaled to at most 12 px tall keeping aspect ratio,
//! pasted with its baseline (bottom row) at row 13, horizontally
//! centred, on a 16x16 canvas; values are gray/255.

use crate::reader::Gray;

pub const CELL: usize = 16;
pub const NUM_CLASSES: usize = 17;
pub const CLASS_LABELS: [&str; NUM_CLASSES] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", ".", ",", "[", "]", "%", "+", "other",
];

struct Tensor {
    dims: Vec<usize>,
    data: Vec<f32>,
}

pub struct DigitCnn {
    pub classes: Vec<String>,
    conv1_w: Tensor,
    conv1_b: Tensor,
    conv2_w: Tensor,
    conv2_b: Tensor,
    fc1_w: Tensor,
    fc1_b: Tensor,
    fc2_w: Tensor,
    fc2_b: Tensor,
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let end = pos.checked_add(4).ok_or("MSCN1: truncated")?;
    let slice = bytes.get(*pos..end).ok_or("MSCN1: truncated")?;
    *pos = end;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_tensor(bytes: &[u8], pos: &mut usize) -> Result<(String, Tensor), String> {
    let name_len = read_u32(bytes, pos)? as usize;
    let name_end = pos.checked_add(name_len).ok_or("MSCN1: truncated")?;
    let name = String::from_utf8(
        bytes.get(*pos..name_end).ok_or("MSCN1: truncated")?.to_vec(),
    )
    .map_err(|_| "MSCN1: bad tensor name")?;
    *pos = name_end;
    let ndim = read_u32(bytes, pos)? as usize;
    let mut dims = Vec::with_capacity(ndim);
    let mut count = 1usize;
    for _ in 0..ndim {
        let d = read_u32(bytes, pos)? as usize;
        dims.push(d);
        count = count.checked_mul(d).ok_or("MSCN1: tensor too large")?;
    }
    let byte_len = count.checked_mul(4).ok_or("MSCN1: tensor too large")?;
    let data_end = pos.checked_add(byte_len).ok_or("MSCN1: truncated")?;
    let raw = bytes.get(*pos..data_end).ok_or("MSCN1: truncated")?;
    *pos = data_end;
    let data = raw
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok((name, Tensor { dims, data }))
}

impl DigitCnn {
    pub fn from_bytes(bytes: &[u8]) -> Result<DigitCnn, String> {
        if bytes.len() < 9 || &bytes[0..5] != b"MSCN1" {
            return Err("MSCN1: bad magic".into());
        }
        let mut pos = 5usize;
        let header_len = read_u32(bytes, &mut pos)? as usize;
        let header_end = pos.checked_add(header_len).ok_or("MSCN1: truncated")?;
        let header: serde_json::Value = serde_json::from_slice(
            bytes.get(pos..header_end).ok_or("MSCN1: truncated")?,
        )
        .map_err(|e| format!("MSCN1: bad header: {e}"))?;
        pos = header_end;
        let classes: Vec<String> = header["classes"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_else(|| CLASS_LABELS.iter().map(|s| s.to_string()).collect());
        if classes.len() != NUM_CLASSES {
            return Err(format!(
                "MSCN1: expected {NUM_CLASSES} classes, got {}",
                classes.len()
            ));
        }
        let mut tensors: std::collections::HashMap<String, Tensor> = Default::default();
        while pos < bytes.len() {
            let (name, tensor) = read_tensor(bytes, &mut pos)?;
            tensors.insert(name, tensor);
        }
        let take = |name: &str, tensors: &mut std::collections::HashMap<String, Tensor>| {
            tensors
                .remove(name)
                .ok_or_else(|| format!("MSCN1: missing tensor {name}"))
        };
        let cnn = DigitCnn {
            classes,
            conv1_w: take("conv1_w", &mut tensors)?,
            conv1_b: take("conv1_b", &mut tensors)?,
            conv2_w: take("conv2_w", &mut tensors)?,
            conv2_b: take("conv2_b", &mut tensors)?,
            fc1_w: take("fc1_w", &mut tensors)?,
            fc1_b: take("fc1_b", &mut tensors)?,
            fc2_w: take("fc2_w", &mut tensors)?,
            fc2_b: take("fc2_b", &mut tensors)?,
        };
        cnn.check_shapes()?;
        Ok(cnn)
    }

    fn check_shapes(&self) -> Result<(), String> {
        let expect = |t: &Tensor, dims: &[usize], name: &str| -> Result<(), String> {
            if t.dims == dims {
                Ok(())
            } else {
                Err(format!("MSCN1: {name} shape {:?}, expected {dims:?}", t.dims))
            }
        };
        expect(&self.conv1_w, &[8, 1, 3, 3], "conv1_w")?;
        expect(&self.conv1_b, &[8], "conv1_b")?;
        expect(&self.conv2_w, &[16, 8, 3, 3], "conv2_w")?;
        expect(&self.conv2_b, &[16], "conv2_b")?;
        expect(&self.fc1_w, &[64, 256], "fc1_w")?;
        expect(&self.fc1_b, &[64], "fc1_b")?;
        expect(&self.fc2_w, &[NUM_CLASSES, 64], "fc2_w")?;
        expect(&self.fc2_b, &[NUM_CLASSES], "fc2_b")?;
        Ok(())
    }

    /// Load the embedded production weights.
    pub fn embedded() -> Result<DigitCnn, String> {
        Self::from_bytes(include_bytes!("../assets/digit-cnn.bin"))
    }

    /// Classify one rendered cell. Returns (class index, softmax
    /// probability of the winner, all class probabilities).
    pub fn classify(&self, cell: &[f32; CELL * CELL]) -> (usize, f32, [f32; NUM_CLASSES]) {
        // conv1: 1 -> 8 channels, 16x16, pad 1; ReLU; pool -> 8x8.
        let mut c1 = [0f32; 8 * 16 * 16];
        for (oc, w_oc) in self.conv1_w.data.chunks_exact(9).enumerate() {
            let bias = self.conv1_b.data[oc];
            for y in 0..16i32 {
                for x in 0..16i32 {
                    let mut acc = bias;
                    for ky in 0..3i32 {
                        for kx in 0..3i32 {
                            let (ix, iy) = (x + kx - 1, y + ky - 1);
                            if (0..16).contains(&ix) && (0..16).contains(&iy) {
                                acc += cell[(iy as usize) * 16 + ix as usize]
                                    * w_oc[(ky * 3 + kx) as usize];
                            }
                        }
                    }
                    c1[oc * 256 + (y as usize) * 16 + x as usize] = acc.max(0.0);
                }
            }
        }
        let mut p1 = [0f32; 8 * 8 * 8];
        for oc in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    let mut m = 0f32;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            m = m.max(c1[oc * 256 + (2 * y + dy) * 16 + (2 * x + dx)]);
                        }
                    }
                    p1[oc * 64 + y * 8 + x] = m;
                }
            }
        }
        // conv2: 8 -> 16 channels, 8x8, pad 1; ReLU; pool -> 4x4.
        let mut c2 = [0f32; 16 * 8 * 8];
        for oc in 0..16 {
            let bias = self.conv2_b.data[oc];
            for y in 0..8i32 {
                for x in 0..8i32 {
                    let mut acc = bias;
                    for ic in 0..8 {
                        let w_off = (oc * 8 + ic) * 9;
                        for ky in 0..3i32 {
                            for kx in 0..3i32 {
                                let (ix, iy) = (x + kx - 1, y + ky - 1);
                                if (0..8).contains(&ix) && (0..8).contains(&iy) {
                                    acc += p1[ic * 64 + (iy as usize) * 8 + ix as usize]
                                        * self.conv2_w.data[w_off + (ky * 3 + kx) as usize];
                                }
                            }
                        }
                    }
                    c2[oc * 64 + (y as usize) * 8 + x as usize] = acc.max(0.0);
                }
            }
        }
        let mut flat = [0f32; 256];
        for oc in 0..16 {
            for y in 0..4 {
                for x in 0..4 {
                    let mut m = 0f32;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            m = m.max(c2[oc * 64 + (2 * y + dy) * 8 + (2 * x + dx)]);
                        }
                    }
                    flat[oc * 16 + y * 4 + x] = m;
                }
            }
        }
        // fc1: 256 -> 64, ReLU.
        let mut h = [0f32; 64];
        for (o, row) in self.fc1_w.data.chunks_exact(256).enumerate() {
            let mut acc = self.fc1_b.data[o];
            for (i, w) in row.iter().enumerate() {
                acc += w * flat[i];
            }
            h[o] = acc.max(0.0);
        }
        // fc2: 64 -> classes, softmax.
        let mut logits = [0f32; NUM_CLASSES];
        for (o, row) in self.fc2_w.data.chunks_exact(64).enumerate() {
            let mut acc = self.fc2_b.data[o];
            for (i, w) in row.iter().enumerate() {
                acc += w * h[i];
            }
            logits[o] = acc;
        }
        let max = logits.iter().cloned().fold(f32::MIN, f32::max);
        let mut probs = [0f32; NUM_CLASSES];
        let mut sum = 0f32;
        for (i, l) in logits.iter().enumerate() {
            probs[i] = (l - max).exp();
            sum += probs[i];
        }
        for p in probs.iter_mut() {
            *p /= sum;
        }
        let (best, _) = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap();
        (best, probs[best], probs)
    }
}

/// Render a segmented glyph bitmap (bright text on dark) into
/// the fixed 16x16 cell, per the cell rule in the module docs.
pub fn render_cell(glyph: &Gray) -> [f32; CELL * CELL] {
    let mut cell = [0f32; CELL * CELL];
    if glyph.width == 0 || glyph.height == 0 {
        return cell;
    }
    // Scale to at most 12 px tall, keeping aspect ratio.
    let scale = (12.0 / glyph.height as f64).min(1.0);
    let w = ((glyph.width as f64 * scale).round() as u32).max(1);
    let h = ((glyph.height as f64 * scale).round() as u32).max(1);
    let scaled = if w == glyph.width && h == glyph.height {
        glyph.clone()
    } else {
        glyph.resize(w, h)
    };
    let x0 = (CELL as i32 - w as i32) / 2;
    let y0 = 13 - h as i32 + 1; // bottom row lands on row 13
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (cx, cy) = (x0 + x, y0 + y);
            if (0..CELL as i32).contains(&cx) && (0..CELL as i32).contains(&cy) {
                cell[(cy as usize) * CELL + cx as usize] =
                    scaled.px[(y as u32 * scaled.width + x as u32) as usize] as f32 / 255.0;
            }
        }
    }
    cell
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid MSCN1 blob with zero weights: every
    /// logit is 0, so the softmax is uniform and parsing/shape
    /// checks are what is really under test.
    fn zero_model() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MSCN1");
        let header = serde_json::json!({
            "classes": CLASS_LABELS,
            "input": [1, 16, 16],
        })
        .to_string();
        out.extend_from_slice(&(header.len() as u32).to_le_bytes());
        out.extend_from_slice(header.as_bytes());
        let tensors: [(&str, &[usize]); 8] = [
            ("conv1_w", &[8, 1, 3, 3]),
            ("conv1_b", &[8]),
            ("conv2_w", &[16, 8, 3, 3]),
            ("conv2_b", &[16]),
            ("fc1_w", &[64, 256]),
            ("fc1_b", &[64]),
            ("fc2_w", &[17, 64]),
            ("fc2_b", &[17]),
        ];
        for (name, dims) in tensors {
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
            let mut count = 1usize;
            for d in dims {
                out.extend_from_slice(&(*d as u32).to_le_bytes());
                count *= d;
            }
            out.extend(std::iter::repeat(0u8).take(count * 4));
        }
        out
    }

    #[test]
    fn parses_zero_model_and_classifies_uniformly() {
        let cnn = DigitCnn::from_bytes(&zero_model()).expect("zero model parses");
        let (_, prob, probs) = cnn.classify(&[0.0; CELL * CELL]);
        assert!((prob - 1.0 / 17.0).abs() < 1e-5, "prob {prob}");
        assert!(probs.iter().all(|p| (p - 1.0 / 17.0).abs() < 1e-5));
    }

    #[test]
    fn rejects_bad_magic_and_missing_tensors() {
        assert!(DigitCnn::from_bytes(b"NOPE").is_err());
        let mut blob = zero_model();
        blob.truncate(40);
        assert!(DigitCnn::from_bytes(&blob).is_err());
    }
}
