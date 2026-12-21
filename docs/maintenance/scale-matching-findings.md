# Scale Matching Findings

Measurements made in November 2026 before adding scale-tolerant image
matching. They decided what the first implementation targets and what it
deliberately leaves out. Everything here is reproducible from the committed
fixtures; rerun the generators when the numbers are questioned.

| Layer | Generator | Fixtures | Rust tests |
|---|---|---|---|
| Synthetic (OpenCV primitives re-rendered per scale) | `tools/golden/gen_scale_golden.py` | `testdata/golden-scale/` | `crates/matching/tests/scale_golden.rs` |
| Real rendering (GDI window drawn at 100 to 200%) | `crates/capture/examples/dpi_fixture.rs` then `tools/golden/gen_dpi_golden.py` | `testdata/golden-dpi/` | same file |
| OS OCR on the same window | `crates/ocr/examples/ocr_dpi_bench.rs` | reads `testdata/golden-dpi/captures/` | none (a measurement tool) |

The display scale of the development machine was never changed. The DPI
fixture draws into a memory bitmap with fonts sized for the target DPI and
icons extracted through the shell at the target size, which is what a
DPI-aware application does on a scaled monitor. Captures taken at a real
Windows scale setting can be dropped into `testdata/golden-dpi/captures/`
in the same PNG plus JSON format and become cases without code changes.

## What scaling does to the ZMD score

Scores below are the planted target's peak with the template resampled to
the true scale (`scaled.planted_peaks` in the manifests). The current
single-scale path is the `mismatch` entry.

### Content decides everything

- **Low-frequency content does not need scale search and does not prove
  it either.** A 64x24 filled button scores 0.91 at 2.0x with the unscaled
  1.0x template; a 48px textured patch 0.73. A larger rectangle is still a
  rectangle. "Far scales miss" is false for such templates.
- **Vector-drawn glyphs are the sweet spot.** Pen-drawn toolbar icons keep
  0.79 to 0.97 across 0.5x to 2.0x once resampled, in both directions.
- **Shell icons switch bitmaps, they do not scale.** Going up from a 16px
  capture, the folder and document icons sit at 0.50 to 0.67 and the plain
  maximum across candidate scales lands on the wrong scale in half the
  cases. The drive and printer icons, whose bitmaps happen to be scaled
  versions of each other, keep 0.91 to 0.96. Going down from 32px bitmaps
  works from 0.75x upward.
- **Small templates win on noise.** A 16px icon resampled to 13px (0.8x)
  scored 0.70 to 0.81 at unrelated places in 1.5x and 2.0x scenes, beating
  the true scale. A multi-scale search must not take a plain maximum across
  scales; the fixtures keep these cases (`argmax_is_truth = false`) as the
  regression guard.

### Text, and why it is out of scope

Resampled text matches poorly on real rendering even at the true scale, for
two separate reasons visible in `testdata/golden-dpi`:

1. **Hinted advance widths accumulate.** A 44-character Consolas line is
   616px wide when the 100% capture is scaled to 2.0x but 660px when drawn
   at 200%. The diff shows doubled letters growing toward the right; the
   score is 0.21 to 0.33 regardless of glyph shape. The Japanese UI font
   line keeps its width (298 vs 301px) and scores 0.58 to 0.74.
2. **Blur against crisp strokes.** Short labels such as 編集(E) align but the
   resampled template is blurred while the real rendering is hinted and
   ClearType-filtered; the stroke weight differs. 0.50 to 0.70.

Shrinking the screen instead of enlarging the template helps text a little
(both sides blurred: 0.639 to 0.763 on one menu label) and is a wash for
icons, so the first implementation resamples the template only.

Text through scaled image matching is therefore not pursued. Word-level
templates would fare better than line-level ones if it is ever revisited,
and the shrunk strategy should be the one tried first.

## The OS OCR engine, measured

`Windows.Media.Ocr`, Japanese engine (the only pack installed on the
development machine), eleven known strings, exact matches at native size:

| Display scale | Text height | Exact / 11 | Mean score |
|---|---|---|---|
| 100% | 12px | 1 | 0.68 |
| 125% | 15px | 5 | 0.84 |
| 150% | 18px | 7 | 0.97 |
| 175% | 21px | 9 | 0.96 |
| 200% | 24px | 10 | 0.99 |

At 12px, "OK" is not detected at all and 編集 reads as 編第. From 18px up the
remaining errors are ones `mekiki_ocr::normalize` already absorbs (spaces,
width, ー versus -) plus a stable 0/e/9 confusion in Latin digits with the
Japanese engine. Recognition takes 20 to 70 ms.

Pre-scaling the image before OCR is a trade, not a fix: 1.5x with Lanczos or
Catmull-Rom lifts 100% to 5 or 6 exact and 125% to 8, but at 150% and above
it adds errors (a bordered edit box reads as 「, "(V)" as Ⅳ) and 2x is worse
than 1.5x everywhere. The engine's comfortable range is roughly 18 to 24px
line height. An OCR improvement should scale adaptively toward that range,
never by a fixed factor, and could use the `en-US` engine for Latin text
where the pack exists (untested here).

## Decisions taken from this

- Scale support targets icons and drawn glyphs; `.scale()` is opt-in and
  the single-scale path stays the default and byte-identical.
- Templates whose resampled short side falls below 12px are refused rather
  than searched.
- Text keeps going through `ocr:` and `ui:`; the script guide's order
  (`ui:`, then `ocr:`, then an image) stands.
- The golden manifests record `mismatch`, `found` and `argmax_is_truth` as
  measurements. Tests pin that the matcher reproduces them; they do not
  assert that the current path fails or that the true scale wins.
