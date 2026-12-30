#!/usr/bin/env python3
"""Phase 6 fixture generator: run the Python v0.9.31 tracker
source itself and record what its MonsterDetector, spot_rankings,
SessionHistory/chart_series and drop_value produce, so the Rust
and TypeScript ports can be tested against the original
implementation rather than against hand-computed values.

Extraction is by AST node (class/function/assignment source
segments), executed in a clean namespace with only stdlib
helpers present. Nothing from the Tk app runs.

Outputs:
  crates/tracker-core/tests/fixtures/phase6_expected.json
  tests/fixtures/phase6_expected.json (same file, for TS tests)
  frontend/public/data/npc-prices.json (NPC_DROP_PRICES + aliases,
    extracted verbatim for the Drops card port)
"""
import ast
import csv
import json
import pathlib

HERE = pathlib.Path(__file__).resolve().parent
PROTO = HERE.parent
PY_APP = pathlib.Path.home() / "workspace/maplestory-classic-tracker/app/MapleStoryClassicAutoTracker.py"
FIXTURE_DIR = PROTO / "bench/migration-fixture"

WANTED = {
    "EXP_MULTIPLIERS", "NPC_DROP_PRICES", "_PRICE_ALIASES",
    "Monster", "Detection", "MonsterDetector", "SessionHistory",
    "_normalize_name", "monster_for_drop", "_finite", "_clamp_finite",
    "per_hour", "spot_rankings", "chart_series", "drop_value",
    "load_session_rows", "SESSION_FIELDS",
}


def extract():
    src = PY_APP.read_text(encoding="utf-8")
    lines = src.splitlines()
    tree = ast.parse(src)
    segments = []
    for node in tree.body:
        names = set()
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
            names = {node.name}
        elif isinstance(node, ast.Assign):
            names = {t.id for t in node.targets if isinstance(t, ast.Name)}
        if names & WANTED:
            start = node.lineno
            for dec in getattr(node, "decorator_list", []):
                start = min(start, dec.lineno)
            segments.append("\n".join(lines[start - 1:node.end_lineno]))
    ns = {}
    header = (
        "import re, math\n"
        "from collections import Counter, deque\n"
        "from dataclasses import dataclass, field\n"
    )
    exec(header + "\n\n".join(segments), ns)
    missing = WANTED - set(ns)
    assert not missing, f"extraction missed: {missing}"
    return ns


def det_view(d):
    return {
        "state": d.state,
        "monster": d.monster.name if d.monster else None,
        "monsters": [[m.name, v] for m, v in d.monsters],
        "multiplier": d.multiplier,
        "effective_exp": d.effective_exp,
        "confidence": d.confidence,
        "votes": d.votes,
        "message": d.message,
    }


def main():
    ns = extract()
    Monster = ns["Monster"]
    MonsterDetector = ns["MonsterDetector"]

    monsters_raw = json.loads(
        (PROTO / "frontend/public/data/monsters.json").read_text())["monsters"]
    monsters = [
        Monster(name=m["name"], level=m["level"], exp=m["exp"],
                drops=tuple(m.get("drops", [])), boss=bool(m.get("boss")))
        for m in monsters_raw
    ]

    def run(ops, player_level=None):
        det = MonsterDetector(monsters, player_level=player_level)
        out = []
        for op in ops:
            kind = op[0]
            if kind == "exp":
                d = det.observe_exp_gain(op[1])
            elif kind == "item":
                d = det.observe_item(op[1])
            elif kind == "bar":
                d = det.observe_bar_delta(op[1])
            elif kind == "manual":
                d = det.set_manual(op[1], op[2])
            elif kind == "clear_manual":
                d = det.clear_manual()
            elif kind == "reset":
                det.reset()
                d = det.detection
            else:
                raise ValueError(kind)
            out.append(det_view(d))
        return out

    sequences = {
        # Plain single-monster detection: Slime 12 EXP x3 confirms.
        "slime_x3": run([["exp", 12], ["exp", 12], ["exp", 12]]),
        # Watching states before the confirm threshold.
        "green_mushroom_watch": run([["exp", 26], ["exp", 26]]),
        # Shared EXP value (26 = Green Mushroom 1x; also others at
        # multipliers): a Green Mushroom Cap drop breaks the tie.
        "tie_broken_by_drop": run(
            [["exp", 26], ["item", "Green Mushroom Cap"],
             ["exp", 26], ["exp", 26]]),
        # 52 = Green Mushroom at 2x vs higher-level 1x monsters;
        # player level 17 makes the 2x read win (Python comment case).
        "buff_2x_with_level": run(
            [["exp", 52], ["exp", 52], ["exp", 52]], player_level=17),
        # Unmatched value: party-split style EXP matches nothing.
        "unmatched": run([["exp", 7], ["exp", 7], ["exp", 7], ["exp", 7]]),
        # Mixed map: Slime 12 and Orange Mushroom 15 alternating.
        "mixed": run([["exp", 12], ["exp", 15], ["exp", 12],
                      ["exp", 15], ["exp", 12], ["exp", 15]]),
        # Bar deltas only (no feed lines): repeated identical
        # deltas become single kills (24 = Ribbon Pig? no: 24 has
        # no 1x monster; use 12 Slime via two deltas + confirmations).
        "bar_only": run([["bar", 12], ["bar", 12], ["bar", 12], ["bar", 24]]),
        # Bar delta cross-check on top of feed observations.
        "bar_confirms_feed": run(
            [["exp", 26], ["exp", 26], ["bar", 52], ["exp", 26]]),
        # Manual override wins over observations; clearing returns
        # to the evaluated verdict.
        "manual_override": run(
            [["exp", 12], ["manual", "Ribbon Pig", 19], ["exp", 26],
             ["clear_manual"], ["exp", 12], ["exp", 12]]),
        # Monster switch: window slides from Slime to Green Mushroom.
        "switch": run([["exp", 12]] * 3 + [["exp", 26]] * 6),
        # Drop with no EXP yet: unknown state carries the drop note.
        "drop_first": run([["item", "Squishy Liquid"]]),
        # Shared drop (Tree Branch is dropped by many): split votes
        # must not settle anything on their own.
        "shared_drop": run([["item", "Tree Branch"], ["exp", 10],
                            ["exp", 10], ["exp", 10]]),
    }

    # ---- sessions: Bruno's real rows through Python's rankings
    rows = list(csv.DictReader(open(FIXTURE_DIR / "sessions-auto.csv")))
    rankings = ns["spot_rankings"](rows, 6)
    rankings_all = ns["spot_rankings"](rows, 50)

    # ---- SessionHistory + chart_series
    hist = ns["SessionHistory"]()
    adds = []
    for active, ehr, mhr in [(10, 5000, 2000), (35, 6000, 2500),
                             (50, 6200, 2600), (80, 7000, 3000),
                             (200, 6500, 2800)]:
        adds.append(hist.add(active, ehr, mhr))
    samples = [list(s) for s in hist.samples]
    series_exp = ns["chart_series"](hist.samples, 1, 400, 110)
    series_meso = ns["chart_series"](hist.samples, 2, 400, 110)

    # ---- drop_value
    dv = ns["drop_value"]({"Snail Shell": 3, "Green Mushroom Cap": 2,
                           "Lupin Banana": 1, "Mystery Item": 5,
                           "Ribbon Pig's Head": 2})

    expected = {
        "detector_sequences": sequences,
        "spot_rankings_top6": rankings,
        "spot_rankings_all": rankings_all,
        "session_history": {"adds": adds, "samples": samples,
                            "series_exp": series_exp,
                            "series_meso": series_meso},
        "drop_value_sample": list(dv),
        "session_fields": ns["SESSION_FIELDS"],
        "fixture_rows": len(rows),
    }
    out = PROTO / "crates/tracker-core/tests/fixtures/phase6_expected.json"
    out.write_text(json.dumps(expected, indent=1))
    ts_out = PROTO / "tests/fixtures/phase6_expected.json"
    ts_out.parent.mkdir(parents=True, exist_ok=True)
    ts_out.write_text(json.dumps(expected, indent=1))

    npc = {"prices": ns["NPC_DROP_PRICES"], "aliases": ns["_PRICE_ALIASES"]}
    (PROTO / "frontend/public/data/npc-prices.json").write_text(
        json.dumps(npc, indent=1, sort_keys=True))
    print(f"wrote {out} ({len(sequences)} detector sequences, "
          f"{len(rankings)} top spots), npc prices {len(npc['prices'])}")


if __name__ == "__main__":
    main()
