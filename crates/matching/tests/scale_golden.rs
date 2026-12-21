//! Golden tests for matching across a change of scale.
//!
//! `golden.rs` pins the ZMD score of a template against a scene of the
//! **same** scale. This file pins what the matcher produces when the target on
//! screen is larger or smaller than the template was captured at, which is the
//! situation a DPI change, a remote desktop session or a zoomed application
//! puts us in.
//!
//! Two fixture sets share one manifest shape and are both checked by every
//! test here:
//!
//! - `testdata/golden-scale/` from `tools/golden/gen_scale_golden.py`: OpenCV
//!   primitives re-rendered at each scale. Pins the search contract.
//! - `testdata/golden-dpi/` from `tools/golden/gen_dpi_golden.py` over the
//!   output of `crates/capture/examples/dpi_fixture.rs`: a window drawn by GDI
//!   at each display scale, with hinted ClearType text and shell icons picked
//!   per size. The real-rendering evidence the synthetic layer cannot give.
//!
//! Every case carries:
//!
//! - `scaled`: the template resampled to the scene's scale, matched as-is. The
//!   matcher itself is unchanged, so this is checked with the same tolerance as
//!   the ordinary goldens.
//! - `shrunk`: for an enlarged scene, the scene shrunk back to the template's
//!   scale instead. The "resample towards the smaller side" strategy.
//! - `mismatch`: the 1.0x template against the scaled scene — what the current
//!   search path sees. **A measurement, not a requirement**: low-frequency
//!   content (a filled button) still scores 0.9 at 2.0x, a 16px icon does not.
//! - `table`: the peak at every candidate scale, and which one wins. Also a
//!   measurement: a 13px template can beat the true scale on noise alone.
//! - `hits`: where NMS must land at the true scale, when that is separable.
//!
//! None of this needs the multi-scale search to exist. Everything here runs
//! through the existing single-scale matcher on pre-resampled inputs, so the
//! tests pass today and keep passing while the search is built on top. The
//! search's own contract (which scale it picks, how it dedupes across scales)
//! gets its tests in `mekiki-core` against the same manifests.
//!
//! Where there is no GPU, the GPU half is skipped. On CI jobs that do have a
//! GPU, set `MEKIKI_REQUIRE_GPU=1` so that a skip fails the run.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use mekiki_matching::{
    Image, MatchMethod, NmsOptions, TemplateMatcher, cpu, cpu_fast::FastCpuMatcher, find_extremes,
    find_matches,
};
use serde::Deserialize;

// ---------------------------------------------------------------------------
// manifest
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct Manifest {
    opencv_version: String,
    conventions: Conventions,
    scales: Vec<f64>,
    tolerance: Tolerance,
    templates: HashMap<String, TemplateMeta>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Conventions {
    round: String,
    min_scaled_side: u32,
    default_threshold: f64,
}

#[derive(Deserialize)]
struct Tolerance {
    zmd_abs: f64,
    zmd_gpu_abs: f64,
    zmd_gpu_vs_cpu_abs: f64,
    peak_px: i64,
    table_abs: f64,
}

#[derive(Deserialize)]
struct TemplateMeta {
    size: [u32; 2],
    base_file: String,
    resized: HashMap<String, Resized>,
}

#[derive(Deserialize)]
struct Resized {
    file: String,
    size: [u32; 2],
    scale: f64,
    below_min_size: bool,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    scale: f64,
    scene: String,
    template: String,
    planted: Vec<[u32; 2]>,
    scaled: MapExpectation,
    shrunk: Option<ShrunkExpectation>,
    mismatch: Option<Mismatch>,
    table: BTreeMap<String, TableRow>,
    argmax: String,
    argmax_is_truth: bool,
    hits: HashMap<String, HitSet>,
}

/// A score map expectation, in the same shape as `golden.rs` uses, plus where
/// the planted targets must peak.
#[derive(Deserialize)]
struct MapExpectation {
    result_size: [u32; 2],
    max: f64,
    samples: Samples,
    full_map: Option<String>,
    template_file: String,
    template_size: [u32; 2],
    below_min_size: bool,
    planted_peaks: Vec<Peak>,
    /// Every planted target out-scores everything else at this scale.
    found: bool,
}

#[derive(Deserialize)]
struct ShrunkExpectation {
    result_size: [u32; 2],
    max: f64,
    samples: Samples,
    full_map: Option<String>,
    scene_file: String,
    template_file: String,
    planted_peaks: Vec<Peak>,
}

#[derive(Deserialize)]
struct Samples {
    indices: Vec<u32>,
    values: Vec<f64>,
}

#[derive(Deserialize)]
struct Peak {
    score: f64,
    at: [u32; 2],
}

#[derive(Deserialize)]
struct Mismatch {
    max: f64,
    peak_on_target: bool,
    above_default_threshold: bool,
}

#[derive(Deserialize)]
struct TableRow {
    max: f64,
    below_min_size: bool,
}

#[derive(Deserialize)]
struct HitSet {
    template_file: String,
    positions: Vec<[u32; 2]>,
    separable: bool,
    floor: Option<f64>,
}

/// The two fixture sets, and the generator that rebuilds each.
const SETS: [(&str, &str); 2] = [
    ("golden-scale", "python tools/golden/gen_scale_golden.py"),
    ("golden-dpi", "python tools/golden/gen_dpi_golden.py"),
];

fn testdata_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("testdata")
}

/// One loaded fixture set: its directory, manifest and image cache.
struct Set {
    name: &'static str,
    dir: PathBuf,
    manifest: Manifest,
    images: HashMap<String, Image<'static>>,
}

impl Set {
    /// Images are loaded once per test: the cases share a few scenes and
    /// templates, and decoding PNGs inside the case loop would dominate.
    fn image(&mut self, rel: &str) -> Image<'static> {
        if let Some(img) = self.images.get(rel) {
            return img.clone();
        }
        let path = self.dir.join(rel);
        let img = image::open(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
            .to_luma8();
        let (w, h) = img.dimensions();
        let img = Image::from_luma8(img.as_raw(), w, h);
        self.images.insert(rel.to_string(), img.clone());
        img
    }

    fn full_map(&self, rel: &str, expected_len: usize) -> Vec<f32> {
        let bytes = std::fs::read(self.dir.join(rel)).expect("cannot read the expected map");
        assert_eq!(
            bytes.len(),
            expected_len * 4,
            "the expected map has the wrong length"
        );
        bytes
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    /// Take the cases out so the set can still hand out images while the
    /// cases are being walked.
    fn take_cases(&mut self) -> Vec<Case> {
        std::mem::take(&mut self.manifest.cases)
    }
}

fn load_sets() -> Vec<Set> {
    SETS.iter()
        .map(|(name, generator)| {
            let dir = testdata_dir().join(name);
            let path = dir.join("manifest.json");
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!(
                    "cannot read the golden data ({}): {e}\nrun `{generator}` first",
                    path.display()
                )
            });
            let manifest =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}/manifest.json: {e}"));
            Set {
                name,
                dir,
                manifest,
                images: HashMap::new(),
            }
        })
        .collect()
}

/// The rounding rule both sides agreed on: `floor(v * s + 0.5)`.
fn scaled_len(v: u32, s: f64) -> u32 {
    (f64::from(v) * s + 0.5).floor() as u32
}

// ---------------------------------------------------------------------------
// backends
// ---------------------------------------------------------------------------

fn try_gpu() -> Option<TemplateMatcher> {
    match TemplateMatcher::new() {
        Ok(m) => Some(m),
        Err(e) => {
            if std::env::var("MEKIKI_REQUIRE_GPU").is_ok() {
                panic!("MEKIKI_REQUIRE_GPU is set but the GPU cannot be initialised: {e}");
            }
            eprintln!("[skip] skipping the GPU tests, cannot initialise a GPU: {e}");
            None
        }
    }
}

enum Backend {
    Reference,
    Fast(FastCpuMatcher),
    Gpu(Box<TemplateMatcher>),
}

impl Backend {
    fn name(&self) -> &'static str {
        match self {
            Backend::Reference => "cpu",
            Backend::Fast(_) => "cpu-fast",
            Backend::Gpu(_) => "gpu",
        }
    }

    fn run(&mut self, scene: &Image<'_>, template: &Image<'_>) -> Image<'static> {
        match self {
            Backend::Reference => cpu::match_template(scene, template, MatchMethod::ZeroMeanDice)
                .expect("reference CPU matching failed"),
            Backend::Fast(m) => m
                .match_template(scene, template)
                .expect("fast CPU matching failed"),
            Backend::Gpu(m) => m
                .match_template(scene, template, MatchMethod::ZeroMeanDice)
                .expect("GPU matching failed"),
        }
    }
}

// ---------------------------------------------------------------------------
// comparison
// ---------------------------------------------------------------------------

/// The local maximum within `tol` pixels of `(x, y)`.
fn peak_near(map: &Image<'_>, x: u32, y: u32, tol: i64) -> (f32, u32, u32) {
    let x0 = (i64::from(x) - tol).max(0) as u32;
    let y0 = (i64::from(y) - tol).max(0) as u32;
    let x1 = (x + tol as u32 + 1).min(map.width);
    let y1 = (y + tol as u32 + 1).min(map.height);
    let mut best = (f32::NEG_INFINITY, x, y);
    for yy in y0..y1 {
        for xx in x0..x1 {
            let v = map.get(xx, yy);
            if v > best.0 {
                best = (v, xx, yy);
            }
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn check_map(
    label: &str,
    actual: &Image<'_>,
    result_size: [u32; 2],
    max: f64,
    samples: &Samples,
    full_map: Option<Vec<f32>>,
    peaks: &[Peak],
    limit: f64,
    peak_px: i64,
) {
    assert_eq!([actual.width, actual.height], result_size, "{label}: size");

    for v in actual.data.iter() {
        assert!(
            v.is_finite() && (-1.001..=1.001).contains(v),
            "{label}: value out of range: {v}"
        );
    }

    let e = find_extremes(actual);
    assert!(
        (f64::from(e.max_value) - max).abs() <= limit,
        "{label}: extreme value mismatch: actual={} expected={max}",
        e.max_value
    );

    for (&idx, &want) in samples.indices.iter().zip(&samples.values) {
        let got = f64::from(actual.data[idx as usize]);
        assert!(
            (got - want).abs() <= limit,
            "{label}: sample {idx} does not match: actual={got:.9} expected={want:.9}"
        );
    }

    if let Some(expected) = full_map {
        let mut worst = 0.0f64;
        let mut worst_at = 0usize;
        for (i, (&a, &b)) in actual.data.iter().zip(&expected).enumerate() {
            let d = (f64::from(a) - f64::from(b)).abs();
            if d > worst {
                worst = d;
                worst_at = i;
            }
        }
        eprintln!("  {label:<40} full map max diff {worst:.3e}");
        assert!(
            worst <= limit,
            "{label}: full map differs by {worst:.3e} at index {worst_at}"
        );
    }

    // `at` is where the generator found the peak within ±peak_px of the
    // planted position, so the score at exactly that point must agree.
    let _ = peak_px;
    for peak in peaks {
        let got = actual.get(peak.at[0], peak.at[1]);
        assert!(
            (f64::from(got) - peak.score).abs() <= limit,
            "{label}: the score at {:?} is {got} but {} was expected",
            peak.at,
            peak.score
        );
    }
}

/// The best score anywhere that does **not** overlap a planted rectangle:
/// the generator's `outside_max`, and what NMS would return as a second hit.
fn outside_max(map: &Image<'_>, planted: &[[u32; 2]], tw: u32, th: u32) -> f32 {
    let mut best = f32::NEG_INFINITY;
    for y in 0..map.height {
        for x in 0..map.width {
            let overlaps = planted.iter().any(|p| {
                (i64::from(x) - i64::from(p[0])).abs() < i64::from(tw)
                    && (i64::from(y) - i64::from(p[1])).abs() < i64::from(th)
            });
            if !overlaps {
                best = best.max(map.get(x, y));
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------
// the tests
// ---------------------------------------------------------------------------

/// The resized templates on disk follow the rounding rule and the minimum
/// size rule exactly as the manifest states them. This is the convention the
/// multi-scale search will have to implement, so it is pinned in Rust too.
#[test]
fn resized_templates_follow_the_conventions() {
    for mut set in load_sets() {
        assert_eq!(set.manifest.conventions.round, "floor(v * s + 0.5)");
        let min_side = set.manifest.conventions.min_scaled_side;
        let scales = set.manifest.scales.clone();
        let templates = std::mem::take(&mut set.manifest.templates);

        for (name, meta) in &templates {
            for (label, resized) in &meta.resized {
                let want = [
                    scaled_len(meta.size[0], resized.scale),
                    scaled_len(meta.size[1], resized.scale),
                ];
                assert_eq!(resized.size, want, "{}/{name}@{label}: size rule", set.name);
                let img = set.image(&resized.file);
                assert_eq!(
                    [img.width, img.height],
                    want,
                    "{}/{name}@{label}: file size",
                    set.name
                );
                assert_eq!(
                    resized.below_min_size,
                    want[0].min(want[1]) < min_side,
                    "{}/{name}@{label}: min size flag",
                    set.name
                );
                assert!(
                    scales.iter().any(|s| (s - resized.scale).abs() < 1e-9),
                    "{}/{name}@{label}: scale {} is not in the scale set",
                    set.name,
                    resized.scale
                );
            }
            assert_eq!(meta.resized["100"].file, meta.base_file);
        }
    }
}

/// Run every case of every set through one backend. `limit_of` picks the
/// tolerance from the set's manifest, since the GPU is allowed more drift.
/// With `full_maps_only` only the cases that carry a whole expected map run,
/// for the slow reference kernel.
fn check_scaled_cases(
    backend: &mut Backend,
    limit_of: fn(&Tolerance) -> f64,
    full_maps_only: bool,
) {
    let name = backend.name();
    let mut checked = 0;

    for mut set in load_sets() {
        let limit = limit_of(&set.manifest.tolerance);
        let peak_px = set.manifest.tolerance.peak_px;

        for case in set.take_cases() {
            if !(full_maps_only && case.scaled.full_map.is_none()) {
                let scene = set.image(&case.scene);
                let template = set.image(&case.scaled.template_file);
                let actual = backend.run(&scene, &template);
                check_map(
                    &format!("{name}/{}/scaled/{}", set.name, case.name),
                    &actual,
                    case.scaled.result_size,
                    case.scaled.max,
                    &case.scaled.samples,
                    case.scaled
                        .full_map
                        .as_deref()
                        .map(|rel| set.full_map(rel, actual.len())),
                    &case.scaled.planted_peaks,
                    limit,
                    peak_px,
                );
                checked += 1;
            }

            if let Some(shrunk) = case
                .shrunk
                .as_ref()
                .filter(|s| !(full_maps_only && s.full_map.is_none()))
            {
                let scene = set.image(&shrunk.scene_file);
                let template = set.image(&shrunk.template_file);
                let actual = backend.run(&scene, &template);
                check_map(
                    &format!("{name}/{}/shrunk/{}", set.name, case.name),
                    &actual,
                    shrunk.result_size,
                    shrunk.max,
                    &shrunk.samples,
                    shrunk
                        .full_map
                        .as_deref()
                        .map(|rel| set.full_map(rel, actual.len())),
                    &shrunk.planted_peaks,
                    limit,
                    peak_px,
                );
                checked += 1;
            }
        }
    }
    assert!(
        checked > 0,
        "nothing was checked; the fixtures are incomplete"
    );
}

/// The production CPU path on every case: resampled template against the
/// scaled scene, and the shrunk scene against the original template.
#[test]
fn fast_cpu_matches_scaled_golden() {
    for set in load_sets() {
        eprintln!(
            "{}: golden data derived from OpenCV {}",
            set.name, set.manifest.opencv_version
        );
    }
    check_scaled_cases(
        &mut Backend::Fast(FastCpuMatcher::new()),
        |t| t.zmd_gpu_abs,
        false,
    );
}

/// The f64 reference on the cases that carry a full map. It is the stricter
/// oracle but orders of magnitude slower, so it only runs where a whole map
/// is compared.
#[test]
fn reference_cpu_matches_scaled_golden_full_maps() {
    check_scaled_cases(&mut Backend::Reference, |t| t.zmd_abs, true);
}

#[test]
fn gpu_matches_scaled_golden() {
    let Some(matcher) = try_gpu() else { return };
    eprintln!("GPU: {}", matcher.adapter_info().name);
    check_scaled_cases(
        &mut Backend::Gpu(Box::new(matcher)),
        |t| t.zmd_gpu_abs,
        false,
    );
}

/// GPU and fast CPU must agree on resampled inputs too. Non-square and
/// odd-sized templates (a 64x24 button at 1.25x is 80x30, a hinted menu label
/// is whatever width GDI gave it) exercise paddings that the square fixtures
/// of `golden.rs` do not.
#[test]
fn gpu_agrees_with_fast_cpu_on_scaled_inputs() {
    let Some(mut gpu) = try_gpu() else { return };
    let mut fast = FastCpuMatcher::new();

    for mut set in load_sets() {
        let limit = set.manifest.tolerance.zmd_gpu_vs_cpu_abs;
        for case in set.take_cases() {
            let scene = set.image(&case.scene);
            let template = set.image(&case.scaled.template_file);
            let g = gpu
                .match_template(&scene, &template, MatchMethod::ZeroMeanDice)
                .unwrap();
            let c = fast.match_template(&scene, &template).unwrap();
            assert_eq!(g.len(), c.len());
            let mut worst = 0.0f64;
            for (a, b) in g.data.iter().zip(c.data.iter()) {
                worst = worst.max((f64::from(*a) - f64::from(*b)).abs());
            }
            assert!(
                worst < limit,
                "{}/{}: GPU and fast CPU differ by {worst:.3e}",
                set.name,
                case.name
            );
        }
    }
}

/// What the current single-scale path sees: the 1.0x template against the
/// scaled scene. The numbers are measurements the generator recorded, and the
/// matcher must reproduce them so that the record stays honest.
///
/// The table printed here is the evidence for the scale work: how far the
/// score falls, and whether the peak still lands on the target at all.
#[test]
fn single_scale_path_reproduces_the_recorded_mismatch() {
    let mut fast = FastCpuMatcher::new();

    for mut set in load_sets() {
        let threshold = set.manifest.conventions.default_threshold;
        let limit = set.manifest.tolerance.table_abs;
        let base_files: HashMap<String, String> = set
            .manifest
            .templates
            .iter()
            .map(|(k, v)| (k.clone(), v.base_file.clone()))
            .collect();

        eprintln!(
            "{:<36} {:>6} {:>8} {:>10} {:>9}",
            format!("{}: case", set.name),
            "scale",
            "max",
            "on target",
            "> default"
        );
        for case in set.take_cases() {
            let Some(mismatch) = &case.mismatch else {
                continue;
            };
            let scene = set.image(&case.scene);
            let base = set.image(&base_files[&case.template]);
            let scores = fast.match_template(&scene, &base).unwrap();
            let got = f64::from(find_extremes(&scores).max_value);

            eprintln!(
                "{:<36} {:>6.3} {:>8.3} {:>10} {:>9}",
                case.name,
                case.scale,
                got,
                mismatch.peak_on_target,
                mismatch.above_default_threshold
            );
            assert!(
                (got - mismatch.max).abs() <= limit,
                "{}/{}: single-scale max {got} differs from the recorded {}",
                set.name,
                case.name,
                mismatch.max
            );
            assert_eq!(
                got >= threshold,
                mismatch.above_default_threshold,
                "{}/{}: the default threshold {threshold} verdict changed",
                set.name,
                case.name
            );
        }
    }
}

/// The peak at every candidate scale, and which scale wins.
///
/// This is the raw material of scale selection. It is computed with the
/// existing matcher on the committed resized templates, so it does not depend
/// on the multi-scale search; the search's own tests in `mekiki-core` must
/// agree with the `argmax` recorded here. `argmax_is_truth` is **not** asserted
/// to be true: the fixture deliberately keeps the cases where a small template
/// wins on noise, as evidence that the search cannot take a plain maximum
/// across scales.
#[test]
fn candidate_scale_table_is_reproduced() {
    let mut fast = FastCpuMatcher::new();

    for mut set in load_sets() {
        let limit = set.manifest.tolerance.table_abs;
        let resized: HashMap<String, HashMap<String, (String, bool)>> = set
            .manifest
            .templates
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.resized
                        .iter()
                        .map(|(l, r)| (l.clone(), (r.file.clone(), r.below_min_size)))
                        .collect(),
                )
            })
            .collect();
        let mut wrong_argmax = Vec::new();
        let mut total = 0;

        for case in set.take_cases() {
            let scene = set.image(&case.scene);
            let mut best: Option<(&str, f64)> = None;

            for (label, row) in &case.table {
                let (file, below) = &resized[&case.template][label];
                let template = set.image(file);
                let scores = fast.match_template(&scene, &template).unwrap();
                let got = f64::from(find_extremes(&scores).max_value);
                assert!(
                    (got - row.max).abs() <= limit,
                    "{}/{}@{label}: peak {got} differs from the recorded {}",
                    set.name,
                    case.name,
                    row.max
                );
                assert_eq!(row.below_min_size, *below);
                if !row.below_min_size && best.is_none_or(|(_, b)| got > b) {
                    best = Some((label, got));
                }
            }

            let (argmax, _) = best.expect("no eligible scale");
            assert_eq!(argmax, case.argmax, "{}/{}: argmax", set.name, case.name);
            if !case.argmax_is_truth {
                wrong_argmax.push(format!("{} -> {}", case.name, case.argmax));
            }
            total += 1;
        }

        eprintln!(
            "{}: {} of {total} cases where a plain maximum across scales picks the wrong scale: {}",
            set.name,
            wrong_argmax.len(),
            wrong_argmax.join(", ")
        );
    }
}

/// The real-rendering evidence, pinned: whether each case is found at its
/// true scale once the template is resampled, as the manifest recorded it
/// (`scaled.found`). This guards the record rather than stating a
/// requirement; the printed counts are what the threshold defaults get
/// decided from.
#[test]
fn found_at_true_scale_matches_the_record() {
    let mut fast = FastCpuMatcher::new();

    for mut set in load_sets() {
        let peak_px = set.manifest.tolerance.peak_px;
        let mut found = 0;
        let mut total = 0;

        for case in set.take_cases() {
            if case.scaled.below_min_size {
                continue;
            }
            let scene = set.image(&case.scene);
            let template = set.image(&case.scaled.template_file);
            let scores = fast.match_template(&scene, &template).unwrap();
            // The generator's rule: every planted target, searched within
            // ±peak_px of where it was planted, beats the best score that does
            // not overlap any planted rectangle. A hinted label can peak a few
            // pixels off its planted position; that still counts as found.
            let lowest = case
                .planted
                .iter()
                .map(|p| peak_near(&scores, p[0], p[1], peak_px).0)
                .fold(f32::INFINITY, f32::min);
            let [tw, th] = case.scaled.template_size;
            let outside = outside_max(&scores, &case.planted, tw, th);
            let is_found = lowest > outside;
            assert_eq!(
                is_found, case.scaled.found,
                "{}/{}: the found verdict changed (lowest planted {lowest}, outside max {outside})",
                set.name, case.name
            );
            total += 1;
            found += usize::from(case.scaled.found);
        }
        eprintln!(
            "{}: {found} of {total} cases found at their true scale",
            set.name
        );
    }
}

/// At the true scale, NMS returns exactly the planted targets, where the
/// generator found them separable from everything else. The recorded
/// positions are what the generator's own greedy NMS returned at the floor,
/// so they may sit a few pixels off the planted position where re-rendering
/// moved the best alignment.
///
/// `mixed` carries two hit sets (1.0x and 2.0x of the same icon in one scene)
/// and `repeated_150` five positions; this is the findAll contract that the
/// multi-scale search must preserve once it dedupes across scales.
#[test]
fn nms_at_the_true_scale_recovers_planted_targets() {
    let mut fast = FastCpuMatcher::new();
    let mut checked = 0;

    for mut set in load_sets() {
        let tol = set.manifest.tolerance.peak_px;
        let mut skipped = 0;

        for case in set.take_cases() {
            if case.scaled.below_min_size {
                continue;
            }
            for (label, hit_set) in &case.hits {
                if !hit_set.separable {
                    skipped += 1;
                    continue;
                }
                let floor = hit_set.floor.expect("a separable hit set carries a floor");
                let scene = set.image(&case.scene);
                let template = set.image(&hit_set.template_file);
                let scores = fast.match_template(&scene, &template).unwrap();
                let hits = find_matches(
                    &scores,
                    (template.width, template.height),
                    &NmsOptions::similar(floor as f32),
                );

                assert_eq!(
                    hits.len(),
                    hit_set.positions.len(),
                    "{}/{}@{label}: NMS at {floor:.3} returned {hits:?}, expected {:?}",
                    set.name,
                    case.name,
                    hit_set.positions
                );
                for want in &hit_set.positions {
                    let found = hits.iter().any(|h| {
                        (i64::from(h.x) - i64::from(want[0])).abs() <= tol
                            && (i64::from(h.y) - i64::from(want[1])).abs() <= tol
                    });
                    assert!(
                        found,
                        "{}/{}@{label}: no hit within {tol}px of {want:?}: {hits:?}",
                        set.name, case.name
                    );
                }
                checked += 1;
            }
        }
        eprintln!("{}: {skipped} hit sets skipped as not separable", set.name);
    }
    assert!(checked > 0);
}
