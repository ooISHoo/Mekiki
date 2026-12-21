//! The scale search against the scale goldens.
//!
//! `crates/matching/tests/scale_golden.rs` pins what the matcher produces on
//! pre-resampled inputs. This file pins the two things built on top of it in
//! this crate:
//!
//! - the resampler (`mekiki_core::resample`) against the OpenCV-resized
//!   templates committed with the fixtures, with the manifests' tolerance;
//! - the multi-scale search (`Pattern::with_scales` + `search::find`), which
//!   must land on the scale and position the manifests recorded as the
//!   brute-force argmax over the candidate scales.
//!
//! Both manifests (`testdata/golden-scale`, `testdata/golden-dpi`) are used.
//! `argmax_is_truth` is not asserted; the search is required to agree with
//! the recorded argmax, which is the honest contract while a plain maximum
//! across scales is what it computes.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use mekiki_core::search::{self, Matcher, SearchParams};
use mekiki_core::{Error, Pattern, resample};
use mekiki_matching::{Image, MatchMethod, cpu};
use serde::Deserialize;

#[derive(Deserialize)]
struct Manifest {
    conventions: Conventions,
    tolerance: Tolerance,
    templates: HashMap<String, TemplateMeta>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Conventions {
    min_scaled_side: u32,
}

#[derive(Deserialize)]
struct Tolerance {
    peak_px: i64,
    resampler: ResamplerTolerance,
}

#[derive(Deserialize)]
struct ResamplerTolerance {
    mean_abs: f64,
    zmd_min: f64,
    peak_score_abs: f64,
}

#[derive(Deserialize)]
struct TemplateMeta {
    base_file: String,
    resized: HashMap<String, Resized>,
    /// Only the DPI set labels its templates (`text`, `icon`, `vector`, ...).
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Resized {
    file: String,
    scale: f64,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    scene: String,
    template: String,
    planted: Vec<[u32; 2]>,
    scaled: Scaled,
    table: BTreeMap<String, TableRow>,
    argmax: String,
    hits: HashMap<String, HitSet>,
}

#[derive(Deserialize)]
struct Scaled {
    below_min_size: bool,
}

#[derive(Deserialize)]
struct TableRow {
    max: f64,
    max_loc: [u32; 2],
    below_min_size: bool,
}

#[derive(Deserialize)]
struct HitSet {
    positions: Vec<[u32; 2]>,
    separable: bool,
}

const SETS: [&str; 2] = ["golden-scale", "golden-dpi"];

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("testdata")
}

fn load(name: &str) -> (PathBuf, Manifest) {
    let dir = testdata().join(name);
    let text = std::fs::read_to_string(dir.join("manifest.json")).unwrap_or_else(|e| {
        panic!("cannot read {name}/manifest.json: {e}; run the generators in tools/golden")
    });
    (dir, serde_json::from_str(&text).expect("manifest"))
}

fn image(dir: &Path, rel: &str) -> Image<'static> {
    let img = image::open(dir.join(rel))
        .unwrap_or_else(|e| panic!("cannot read {rel}: {e}"))
        .to_luma8();
    let (w, h) = img.dimensions();
    Image::from_luma8(img.as_raw(), w, h)
}

fn pattern(img: Image<'_>, name: &str) -> Pattern {
    let params = SearchParams::default();
    Pattern::from_image(img, name, 0.0, params.max_levels, params.min_level_size)
}

/// ZMD of two equally sized images: a 1x1 score map.
fn zmd(a: &Image<'_>, b: &Image<'_>) -> f64 {
    let map = cpu::match_template(a, b, MatchMethod::ZeroMeanDice).expect("same size");
    f64::from(map.data[0])
}

/// The Rust resampler against the OpenCV-resized templates on disk.
///
/// Not bit-identical (different filters), so the manifests carry a tolerance
/// for it. The worst case per set is printed so a change in filter shows up
/// as a number.
#[test]
fn resampler_agrees_with_opencv_within_tolerance() {
    for name in SETS {
        let (dir, manifest) = load(name);
        let tol = &manifest.tolerance.resampler;
        let mut worst_mean = 0.0f64;
        let mut worst_zmd = 1.0f64;
        let mut worst_label = String::new();
        let mut checked = 0;

        for (tname, meta) in &manifest.templates {
            let base = image(&dir, &meta.base_file);
            for (label, resized) in &meta.resized {
                if (resized.scale - 1.0).abs() < 1e-9 {
                    continue;
                }
                let want = image(&dir, &resized.file);
                let got = resample::resample(&base, resized.scale)
                    .unwrap_or_else(|| panic!("{tname}@{label}: resample returned nothing"));
                assert_eq!(
                    (got.width, got.height),
                    (want.width, want.height),
                    "{name}/{tname}@{label}: size"
                );
                let mean = got
                    .data
                    .iter()
                    .zip(want.data.iter())
                    .map(|(a, b)| f64::from((a - b).abs()))
                    .sum::<f64>()
                    / got.len() as f64;
                let similarity = zmd(&want, &got);
                if mean > worst_mean {
                    worst_mean = mean;
                    worst_label = format!("{tname}@{label}");
                }
                worst_zmd = worst_zmd.min(similarity);
                assert!(
                    mean <= tol.mean_abs,
                    "{name}/{tname}@{label}: mean abs diff {mean:.5} exceeds {:.5}",
                    tol.mean_abs
                );
                assert!(
                    similarity >= tol.zmd_min,
                    "{name}/{tname}@{label}: ZMD between resamplers {similarity:.4} below {:.4}",
                    tol.zmd_min
                );
                checked += 1;
            }
        }
        eprintln!(
            "{name}: {checked} resized templates, worst mean abs diff {worst_mean:.5} ({worst_label}), lowest ZMD {worst_zmd:.4}"
        );
        assert!(checked > 0);
    }
}

/// The candidate scales of a case that the search may use: every entry of
/// the table whose template is not below the minimum side.
fn candidate_scales(meta: &TemplateMeta, case: &Case) -> Vec<f64> {
    case.table
        .iter()
        .filter(|(_, row)| !row.below_min_size)
        .map(|(label, _)| meta.resized[label].scale)
        .collect()
}

fn label_of(meta: &TemplateMeta, scale: f32) -> String {
    meta.resized
        .iter()
        .find(|(_, r)| (r.scale as f32 - scale).abs() < 1e-5)
        .map(|(l, _)| l.clone())
        .unwrap_or_else(|| format!("{scale}"))
}

/// A single find over the candidate scales lands on the recorded argmax, at
/// the recorded position and score.
#[test]
fn scale_search_picks_the_recorded_argmax() {
    let mut matcher = Matcher::cpu();
    let params = SearchParams::default();

    for name in SETS {
        let (dir, manifest) = load(name);
        let tol = &manifest.tolerance;
        let mut checked = 0;

        for case in &manifest.cases {
            if case.scaled.below_min_size {
                continue;
            }
            let meta = &manifest.templates[&case.template];
            let scales = candidate_scales(meta, case);
            let base = image(&dir, &meta.base_file);
            let pat = pattern(base, &case.template)
                .with_scales(&scales)
                .unwrap_or_else(|e| panic!("{name}/{}: {e}", case.name));

            let hay = image(&dir, &case.scene);
            let levels = search::build_haystack_pyramid(&hay, pat.max_level());
            let hits = search::find(&mut matcher, &levels, &pat, &params, false);
            assert_eq!(hits.len(), 1, "{name}/{}: no hit at all", case.name);
            let hit = hits[0];

            let got = label_of(meta, hit.scale);
            let want = &case.table[&case.argmax];
            assert_eq!(
                got, case.argmax,
                "{name}/{}: picked scale {got} (score {:.4}) but the brute-force argmax is {} (score {:.4})",
                case.name, hit.score, case.argmax, want.max
            );
            assert!(
                (f64::from(hit.score) - want.max).abs() <= tol.resampler.peak_score_abs,
                "{name}/{}: score {:.4} differs from the recorded {:.4}",
                case.name,
                hit.score,
                want.max
            );
            let dx = (i64::from(hit.x) - i64::from(want.max_loc[0])).abs();
            let dy = (i64::from(hit.y) - i64::from(want.max_loc[1])).abs();
            // Text is out of scope for scaling (hinting drifts the letter
            // widths, see docs/maintenance/scale-matching-findings.md): a
            // long line has a flat ridge of near-equal scores along x, and a
            // resampler that differs from OpenCV by a thousandth moves the
            // argmax a few pixels along it. Scale and score are still held.
            let loose = meta.kind.as_deref() == Some("text");
            let allowed = if loose {
                hit.width as i64 / 4
            } else {
                tol.peak_px
            };
            assert!(
                dx <= allowed && dy <= tol.peak_px,
                "{name}/{}: hit at ({}, {}) but the recorded peak is at {:?}",
                case.name,
                hit.x,
                hit.y,
                want.max_loc
            );
            checked += 1;
        }
        eprintln!("{name}: {checked} cases agree with the recorded argmax");
        assert!(checked > 0);
    }
}

/// `find_all` over several scales returns each planted target once, at the
/// scale it was drawn at, and merges the overlapping hits other scales
/// produce for the same target.
#[test]
fn find_all_merges_hits_across_scales() {
    let mut matcher = Matcher::cpu();
    let params = SearchParams::default();
    let (dir, manifest) = load("golden-scale");
    let tol = manifest.tolerance.peak_px;

    // Five icons re-rendered at 1.5x; 1.25x and 1.75x also fire on them.
    let case = manifest
        .cases
        .iter()
        .find(|c| c.name == "repeated_150/icon32")
        .expect("repeated_150/icon32");
    let meta = &manifest.templates[&case.template];
    let floor = case.hits["150"].positions.len();
    assert_eq!(floor, 5);
    assert!(case.hits["150"].separable);
    let pat = pattern(image(&dir, &meta.base_file), "icon32")
        .with_scales(&[1.25, 1.5, 1.75])
        .unwrap()
        .similar(0.7);
    let hay = image(&dir, &case.scene);
    let levels = search::build_haystack_pyramid(&hay, pat.max_level());
    let hits = search::find(&mut matcher, &levels, &pat, &params, true);
    assert_eq!(hits.len(), 5, "{hits:?}");
    for hit in &hits {
        assert!((hit.scale - 1.5).abs() < 1e-5, "{hit:?}");
        assert!(
            case.planted.iter().any(|p| {
                (i64::from(hit.x) - i64::from(p[0])).abs() <= tol
                    && (i64::from(hit.y) - i64::from(p[1])).abs() <= tol
            }),
            "{hit:?} is not at a planted position {:?}",
            case.planted
        );
    }

    // The same icon at 1.0x and 2.0x in one scene: both come back, each
    // tagged with its scale and sized accordingly.
    let case = manifest
        .cases
        .iter()
        .find(|c| c.name == "mixed/icon16")
        .expect("mixed/icon16");
    let meta = &manifest.templates[&case.template];
    let pat = pattern(image(&dir, &meta.base_file), "icon16")
        .with_scales(&[1.0, 2.0])
        .unwrap()
        .similar(0.8);
    let hay = image(&dir, &case.scene);
    let levels = search::build_haystack_pyramid(&hay, pat.max_level());
    let mut hits = search::find(&mut matcher, &levels, &pat, &params, true);
    hits.sort_by(|a, b| a.scale.partial_cmp(&b.scale).unwrap());
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(
        (hits[0].scale, hits[0].width, hits[0].height),
        (1.0, 16, 16)
    );
    assert_eq!(
        (hits[1].scale, hits[1].width, hits[1].height),
        (2.0, 32, 32)
    );
    let small = case.hits["100"].positions[0];
    let big = case.hits["200"].positions[0];
    assert!((i64::from(hits[0].x) - i64::from(small[0])).abs() <= tol);
    assert!((i64::from(hits[1].x) - i64::from(big[0])).abs() <= tol);
    assert!((i64::from(hits[1].y) - i64::from(big[1])).abs() <= tol);
}

/// The rules of `with_scales`: ordering, deduplication, refusal.
#[test]
fn with_scales_orders_dedupes_and_refuses() {
    let (dir, manifest) = load("golden-scale");
    let min_side = manifest.conventions.min_scaled_side;
    let meta = &manifest.templates["icon16"];
    let pat = pattern(image(&dir, &meta.base_file), "icon16");

    assert_eq!(pat.scales(), vec![1.0]);
    assert_eq!(pat.describe(), "icon16");

    let p = pat.with_scales(&[2.0, 1.25, 1.0, 1.25]).unwrap();
    assert_eq!(p.scales(), vec![1.0, 1.25, 2.0]);
    assert_eq!(p.describe(), "icon16@[1, 1.25, 2]x");
    assert_eq!(p.width(), 16, "width stays the base width");
    assert_eq!(p.search_sets()[2].width(), 32);

    let p = pat.with_scales(&[1.5]).unwrap();
    assert_eq!(p.scales(), vec![1.5]);
    assert_eq!(p.describe(), "icon16@1.5x");
    assert_eq!(p.search_sets().len(), 1);

    // `[1.0]` is the default representation again.
    let p = pat.with_scales(&[1.0]).unwrap();
    assert_eq!(p.describe(), "icon16");
    assert_eq!(p.search_sets().len(), 1);

    // 16px * 0.5 = 8px < min side.
    for bad in [&[0.5][..], &[0.0], &[-1.0], &[f64::NAN], &[]] {
        match pat.with_scales(bad) {
            Err(Error::InvalidScale(msg)) => {
                if bad == [0.5] {
                    assert!(msg.contains(&format!("{min_side}px")), "{msg}");
                }
            }
            other => panic!(
                "{bad:?} should be refused, got {:?}",
                other.map(|p| p.scales())
            ),
        }
    }
}
