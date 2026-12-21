//! The Mekiki CLI runner.
//!
//! ```text
//! mekiki run script.rhai       run a script
//! mekiki eval "expr"           evaluate a single expression and print the result
//! mekiki import image.png ...  import images into the content-addressed store
//! mekiki windows               list windows
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mekiki_core::Settings;
use mekiki_scripting::{ScriptHost, assets::AssetStore};

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("mekiki {}", mekiki_core::VERSION);
        return ExitCode::SUCCESS;
    }

    let Some(command) = args.first().map(String::as_str) else {
        usage();
        return ExitCode::from(2);
    };
    if matches!(command, "-h" | "--help" | "help") {
        usage();
        return ExitCode::SUCCESS;
    }

    // The startup banner goes to stderr; stdout carries the machine-readable
    // output of windows / eval.
    eprintln!("Mekiki {}", mekiki_core::VERSION);

    let result = match command {
        "run" => run_script(args.get(1)),
        "eval" => eval_expr(args.get(1)),
        "import" => import_assets(&args[1..]),
        "capture" => capture_region(&args[1..]),
        "windows" => list_windows(),
        other => Err(format!("unknown command: '{other}'")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() {
    eprintln!(
        "Mekiki {version} - RPA by image matching

Usage:
  mekiki run <script.rhai>     run a script
  mekiki eval <expr>           evaluate a single expression
  mekiki import <image>...     import images into the content-addressed store
  mekiki capture <x> <y> <w> <h> <out.png>
                               crop a screen rectangle and save it
  mekiki windows               list windows
  mekiki --version             print the version

A script's base directory is where the script file lives (for eval, the current
directory). Every relative path in a script is resolved from it: images,
region.save(...) and import. Failure diagnostics go to <base>\\.mekiki\\artifacts.
Images can also be referenced as sha256:... .",
        version = mekiki_core::VERSION
    );
}

fn run_script(path: Option<&String>) -> Result<(), String> {
    let path = PathBuf::from(path.ok_or("specify the script path")?);
    if !path.is_file() {
        return Err(format!("{} does not exist", path.display()));
    }
    let base = script_base(&path)?;
    let host = host_at(&base)?;
    host.run_file(&path).map_err(|e| format!("{e}"))
}

fn eval_expr(expr: Option<&String>) -> Result<(), String> {
    let expr = expr.ok_or("specify the expression to evaluate")?;
    // An expression has no file, so its base is where it was typed.
    let base = std::path::absolute(".").map_err(|e| format!("cannot resolve '.': {e}"))?;
    let host = host_at(&base)?;
    let value = host
        .eval::<rhai::Dynamic>(expr)
        .map_err(|e| format!("{e}"))?;
    println!("{value}");
    Ok(())
}

/// The base directory of a script: the directory the file is in, as an
/// absolute path.
///
/// Depending on the working directory instead would make images resolve, and
/// output land, differently depending on where the script was launched from.
/// It is made absolute so that every path the run reports (a missing image,
/// a failed save, the diagnostic files) can be opened from anywhere.
/// `std::path::absolute` rather than `canonicalize`: no `\\?\` prefix in
/// messages, and no surprise from links.
fn script_base(script: &Path) -> Result<PathBuf, String> {
    let script = std::path::absolute(script)
        .map_err(|e| format!("cannot resolve {}: {e}", script.display()))?;
    script
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{} has no parent directory", script.display()))
}

/// A script host for the CLI.
///
/// Failure diagnostics go under the base, as for the MCP server, so they sit
/// next to the script that produced them and under the same `.mekiki` folder
/// as the image store (which `.gitignore` files usually already exclude).
/// The core default, a `mekiki-artifacts` folder in the working directory, is
/// for library users who have no script base.
fn host_at(base: &Path) -> Result<ScriptHost, String> {
    ScriptHost::with_settings(base, cli_settings(base)).map_err(|e| e.to_string())
}

fn cli_settings(base: &Path) -> Settings {
    Settings {
        artifact_dir: Some(base.join(".mekiki").join("artifacts")),
        ..Default::default()
    }
}

fn import_assets(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("specify the images to import".to_string());
    }
    let store = AssetStore::new(".");
    for p in paths {
        let reference = store.import(p).map_err(|e| e.to_string())?;
        println!("{reference}  {p}");
    }
    println!();
    println!("store: {}", store.store_dir().display());
    println!("Reference them from a script as image:sha256:... .");
    Ok(())
}

/// Crop a screen rectangle and save it as a PNG.
///
/// A way to prepare pattern images until the IDE's capture UI (Phase 3-4 of the
/// plan) lands.
fn capture_region(args: &[String]) -> Result<(), String> {
    if args.len() != 5 {
        return Err("capture <x> <y> <w> <h> <out.png>".to_string());
    }
    let num = |s: &String, what: &str| -> Result<i64, String> {
        s.parse::<i64>()
            .map_err(|_| format!("{what} is not a number: '{s}'"))
    };
    let x = num(&args[0], "x")? as i32;
    let y = num(&args[1], "y")? as i32;
    let w = num(&args[2], "width")?;
    let h = num(&args[3], "height")?;
    if w <= 0 || h <= 0 {
        return Err("width and height must be at least 1".to_string());
    }
    let out = PathBuf::from(&args[4]);

    let mut mekiki = mekiki_core::Mekiki::new().map_err(|e| e.to_string())?;
    let rect = mekiki_core::Rect::new(x, y, w as u32, h as u32);
    let region = mekiki.region(rect);
    let frame = mekiki.capture_region(region).map_err(|e| e.to_string())?;

    // BGRA -> RGBA
    let rgba: Vec<u8> = frame
        .bgra
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0], 255])
        .collect();
    let img = image::RgbaImage::from_raw(frame.width, frame.height, rgba)
        .ok_or("the image buffer size does not match")?;
    img.save(&out).map_err(|e| e.to_string())?;

    println!(
        "saved {}x{} to {}",
        frame.width,
        frame.height,
        out.display()
    );
    Ok(())
}

fn list_windows() -> Result<(), String> {
    let windows = mekiki_core::window_list().map_err(|e| e.to_string())?;

    // Also print the executable name and class. **A title changes with the file
    // being edited**, so these are what you would write in a script (see
    // docs/architecture/window-locators.md).
    println!(
        "{:<3} {:<22} {:<22} {:<26} title",
        "Z", "exe", "class", "bounds"
    );
    for w in &windows {
        println!(
            "{:<3} {:<22} {:<22} {:<26} {}",
            w.z_order,
            truncate(&w.exe, 20),
            truncate(&w.class_name, 20),
            w.bounds.to_string(),
            w.title
        );
    }
    println!("\n{} in total", windows.len());
    println!("From a script, address them as window(\"exe=...\").");
    Ok(())
}

/// Truncate by character count rather than display width; slight column drift
/// is fine as long as it reads.
fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_script_name_is_based_in_the_working_directory_as_an_absolute_path() {
        let base = script_base(Path::new("demo.rhai")).unwrap();
        assert!(base.is_absolute(), "{}", base.display());
        assert_eq!(base, std::env::current_dir().unwrap());
    }

    #[test]
    fn a_script_in_a_subdirectory_is_based_there() {
        let base = script_base(Path::new("sub/dir/demo.rhai")).unwrap();
        assert_eq!(
            base,
            std::env::current_dir().unwrap().join("sub").join("dir")
        );
    }

    #[test]
    fn the_base_has_no_verbatim_prefix() {
        let base = script_base(Path::new("demo.rhai")).unwrap();
        assert!(!base.display().to_string().starts_with(r"\\?\"));
    }

    #[test]
    fn failure_diagnostics_go_under_the_base() {
        let base = Path::new(r"D:\work\scripts");
        assert_eq!(
            cli_settings(base).artifact_dir,
            Some(base.join(".mekiki").join("artifacts"))
        );
    }
}
