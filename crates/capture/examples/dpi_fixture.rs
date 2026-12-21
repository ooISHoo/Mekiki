//! Render the DPI fixture: one synthetic application window per display scale,
//! drawn by GDI the way Windows itself would draw it at that DPI.
//!
//! The synthetic scale goldens (`tools/golden/gen_scale_golden.py`) re-render
//! OpenCV primitives at each scale. That pins the search contract, but it
//! cannot say how far a score falls on **real** rendering, because two things
//! do not scale like geometry:
//!
//! - text is hinted and ClearType-filtered per pixel size, so "File" at 125%
//!   is not "File" at 100% stretched;
//! - a shell icon is a set of bitmaps (16/20/24/32/48 px), and a DPI change
//!   switches to a different one rather than scaling.
//!
//! Changing the display scale in Windows Settings and capturing a real window
//! would give that evidence, but it changes the whole session and cannot run
//! unattended. This tool gives the same rendering regimes without touching the
//! display: it draws into a memory bitmap with GDI fonts sized for the target
//! DPI and with icons extracted at the target size through the shell, which
//! is exactly what a DPI-aware application does. Vector regime elements (pen
//! drawings) are included for comparison.
//!
//! The output is a greyscale PNG per scale plus a JSON file listing where each
//! element was drawn. `tools/golden/gen_dpi_golden.py` turns those into golden
//! cases with the same shape as the synthetic ones.
//!
//! Output depends on the installed fonts, so this is run by hand and the
//! results are committed; CI never regenerates them.
//!
//! ```text
//! cargo run -p mekiki-capture --release --example dpi_fixture -- \
//!     --out testdata/golden-dpi/captures --scales 100,125,150,175,200
//! ```

#[cfg(not(windows))]
fn main() {
    eprintln!("dpi_fixture draws with GDI and only runs on Windows");
}

#[cfg(windows)]
fn main() {
    if let Err(e) = win::run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
        CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush,
        DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_NOPREFIX,
        DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, Ellipse, FW_NORMAL, FillRect,
        GdiFlush, HDC, HFONT, HGDIOBJ, LineTo, MoveToEx, OUT_DEFAULT_PRECIS, PS_SOLID, Rectangle,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::UI::Shell::{
        SHDefExtractIconW, SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONID, SHSTOCKICONINFO,
        SIID_DOCNOASSOC, SIID_DRIVEFIXED, SIID_FOLDER, SIID_PRINTER,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON};
    use windows::core::PCWSTR;

    /// Logical size of the window at 100%.
    const BASE_W: i32 = 400;
    const BASE_H: i32 = 300;

    /// `floor(v * s + 0.5)`: the same rounding rule as the goldens.
    fn r(v: f64) -> i32 {
        (v + 0.5).floor() as i32
    }

    struct Element {
        name: &'static str,
        kind: &'static str,
        rect: RECT,
    }

    struct Canvas {
        hdc: HDC,
        bitmap: HGDIOBJ,
        bits: *mut u8,
        width: i32,
        height: i32,
        scale: f64,
        elements: Vec<Element>,
    }

    impl Canvas {
        fn new(scale: f64) -> Result<Self, String> {
            let width = r(f64::from(BASE_W) * scale);
            let height = r(f64::from(BASE_H) * scale);
            unsafe {
                let hdc = CreateCompatibleDC(None);
                if hdc.is_invalid() {
                    return Err("CreateCompatibleDC failed".into());
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        // Negative height: top-down rows, like a capture.
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bitmap = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                    .map_err(|e| format!("CreateDIBSection: {e}"))?;
                SelectObject(hdc, bitmap.into());
                Ok(Self {
                    hdc,
                    bitmap: bitmap.into(),
                    bits: bits.cast(),
                    width,
                    height,
                    scale,
                    elements: Vec::new(),
                })
            }
        }

        fn s(&self, v: i32) -> i32 {
            r(f64::from(v) * self.scale)
        }

        fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
            RECT {
                left: self.s(x),
                top: self.s(y),
                right: self.s(x + w),
                bottom: self.s(y + h),
            }
        }

        fn fill(&self, rect: &RECT, color: u32) {
            unsafe {
                let brush = CreateSolidBrush(COLORREF(color));
                FillRect(self.hdc, rect, brush);
                let _ = DeleteObject(brush.into());
            }
        }

        /// A font of `pt` points at this scale: Windows sizes text as
        /// `pt * dpi / 72`, so 9pt is 12px at 96 DPI and 18px at 192 DPI.
        fn font(&self, face: &str, pt: f64) -> HFONT {
            let px = r(pt * 96.0 / 72.0 * self.scale);
            let wide: Vec<u16> = face.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                CreateFontW(
                    -px,
                    0,
                    0,
                    0,
                    FW_NORMAL.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH.0 as u32,
                    PCWSTR(wide.as_ptr()),
                )
            }
        }

        /// Draw one line of text with its top-left at logical `(x, y)` and
        /// register the bounding rectangle GDI reports for it.
        fn text(
            &mut self,
            name: &'static str,
            font: HFONT,
            text: &str,
            x: i32,
            y: i32,
            color: u32,
        ) {
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut rect = RECT {
                left: self.s(x),
                top: self.s(y),
                right: self.s(x),
                bottom: self.s(y),
            };
            unsafe {
                let old = SelectObject(self.hdc, font.into());
                SetBkMode(self.hdc, TRANSPARENT);
                SetTextColor(self.hdc, COLORREF(color));
                DrawTextW(
                    self.hdc,
                    &mut wide,
                    &mut rect,
                    DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT,
                );
                DrawTextW(self.hdc, &mut wide, &mut rect, DT_SINGLELINE | DT_NOPREFIX);
                SelectObject(self.hdc, old);
            }
            self.elements.push(Element {
                name,
                kind: "text",
                rect,
            });
        }

        /// A push button: a flat Win32-style box with centred label.
        fn button(
            &mut self,
            name: &'static str,
            font: HFONT,
            label: &str,
            (x, y, w, h): (i32, i32, i32, i32),
        ) {
            let rect = self.rect(x, y, w, h);
            self.fill(&rect, 0x00E1_E1E1);
            let border = self.s(1).max(1);
            unsafe {
                let pen = CreatePen(PS_SOLID, border, COLORREF(0x00AD_ADAD));
                let old_pen = SelectObject(self.hdc, pen.into());
                let old_brush =
                    SelectObject(self.hdc, CreateSolidBrush(COLORREF(0x00E1_E1E1)).into());
                let _ = Rectangle(self.hdc, rect.left, rect.top, rect.right, rect.bottom);
                let _ = DeleteObject(SelectObject(self.hdc, old_brush));
                SelectObject(self.hdc, old_pen);
                let _ = DeleteObject(pen.into());

                let mut wide: Vec<u16> = label.encode_utf16().collect();
                let mut inner = rect;
                let old = SelectObject(self.hdc, font.into());
                SetBkMode(self.hdc, TRANSPARENT);
                SetTextColor(self.hdc, COLORREF(0x0000_0000));
                DrawTextW(
                    self.hdc,
                    &mut wide,
                    &mut inner,
                    DT_SINGLELINE | DT_NOPREFIX | DT_CENTER | DT_VCENTER,
                );
                SelectObject(self.hdc, old);
            }
            self.elements.push(Element {
                name,
                kind: "button",
                rect,
            });
        }

        /// A shell stock icon extracted at the size a DPI-aware shell would
        /// ask for. `SHDefExtractIcon` picks the nearest bitmap in the icon
        /// group and scales only when no size fits, which is the behaviour
        /// Explorer shows when the DPI changes.
        fn icon(
            &mut self,
            name: &'static str,
            id: SHSTOCKICONID,
            x: i32,
            y: i32,
            base: i32,
        ) -> Result<(), String> {
            let size = self.s(base);
            let hicon = extract_icon(id, size)?;
            let rect = RECT {
                left: self.s(x),
                top: self.s(y),
                right: self.s(x) + size,
                bottom: self.s(y) + size,
            };
            unsafe {
                DrawIconEx(
                    self.hdc, rect.left, rect.top, hicon, size, size, 0, None, DI_NORMAL,
                )
                .map_err(|e| format!("DrawIconEx: {e}"))?;
                let _ = DestroyIcon(hicon);
            }
            self.elements.push(Element {
                name,
                kind: "icon",
                rect,
            });
            Ok(())
        }

        /// Vector-drawn glyphs: GDI pens scaled with the DPI. The nearest
        /// thing to an application that draws its own toolbar.
        fn glyph(&mut self, name: &'static str, which: &str, x: i32, y: i32, base: i32) {
            let rect = self.rect(x, y, base, base);
            let pen_w = self.s(2).max(1);
            unsafe {
                let pen = CreatePen(PS_SOLID, pen_w, COLORREF(0x0040_4040));
                let old_pen = SelectObject(self.hdc, pen.into());
                let hollow = windows::Win32::Graphics::Gdi::GetStockObject(
                    windows::Win32::Graphics::Gdi::NULL_BRUSH,
                );
                let old_brush = SelectObject(self.hdc, hollow);
                let (l, t, rr, b) = (rect.left, rect.top, rect.right, rect.bottom);
                let (cx, cy) = ((l + rr) / 2, (t + b) / 2);
                let rad = (rr - l) / 3;
                match which {
                    "gear" => {
                        let _ = Ellipse(self.hdc, cx - rad, cy - rad, cx + rad, cy + rad);
                        for k in 0..4 {
                            let a = std::f64::consts::PI / 4.0 * f64::from(k);
                            let (dx, dy) = (a.cos(), a.sin());
                            let far = f64::from(rr - l) / 2.0 - 1.0;
                            let _ = MoveToEx(self.hdc, cx + r(-dx * far), cy + r(-dy * far), None);
                            let _ = LineTo(self.hdc, cx + r(dx * far), cy + r(dy * far));
                        }
                    }
                    "lens" => {
                        let _ = Ellipse(self.hdc, l + 1, t + 1, l + 1 + rad * 2, t + 1 + rad * 2);
                        let _ = MoveToEx(
                            self.hdc,
                            l + 1 + rad * 2 - pen_w,
                            t + 1 + rad * 2 - pen_w,
                            None,
                        );
                        let _ = LineTo(self.hdc, rr - 1, b - 1);
                    }
                    _ => {
                        let _ = MoveToEx(self.hdc, l + 1, cy, None);
                        let _ = LineTo(self.hdc, rr - 1, cy);
                        let _ = MoveToEx(self.hdc, cx, t + 1, None);
                        let _ = LineTo(self.hdc, rr - 1, cy);
                        let _ = LineTo(self.hdc, cx, b - 1);
                    }
                }
                SelectObject(self.hdc, old_brush);
                SelectObject(self.hdc, old_pen);
                let _ = DeleteObject(pen.into());
            }
            self.elements.push(Element {
                name,
                kind: "vector",
                rect,
            });
        }

        /// Read the bitmap back as 8-bit greyscale, with the same BT.601
        /// weights `Frame::to_luma_f32` uses on a real capture.
        fn to_luma8(&self) -> Vec<u8> {
            unsafe {
                let _ = GdiFlush();
            }
            let n = (self.width * self.height) as usize;
            let bgra = unsafe { std::slice::from_raw_parts(self.bits, n * 4) };
            bgra.chunks_exact(4)
                .map(|p| {
                    let (b, g, rr) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
                    (0.114 * b + 0.587 * g + 0.299 * rr)
                        .round()
                        .clamp(0.0, 255.0) as u8
                })
                .collect()
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteObject(self.bitmap);
                let _ = DeleteDC(self.hdc);
            }
        }
    }

    fn extract_icon(id: SHSTOCKICONID, size: i32) -> Result<HICON, String> {
        let mut info = SHSTOCKICONINFO {
            cbSize: size_of::<SHSTOCKICONINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            SHGetStockIconInfo(id, SHGSI_ICONLOCATION, &mut info)
                .map_err(|e| format!("SHGetStockIconInfo({}): {e}", id.0))?;
            let mut large = HICON::default();
            let packed = (size as u32) | ((size as u32) << 16);
            SHDefExtractIconW(
                PCWSTR(info.szPath.as_ptr()),
                info.iIcon,
                0,
                Some(&mut large),
                None,
                packed,
            )
            .ok()
            .map_err(|e| format!("SHDefExtractIconW({}): {e}", id.0))?;
            if large.is_invalid() {
                return Err(format!("no icon for stock id {}", id.0));
            }
            Ok(large)
        }
    }

    /// Draw the whole fixture window at one scale.
    fn draw(scale: f64) -> Result<Canvas, String> {
        let mut c = Canvas::new(scale)?;
        let ui = c.font("Yu Gothic UI", 9.0);
        let mono = c.font("Consolas", 10.0);

        // Window background and a white menu bar.
        c.fill(&c.rect(0, 0, BASE_W, BASE_H), 0x00F0_F0F0);
        c.fill(&c.rect(0, 0, BASE_W, 22), 0x00FF_FFFF);

        // Menu items: hinted Japanese UI text with accelerators, as on a
        // Japanese Windows. `ui_tree` sees names like 保存(S); so do we.
        let mut x = 8;
        for (name, label) in [
            ("menu_file", "ファイル(F)"),
            ("menu_edit", "編集(E)"),
            ("menu_view", "表示(V)"),
            ("menu_help", "ヘルプ(H)"),
        ] {
            c.text(name, ui, label, x, 4, 0x0000_0000);
            let w = c
                .elements
                .last()
                .map(|e| e.rect.right - e.rect.left)
                .unwrap_or(0);
            x += r(f64::from(w) / scale) + 14;
        }

        // Toolbar: shell icons (bitmap regime) and pen glyphs (vector regime).
        c.icon("icon_folder16", SIID_FOLDER, 8, 30, 16)?;
        c.icon("icon_doc16", SIID_DOCNOASSOC, 32, 30, 16)?;
        c.icon("icon_drive16", SIID_DRIVEFIXED, 56, 30, 16)?;
        c.icon("icon_printer32", SIID_PRINTER, 96, 26, 32)?;
        c.glyph("vec_gear", "gear", 150, 28, 24);
        c.glyph("vec_lens", "lens", 180, 28, 24);
        c.glyph("vec_arrow", "arrow", 210, 28, 24);

        // Document text: a Latin monospace line and a Japanese line, the
        // Notepad regime where hinting changes the glyph shapes per size.
        c.text(
            "text_latin",
            mono,
            "The quick brown fox jumps over the lazy dog.",
            8,
            70,
            0x0000_0000,
        );
        c.text(
            "text_digits",
            mono,
            "0123456789 report.txt 2026-11-02",
            8,
            90,
            0x0000_0000,
        );
        c.text(
            "text_jp",
            ui,
            "メキキは画面を見て操作します。",
            8,
            110,
            0x0000_0000,
        );

        // A labelled field.
        c.text("label_name", ui, "名前(N):", 8, 150, 0x0000_0000);
        let field = c.rect(70, 146, 200, 24);
        c.fill(&field, 0x00FF_FFFF);
        let border = c.s(1).max(1);
        unsafe {
            let pen = CreatePen(PS_SOLID, border, COLORREF(0x007A_7A7A));
            let old_pen = SelectObject(c.hdc, pen.into());
            let hollow = windows::Win32::Graphics::Gdi::GetStockObject(
                windows::Win32::Graphics::Gdi::NULL_BRUSH,
            );
            let old_brush = SelectObject(c.hdc, hollow);
            let _ = Rectangle(c.hdc, field.left, field.top, field.right, field.bottom);
            SelectObject(c.hdc, old_brush);
            SelectObject(c.hdc, old_pen);
            let _ = DeleteObject(pen.into());
        }
        c.elements.push(Element {
            name: "edit_name",
            kind: "edit",
            rect: field,
        });
        c.text("edit_value", ui, "report.txt", 76, 150, 0x0000_0000);

        // Buttons, bottom right: Latin and Japanese labels.
        c.button("btn_ok", ui, "OK", (230, 262, 70, 26));
        c.button("btn_cancel", ui, "キャンセル", (310, 262, 80, 26));

        unsafe {
            let _ = DeleteObject(ui.into());
            let _ = DeleteObject(mono.into());
        }
        Ok(c)
    }

    /// Refuse a fixture in which an element came out flat.
    ///
    /// A stock icon id that resolves to nothing draws nothing, and the
    /// template cut from that rectangle would be rejected at load time
    /// (`Error::FlatPattern`) or, worse, match anything. Better to fail here
    /// than to commit a hole.
    fn check_not_flat(c: &Canvas, luma: &[u8]) -> Result<(), String> {
        for e in &c.elements {
            let mut min = u8::MAX;
            let mut max = u8::MIN;
            for y in e.rect.top..e.rect.bottom {
                for x in e.rect.left..e.rect.right {
                    let v = luma[(y * c.width + x) as usize];
                    min = min.min(v);
                    max = max.max(v);
                }
            }
            if max - min < 16 {
                return Err(format!(
                    "{} at {}%: the element is flat (luma range {min}..{max})",
                    e.name,
                    (c.scale * 100.0).round()
                ));
            }
        }
        Ok(())
    }

    fn write_outputs(c: &Canvas, percent: u32, out: &Path) -> Result<(), String> {
        let luma = c.to_luma8();
        check_not_flat(c, &luma)?;
        let png = out.join(format!("{percent:03}.png"));
        image::save_buffer(
            &png,
            &luma,
            c.width as u32,
            c.height as u32,
            image::ColorType::L8,
        )
        .map_err(|e| format!("{}: {e}", png.display()))?;

        let mut json = String::new();
        let _ = writeln!(json, "{{");
        let _ = writeln!(json, "  \"percent\": {percent},");
        let _ = writeln!(json, "  \"scale\": {},", f64::from(percent) / 100.0);
        let _ = writeln!(json, "  \"size\": [{}, {}],", c.width, c.height);
        let _ = writeln!(
            json,
            "  \"luma\": \"0.299 R + 0.587 G + 0.114 B, rounded\","
        );
        let _ = writeln!(json, "  \"elements\": [");
        for (i, e) in c.elements.iter().enumerate() {
            let comma = if i + 1 < c.elements.len() { "," } else { "" };
            let _ = writeln!(
                json,
                "    {{\"name\": \"{}\", \"kind\": \"{}\", \"rect\": [{}, {}, {}, {}]}}{comma}",
                e.name,
                e.kind,
                e.rect.left,
                e.rect.top,
                e.rect.right - e.rect.left,
                e.rect.bottom - e.rect.top
            );
        }
        let _ = writeln!(json, "  ]");
        let _ = writeln!(json, "}}");
        let path = out.join(format!("{percent:03}.json"));
        std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
        println!(
            "{} {}x{} ({} elements)",
            png.display(),
            c.width,
            c.height,
            c.elements.len()
        );
        Ok(())
    }

    pub fn run() -> Result<(), String> {
        let mut out = PathBuf::from("testdata/golden-dpi/captures");
        let mut scales = vec![100u32, 125, 150, 175, 200];
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--out" => out = PathBuf::from(args.next().ok_or("--out needs a path")?),
                "--scales" => {
                    scales = args
                        .next()
                        .ok_or("--scales needs a list")?
                        .split(',')
                        .map(|s| s.trim().parse::<u32>().map_err(|e| format!("{s}: {e}")))
                        .collect::<Result<_, _>>()?;
                }
                other => return Err(format!("unknown argument {other}")),
            }
        }
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        for percent in scales {
            let canvas = draw(f64::from(percent) / 100.0)?;
            write_outputs(&canvas, percent, &out)?;
        }
        Ok(())
    }
}
