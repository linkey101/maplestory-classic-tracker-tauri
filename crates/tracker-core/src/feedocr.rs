//! Pickup-feed item-name recognition — programme stage 5
//! (research report 2027-01-01, §2a and §7 step 5).
//!
//! The feed's meso and EXP lines are fixed-format and keep the
//! deterministic parser (pickup.rs). Item names are the one
//! open-vocabulary text in the app, and the one place a general
//! recogniser belongs: a recogniser (PP-OCRv5 recogniser-only,
//! see below) proposes raw candidate strings, and the dictionary
//! resolver decides what may be credited. A name that does not
//! resolve is dropped — the Meso Tracker standard: uncertain
//! reads are "Unrecognised", never guessed (their published
//! item-name record is 60/66 correct with 0 wrong).
//!
//! PP-OCR status: the recogniser runs through the `ppocr`
//! Cargo feature (ONNX Runtime via the `ort` crate, model file
//! loaded from the app data `models/` folder). The trait is the
//! seam: without the feature, `UnavailableRecognizer` reports no
//! candidates and item crediting falls back to the deterministic
//! parser's own fuzzy path, unchanged.

use crate::pickup::KnownItems;
use crate::reader::Gray;

/// A source of raw text candidates for one feed line image.
pub trait ItemNameRecognizer {
    /// Candidate raw strings for the line, best first. Empty
    /// when the recogniser is unavailable or sees no text.
    fn candidates(&self, line: &Gray) -> Vec<String>;
}

/// No recogniser wired (builds without the `ppocr` feature).
pub struct UnavailableRecognizer;

impl ItemNameRecognizer for UnavailableRecognizer {
    fn candidates(&self, _line: &Gray) -> Vec<String> {
        Vec::new()
    }
}

/// Dictionary-constrained resolution of a raw OCR string to a
/// known item name. Deliberately stricter than the legacy
/// parser's crediting threshold: this resolver feeds the new
/// pipeline, whose rule is reject-rather-than-guess.
pub struct DictionaryResolver<'a> {
    known: &'a KnownItems,
}

/// Minimum `KnownItems::canonical` confidence for the fuzzy path.
const FUZZY_ACCEPT: f64 = 0.85;
/// Minimum cleaned length for the game-truncation prefix path.
const PREFIX_MIN: usize = 8;

impl<'a> DictionaryResolver<'a> {
    pub fn new(known: &'a KnownItems) -> Self {
        Self { known }
    }

    pub fn resolve(&self, raw: &str) -> Option<String> {
        let cleaned = raw
            .trim()
            .trim_end_matches("...")
            .trim_end_matches('\u{2026}')
            .trim();
        if cleaned.is_empty() {
            return None;
        }
        // The game itself truncates long names in the feed box
        // ("Orange Mushro... x1 earned"): a cleaned string that
        // is a prefix of exactly one known item resolves to it.
        let squash = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(|c| c.to_lowercase())
                .collect()
        };
        let needle = squash(cleaned);
        if needle.len() >= PREFIX_MIN {
            let mut prefix_hits = self
                .known
                .names
                .iter()
                .filter(|name| squash(name).starts_with(&needle));
            if let (Some(only), None) = (prefix_hits.next(), prefix_hits.next()) {
                return Some(only.clone());
            }
        }
        // Feed lines are "<name> xN earned. (Cat)": the name is
        // always the leading segment, and OCR noise lands in
        // the tail (it even merges the quantity into the last
        // name token: "Mushro..1"). Try leading word-prefixes,
        // longest first, under the same unique-prefix rule.
        // Prefix needles are cut at the first digit: in a feed
        // line, the first digit belongs to the quantity, never
        // to the name's leading segment.
        let cut_at_digit = |s: String| -> String {
            s.chars().take_while(|c| !c.is_ascii_digit()).collect()
        };
        let words: Vec<&str> = cleaned.split_whitespace().collect();
        for take in (1..=words.len()).rev() {
            let prefix: String = words[..take].join(" ");
            let needle = cut_at_digit(squash(&prefix));
            if needle.len() < PREFIX_MIN {
                continue;
            }
            let mut hits = self
                .known
                .names
                .iter()
                .filter(|name| squash(name).starts_with(&needle));
            if let (Some(only), None) = (hits.next(), hits.next()) {
                return Some(only.clone());
            }
        }
        let (name, confidence) = self.known.canonical(cleaned);
        if !name.is_empty() && confidence >= FUZZY_ACCEPT {
            Some(name)
        } else {
            None
        }
    }

    /// Resolve the first resolvable candidate from a recogniser.
    pub fn resolve_candidates(&self, candidates: &[String]) -> Option<String> {
        candidates.iter().find_map(|c| self.resolve(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolver() -> DictionaryResolver<'static> {
        // KnownItems::new is cheap; leak a small instance for the
        // test's static lifetime.
        let known = Box::leak(Box::new(KnownItems::new(&[
            "Orange Mushroom Cap".to_string(),
            "Red Potion".to_string(),
            "Leaf".to_string(),
        ])));
        DictionaryResolver::new(known)
    }

    #[test]
    fn resolves_exact_and_truncated_names() {
        let r = resolver();
        assert_eq!(r.resolve("Red Potion").as_deref(), Some("Red Potion"));
        assert_eq!(
            r.resolve("Orange Mushro...").as_deref(),
            Some("Orange Mushroom Cap")
        );
    }

    #[test]
    fn refuses_gibberish() {
        let r = resolver();
        assert_eq!(r.resolve("xqr zzz blorp"), None);
        assert_eq!(r.resolve(""), None);
    }
}
