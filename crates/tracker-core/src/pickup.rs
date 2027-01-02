//! Pickup feed parsing + occurrence tracking + inventory meso
//! reconciliation, ported from the Python app.
//!
//! The Dec 26, 2026 overcount rules live here: a fading feed
//! line is identified by fingerprint (kind + canonical item
//! name, amount removed), credited once at the mode of its
//! reads, repaired when an unclosed paren glues a digit on, and
//! held for repeat confirmation when the amount is an outlier
//! against the recent median. Categories never cross: EXP
//! events from the feed NEVER add to session EXP (that comes
//! only from the EXP bar through ExpTracker).

use crate::levelmath::{sequence_quick_ratio, sequence_ratio};
use regex::Regex;
use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq)]
pub struct PickupEvent {
    pub kind: &'static str, // "meso" | "exp" | "item"
    pub amount: i64,
    pub name: String,
    pub raw: String,
    pub confidence: f64,
    pub closed: bool,
    pub is_adjustment: bool,
}

impl PickupEvent {
    pub fn new(kind: &'static str, amount: i64) -> PickupEvent {
        PickupEvent { kind, amount, name: String::new(), raw: String::new(),
                      confidence: 1.0, closed: true, is_adjustment: false }
    }

    /// Line identity with the amount removed (Python
    /// `PickupEvent.fingerprint`).
    pub fn fingerprint(&self) -> String {
        let name = normalize_name(&self.name);
        format!("{}:{}", self.kind, name)
    }

    /// Category + amount + name (Python `PickupEvent.key`).
    pub fn key(&self) -> String {
        let name = normalize_name(&self.name);
        format!("{}:{}:{}", self.kind, self.amount, name)
    }
}

fn normalize_name(name: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]+").unwrap());
    RE.replace_all(&name.to_lowercase(), " ").trim().to_string()
}

const GAINED: &str = r"(?:ga[il1]ned|earned|received|obtained|acquired|got)";
pub const MESO_WORD: &str = r"mes[0o]s?";
const EXP_WORD: &str = r"(?:exper[il1]ence|exp)";
const AMOUNT: &str = r"\+?\s*([0-9][0-9,\.]{0,12})";
const EARNED: &str = r"(?:earned|eared|parted|entod|eanged|searqed|ear\w{0,3}ed|armed|smeared|peathed|earn\s*-\s*d|hed)";
const CATEGORY_TAG: &str = r"\(\s*[A-Za-z]{2,6}[^)]*\)";

fn ci(pattern: String) -> Regex {
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .build()
        .unwrap()
}

static ITEM_X_EARNED: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"(.+?)\s*(?:[x×»]|\bv)\s*([0-9lI]{{1,3}})\s*@?\s*(?:{EARNED})\b"))
});
static ITEM_X_TAG: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"(.+?)\s*[x×»]\s*([0-9lI]{{1,3}})\s*[.!]?\s*{CATEGORY_TAG}"))
});
static ITEM_NOQTY: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"(.+?)[!.\s]+{EARNED}\b[^A-Za-z0-9(]{{0,3}}{CATEGORY_TAG}"))
});
static GAINED_ITEM: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"{GAINED}\s+an?\s+item\s*[:\(]?\s*(.+?)\)?\s*$"))
});
static GAINED_ITEM_QTY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)\s*[x×]\s*(\d{1,3})$").unwrap());
static GAINED_X: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"{GAINED}\s+(?:an?\s+)?(.+?)\s*[x×]\s*(\d{{1,3}})\b"))
});
static EXP_FALLBACK: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"\b{EXP_WORD}\b[^0-9+]{{0,8}}{AMOUNT}"))
});
static AMOUNT_CLOSED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\(\[\{]\s*([+#]?\s*[0-9sSoOlI|BgqZz][0-9sSoOlI|BgqZz\s,\.]{0,8}?)\s*[\)\]\}]")
        .unwrap()
});
static AMOUNT_OPEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[+#]\s*([0-9sSoOlI|BgqZz][0-9sSoOlI|BgqZz\s,\.]{0,8})").unwrap()
});
static TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z]+").unwrap());
/// Full gained-mesos line, anchored at the line start (Dec 31,
/// 2026 hardening): "You have gained mesos (+24)", with the
/// OCR-garble tolerance the Python replay needs ("mesogh",
/// unclosed paren, digit-letter swaps in the amount). A meso
/// credit requires this whole sentence shape; a meso-like
/// token plus a "+N" fragment ANYWHERE in a line (the old
/// rule) mined phantom credits out of game-world OCR garble
/// (player names, quickslot counts) on Bruno's machine.
static MESO_LINE_START: LazyLock<Regex> = LazyLock::new(|| {
    ci(r"^\s*(?:you\s+)?(?:have\s+)?ga[il1]ned\s+mes\w{0,4}\b".to_string())
});
static MESO_LINE_START_RECEIVED: LazyLock<Regex> = LazyLock::new(|| {
    ci(r"^\s*(?:you\s+)?(?:have\s+)?received\s+mes\w{0,4}\b".to_string())
});

/// True when the line is a full gained-mesos sentence, not a
/// fragment: the gained/received + mesos wording leads the
/// line and a (+amount) follows it.
pub fn is_full_meso_line(raw: &str) -> bool {
    if !(MESO_LINE_START.is_match(raw) || MESO_LINE_START_RECEIVED.is_match(raw)) {
        return false;
    }
    amount_details(raw).0.is_some()
}
static MESO_50S: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:50s|os)\b[^0-9]{0,6}\(\+").unwrap());
static CLEAN_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    ci(format!(r"^you\s+have\s+{GAINED}\s+(?:an?\s+)?"))
});
static GAINED_WORD: LazyLock<Regex> = LazyLock::new(|| ci(format!(r"\b{GAINED}\b")));
static NON_ITEM_CHARS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^A-Za-z0-9' .\-]").unwrap());
static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static SQUASH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]+").unwrap());

pub const COMMON_ITEMS: &[&str] = &[
    "Leaf", "Slime Bubble", "Tree Branch", "Squishy Liquid",
    "Red Potion", "Blue Potion", "Exp Potion", "Orange Potion", "White Potion",
    "Mana Elixir", "Elixir", "Power Elixir", "Sunrise Dew",
    "Sunset Dew", "Pure Water", "Unagi", "Watermelon",
    "Bronze Ore", "Steel Ore", "Mithril Ore", "Adamantium Ore",
    "Silver Ore", "Gold Ore", "Orihalcon Ore", "Lidium Ore",
    "Garnet Ore", "Amethyst Ore", "Aquamarine Ore", "Emerald Ore",
    "Opal Ore", "Sapphire Ore", "Topaz Ore", "Diamond Ore",
    "Black Crystal Ore", "Power Crystal Ore", "Wisdom Crystal Ore",
    "DEX Crystal Ore", "LUK Crystal Ore", "Dark Crystal Ore",
    "Bronze Plate", "Steel Plate", "Mithril Plate",
    "Adamantium Plate", "Silver Plate", "Gold Plate",
    "Orihalcon Plate", "Lidium Plate",
    "Screw", "Spring", "Leather", "Dragon Skin", "Dragon Scale",
    "Dragon Spirit", "Mystic Powder", "Magic Powder",
    "Summoning Rock", "Magic Rock", "All Cure Potion",
    "Drake's Blood", "Drake's Meat", "Wild Boar's Tooth",
    "Jr. Necki Skin", "Octopus Leg", "Pig's Head", "Ribbon Pig's Head",
    "Snail Shell", "Blue Snail Shell", "Red Snail Shell",
    "Mushroom Spore", "Orange Mushroom Cap", "Green Mushroom Cap",
    "Blue Mushroom Cap", "Horny Mushroom Cap",
    "Zombie Mushroom Cap", "Bubbling's Huge Bubble", "Stirge Wing",
    "Firewood", "Evil Eye Tail", "Curse Eye Tail",
    "Iron Hog's Metal Hoof", "Fairy's Wing", "Ligator Skin",
    "Fire Boar Tooth", "Lupin Banana", "Cursed Doll",
    "Wraith's Cloth", "Jr. Wraith's Cloth", "Drake Skull",
    "Tauromacis Horn", "Taurospear Horn", "Stone Golem Rubble",
    "Dark Stone Golem Rubble", "Wooden Mask", "Rocky Mask",
];

/// Known item dictionary: COMMON_ITEMS plus monster drops from
/// monsters.json (Python `known_item_names`).
#[derive(Debug)]
pub struct KnownItems {
    pub names: Vec<String>,
    squashes: Vec<(String, String)>,
    cache: std::cell::RefCell<HashMap<String, (String, f64)>>,
}

impl KnownItems {
    pub fn new(monster_drops: &[String]) -> KnownItems {
        let mut names: Vec<String> = COMMON_ITEMS.iter().map(|s| s.to_string()).collect();
        for drop in monster_drops {
            let d = drop.trim();
            if !d.is_empty() && !names.iter().any(|n| n == d) {
                names.push(d.to_string());
            }
        }
        let squashes = names.iter().map(|n| (n.clone(), squash(n))).collect();
        KnownItems { names, squashes, cache: Default::default() }
    }

    pub fn from_monsters_json(text: &str) -> KnownItems {
        let mut drops = Vec::new();
        if let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) {
            if let Some(monsters) = doc.get("monsters").and_then(|m| m.as_array()) {
                for monster in monsters {
                    if let Some(list) = monster.get("drops").and_then(|d| d.as_array()) {
                        for drop in list {
                            if let Some(s) = drop.as_str() {
                                drops.push(s.to_string());
                            }
                        }
                    }
                }
            }
        }
        KnownItems::new(&drops)
    }

    /// Python `canonical_item_name` (cached).
    pub fn canonical(&self, raw_name: &str) -> (String, f64) {
        if let Some(hit) = self.cache.borrow().get(raw_name) {
            return hit.clone();
        }
        let result = self.canonical_uncached(raw_name);
        let mut cache = self.cache.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(raw_name.to_string(), result.clone());
        result
    }

    fn canonical_uncached(&self, raw_name: &str) -> (String, f64) {
        let cleaned0 = clean_item_name(raw_name);
        let cleaned = NON_ITEM_CHARS.replace_all(&cleaned0, " ");
        let cleaned = WS_RE.replace_all(&cleaned, " ");
        let cleaned = cleaned.trim_matches(|c| c == ' ' || c == '.' || c == '-').to_string();
        if cleaned.is_empty() {
            return (String::new(), 0.0);
        }
        let words: Vec<&str> = cleaned.split(' ').filter(|w| !w.is_empty()).collect();
        let mut candidates: Vec<String> = (1..=4.min(words.len()))
            .map(|n| words[words.len() - n..].join(" "))
            .collect();
        candidates.push(cleaned.clone());
        let cand_squashes: Vec<String> =
            candidates.iter().map(|c| squash(c)).filter(|s| !s.is_empty()).collect();
        let mut best_name = String::new();
        let mut best_ratio = 0.0f64;
        for (known, known_squash) in &self.squashes {
            for cand_squash in &cand_squashes {
                let ratio = if cand_squash == known_squash {
                    return (known.clone(), 1.0);
                } else if known_squash.len() >= 4 && cand_squash.contains(known_squash.as_str()) {
                    0.95
                } else {
                    let (shorter, longer) = if cand_squash.len() <= known_squash.len() {
                        (cand_squash.len(), known_squash.len())
                    } else {
                        (known_squash.len(), cand_squash.len())
                    };
                    if longer > 0
                        && (2.0 * shorter as f64 / (shorter + longer) as f64)
                            < f64::max(0.60, best_ratio)
                    {
                        continue;
                    }
                    if sequence_quick_ratio(cand_squash, known_squash)
                        < 0.60f64.max(best_ratio)
                    {
                        continue;
                    }
                    sequence_ratio(cand_squash, known_squash)
                };
                if cand_squash.len() < 4 && ratio < 0.75 {
                    continue;
                }
                if ratio > best_ratio {
                    best_name = known.clone();
                    best_ratio = ratio;
                }
            }
        }
        if best_ratio >= 0.60 {
            // Distinctive-token gate (Dec 31, 2026): a fuzzy
            // snap may only credit an item when the raw line
            // actually carries a significant word of that
            // item's name ("Mushroom"/"Cap" for Orange Mushroom
            // Cap, "Potion" for Red Potion). Nearest-neighbour
            // snapping without a shared significant token must
            // never credit: OCR garble of one item must not
            // become another item. (The Dec 31 session's
            // Leaf/Lemon credits were later shown to be genuine
            // pickups echoed in the chat window, not proven
            // matcher failures - the gate stays as a guard for
            // the clean bottom-right feed, not as a verdict on
            // those credits.)
            if shares_significant_token(&cleaned, &best_name) {
                return (best_name, best_ratio);
            }
        }
        (words[words.len().saturating_sub(4)..].join(" "), 0.5)
    }
}

/// True when the cleaned raw name shares a significant word
/// with the canonical item name. Significant = a canonical
/// word of 4+ letters (short words like "Cap" or "Ore" are
/// not distinctive); a raw word counts when it equals,
/// contains, is contained in, or is at least 0.7-similar to
/// the canonical word, so ordinary OCR garble ("Leat",
/// "Mushro…" truncated at the feed's edge) still passes while
/// an unrelated word ("Lemon" for "Leaf") does not. When the
/// canonical name has no 4+ letter word, any of its words may
/// serve.
fn shares_significant_token(cleaned: &str, canonical: &str) -> bool {
    let canon_words: Vec<String> = canonical
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect();
    if canon_words.is_empty() {
        return false;
    }
    let significant: Vec<&String> =
        canon_words.iter().filter(|w| w.len() >= 4).collect();
    let targets: Vec<&String> = if significant.is_empty() {
        canon_words.iter().collect()
    } else {
        significant
    };
    let lowered = cleaned.to_lowercase();
    let raw_words: Vec<&str> =
        lowered.split(' ').filter(|w| !w.is_empty()).collect();
    targets
        .iter()
        .any(|t| raw_words.iter().any(|r| word_similar(r, t, 0.7)))
}

fn squash(text: &str) -> String {
    SQUASH_RE.replace_all(&text.to_lowercase(), "").to_string()
}

fn word_similar(token: &str, target: &str, threshold: f64) -> bool {
    if token.is_empty() {
        return false;
    }
    if token == target || token.contains(target) || target.contains(token) {
        return true;
    }
    sequence_ratio(token, target) >= threshold
}

/// Python `_clean_item_name`.
pub fn clean_item_name(name: &str) -> String {
    let stripped = CLEAN_PREFIX.replace(name.trim(), "");
    let trimmed = stripped.trim_matches(|c| " .:-+()[]!¥".contains(c));
    WS_RE.replace_all(trimmed, " ").to_string()
}

fn valid_item_name(name: &str) -> bool {
    if !(2..=60).contains(&name.chars().count()) {
        return false;
    }
    let lowered = name.to_lowercase();
    if ["meso", "mesos", "exp", "experience", "item"].contains(&lowered.as_str()) {
        return false;
    }
    if GAINED_WORD.is_match(&lowered) {
        return false;
    }
    if name.contains(':') || name.contains('[') {
        return false;
    }
    name.chars().any(|c| c.is_alphabetic())
}

fn repair_amount_char(c: char) -> char {
    match c {
        's' | 'S' => '5',
        'O' | 'o' => '0',
        'l' | 'I' | '|' => '1',
        'B' => '8',
        'g' | 'q' => '9',
        'Z' | 'z' => '2',
        _ => c,
    }
}

/// Python `_parse_amount_token`: (value) with digit repair and
/// the leading-4-is-a-plus rule.
pub fn parse_amount_token(token: &str) -> Option<i64> {
    let text = token.trim();
    if text.is_empty() {
        return None;
    }
    let has_plus = text.starts_with('+') || text.starts_with('#');
    let mut digits: String = text
        .chars()
        .map(repair_amount_char)
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    if !has_plus && digits.len() >= 3 && digits.starts_with('4') {
        digits.remove(0);
    }
    if digits.len() > 7 {
        return None;
    }
    let value: i64 = digits.parse().ok()?;
    if value > 0 && value < 10_000_000 {
        Some(value)
    } else {
        None
    }
}

/// Python `_amount_details`: (amount, closed).
pub fn amount_details(raw: &str) -> (Option<i64>, bool) {
    if let Some(m) = AMOUNT_CLOSED.captures(raw) {
        return (parse_amount_token(m.get(1).unwrap().as_str()), true);
    }
    if let Some(m) = AMOUNT_OPEN.captures(raw) {
        let token = format!("+{}", m.get(1).unwrap().as_str());
        return (parse_amount_token(&token), false);
    }
    (None, true)
}

/// (has_meso, has_exp, gained_like, received_like), Python
/// `_segment_signals`.
pub fn segment_signals(raw: &str) -> (bool, bool, bool, bool) {
    let lower = raw.to_lowercase();
    let tokens: Vec<&str> = TOKEN_RE.find_iter(&lower).map(|m| m.as_str()).collect();
    let has_meso = tokens.iter().any(|t| {
        word_similar(t, "mesos", 0.5) || t.ends_with("mesos") || t.ends_with("mesas")
    });
    let has_exp = tokens.iter().any(|t| {
        ["exp", "erp", "exf", "eap", "herp", "experience"].contains(t)
            || t.contains("exp")
            || t.contains("herp")
    });
    let gained_like = tokens
        .iter()
        .any(|t| word_similar(t, "gained", 0.55) || *t == "have" || *t == "gaine");
    let received_like = tokens
        .iter()
        .any(|t| word_similar(t, "received", 0.55) || t.contains("ceiv"));
    let mut has_meso = has_meso;
    if !has_meso && gained_like && MESO_50S.is_match(&lower) {
        has_meso = true;
    }
    (has_meso, has_exp, gained_like, received_like)
}

fn item_event(known: &KnownItems, name: &str, qty: i64, raw: &str) -> Option<PickupEvent> {
    if name.contains(':') || name.contains('[') {
        return None;
    }
    let (canonical, confidence) = known.canonical(name);
    if !canonical.is_empty() && valid_item_name(&canonical) && (1..=99).contains(&qty) {
        let mut ev = PickupEvent::new("item", qty);
        ev.name = canonical;
        ev.raw = raw.to_string();
        ev.confidence = confidence;
        return Some(ev);
    }
    None
}

/// Parse one pickup-feed segment (Python `parse_pickup_line`).
pub fn parse_pickup_line(known: &KnownItems, line: &str) -> Option<PickupEvent> {
    let raw = line.trim();
    if raw.is_empty() || raw.contains(':') || raw.contains('：') {
        return None;
    }
    let (has_meso, has_exp, gained_like, received_like) = segment_signals(raw);
    if has_meso && has_exp {
        return None;
    }

    if let Some(item) = ITEM_X_EARNED.captures(raw).or_else(|| ITEM_X_TAG.captures(raw)) {
        let qty_text = item.get(2).unwrap().as_str().to_lowercase()
            .replace('l', "1").replace('i', "1");
        let qty: i64 = qty_text.parse().ok()?;
        return item_event(known, item.get(1).unwrap().as_str(), qty, raw);
    }

    if let Some(item) = ITEM_NOQTY.captures(raw) {
        if !has_meso && !has_exp {
            return item_event(known, item.get(1).unwrap().as_str(), 1, raw);
        }
        // Signals say meso/EXP: fall through like Python does.
    }

    let (amount, amount_closed) = amount_details(raw);
    if has_meso && (gained_like || received_like || amount.is_some()) {
        if let Some(amount) = amount {
            if amount < 10_000_000 {
                let mut ev = PickupEvent::new("meso", amount);
                ev.raw = raw.to_string();
                ev.confidence = if gained_like { 0.9 } else { 0.7 };
                ev.closed = amount_closed;
                // Full-line gate (Dec 31, 2026 hardening): a
                // meso credit on first sight requires the full
                // gained-mesos sentence (MESO_LINE_START).
                // Fuzzy fragments (a meso-like token plus a
                // "+N" scrap, the shape game-world OCR garble
                // takes) are capped below the tracker's
                // strong-line threshold, so they must be seen
                // again, same amount, before they can credit:
                // a real feed line persists across polls,
                // one-frame garble does not. Bruno's phantom
                // +2s were first-sight fragment credits.
                if !is_full_meso_line(raw) {
                    ev.confidence = ev.confidence.min(0.5);
                }
                return Some(ev);
            }
        }
        return None;
    }

    if has_exp || (received_like && amount.is_some()) {
        let mut amount = amount;
        let mut amount_closed = amount_closed;
        if amount.is_none() {
            if let Some(m) = EXP_FALLBACK.captures(raw) {
                amount = parse_amount_token(m.get(1).unwrap().as_str());
                amount_closed = true;
            }
        }
        if let Some(amount) = amount {
            if amount < 10_000_000 {
                let mut ev = PickupEvent::new("exp", amount);
                ev.raw = raw.to_string();
                ev.confidence = if has_exp { 0.95 } else { 0.7 };
                ev.closed = amount_closed;
                return Some(ev);
            }
        }
        return None;
    }

    if let Some(item) = GAINED_ITEM.captures(raw) {
        let mut name = clean_item_name(item.get(1).unwrap().as_str());
        let mut qty = 1i64;
        if let Some(qm) = GAINED_ITEM_QTY.captures(&name) {
            let g1 = qm.get(1).unwrap().as_str().to_string();
            let g2 = qm.get(2).unwrap().as_str().to_string();
            name = clean_item_name(&g1);
            qty = g2.parse().unwrap_or(1);
        }
        return item_event(known, &name, qty, raw);
    }

    if let Some(item) = GAINED_X.captures(raw) {
        let qty: i64 = item.get(2).unwrap().as_str().parse().ok()?;
        return item_event(known, item.get(1).unwrap().as_str(), qty, raw);
    }

    None
}

/// Python `parse_pickup_text`: lines, then " | " segments.
///
/// Frame-verification (Dec 31, 2026 hardening): a fuzzy meso
/// event (see the cap in parse_pickup_line) regains full
/// confidence when the SAME OCR text independently proves it
/// is a pickup feed: a known-item drop, an EXP feed line, or
/// a full gained-mesos line somewhere in the text. Real feed
/// frames always carry such company (the Dec 26, 2026 log
/// replay is unchanged by this rule); game-world OCR garble
/// never does, so its fragment meso reads stay capped and
/// need a repeat sighting before they can credit.
pub fn parse_pickup_text(known: &KnownItems, text: &str) -> Vec<PickupEvent> {
    let mut events = Vec::new();
    for line in text.lines() {
        for segment in line.split(" | ") {
            if let Some(event) = parse_pickup_line(known, segment) {
                events.push(event);
            }
        }
    }
    let feed_proven = events.iter().any(|e| {
        e.kind == "item"
            || e.kind == "exp"
            || (e.kind == "meso" && is_full_meso_line(&e.raw))
    });
    if feed_proven {
        for event in &mut events {
            if event.kind == "meso" && !is_full_meso_line(&event.raw) {
                // Restore the uncapped Python confidence.
                let (_, _, gained_like, _) = segment_signals(&event.raw);
                event.confidence = if gained_like { 0.9 } else { 0.7 };
            }
        }
    }
    events
}

/// Meso-only feed parse (Jan 1, 2027 removal): the session
/// no longer tracks item drops, so the live paths parse the
/// feed for MESO lines only — the MesoLedger cross-check is
/// their one remaining consumer. This is exactly the meso
/// branch of `parse_pickup_line` (same signals, same amount
/// rules, same full-line gate capping fuzzy fragments at 0.5
/// confidence) with the item patterns never attempted: no
/// item-name matching runs per poll at all. Item and EXP
/// lines parse to nothing here.
pub fn parse_meso_line(line: &str) -> Option<PickupEvent> {
    let raw = line.trim();
    if raw.is_empty() || raw.contains(':') || raw.contains('：') {
        return None;
    }
    let (has_meso, has_exp, gained_like, received_like) = segment_signals(raw);
    if has_meso && has_exp {
        return None;
    }
    if !has_meso {
        return None;
    }
    let (amount, amount_closed) = amount_details(raw);
    if !(gained_like || received_like || amount.is_some()) {
        return None;
    }
    let amount = amount?;
    if amount >= 10_000_000 {
        return None;
    }
    let mut ev = PickupEvent::new("meso", amount);
    ev.raw = raw.to_string();
    ev.confidence = if gained_like { 0.9 } else { 0.7 };
    ev.closed = amount_closed;
    // The full-line gate, identical to parse_pickup_line:
    // fragments are capped below the strong-line threshold
    // and must be seen again before they can credit.
    if !is_full_meso_line(raw) {
        ev.confidence = ev.confidence.min(0.5);
    }
    Some(ev)
}

/// `parse_pickup_text` for the meso-only paths: lines, then
/// " | " segments, with the same frame-verification rule —
/// a full gained-mesos line anywhere in the text proves the
/// text is a pickup feed and restores fuzzy fragments to
/// their uncapped confidence.
pub fn parse_meso_feed_text(text: &str) -> Vec<PickupEvent> {
    let mut events = Vec::new();
    for line in text.lines() {
        for segment in line.split(" | ") {
            if let Some(event) = parse_meso_line(segment) {
                events.push(event);
            }
        }
    }
    let feed_proven = events.iter().any(|e| is_full_meso_line(&e.raw));
    if feed_proven {
        for event in &mut events {
            if !is_full_meso_line(&event.raw) {
                // Restore the uncapped Python confidence.
                let (_, _, gained_like, _) = segment_signals(&event.raw);
                event.confidence = if gained_like { 0.9 } else { 0.7 };
            }
        }
    }
    events
}

// ------------------------------------------------------------ PickupTotals

/// Session totals from confirmed pickup events (Python
/// `PickupTotals`). EXP here counts pickup EXP LINES only; the
/// headline EXP gained never comes from this struct. Since
/// the Jan 1, 2027 removal the live feed paths credit meso
/// events only (items are no longer tracked), so the totals
/// carry no item counter.
#[derive(Debug, Default, Clone)]
pub struct PickupTotals {
    pub meso_total: i64,
    pub exp_total: i64,
    pub exp_events: u64,
}

impl PickupTotals {
    pub fn reset(&mut self) {
        *self = PickupTotals::default();
    }

    pub fn apply(&mut self, event: &PickupEvent) -> bool {
        match event.kind {
            "meso" => self.meso_total += event.amount,
            "exp" => {
                self.exp_total += event.amount;
                if !event.is_adjustment {
                    self.exp_events += 1;
                }
            }
            _ => return false,
        }
        true
    }
}

/// Python `meso_source`: (amount, label).
pub fn meso_source(pickup_total: i64, inventory_gained: i64) -> (i64, &'static str) {
    if pickup_total > 0 && inventory_gained > 0 {
        let divergence = (pickup_total - inventory_gained).abs() as f64
            / pickup_total.max(inventory_gained) as f64;
        if divergence > 0.25 {
            return (inventory_gained, "inventory");
        }
        return (pickup_total, "pickup feed");
    }
    if pickup_total > 0 {
        return (pickup_total, "pickup feed");
    }
    if inventory_gained > 0 {
        return (inventory_gained, "inventory");
    }
    (0, "none yet")
}

/// Python `inventory_rate_delta`.
pub fn inventory_rate_delta(previous_gained: i64, new_gained: i64, pickup_total: i64) -> i64 {
    if pickup_total > 0 {
        return 0;
    }
    (new_gained - previous_gained).max(0)
}

/// Python `current_mesos_estimate`: (estimate, picked since read).
pub fn current_mesos_estimate(
    inventory_last: Option<i64>,
    picked_total: i64,
    picked_at_read: Option<i64>,
) -> Option<(i64, i64)> {
    let last = inventory_last?;
    let since = picked_at_read.map_or(0, |at| (picked_total - at).max(0));
    Some((last + since, since))
}

// ------------------------------------------------------------ FrameLineTracker

#[derive(Debug, Clone)]
struct Occurrence {
    fingerprint: String,
    kind: &'static str,
    name: String,
    first_seen: f64,
    last_seen: f64,
    amounts: Vec<(i64, u64)>,
    clean_reads: Vec<(i64, u64)>,
    frames: u64,
    credited: Option<i64>,
    confidence: f64,
}

fn counter_add(counter: &mut Vec<(i64, u64)>, amount: i64) {
    if let Some(entry) = counter.iter_mut().find(|(a, _)| *a == amount) {
        entry.1 += 1;
    } else {
        counter.push((amount, 1));
    }
}

fn counter_get(counter: &[(i64, u64)], amount: i64) -> u64 {
    counter.iter().find(|(a, _)| *a == amount).map(|(_, c)| *c).unwrap_or(0)
}

/// Repeated OCR frames of a fading pickup feed -> credited
/// occurrences only (Python `FrameLineTracker`, v0.4.9 rules).
#[derive(Debug)]
pub struct FrameLineTracker {
    pub confirm_frames: u32,
    pub occurrences: Vec<Occurrence>,
    pub decisions: Vec<String>,
    history: HashMap<&'static str, VecDeque<i64>>,
    clock: f64,
}

impl Default for FrameLineTracker {
    fn default() -> Self {
        let mut history = HashMap::new();
        history.insert("meso", VecDeque::new());
        history.insert("exp", VecDeque::new());
        FrameLineTracker {
            confirm_frames: 2,
            occurrences: Vec::new(),
            decisions: Vec::new(),
            history,
            clock: 0.0,
        }
    }
}

impl FrameLineTracker {
    pub fn reset(&mut self) {
        *self = FrameLineTracker { confirm_frames: self.confirm_frames, ..Default::default() };
    }

    pub fn drain_decisions(&mut self) -> Vec<String> {
        std::mem::take(&mut self.decisions)
    }

    fn median(&self, kind: &str) -> Option<f64> {
        let history = self.history.get(kind)?;
        if history.len() < 2 {
            return None;
        }
        let mut ordered: Vec<i64> = history.iter().copied().collect();
        ordered.sort();
        Some(ordered[ordered.len() / 2] as f64)
    }

    fn repair_amount(
        &mut self,
        event: &PickupEvent,
        active: &[(Option<i64>, Vec<(i64, u64)>)],
    ) -> i64 {
        let amount = event.amount;
        if event.closed || amount < 100 {
            return amount;
        }
        let stripped = amount / 10;
        if stripped <= 0 {
            return amount;
        }
        let median = self.median(event.kind);
        let cap = median.map_or(200.0, |m| 200.0f64.max(8.0 * m));
        let matches_active = active.iter().any(|(credited, amounts)| {
            *credited == Some(stripped) || counter_get(amounts, stripped) > 0
        });
        let median_rule = median.map_or(false, |m| {
            amount as f64 > 3.0 * m && 3.0 * m >= stripped as f64
        });
        if matches_active || amount as f64 > cap || median_rule {
            self.decisions.push(format!(
                "repair {} {}->{} (unclosed paren) fp={}",
                event.kind,
                amount,
                stripped,
                event.fingerprint()
            ));
            return stripped;
        }
        amount
    }

    fn outlier_need(&self, kind: &str, amount: i64) -> u32 {
        Self::outlier_need_with_median(kind, amount, self.median(kind))
    }

    fn outlier_need_with_median(kind: &str, amount: i64, median: Option<f64>) -> u32 {
        if kind == "item" {
            return 1;
        }
        let Some(median) = median else { return 1 };
        if amount as f64 > f64::max(200.0, 8.0 * median) {
            return 3;
        }
        if amount as f64 > 3.0 * median || (amount as f64) * 3.0 < median {
            return 2;
        }
        1
    }

    fn mode(amounts: &[(i64, u64)]) -> i64 {
        let top = amounts.iter().map(|(_, c)| *c).max().unwrap_or(0);
        let candidates: Vec<i64> = amounts
            .iter()
            .filter(|(_, c)| *c == top)
            .map(|(a, _)| *a)
            .collect();
        if candidates.len() == 1 {
            return candidates[0];
        }
        let mut reads: Vec<i64> = amounts
            .iter()
            .flat_map(|(a, c)| std::iter::repeat(*a).take(*c as usize))
            .collect();
        reads.sort();
        let median = reads[reads.len() / 2];
        *candidates
            .iter()
            .min_by_key(|a| ((**a - median).abs(), **a))
            .unwrap()
    }

    fn similar(first: i64, second: i64) -> bool {
        if first == second {
            return true;
        }
        (first - second).abs() as f64 <= 2.0f64.max(0.25 * first.max(second) as f64)
    }

    fn clean_similar_count(occ: &Occurrence, mode: i64) -> u64 {
        occ.clean_reads
            .iter()
            .filter(|(a, _)| Self::similar(*a, mode))
            .map(|(_, c)| *c)
            .sum()
    }

    /// Identical frame hash: lines are still on screen (Python
    /// `touch_unchanged`).
    pub fn touch_unchanged(&mut self, events: &[PickupEvent], now: f64) -> Vec<PickupEvent> {
        self.update(events, Some(now), true)
    }

    pub fn update(
        &mut self,
        events: &[PickupEvent],
        now: Option<f64>,
        unchanged: bool,
    ) -> Vec<PickupEvent> {
        let now = match now {
            Some(n) => {
                self.clock = n;
                n
            }
            None => {
                self.clock += 0.7;
                self.clock
            }
        };
        let mut credited: Vec<PickupEvent> = Vec::new();
        if unchanged {
            for occ in &mut self.occurrences {
                occ.last_seen = now;
            }
            if events.is_empty() {
                return credited;
            }
        } else {
            self.occurrences
                .retain(|occ| now - occ.last_seen <= 2.5);
        }

        // Group by fingerprint, preserving first-seen order.
        let mut groups: Vec<(String, Vec<PickupEvent>)> = Vec::new();
        for event in events {
            let fp = event.fingerprint();
            if let Some((_, group)) = groups.iter_mut().find(|(f, _)| *f == fp) {
                group.push(event.clone());
            } else {
                groups.push((fp, vec![event.clone()]));
            }
        }

        for (fingerprint, group) in groups {
            let active_idx: Vec<usize> = self
                .occurrences
                .iter()
                .enumerate()
                .filter(|(_, o)| o.fingerprint == fingerprint)
                .map(|(i, _)| i)
                .collect();
            let active_facts: Vec<(Option<i64>, Vec<(i64, u64)>)> = active_idx
                .iter()
                .map(|&i| {
                    let occ = &self.occurrences[i];
                    (occ.credited, occ.amounts.clone())
                })
                .collect();
            let mut reads: Vec<(PickupEvent, i64)> = group
                .iter()
                .map(|e| (e.clone(), self.repair_amount(e, &active_facts)))
                .collect();
            let n_active = active_idx.len();
            let mut unmatched: Vec<usize> = active_idx.clone();
            // pairs: (event, amount, occurrence index)
            let mut pairs: Vec<(PickupEvent, i64, Option<usize>)> =
                reads.drain(..).map(|(e, a)| (e, a, None)).collect();
            for exact in [true, false] {
                for pi in 0..pairs.len() {
                    if pairs[pi].2.is_some() {
                        continue;
                    }
                    let amount = pairs[pi].1;
                    let mut found: Option<usize> = None;
                    for (pos, &oi) in unmatched.iter().enumerate() {
                        let occ = &self.occurrences[oi];
                        let known = occ.credited.unwrap_or_else(|| Self::mode(&occ.amounts));
                        let hit = if exact {
                            amount == known
                        } else {
                            Self::similar(amount, known)
                        };
                        if hit {
                            found = Some(pos);
                            break;
                        }
                    }
                    if let Some(pos) = found {
                        let oi = unmatched.remove(pos);
                        pairs[pi].2 = Some(oi);
                    }
                }
            }
            let mut spare = unmatched.clone();
            for pi in 0..pairs.len() {
                if pairs[pi].2.is_none() && !spare.is_empty() {
                    let (event, amount, _) = &pairs[pi];
                    if pairs.len() <= n_active
                        && (!event.closed
                            || event.confidence < 0.9
                            || self.outlier_need(event.kind, *amount) > 1)
                    {
                        pairs[pi].2 = Some(spare.remove(0));
                    }
                }
            }

            for (event, amount, occ_idx) in pairs {
                let median_before = self.median(event.kind);
                let oi = match occ_idx {
                    Some(i) => i,
                    None => {
                        self.occurrences.push(Occurrence {
                            fingerprint: fingerprint.clone(),
                            kind: event.kind,
                            name: event.name.clone(),
                            first_seen: now,
                            last_seen: now,
                            amounts: Vec::new(),
                            clean_reads: Vec::new(),
                            frames: 0,
                            credited: None,
                            confidence: event.confidence,
                        });
                        self.occurrences.len() - 1
                    }
                };
                let (mode, need, clean_similar, was_credited, conf_now, frames_now) = {
                    let occ = &mut self.occurrences[oi];
                    occ.last_seen = now;
                    occ.frames += 1;
                    counter_add(&mut occ.amounts, amount);
                    if event.closed {
                        counter_add(&mut occ.clean_reads, amount);
                    }
                    occ.confidence = occ.confidence.max(event.confidence);
                    let mode = Self::mode(&occ.amounts);
                    let need = Self::outlier_need_with_median(event.kind, mode, median_before);
                    let clean_similar = Self::clean_similar_count(occ, mode);
                    (mode, need, clean_similar, occ.credited, occ.confidence, occ.frames)
                };
                if need > 1 && clean_similar < need as u64 {
                    self.decisions.push(format!(
                        "outlier-hold {} +{} mode={} clean={}/{} fp={}",
                        event.kind, amount, mode, clean_similar, need, fingerprint
                    ));
                    continue;
                }
                match was_credited {
                    None => {
                        let strong = conf_now >= 0.6;
                        if !strong && frames_now < self.confirm_frames as u64 {
                            continue;
                        }
                        self.occurrences[oi].credited = Some(mode);
                        if let Some(history) = self.history.get_mut(event.kind) {
                            history.push_back(mode);
                            while history.len() > 20 {
                                history.pop_front();
                            }
                        }
                        self.decisions.push(format!(
                            "credit {} +{} fp={}",
                            event.kind, mode, fingerprint
                        ));
                        let mut ev = PickupEvent::new(event.kind, mode);
                        ev.name = event.name.clone();
                        ev.raw = event.raw.clone();
                        ev.confidence = event.confidence;
                        ev.closed = event.closed;
                        credited.push(ev);
                    }
                    Some(previous) if mode != previous => {
                        let delta = mode - previous;
                        if counter_get(&self.occurrences[oi].amounts, mode) >= 2 {
                            self.occurrences[oi].credited = Some(mode);
                            self.decisions.push(format!(
                                "adjust {} {:+} to +{} fp={}",
                                event.kind, delta, mode, fingerprint
                            ));
                            let mut ev = PickupEvent::new(event.kind, delta);
                            ev.name = event.name.clone();
                            ev.raw = event.raw.clone();
                            ev.confidence = event.confidence;
                            ev.closed = event.closed;
                            ev.is_adjustment = true;
                            credited.push(ev);
                        } else {
                            self.decisions.push(format!(
                                "duplicate {} +{} (mode wobble, credited +{}) fp={}",
                                event.kind, amount, previous, fingerprint
                            ));
                        }
                    }
                    Some(_) => {
                        self.decisions.push(format!(
                            "duplicate {} +{} fp={}",
                            event.kind, amount, fingerprint
                        ));
                    }
                }
            }
        }
        credited
    }
}

// ------------------------------------------------------------ MesoInventoryTracker

/// How the most recent tracker update resolved. The
/// engine's diagnostics note reads this so the note names
/// the path that actually accepted a reading — after the
/// Jan 1, 2027 phantom (below), a tiered acceptance could
/// no longer be misreported as a single exact sighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MesoAcceptKind {
    #[default]
    None,
    /// The read equals the confirmed balance.
    Unchanged,
    /// Exact-grade single-sighting confirmation.
    SingleExact,
    /// Ordinary repeat-sighting tiers.
    Tiered,
    /// The guarded suspect path: sustained repetition
    /// over time after a shop/trade re-baseline.
    Suspect,
}

/// Number of decimal digits in a non-negative amount.
pub fn digit_count(v: i64) -> usize {
    let mut n = 1usize;
    let mut x = v.max(0);
    while x >= 10 {
        x /= 10;
        n += 1;
    }
    n
}

/// The segmentation-miss signature: `candidate` is
/// exactly `confirmed` with one or more leading digits
/// stripped (447,335 read as 47,335). A real balance
/// essentially never loses exactly its leading digits
/// and keeps every trailing digit; a segmentation slip
/// does precisely that.
pub fn is_leading_digit_miss(candidate: i64, confirmed: i64) -> bool {
    if candidate <= 0 || candidate >= confirmed {
        return false;
    }
    let mut m = 10i64;
    while m <= confirmed {
        if confirmed % m == candidate {
            return true;
        }
        m *= 10;
    }
    false
}

/// A guarded suspect confirms only after this many
/// sightings spanning at least this much real time. Two
/// (or three) identical consecutive reads prove nothing:
/// a deterministic misread repeats identically, which is
/// exactly how the Jan 1, 2027 phantom got through the
/// tiers.
pub const SUSPECT_MIN_SIGHTINGS: u32 = 8;
pub const SUSPECT_MIN_SPAN_SECS: f64 = 20.0;
/// Reversal-pair window, shared by the tracker's
/// gained() guard and the ledger's re-baseline guard: a
/// drop and an (near-)equal return inside this window
/// are one event, not a spend plus a windfall.
pub const REVERSAL_WINDOW_SECS: f64 = 60.0;
/// The tracker applies its reversal guard only to drops
/// at least this large; smaller pairs are left to the
/// ledger's feed cross-check, which has the evidence to
/// arbitrate them.
pub const REVERSAL_MIN_MAGNITUDE: i64 = 10_000;

/// Inventory meso total acceptance (Python
/// `MesoInventoryTracker`): repeat tiers 2 / 3 / 8, excluded
/// shop-window reads re-baseline so a sale never credits.
/// Two Jan 1, 2027 meso-latency additions: exact-grade
/// reads confirm on a single ledger-consistent sighting
/// (`update_exact`), and any accepted drop moves the
/// baseline with it, so a spend never shows as negative
/// gain.
///
/// Phantom guard (Jan 1, 2027, v1.0.15 regression): an
/// exact-grade read of 47,335 against a confirmed 447,335
/// was refused by `update_exact`'s drop-size check — the
/// drop is over half, by construction: a stripped leading
/// digit always exceeds the remainder, so a miss always
/// drops more than half the balance. The hole was the
/// FALLBACK: the refused read delegated to the tiered
/// path, whose bar for a digit-length change is 3
/// sightings, and the finder — its segmentation dropping
/// the leading '4' — produced the identical wrong value
/// on every poll, so the tiers confirmed it within
/// seconds. The ledger then logged the -400,000 as a
/// spend and, when the true 447,335 returned 23 s later,
/// credited the +400,000 as a pickup. The guards:
/// - a leading-digit-miss candidate is refused outright
///   (never fast path, never tiers) while it remains a
///   miss of the confirmed balance; the single exception
///   is a pending shop/trade re-baseline, where a real
///   purchase can produce the pattern — and even then it
///   must sustain (SUSPECT_MIN_SIGHTINGS over
///   SUSPECT_MIN_SPAN_SECS) before it confirms;
/// - a bare digit-count drop (no miss signature) is
///   never single-sighting confirmable either; it takes
///   the tiered path;
/// - an accepted increase that reverses a recent large
///   accepted drop re-baselines instead of counting as
///   gain, so gained() cannot credit a phantom pair.
#[derive(Debug, Default, Clone)]
pub struct MesoInventoryTracker {
    pub baseline: Option<i64>,
    pub last: Option<i64>,
    pub readings: u64,
    pub excluded_reads: u64,
    pending: Option<i64>,
    pending_count: u32,
    rebaseline_pending: bool,
    suspect: Option<i64>,
    suspect_count: u32,
    suspect_since: f64,
    last_drop: Option<(i64, i64, f64)>,
    accept_kind: MesoAcceptKind,
}

impl MesoInventoryTracker {
    /// Net inventory gain since the baseline. Spends move
    /// the baseline (see `accept`), so this figure counts
    /// gains only and can never be dragged negative by a
    /// purchase — the Jan 1, 2027 live log sat at -14,831
    /// for the rest of a session after one 15,093 spend
    /// because the baseline never moved. The max(0) is the
    /// hard floor behind that rule.
    pub fn gained(&self) -> i64 {
        match (self.baseline, self.last) {
            (Some(b), Some(l)) => (l - b).max(0),
            _ => 0,
        }
    }

    pub fn reset(&mut self) {
        *self = MesoInventoryTracker::default();
    }

    /// The unconfirmed sighting currently collecting repeat
    /// sightings, if any: (value, sightings so far). The
    /// engine surfaces this in the poll diagnostics so a
    /// frozen balance says WHY it is frozen.
    pub fn confirmation_pending(&self) -> Option<(i64, u32)> {
        self.pending.map(|p| (p, self.pending_count))
    }

    /// The guarded suspect currently being refused, if
    /// any: (value, sightings so far, whether it carries
    /// the leading-digit-miss signature against the
    /// confirmed balance). The engine's note names the
    /// guard from this when it fires.
    pub fn suspect_pending(&self) -> Option<(i64, u32, bool)> {
        self.suspect.map(|v| {
            (
                v,
                self.suspect_count,
                self.last.map_or(false, |l| is_leading_digit_miss(v, l)),
            )
        })
    }

    /// How the most recent update call resolved.
    pub fn accept_kind(&self) -> MesoAcceptKind {
        self.accept_kind
    }

    fn clear_suspect(&mut self) {
        self.suspect = None;
        self.suspect_count = 0;
        self.suspect_since = 0.0;
    }

    fn record_suspect(&mut self, value: i64, now: f64) {
        // A guarded candidate supersedes any tiered
        // pending: the two never mix counts.
        self.pending = None;
        self.pending_count = 0;
        if self.suspect == Some(value) && now >= self.suspect_since {
            self.suspect_count += 1;
        } else {
            self.suspect = Some(value);
            self.suspect_count = 1;
            self.suspect_since = now;
        }
    }

    /// True when accepting `value` would complete a
    /// reversal pair: a recent (within
    /// REVERSAL_WINDOW_SECS) accepted drop of at least
    /// REVERSAL_MIN_MAGNITUDE that this increase restores
    /// to (near) the pre-drop balance.
    fn reversal_of_recent_drop(&self, value: i64, now: f64) -> bool {
        let Some((from, to, at)) = self.last_drop else {
            return false;
        };
        if self.last != Some(to) {
            return false;
        }
        let mag = from - to;
        if mag < REVERSAL_MIN_MAGNITUDE {
            return false;
        }
        if now < at || now - at > REVERSAL_WINDOW_SECS {
            return false;
        }
        let jump = value - to;
        jump * 10 >= mag * 9 && value <= from + mag / 4
    }

    /// Shared acceptance tail: baseline / re-baseline rules
    /// and the last-value latch.
    fn accept(&mut self, value: i64, now: f64) {
        self.pending = None;
        self.pending_count = 0;
        self.clear_suspect();
        if self.baseline.is_none() {
            self.baseline = Some(value);
            self.last_drop = None;
        } else if let Some(last) = self.last {
            // A spend (any accepted drop), a post-shop
            // re-baseline, or the return half of a reversal
            // pair: the baseline moves WITH the balance by
            // the same delta, so the change never enters
            // gained() in either direction — a purchase is
            // not negative gain, shop proceeds are not
            // pickups, and a phantom drop-and-return is a
            // wash, not a windfall.
            let reversal =
                value > last && self.reversal_of_recent_drop(value, now);
            if self.rebaseline_pending || value < last || reversal {
                let base = self.baseline.unwrap();
                self.baseline = Some(base + value - last);
            }
            if value < last {
                self.last_drop = Some((last, value, now));
            } else {
                self.last_drop = None;
            }
        }
        self.rebaseline_pending = false;
        self.last = Some(value);
        self.readings += 1;
    }

    /// The phantom guard, consulted by both update paths
    /// before any confirmation logic. Returns Some(result)
    /// when the guard decides the read's fate, None when
    /// the read is unguarded and the caller's normal path
    /// applies.
    fn route_guarded(&mut self, value: i64, now: f64) -> Option<bool> {
        let last = self.last?;
        let miss = is_leading_digit_miss(value, last);
        if !miss && digit_count(value) >= digit_count(last) {
            return None;
        }
        if miss && !self.rebaseline_pending {
            // Full stop: refused however often it repeats.
            // Recorded only so the diagnostics can name
            // the guard.
            self.record_suspect(value, now);
            return Some(false);
        }
        if !miss {
            // A bare digit-count drop: never confirmable
            // here, but the ordinary tiers (which raise
            // their bar when the digit length changes)
            // remain its path.
            return None;
        }
        // Miss signature WITH a shop/trade re-baseline
        // pending: the one context where the pattern can
        // be real. It must sustain — many sightings
        // spanning real time, not identical consecutive
        // reads.
        self.record_suspect(value, now);
        if self.suspect_count >= SUSPECT_MIN_SIGHTINGS
            && now - self.suspect_since >= SUSPECT_MIN_SPAN_SECS
        {
            self.accept(value, now);
            self.accept_kind = MesoAcceptKind::Suspect;
            return Some(true);
        }
        Some(false)
    }

    pub fn update(&mut self, value: Option<i64>, excluded: bool, now: f64) -> bool {
        self.accept_kind = MesoAcceptKind::None;
        if excluded {
            self.excluded_reads += 1;
            self.pending = None;
            self.pending_count = 0;
            self.rebaseline_pending = true;
            return false;
        }
        let Some(value) = value else { return false };
        let value = value.clamp(0, 2_147_483_647);
        if value == self.last.unwrap_or(i64::MIN) && self.last.is_some() {
            self.pending = None;
            self.pending_count = 0;
            self.rebaseline_pending = false;
            self.clear_suspect();
            self.accept_kind = MesoAcceptKind::Unchanged;
            return true;
        }
        if let Some(result) = self.route_guarded(value, now) {
            return result;
        }
        if self.pending == Some(value) {
            self.pending_count += 1;
        } else {
            self.pending = Some(value);
            self.pending_count = 1;
        }
        let mut needed = 2u32;
        if let Some(last) = self.last {
            if last > 0 {
                let ratio = (value.max(1) as f64) / (last.max(1) as f64);
                if ratio >= 10.0 || ratio <= 0.1 {
                    needed = 8;
                } else if (value - last).abs() > 10_000_000
                    || value.to_string().len() != last.to_string().len()
                {
                    needed = 3;
                }
            }
        }
        if self.pending_count < needed {
            return false;
        }
        self.accept(value, now);
        self.accept_kind = MesoAcceptKind::Tiered;
        true
    }

    /// Single-sighting confirmation for an EXACT-GRADE
    /// finder read (mesopanel's grade: white-box panel
    /// check passed, thousands-grouping grammar valid,
    /// per-digit evidence strong). The grade replaces the
    /// second recogniser; ledger consistency replaces the
    /// repeat sighting:
    /// - no confirmed balance yet: the read is the baseline;
    /// - an increase: creditable as-is (gains are what the
    ///   ledger reconciles against the feed);
    /// - a decrease: a spend, confirmed at once when the
    ///   drop is at most half the confirmed balance — the
    ///   plausible-spend bound.
    /// Anything failing the consistency check falls back to
    /// the ordinary `update` tiers — EXCEPT the guarded
    /// shapes (see the struct docs): a leading-digit-miss
    /// candidate never reaches the tiers mid-grind, and a
    /// bare digit-count drop is never single-sighting
    /// confirmable, whatever its per-digit scores. (The
    /// grade measures the digits the finder FOUND; it says
    /// nothing about a digit it missed.)
    pub fn update_exact(&mut self, value: Option<i64>, excluded: bool, now: f64) -> bool {
        if excluded {
            return self.update(None, true, now);
        }
        let Some(value) = value else { return false };
        let value = value.clamp(0, 2_147_483_647);
        self.accept_kind = MesoAcceptKind::None;
        if value == self.last.unwrap_or(i64::MIN) && self.last.is_some() {
            // Same fast path as update(): already the
            // confirmed balance.
            self.pending = None;
            self.pending_count = 0;
            self.rebaseline_pending = false;
            self.clear_suspect();
            self.accept_kind = MesoAcceptKind::Unchanged;
            return true;
        }
        if let Some(last) = self.last {
            if is_leading_digit_miss(value, last)
                || digit_count(value) < digit_count(last)
            {
                // Guarded shapes take the guarded path:
                // refused, sustained, or tiered — never a
                // single sighting.
                return self.update(Some(value), false, now);
            }
        }
        let confirm_now = match self.last {
            None => true,
            Some(last) if value >= last => true,
            Some(last) => last - value <= last / 2,
        };
        if !confirm_now {
            return self.update(Some(value), false, now);
        }
        self.accept(value, now);
        self.accept_kind = MesoAcceptKind::SingleExact;
        true
    }
}

// ------------------------------------------------------------ MesoLedger

/// A reconciliation disagreement worth auditing: over one
/// anchor window the inventory delta and the feed sum were
/// both observed and did not agree. The displayed total
/// follows the inventory figure; the pair is logged to the
/// diagnostics file so accuracy is auditable, not asserted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MesoDiscrepancy {
    /// Inventory change across the window (may be negative
    /// when spending outweighs gains).
    pub delta: i64,
    /// Feed-credited mesos across the same window.
    pub feed: i64,
    /// True when the delta went negative (a spend window):
    /// the feed sum is the gains estimate there, because the
    /// delta is contaminated by the spending.
    pub spend_window: bool,
}

/// Outcome of one anchor reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchorOutcome {
    pub discrepancy: Option<MesoDiscrepancy>,
    /// Correction to add to the rolling rate window so rates
    /// track the committed total (feed credits already added
    /// their provisional amounts when they landed).
    pub rate_correction: i64,
}

/// Meso accounting by inventory delta with feed cross-check
/// (Bruno's design, Dec 31, 2026: "read the mesos from my
/// inventory and calculate the amount picked up from the
/// difference - or both to ensure accurate numbers").
///
/// Both sources run continuously:
/// - the red-box feed's full meso lines credit provisionally
///   the moment they are confirmed (PickupTotals::meso_total
///   is the feed series);
/// - every accepted inventory reading ANCHORS a window: the
///   inventory delta across the window is compared with the
///   feed sum across the same window, and the COMMITTED total
///   advances by the delta when it is non-negative (the delta
///   is the authority: it catches lines the feed missed and
///   refutes lines the feed garbled). When the delta is
///   negative, spending contaminates it, so the committed
///   total advances by the feed sum instead and the spend
///   itself is never counted. Either way the provisional feed
///   sum for the window is then superseded, so no gain is
///   ever counted twice, and any disagreement is returned for
///   the diagnostics log.
/// - the first accepted reading is a baseline: it credits
///   nothing itself; feed credits made before it stand (they
///   are committed as-is) because no delta can cover them.
/// - an excluded (shop/trade) reading moves the anchor
///   without crediting the balance delta: what changed
///   hands in a shop is not pickups. The window's feed sum
///   still stands (feed lines are pickups whenever they
///   printed); discarding it stepped the total backwards
///   over a shop spend, which the Jan 1, 2027 spend fix
///   removed.
///
/// Phantom guards (Jan 1, 2027, v1.0.15 regression): the
/// delta's authority is now bounded by feed plausibility.
/// A positive delta credits at once only up to the
/// window's feed sum plus FEED_CREDIT_MARGIN; the excess
/// is held until the higher balance sustains across
/// readings spanning HELD_SUSTAIN_SECS, and a fall back
/// below the jumped-to anchor cancels the hold. And a
/// spend-like drop followed within REVERSAL_WINDOW_SECS
/// by a (near-)equal restoring jump — the pair itself
/// feed-implausible on both legs — re-baselines instead
/// of crediting: the +400,000 "return" of a misread
/// balance is not a pickup. Small pairs never engage
/// either guard; the ordinary delta rule arbitrates
/// them, feed-checked as always.
///
/// Gap rule (decided here, stated in the 1.0.8 report): there
/// is NO special baseline reset when the inventory becomes
/// readable again after an unreadable gap. The same
/// reconciliation covers the gap window: the delta across
/// the gap is authoritative for it, the feed sum across the
/// gap is the cross-check, and each gain is credited exactly
/// once. A reset would throw away gains the delta proves;
/// crediting both would double-count the ones the feed saw.
/// A positive inventory delta is credited immediately
/// only up to the window's feed sum plus this margin for
/// feed misses; any excess is held until the higher
/// balance sustains (see HeldCredit). Per-window genuine
/// gains beyond the feed are small — feed lines are tens
/// of mesos and anchors land seconds apart — while a
/// phantom jump is enormous by comparison (the Jan 1,
/// 2027 incident: delta 400,000 against a feed total of
/// 168 for the whole session).
pub const FEED_CREDIT_MARGIN: i64 = 2_500;
/// A held excess reconciles once the jumped-to balance
/// has sustained at or above its anchor across readings
/// spanning at least this long.
pub const HELD_SUSTAIN_SECS: f64 = 5.0;

/// The un-credited excess of an inventory jump that
/// outran feed plausibility. It reconciles when the
/// higher balance sustains across readings spanning
/// HELD_SUSTAIN_SECS, and is cancelled first if the
/// balance falls back below the jumped-to anchor (the
/// reversal shape: the jump never happened).
#[derive(Debug, Clone, Copy)]
struct HeldCredit {
    amount: i64,
    anchor_value: i64,
    since: f64,
}

/// A spend-like anchor drop on watch for its mirror: if
/// a (near-)equal increase lands within
/// REVERSAL_WINDOW_SECS and restores (near) the pre-drop
/// balance, the pair re-baselines instead of crediting —
/// provided the pair is itself feed-implausible (a drop
/// far larger than anything the feed can account for,
/// mirrored by a jump the window's feed cannot cover).
/// Small pairs never engage the watch's effect: the
/// ordinary delta rule arbitrates them, feed-checked.
#[derive(Debug, Clone, Copy)]
struct ReversalWatch {
    prev_anchor: i64,
    dropped_to: i64,
    magnitude: i64,
    feed_at_drop: i64,
    at: f64,
}

#[derive(Debug, Default, Clone)]
pub struct MesoLedger {
    committed: i64,
    anchor: Option<i64>,
    feed_at_anchor: i64,
    excluded_seen: u64,
    held: Option<HeldCredit>,
    reversal_watch: Option<ReversalWatch>,
}

impl MesoLedger {
    pub fn reset(&mut self) {
        *self = MesoLedger::default();
    }

    /// The displayed MESOS PICKED UP total: committed windows
    /// plus the current window's provisional feed credits.
    /// Held (un-sustained) excess is NOT included.
    pub fn total(&self, feed_total: i64) -> i64 {
        (self.committed + (feed_total - self.feed_at_anchor)).max(0)
    }

    pub fn committed(&self) -> i64 {
        self.committed
    }

    /// Reconcile one anchor event: the inventory tracker's
    /// accepted amount is `new_last` (or was first set).
    /// `feed_total` is the feed series total right now;
    /// `excluded_reads` is the tracker's excluded-read count
    /// (a rise since the last anchor means a shop/trade window
    /// intervened and this anchor is a re-baseline). The
    /// engine calls this on EVERY accepted reading, not only
    /// on changes, so a held credit can reconcile the moment
    /// its sustain window elapses; unchanged anchors return
    /// early after that check.
    pub fn on_anchor(
        &mut self,
        new_last: i64,
        feed_total: i64,
        excluded_reads: u64,
        now: f64,
    ) -> AnchorOutcome {
        let mut outcome = AnchorOutcome { discrepancy: None, rate_correction: 0 };
        // Held-credit release: the jumped-to balance has
        // sustained at or above its anchor across readings
        // spanning HELD_SUSTAIN_SECS. A reversal cancels
        // the hold first (below), so a release here means
        // the higher balance is real.
        if let Some(held) = self.held {
            if self.anchor == Some(held.anchor_value)
                && new_last >= held.anchor_value
                && now - held.since >= HELD_SUSTAIN_SECS
            {
                self.committed += held.amount;
                outcome.rate_correction += held.amount;
                self.held = None;
            }
        }
        match self.anchor {
            None => {
                // Baseline: pre-baseline feed credits stand
                // (no delta can cover them); the window for
                // future deltas starts here.
                let pre = (feed_total - self.feed_at_anchor).max(0);
                self.committed += pre;
                self.anchor = Some(new_last);
                self.feed_at_anchor = feed_total;
                self.excluded_seen = excluded_reads;
                outcome
            }
            Some(prev) => {
                if new_last == prev && excluded_reads <= self.excluded_seen {
                    return outcome;
                }
                let feed_window = feed_total - self.feed_at_anchor;
                let rebaselined = excluded_reads > self.excluded_seen;
                self.anchor = Some(new_last);
                self.feed_at_anchor = feed_total;
                self.excluded_seen = excluded_reads;
                if rebaselined {
                    // Shop/trade window: the balance delta
                    // across it is contaminated by what
                    // changed hands, so the delta itself is
                    // never credited — but the window's FEED
                    // credits are genuine pickups (feed lines
                    // print for pickups, never for shop
                    // transactions), and discarding them
                    // dragged the displayed total backwards
                    // over a shop spend (Jan 1, 2027 live:
                    // picked up stepped 1,559 -> 875 when the
                    // post-shop reading landed). The window
                    // is reconciled like a spend window: the
                    // feed sum stands, the balance re-anchors,
                    // and the total never steps down here.
                    // Any held excess or reversal watch also
                    // dies here: the balance moved through a
                    // shop, so neither sustain story survives.
                    self.held = None;
                    self.reversal_watch = None;
                    self.committed += feed_window.max(0);
                    return AnchorOutcome {
                        discrepancy: None,
                        rate_correction: outcome.rate_correction,
                    };
                }
                // A fall below the held anchor cancels the
                // held excess before anything else: the
                // jump it belonged to did not sustain.
                if let Some(held) = self.held {
                    if new_last < held.anchor_value {
                        self.held = None;
                    }
                }
                let delta = new_last - prev;
                if delta > 0 {
                    if let Some(watch) = self.reversal_watch {
                        let jump = new_last - watch.dropped_to;
                        let engages = now >= watch.at
                            && now - watch.at <= REVERSAL_WINDOW_SECS
                            && watch.magnitude
                                > watch.feed_at_drop + FEED_CREDIT_MARGIN
                            && jump > feed_window + FEED_CREDIT_MARGIN
                            && jump * 10 >= watch.magnitude * 9
                            && new_last <= watch.prev_anchor + watch.magnitude / 4;
                        // The watch resolves with this
                        // increase either way: engaged, it
                        // re-baselines; not engaged, the pair
                        // was ordinary and the delta rule
                        // below arbitrates.
                        self.reversal_watch = None;
                        if engages {
                            self.committed += feed_window.max(0);
                            return AnchorOutcome {
                                discrepancy: Some(MesoDiscrepancy {
                                    delta,
                                    feed: feed_window,
                                    spend_window: true,
                                }),
                                rate_correction: outcome.rate_correction,
                            };
                        }
                    }
                }
                if delta < 0 {
                    self.reversal_watch = Some(ReversalWatch {
                        prev_anchor: prev,
                        dropped_to: new_last,
                        magnitude: -delta,
                        feed_at_drop: feed_total,
                        at: now,
                    });
                }
                let discrepancy = if delta != feed_window {
                    Some(MesoDiscrepancy {
                        delta,
                        feed: feed_window,
                        spend_window: delta < 0,
                    })
                } else {
                    None
                };
                if delta >= 0 {
                    // Feed-plausibility cap: the delta is
                    // the authority, but only the part of
                    // it the feed can nearly account for
                    // credits at once. The excess is held
                    // until the higher balance sustains
                    // (top of this function); a reversal
                    // cancels it first.
                    let credit_now =
                        delta.min(feed_window.max(0) + FEED_CREDIT_MARGIN);
                    let excess = delta - credit_now;
                    if excess > 0 {
                        let amount = match self.held {
                            Some(h) => h.amount + excess,
                            None => excess,
                        };
                        self.held = Some(HeldCredit {
                            amount,
                            anchor_value: new_last,
                            since: now,
                        });
                    }
                    self.committed += credit_now;
                    AnchorOutcome {
                        discrepancy,
                        rate_correction: outcome.rate_correction
                            + credit_now
                            - feed_window,
                    }
                } else {
                    // Spend window: the feed sum is the gains
                    // estimate; the spend never counts.
                    self.committed += feed_window.max(0);
                    AnchorOutcome {
                        discrepancy,
                        rate_correction: outcome.rate_correction,
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> KnownItems {
        KnownItems::new(&[
            "Orange Mushroom Cap".to_string(),
            "Green Mushroom Cap".to_string(),
        ])
    }

    #[test]
    fn headline_lines_parse() {
        let k = known();
        let ev = parse_pickup_line(&k, "You received EXP (+12)").unwrap();
        assert_eq!((ev.kind, ev.amount), ("exp", 12));
        let ev = parse_pickup_line(&k, "You have gained mesos (+29)").unwrap();
        assert_eq!((ev.kind, ev.amount), ("meso", 29));
        let ev = parse_pickup_line(&k, "Red Potion earned. (Use)").unwrap();
        assert_eq!((ev.kind, ev.amount, ev.name.as_str()), ("item", 1, "Red Potion"));
        let ev = parse_pickup_line(&k, "Tree Branch x1 earned. (Etc)").unwrap();
        assert_eq!((ev.kind, ev.amount, ev.name.as_str()), ("item", 1, "Tree Branch"));
        assert!(parse_pickup_line(&k, "PlayerOne: selling mesos (+50)").is_none());
    }

    #[test]
    fn garble_lines_parse() {
        let k = known();
        // Live-log garbles from Dec 26, 2026.
        let ev = parse_pickup_line(&k, "You have gained mesogh+24)").unwrap();
        assert_eq!((ev.kind, ev.amount), ("meso", 24));
        let ev = parse_pickup_line(&k, "Leatx1 earned. (Etc)").unwrap();
        assert_eq!((ev.kind, ev.name.as_str()), ("item", "Leaf"));
        let ev = parse_pickup_line(&k, "Squishy Lignin! earned! (Etc)").unwrap();
        assert_eq!((ev.kind, ev.name.as_str()), ("item", "Squishy Liquid"));
    }

    #[test]
    fn world_art_garble_credits_nothing() {
        // Bruno's Dec 31, 2026 negative fixture: the old
        // pickup region covered game world + the quickslot
        // bar, and its OCR garble (player names, potion
        // counts, fragments like "£435)", "x3", "21)") was
        // mined into phantom meso credits (+2 ticking up
        // while he collected nothing). None of these lines
        // may produce a meso event, and the line tracker fed
        // the full garble text must credit zero.
        let k = known();
        for line in [
            "() Synergy® & £435) NoFlutfGivent J",
            "x3",
            "21)",
            "ha oP an",
            "inma,",
            "Cieew \"S",
            "gained (+2)",
            "you have gained (+2)",
            "have gained mesos",
            "NoFluffGiven x2",
            "25 48",
        ] {
            let ev = parse_pickup_line(&k, line);
            assert!(
                ev.as_ref().map_or(true, |e| e.kind != "meso"),
                "fragment {line:?} produced {ev:?}"
            );
        }
        // Fragment-shaped meso reads (a meso token plus a
        // "+N" scrap, no gained-mesos sentence) may still
        // parse as events, but capped below the strong-line
        // threshold: a single sighting must never credit.
        for line in ["mesos (+2)", "xPew mesos (+2)", "amesos (+2)"] {
            let ev = parse_pickup_line(&k, line).expect("capped fragment event");
            assert_eq!(ev.kind, "meso");
            assert!(ev.confidence <= 0.5, "{line:?} not capped: {ev:?}");
            let mut tracker = FrameLineTracker::default();
            let credited = tracker.update(&[ev], Some(50.0), false);
            assert!(credited.is_empty(), "fragment {line:?} credited on first sight");
        }
        let raw = "\"4\na\na) le\nwe\"\nfs\nCieew \"S\n4) aS\nAf\ninma,\ni=\n{ A i]\n() Synergy® & £435) NoFlutfGivent J\nha oP an\nee\nAS\nx3\n21)\nLO\n";
        let events = parse_pickup_text(&k, raw);
        assert!(events.iter().all(|e| e.kind != "meso"), "{events:?}");
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        for i in 0..6 {
            for ev in tracker.update(&events, Some(100.0 + i as f64 * 0.3), false) {
                totals.apply(&ev);
            }
        }
        assert_eq!(totals.meso_total, 0);
        // Repeated identical full lines still dedupe by line
        // identity: the same line re-read credits once.
        let line = parse_pickup_text(&k, "You have gained mesos (+24)");
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        for i in 0..4 {
            for ev in tracker.update(&line, Some(200.0 + i as f64 * 0.3), false) {
                totals.apply(&ev);
            }
        }
        assert_eq!(totals.meso_total, 24);
    }

    #[test]
    fn v049_replay_credits_195() {
        // Exact Python v0.4.9 suite replay of the live
        // Dec 26, 2026 23:22-23:23 evidence. Hand count:
        // 16 + (32+33) + 22 + 15 + (14+34+29) = 195.
        let k = known();
        let seq: Vec<(f64, &str)> = vec![
            (0.0, "You have gained mesos (+16)"),
            (0.7, "You have gained mesos (+16)"),
            (4.0, "You have gained mesos (+32)"),
            (4.7, "You have gained mesos (+32)\nYou have gained mesos (+33)"),
            (5.4, "You have gained mesos (+33)"),
            (6.1, "YOU have gained mesos (+334"),
            (6.8, "You have gained mesos (+33)"),
            (10.0, "You have gained mesos (+224"),
            (10.7, "You have gained mesos (+22)"),
            (14.0, "You have gained mesos (+15)"),
            (14.7, "You have gained mesos (+3)"),
            (15.4, "You have gained mesos (+15)"),
            (19.0, "You have gained mesos (+14)\nYou have gained mesos (+34)"),
            (19.7, "You have gained mesos (+14)\nYou have gained mesos (+34)\n\
                    You have gained mesos (+29)"),
            (20.4, "You have gained mesos (+29)"),
        ];
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        let mut credited = Vec::new();
        for (now, frame) in &seq {
            for ev in tracker.update(&parse_pickup_text(&k, frame), Some(*now), false) {
                totals.apply(&ev);
                credited.push(ev.amount);
            }
        }
        assert_eq!(credited, vec![16, 32, 33, 22, 15, 14, 34, 29]);
        assert_eq!(totals.meso_total, 195);
        assert!(tracker.decisions.iter().any(|d| d.contains("repair meso 334->33")));
        assert!(tracker.decisions.iter().any(|d| d.contains("duplicate")));
    }

    #[test]
    fn v049_wobble_outlier_and_dedupe() {
        let k = known();
        // Amount wobble settles by mode adjustment, not recount.
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        for (now, amt) in [(0.0, 32), (0.7, 33), (1.4, 33), (2.1, 33)] {
            let text = format!("You have gained mesos (+{amt})");
            for ev in tracker.update(&parse_pickup_text(&k, &text), Some(now), false) {
                totals.apply(&ev);
            }
        }
        assert_eq!(totals.meso_total, 33);
        // Outlier cap: huge clean amount needs 3 clean repeats.
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        for (now, amt) in [(0.0, 20), (4.0, 22), (8.0, 21),
                            (12.0, 900), (12.7, 900), (13.4, 900)] {
            let text = format!("You have gained mesos (+{amt})");
            for ev in tracker.update(&parse_pickup_text(&k, &text), Some(now), false) {
                totals.apply(&ev);
            }
        }
        assert_eq!(totals.meso_total, 20 + 22 + 21 + 900);
        // Item + EXP occurrences dedupe, then re-count after expiry.
        // (PickupTotals no longer counts items — the session
        // dropped drop tracking Jan 1, 2027 — so the item side
        // is asserted on the credited events themselves.)
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        let mut item_credits = 0u64;
        for now in [0.0, 0.7, 1.4] {
            for ev in tracker.update(
                &parse_pickup_text(&k, "Leaf x1 earned. (Etc)\nYou received EXP (+26)"),
                Some(now),
                false,
            ) {
                if ev.kind == "item" {
                    item_credits += 1;
                }
                totals.apply(&ev);
            }
        }
        assert_eq!(item_credits, 1);
        assert_eq!(totals.exp_events, 1);
        for ev in tracker.update(
            &parse_pickup_text(&k, "Leaf x1 earned. (Etc)\nYou received EXP (+26)"),
            Some(5.0),
            false,
        ) {
            if ev.kind == "item" {
                item_credits += 1;
            }
            totals.apply(&ev);
        }
        assert_eq!(item_credits, 2);
        assert_eq!(totals.exp_events, 2);
        // Amount digit repair + unclosed flag (Python asserts).
        let ev = parse_pickup_line(&k, "You have gained mesos (+3s)").unwrap();
        assert_eq!((ev.amount, ev.closed), (35, true));
        let ev = parse_pickup_line(&k, "YOU have gained mesos (+334").unwrap();
        assert_eq!((ev.amount, ev.closed), (334, false));
    }

    #[test]
    fn meso_only_parse_ignores_items_and_exp() {
        // The live feed paths parse meso lines only (Jan 1,
        // 2027 removal): item and EXP lines produce nothing,
        // and the meso events match parse_pickup_line's meso
        // branch exactly, full-line gate included.
        let k = KnownItems::new(&["Leaf".to_string()]);
        let line = "You have gained mesos (+24)";
        let full = parse_pickup_line(&k, line).unwrap();
        let meso = parse_meso_line(line).unwrap();
        assert_eq!((meso.kind, meso.amount, meso.confidence, meso.closed),
                   (full.kind, full.amount, full.confidence, full.closed));
        assert_eq!(parse_meso_line("Leaf x1 earned. (Etc)"), None);
        assert_eq!(parse_meso_line("You received EXP (+26)"), None);
        assert_eq!(parse_meso_line("You gained mesos and EXP (+24)"), None);
        // A fuzzy fragment stays capped below the strong-line
        // threshold until the same text proves it is a feed.
        let frag = parse_meso_line("mesos +19").unwrap();
        assert!(frag.confidence <= 0.5, "fragment uncapped: {}", frag.confidence);
        let events = parse_meso_feed_text(
            "Leaf x1 earned. (Etc)\nYou have gained mesos (+19)\nmesos +19",
        );
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.kind == "meso"));
        assert!(events.iter().all(|e| e.confidence > 0.5),
                "feed proof must restore the fragment: {events:?}");
    }

    #[test]
    fn inventory_tracker_tiers_and_rebaseline() {
        let mut t = MesoInventoryTracker::default();
        assert!(!t.update(Some(1000), false, 0.0));
        assert!(t.update(Some(1000), false, 0.0));
        assert_eq!(t.gained(), 0);
        assert!(!t.update(Some(1250), false, 0.0));
        assert!(t.update(Some(1250), false, 0.0));
        assert_eq!(t.gained(), 250);
        // Shop open: excluded read, then a sale drops the total;
        // the clean read re-baselines instead of going negative.
        assert!(!t.update(Some(900), true, 0.0));
        assert!(!t.update(Some(900), false, 0.0));
        // Digit count changed (1250 -> 900): the 3-read tier.
        assert!(!t.update(Some(900), false, 0.0));
        assert!(t.update(Some(900), false, 0.0));
        assert_eq!(t.gained(), 250);
        assert_eq!(t.last, Some(900));
    }

    #[test]
    fn inventory_tracker_spend_moves_baseline_on_plain_path() {
        // Bruno's spend through the ordinary tiered path
        // (no shop read in between): confirming the drop
        // moves the baseline with it, so gained() never
        // shows the spend as negative gain.
        let mut t = MesoInventoryTracker::default();
        assert!(!t.update(Some(455_999), false, 0.0));
        assert!(t.update(Some(455_999), false, 0.0));
        assert!(!t.update(Some(440_906), false, 0.0));
        assert!(t.update(Some(440_906), false, 0.0));
        assert_eq!(t.gained(), 0, "the -15,093 must not appear");
        assert!(!t.update(Some(442_003), false, 0.0));
        assert!(t.update(Some(442_003), false, 0.0));
        assert_eq!(t.gained(), 1_097);
    }

    #[test]
    fn inventory_tracker_exact_grade_single_sighting() {
        let mut t = MesoInventoryTracker::default();
        // Baseline on ONE exact sighting.
        assert!(t.update_exact(Some(455_999), false, 0.0));
        assert_eq!(t.last, Some(455_999));
        assert_eq!(t.gained(), 0);
        // An increase on one exact sighting.
        assert!(t.update_exact(Some(457_000), false, 0.0));
        assert_eq!(t.gained(), 1_001);
        // A plausible spend (drop <= half the balance) on
        // one exact sighting; the baseline moves with it and
        // gained() is untouched.
        assert!(t.update_exact(Some(441_907), false, 0.0));
        assert_eq!(t.last, Some(441_907));
        assert_eq!(t.gained(), 1_001);
        // An implausible drop (> half the balance: the lost-
        // leading-digit shape) is NOT single-sight confirmed;
        // it falls back to the tiered path...
        assert!(!t.update_exact(Some(100_000), false, 0.0));
        assert_eq!(t.last, Some(441_907));
        assert_eq!(t.confirmation_pending(), Some((100_000, 1)));
        // ...which still confirms it on the repeat sighting.
        assert!(t.update_exact(Some(100_000), false, 0.0));
        assert_eq!(t.last, Some(100_000));
        assert_eq!(t.gained(), 1_001, "gains survive every re-anchor");
    }

    #[test]
    fn meso_source_divergence() {
        assert_eq!(meso_source(1000, 700), (700, "inventory")); // 30% > 25%
        assert_eq!(meso_source(1000, 800), (1000, "pickup feed"));
        assert_eq!(meso_source(0, 500), (500, "inventory"));
        assert_eq!(meso_source(0, 0), (0, "none yet"));
    }

    #[test]
    fn token_gate_blocks_unrelated_snaps() {
        // Dec 31, 2026: a fuzzy snap without a shared
        // significant token must not credit. "Lemon" garble
        // must never become "Leaf"; the genuine items keep
        // matching through ordinary OCR noise, including the
        // feed's own truncation ("Orange Mushro...").
        let k = KnownItems::new(&["Lemon".to_string()]);
        let (name, conf) = k.canonical("Lemon");
        assert_eq!((name.as_str(), conf), ("Lemon", 1.0), "genuine item, exact");
        let (name, _) = k.canonical("Leat");
        assert_eq!(name, "Leaf", "real Dec 26 garble still resolves");
        let (name, _) = k.canonical("Orange Mushro");
        assert_eq!(name, "Orange Mushroom Cap", "truncated feed name resolves");
        let (name, _) = k.canonical("Red Potlon");
        assert_eq!(name, "Red Potion", "one-letter garble resolves");
        // The gate itself: unrelated words share no token,
        // genuine garble keeps at least one.
        assert!(!shares_significant_token("lemon", "Leaf"));
        assert!(!shares_significant_token("lemon", "Orange Mushroom Cap"));
        assert!(shares_significant_token("leat", "Leaf"));
        assert!(shares_significant_token("orange mushro", "Orange Mushroom Cap"));
        assert!(shares_significant_token("red potlon", "Red Potion"));
        assert!(shares_significant_token("squishy lignin", "Squishy Liquid"));
    }

    #[test]
    fn red_box_feed_lines_credit_once_with_jitter() {
        // Fixture built from the real red-box feed shapes
        // (Bruno's Dec 31, 2026 screenshot): the same physical
        // lines re-read across polls with per-poll OCR jitter
        // as the feed scrolls. Each line must credit exactly
        // once, under its true item name.
        let known = KnownItems::new(&[]);
        let mut tracker = FrameLineTracker::default();
        let mut totals = PickupTotals::default();
        // Item credits are counted off the credited events:
        // PickupTotals carries no item counter since the
        // session dropped drop tracking (Jan 1, 2027).
        let mut item_credits: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        let frames = [
            "Orange Mushroom Cap x1 earned. (Etc)\nYou have gained mesos (+19)",
            "Orange Mushroorn Cap x1 earned. (Etc)\nYou have gained mesos (+19)",
            "Orange Mushroom Cap x1 earned. (Etc)\nRed Potion x1 earned. (Use)\nYou have gained mesos (+19)",
            "Orange Mushroom Cap x1 earned. (Etc)\nRed Potlon x1 earned. (Use)\nYou have gained mesos (+19)",
        ];
        for (i, text) in frames.iter().enumerate() {
            let events = parse_pickup_text(&known, text);
            let credited = tracker.update(&events, Some(i as f64 * 0.7), false);
            for ev in &credited {
                if ev.kind == "item" {
                    *item_credits.entry(ev.name.clone()).or_insert(0) += ev.amount;
                }
                totals.apply(ev);
            }
        }
        assert_eq!(item_credits.get("Orange Mushroom Cap"), Some(&1));
        assert_eq!(item_credits.get("Red Potion"), Some(&1));
        assert_eq!(totals.meso_total, 19, "one physical meso line, one credit");
        assert!(!item_credits.contains_key("Leaf"));
        assert!(!item_credits.contains_key("Lemon"));
    }

    #[test]
    fn meso_ledger_bruno_sequence() {
        // Bruno's fixture: readings 2,026 -> 2,940 -> 2,900
        // (spend) -> 2,950 credit exactly 914 + 50 = 964,
        // the spend invisible. Feed silent throughout.
        let mut ledger = MesoLedger::default();
        let out = ledger.on_anchor(2026, 0, 0, 0.0);
        assert_eq!(out, AnchorOutcome { discrepancy: None, rate_correction: 0 });
        assert_eq!(ledger.total(0), 0, "first reading is a baseline");
        let out = ledger.on_anchor(2940, 0, 0, 0.0);
        assert_eq!(ledger.total(0), 914);
        assert_eq!(
            out.discrepancy,
            Some(MesoDiscrepancy { delta: 914, feed: 0, spend_window: false }),
            "feed missed what the delta caught: auditable disagreement",
        );
        assert_eq!(out.rate_correction, 914);
        let out = ledger.on_anchor(2900, 0, 0, 0.0);
        assert_eq!(ledger.total(0), 914, "spend re-baselines silently");
        assert_eq!(
            out.discrepancy,
            Some(MesoDiscrepancy { delta: -40, feed: 0, spend_window: true }),
        );
        let out = ledger.on_anchor(2950, 0, 0, 0.0);
        assert_eq!(ledger.total(0), 964);
        assert_eq!(out.discrepancy.unwrap().delta, 50);
    }

    #[test]
    fn meso_ledger_feed_and_delta_agree_credit_once() {
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(1000, 0, 0, 0.0);
        // Feed credits +19 provisionally; the display moves
        // before any new inventory reading lands.
        assert_eq!(ledger.total(19), 19);
        // The delta confirms the same 19: committed once, no
        // double count, no discrepancy, no rate correction.
        let out = ledger.on_anchor(1019, 19, 0, 0.0);
        assert_eq!(out, AnchorOutcome { discrepancy: None, rate_correction: 0 });
        assert_eq!(ledger.total(19), 19);
    }

    #[test]
    fn meso_ledger_delta_refutes_garbled_feed() {
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(1000, 0, 0, 0.0);
        // Feed saw a real +19 and garbled an extra +24.
        assert_eq!(ledger.total(43), 43, "provisional display follows the feed");
        let out = ledger.on_anchor(1019, 43, 0, 0.0);
        assert_eq!(
            out.discrepancy,
            Some(MesoDiscrepancy { delta: 19, feed: 43, spend_window: false }),
        );
        assert_eq!(out.rate_correction, 19 - 43);
        assert_eq!(ledger.total(43), 19, "display follows the inventory figure");
    }

    #[test]
    fn meso_ledger_gap_covered_by_feed_then_reconciled() {
        // Inventory unreadable for a stretch: the feed alone
        // covers the gap provisionally. On reacquisition the
        // SAME reconciliation runs over the gap window (the
        // decided gap rule: no baseline reset; the delta is
        // authoritative for the window, each gain once).
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(1000, 0, 0, 0.0);
        assert_eq!(ledger.total(30), 30, "feed covers the gap");
        let out = ledger.on_anchor(1080, 30, 0, 0.0);
        assert_eq!(
            out.discrepancy,
            Some(MesoDiscrepancy { delta: 80, feed: 30, spend_window: false }),
            "delta caught 50 the feed missed during the gap",
        );
        assert_eq!(ledger.total(30), 80, "credited once, by the delta");
    }

    #[test]
    fn meso_ledger_shop_window_rebaselines() {
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(1000, 0, 0, 0.0);
        // Sale in a shop: excluded read intervenes, the next
        // accepted reading is far higher but none of it is
        // pickups.
        let out = ledger.on_anchor(5000, 0, 1, 0.0);
        assert_eq!(out.discrepancy, None);
        assert_eq!(ledger.total(0), 0, "shop proceeds are not pickups");
        // Farming resumes from the new anchor.
        ledger.on_anchor(5025, 0, 1, 0.0);
        assert_eq!(ledger.total(0), 25);
    }

    #[test]
    fn meso_ledger_shop_window_keeps_feed_credits() {
        // Bruno's step-down, at ledger level: feed credits
        // 1,559 stand provisionally; a shop spend intervenes
        // (excluded read) and the post-shop anchor lands
        // BELOW the old one. The re-baseline used to discard
        // the feed window (1,559 -> 875 live); now the feed
        // sum stands and only the delta is set aside.
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(455_999, 0, 0, 0.0);
        assert_eq!(ledger.total(1_559), 1_559);
        let out = ledger.on_anchor(440_906, 1_559, 1, 0.0);
        assert_eq!(out.discrepancy, None);
        assert_eq!(out.rate_correction, 0);
        assert_eq!(ledger.total(1_559), 1_559, "no step down over a shop spend");
    }

    // ------------------------------------------------ phantom guards (Jan 1, 2027)

    #[test]
    fn leading_digit_miss_signature() {
        assert!(is_leading_digit_miss(47_335, 447_335));
        assert!(is_leading_digit_miss(7_335, 447_335));
        assert!(is_leading_digit_miss(335, 447_335));
        assert!(!is_leading_digit_miss(47_336, 447_335), "trailing digit differs");
        assert!(!is_leading_digit_miss(447_335, 447_335), "equal is not a miss");
        assert!(!is_leading_digit_miss(547_335, 447_335), "an increase is not a miss");
        assert!(!is_leading_digit_miss(0, 447_335));
        assert!(!is_leading_digit_miss(100_000, 441_907));
        assert_eq!(digit_count(0), 1);
        assert_eq!(digit_count(47_335), 5);
        assert_eq!(digit_count(447_335), 6);
    }

    #[test]
    fn phantom_miss_never_confirms_mid_grind() {
        // The v1.0.15 live incident at tracker level: the
        // confirmed balance is 447,335 and the finder starts
        // returning 47,335 (leading '4' dropped by
        // segmentation), exact-grade every time, repeating
        // identically poll after poll. The old code refused
        // the single sighting, then let the TIERS confirm
        // the identical misread within seconds. Now neither
        // path may confirm it, however long it repeats.
        let mut t = MesoInventoryTracker::default();
        assert!(t.update_exact(Some(447_335), false, 0.0));
        assert_eq!(t.accept_kind(), MesoAcceptKind::SingleExact);
        for i in 1..=30 {
            assert!(
                !t.update_exact(Some(47_335), false, i as f64 * 2.0),
                "exact path confirmed the miss at sighting {i}"
            );
            assert_eq!(t.last, Some(447_335));
        }
        assert_eq!(t.suspect_pending(), Some((47_335, 30, true)));
        assert_eq!(t.gained(), 0);
        // The plain tiered path refuses it too.
        let mut t2 = MesoInventoryTracker::default();
        assert!(!t2.update(Some(447_335), false, 0.0));
        assert!(t2.update(Some(447_335), false, 1.0));
        for i in 0..10 {
            assert!(!t2.update(Some(47_335), false, 2.0 + i as f64));
        }
        assert_eq!(t2.last, Some(447_335));
        assert_eq!(t2.suspect_pending().map(|s| s.2), Some(true));
    }

    #[test]
    fn phantom_miss_after_shop_must_sustain() {
        // The one context where the miss pattern can be
        // real: a shop purchase of exactly the stripped
        // amount, with an excluded read in between. Even
        // then it confirms only on sustained repetition
        // over real time — 8 sightings spanning 20 s — not
        // on identical consecutive reads.
        let mut t = MesoInventoryTracker::default();
        assert!(t.update_exact(Some(447_335), false, 0.0));
        assert!(!t.update(None, true, 1.0)); // shop window intervenes
        for i in 0..8 {
            let now = 100.0 + i as f64 * 2.0;
            assert!(
                !t.update_exact(Some(47_335), false, now),
                "sighting {} confirmed early",
                i + 1
            );
            assert_eq!(t.last, Some(447_335));
        }
        // 8 sightings but only 14 s spanned: still refused.
        // The 9th sighting, 21 s after the first, confirms.
        assert!(t.update_exact(Some(47_335), false, 121.0));
        assert_eq!(t.accept_kind(), MesoAcceptKind::Suspect);
        assert_eq!(t.last, Some(47_335));
        assert_eq!(t.gained(), 0, "the re-baseline is not negative gain");
    }

    #[test]
    fn digit_count_drop_takes_tiers_not_single_sighting() {
        // 100,000 -> 99,500 crosses a digit boundary but is
        // NOT the miss signature (100,000 stripped is 0).
        // An exact-grade read of it must not single-sight
        // confirm; the tiered path (digit-length tier: 3)
        // still can.
        let mut t = MesoInventoryTracker::default();
        assert!(t.update_exact(Some(100_000), false, 0.0));
        assert!(!t.update_exact(Some(99_500), false, 1.0));
        assert_eq!(t.last, Some(100_000));
        assert!(!t.update_exact(Some(99_500), false, 2.0));
        assert!(t.update_exact(Some(99_500), false, 3.0));
        assert_eq!(t.accept_kind(), MesoAcceptKind::Tiered);
        assert_eq!(t.last, Some(99_500));
    }

    #[test]
    fn gained_reversal_pair_is_a_wash() {
        // A large accepted drop and its (near-)equal return
        // inside a minute: the return re-baselines, so
        // gained() credits neither leg.
        let mut t = MesoInventoryTracker::default();
        assert!(t.update_exact(Some(447_335), false, 0.0));
        assert!(t.update_exact(Some(437_335), false, 10.0));
        assert_eq!(t.gained(), 0);
        assert!(t.update_exact(Some(447_335), false, 40.0));
        assert_eq!(t.gained(), 0, "the return of a recent drop is not a gain");
        // The same return an hour later is a genuine
        // re-gain and counts.
        let mut t2 = MesoInventoryTracker::default();
        assert!(t2.update_exact(Some(447_335), false, 0.0));
        assert!(t2.update_exact(Some(437_335), false, 10.0));
        assert!(t2.update_exact(Some(447_335), false, 3_600.0));
        assert_eq!(t2.gained(), 10_000);
    }

    #[test]
    fn meso_ledger_phantom_pair_rebaselines() {
        // The incident sequence at ledger level (the anchor
        // series the OLD tracker produced): 447,335
        // confirmed, feed total 168; a -400,000 "spend" to
        // 47,335; the true 447,335 back 23 s later. The
        // return must re-baseline, not credit: picked_up
        // stays at the feed-driven 168 throughout.
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(447_335, 168, 0, 0.0);
        assert_eq!(ledger.total(168), 168);
        let out = ledger.on_anchor(47_335, 168, 0, 20.0);
        assert_eq!(
            out.discrepancy,
            Some(MesoDiscrepancy { delta: -400_000, feed: 0, spend_window: true })
        );
        assert_eq!(ledger.total(168), 168, "a spend never counts");
        let out = ledger.on_anchor(447_335, 168, 0, 43.0);
        assert_eq!(ledger.total(168), 168, "the reversal is not a 400,000 pickup");
        assert_eq!(out.rate_correction, 0);
        assert_eq!(
            out.discrepancy,
            Some(MesoDiscrepancy { delta: 400_000, feed: 0, spend_window: true }),
            "the pair is audited as one spend-shaped event"
        );
    }

    #[test]
    fn meso_ledger_feed_implausible_jump_is_held_then_sustains() {
        // A +400,000 delta against a feed window of 168:
        // only feed + margin credits at once; the excess
        // waits for the higher balance to sustain.
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(100_000, 0, 0, 0.0);
        let out = ledger.on_anchor(500_000, 168, 0, 1.0);
        assert_eq!(out.rate_correction, FEED_CREDIT_MARGIN);
        assert_eq!(ledger.total(168), 168 + FEED_CREDIT_MARGIN);
        // Two seconds on: not yet sustained, still held.
        let out = ledger.on_anchor(500_000, 168, 0, 3.0);
        assert_eq!(out.rate_correction, 0);
        assert_eq!(ledger.total(168), 168 + FEED_CREDIT_MARGIN);
        // Six seconds on, balance still there: it reconciles.
        let out = ledger.on_anchor(500_000, 200, 0, 7.0);
        assert_eq!(out.rate_correction, 400_000 - (168 + FEED_CREDIT_MARGIN));
        assert_eq!(ledger.total(200), 400_000 + (200 - 168));
    }

    #[test]
    fn meso_ledger_held_credit_cancelled_by_reversal() {
        // The jump does not sustain: the balance falls back
        // below the jumped-to anchor, cancelling the held
        // excess for good.
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(100_000, 0, 0, 0.0);
        ledger.on_anchor(500_000, 168, 0, 1.0);
        assert_eq!(ledger.total(168), 168 + FEED_CREDIT_MARGIN);
        ledger.on_anchor(100_000, 168, 0, 3.0);
        assert_eq!(ledger.total(168), 168 + FEED_CREDIT_MARGIN);
        // Long past the sustain window, at the old balance:
        // nothing releases, ever.
        let out = ledger.on_anchor(100_000, 168, 0, 30.0);
        assert_eq!(out.rate_correction, 0);
        assert_eq!(ledger.total(168), 168 + FEED_CREDIT_MARGIN);
    }

    #[test]
    fn meso_ledger_reversal_watch_expires() {
        // The same pair shape, but the return lands two
        // minutes later: no re-baseline. The jump takes the
        // ordinary (capped) delta path instead.
        let mut ledger = MesoLedger::default();
        ledger.on_anchor(447_335, 168, 0, 0.0);
        ledger.on_anchor(47_335, 168, 0, 10.0);
        let out = ledger.on_anchor(447_335, 168, 0, 130.0);
        assert_eq!(ledger.total(168), 168 + FEED_CREDIT_MARGIN);
        assert_eq!(
            out.discrepancy.map(|d| d.spend_window),
            Some(false),
            "an expired pair is a gain-shaped delta, not a reversal"
        );
    }
}
