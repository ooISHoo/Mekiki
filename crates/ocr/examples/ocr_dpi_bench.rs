//! Measure the OS OCR engine against the DPI fixture.
//!
//! `crates/capture/examples/dpi_fixture.rs` draws the same window at 100% to
//! 200% and records where each text element is. The strings are known, so
//! the recognised text can be scored against them per display scale. This is
//! how "the built-in OCR is not accurate" becomes a number: which text sizes
//! it reads, which it does not, and whether scaling the image up first helps.
//!
//! ```text
//! cargo run --release -p mekiki-ocr --example ocr_dpi_bench
//! cargo run --release -p mekiki-ocr --example ocr_dpi_bench -- --lang en-US --scale 2 --verbose
//! ```
//!
//! `--scale N` resizes the capture N times before OCR (`--filter triangle|
//! catmull|lanczos`, bilinear by default), the way a caller would for a small
//! region. Word rectangles are mapped back.

use std::path::PathBuf;

use mekiki_ocr::{Recognition, TextRecognizer, match_score, normalize};

/// Element name, the string that was drawn, and its script.
const TRUTH: &[(&str, &str)] = &[
    ("menu_file", "ファイル(F)"),
    ("menu_edit", "編集(E)"),
    ("menu_view", "表示(V)"),
    ("menu_help", "ヘルプ(H)"),
    ("text_latin", "The quick brown fox jumps over the lazy dog."),
    ("text_digits", "0123456789 report.txt 2026-11-02"),
    ("text_jp", "メキキは画面を見て操作します。"),
    ("label_name", "名前(N):"),
    ("edit_value", "report.txt"),
    ("btn_ok", "OK"),
    ("btn_cancel", "キャンセル"),
];

struct Element {
    name: String,
    rect: (i32, i32, i32, i32),
}

fn main() {
    if let Err(e) = run() {
        eprintln!("failed: {e}");
        std::process::exit(1);
    }
}

/// The fixture JSON is tiny and hand-shaped, so a few string searches are
/// enough to read it without pulling serde into this crate.
fn parse_elements(json: &str) -> Vec<Element> {
    let mut out = Vec::new();
    for line in json.lines() {
        let Some(name_at) = line.find("\"name\": \"") else {
            continue;
        };
        let rest = &line[name_at + 9..];
        let name = rest[..rest.find('"').unwrap()].to_string();
        let rect_at = line.find("\"rect\": [").unwrap();
        let rest = &line[rect_at + 9..];
        let nums: Vec<i32> = rest[..rest.find(']').unwrap()]
            .split(',')
            .map(|v| v.trim().parse().unwrap())
            .collect();
        out.push(Element {
            name,
            rect: (nums[0], nums[1], nums[2], nums[3]),
        });
    }
    out
}

/// Words whose centre falls inside the element, in reading order, joined.
fn text_in(rec: &Recognition, rect: (i32, i32, i32, i32), scale: f32, latin: bool) -> String {
    let (x, y, w, h) = rect;
    let mut words: Vec<(i32, String)> = rec
        .words()
        .filter(|wd| {
            let cx = ((wd.x + wd.width as i32 / 2) as f32 / scale) as i32;
            let cy = ((wd.y + wd.height as i32 / 2) as f32 / scale) as i32;
            cx >= x - 2 && cx < x + w + 2 && cy >= y - 2 && cy < y + h + 2
        })
        .map(|wd| (wd.x, wd.text.clone()))
        .collect();
    words.sort_by_key(|(x, _)| *x);
    let parts: Vec<String> = words.into_iter().map(|(_, t)| t).collect();
    parts.join(if latin { " " } else { "" })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut dir = PathBuf::from("testdata/golden-dpi/captures");
    let mut lang: Option<String> = None;
    let mut scale = 1.0f32;
    let mut filter = image::imageops::FilterType::Triangle;
    let mut verbose = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dir" => dir = PathBuf::from(args.next().ok_or("--dir needs a path")?),
            "--lang" => lang = Some(args.next().ok_or("--lang needs a tag")?),
            "--scale" => scale = args.next().ok_or("--scale needs a number")?.parse()?,
            "--filter" => {
                filter = match args.next().ok_or("--filter needs a name")?.as_str() {
                    "triangle" => image::imageops::FilterType::Triangle,
                    "catmull" => image::imageops::FilterType::CatmullRom,
                    "lanczos" => image::imageops::FilterType::Lanczos3,
                    other => return Err(format!("unknown filter {other}").into()),
                }
            }
            "--verbose" => verbose = true,
            other => return Err(format!("unknown argument {other}").into()),
        }
    }

    let mut engine: Box<dyn TextRecognizer> = match &lang {
        Some(tag) => mekiki_ocr::open_with_language(tag)?,
        None => mekiki_ocr::open()?,
    };
    println!(
        "engine {} / language {} / pre-scale x{scale} ({filter:?})",
        engine.backend_name(),
        engine.language()
    );
    println!(
        "{:>4} {:>6} {:>6} {:>7} {:>5}  worst",
        "dpi", "exact", "n", "mean", "ms"
    );

    for percent in [100u32, 125, 150, 175, 200] {
        let png = dir.join(format!("{percent:03}.png"));
        let json = std::fs::read_to_string(dir.join(format!("{percent:03}.json")))?;
        let elements = parse_elements(&json);

        let img = image::open(&png)?.to_luma8();
        let (w, h) = img.dimensions();
        let (bgra, bw, bh) = if scale != 1.0 {
            let big = image::imageops::resize(
                &img,
                (w as f32 * scale).round() as u32,
                (h as f32 * scale).round() as u32,
                filter,
            );
            let (bw, bh) = big.dimensions();
            (
                big.as_raw()
                    .iter()
                    .flat_map(|&v| [v, v, v, 255])
                    .collect::<Vec<u8>>(),
                bw,
                bh,
            )
        } else {
            (
                img.as_raw()
                    .iter()
                    .flat_map(|&v| [v, v, v, 255])
                    .collect::<Vec<u8>>(),
                w,
                h,
            )
        };

        let started = std::time::Instant::now();
        let rec = engine.recognize_bgra(&bgra, bw, bh)?;
        let ms = started.elapsed().as_secs_f64() * 1000.0;

        let mut exact = 0;
        let mut total = 0;
        let mut sum = 0.0f32;
        let mut worst: Option<(f32, String, String)> = None;
        for (name, truth) in TRUTH {
            let Some(el) = elements.iter().find(|e| e.name == *name) else {
                continue;
            };
            let latin = truth.is_ascii();
            let got = text_in(&rec, el.rect, scale, latin);
            let score = match_score(truth, &got);
            let is_exact = normalize(truth) == normalize(&got);
            exact += usize::from(is_exact);
            total += 1;
            sum += score;
            if worst.as_ref().is_none_or(|(s, _, _)| score < *s) {
                worst = Some((score, (*name).to_string(), got.clone()));
            }
            if verbose {
                println!(
                    "      {:<12} {:>5.3} {} {:<40} -> {}",
                    name,
                    score,
                    if is_exact { "ok " } else { "NG " },
                    truth,
                    got
                );
            }
        }
        let (ws, wn, wt) = worst.unwrap();
        println!(
            "{percent:>4} {exact:>6} {total:>6} {:>7.3} {ms:>5.0}  {wn} ({ws:.2}) -> {wt:?}",
            sum / total as f32
        );
    }
    Ok(())
}
