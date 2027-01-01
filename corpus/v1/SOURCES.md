# Sources for corpus v1

Every source file copied into `frames/` (converted to PNG; originals
never moved or modified), with its origin path. 14 corpus frames from
18 source files: 4 repo fixtures are byte-identical duplicates of
Dec 31 debug files and were copied only once.

| Corpus file | Origin path(s) | Notes |
| --- | --- | --- |
| `frames/debug-exp.png` | `~/workspace/user/files/exp.pgm`; also `crates/tracker-core/tests/fixtures/bruno-exp.pgm` | Byte-identical duplicates, md5 `6113532d214902784ab60d9c22450109`. Companion file `~/workspace/user/files/debug.json` was read for truth context but is not an image and was not copied. |
| `frames/debug-exp-search.png` | `~/workspace/user/files/exp_search.pgm`; also `crates/tracker-core/tests/fixtures/bruno-exp-search.pgm` | Byte-identical duplicates, md5 `7a8c47b8d1b48f2e19e4880f1672a185`. |
| `frames/debug-meso-search.png` | `~/workspace/user/files/meso.pgm`; also `crates/tracker-core/tests/fixtures/bruno-meso-search.pgm` | Byte-identical duplicates, md5 `f006e6ce6707d0ded4a30b6e0b89b395`. |
| `frames/debug-minimap.png` | `~/workspace/user/files/minimap.pgm` | Dec 31, 2026 debug snapshot set only; no repo-fixture copy. |
| `frames/debug-pickup-world.png` | `~/workspace/user/files/pickup.pgm`; also `crates/tracker-core/tests/fixtures/bruno-pickup-world.pgm` | Byte-identical duplicates, md5 `64d6ccf4f3e1b39423a6cc54052d845b`. |
| `frames/exp-status-crop.png` | `crates/tracker-core/tests/fixtures/exp-status-crop.rgba` | Raw RGBA, 220x55 per `fixtures/expected.json` and `proof_set.rs`. |
| `frames/status-strip-crop.png` | `crates/tracker-core/tests/fixtures/status-strip-crop.rgba` | Raw RGBA, 1300x60 per `fixtures/expected.json`. |
| `frames/anchor-window.png` | `crates/tracker-core/tests/fixtures/anchor-window.rgba` | Raw RGBA, 1600x1000 per `fixtures/expected.json`. Synthetic fixture. |
| `frames/anchor-clipped.png` | `crates/tracker-core/tests/fixtures/anchor-clipped.rgba` | Raw RGBA, 200x45 per `fixtures/expected.json`. |
| `frames/meso-window.png` | `crates/tracker-core/tests/fixtures/meso-window.rgba` | Raw RGBA, 640x300 per `fixtures/expected.json`. Synthetic fixture. |
| `frames/meso-strip.png` | `crates/tracker-core/tests/fixtures/meso-strip.rgba` | Raw RGBA, 640x100 per `fixtures/expected.json`. Synthetic fixture, cropped from meso-window by `scripts/make_phase5_fixtures.py`. |
| `frames/jan1-strip.png` | `crates/tracker-core/tests/fixtures/jan1-strip.rgba` | Raw RGBA, 1922x130 per `proof_set.rs` (`rgba_frame("jan1-strip.rgba", 1922, 130)`). |
| `frames/jan1-meso.png` | `crates/tracker-core/tests/fixtures/jan1-meso.rgba` | Raw RGBA, 340x70 per `proof_set.rs` (`rgba_frame("jan1-meso.rgba", 340, 70)`). |
| `frames/jan1-full-screenshot.png` | `~/workspace/user/media_library/image/image-b430875a.png` | Full game screenshot, 1922x1232, Jan 1, 2027. Already PNG; copied and re-saved as PNG. |

Truth sources (read, not copied as frames): `~/workspace/user/files/debug.json`,
`crates/tracker-core/tests/fixtures/expected.json`,
`crates/tracker-core/tests/proof_set.rs`,
`crates/tracker-core/tests/phase5_parity.rs`,
`scripts/make_phase5_fixtures.py`, and
`bench/proof-set-2027-01-01.md`.

Note: PNG conversions of the Dec 31 debug PGMs already existed beside
them in `~/workspace/user/files/` (`exp.png`, `exp_search.png`,
`meso.png`, `minimap.png`, `pickup.png`); the corpus frames were
converted from the `.pgm` originals, not taken from those conversions.
