//! Resampling a template to another scale.
//!
//! The scale search (`Pattern::with_scales`) matches a template captured at
//! one display scale against a screen drawn at another. The template is
//! resampled, never the screen: a template is a few thousand pixels, a 4K
//! frame is eight million, and the measured difference between the two
//! strategies on icons was within noise (`docs/maintenance/scale-matching-findings.md`).
//!
//! # Conventions shared with the goldens
//!
//! `testdata/golden-scale` and `testdata/golden-dpi` were resized with OpenCV
//! and the rules are written in their manifests:
//!
//! - size: `floor(v * s + 0.5)` per axis ([`scaled_len`]);
//! - down: `INTER_AREA`, up: `INTER_LINEAR`.
//!
//! A downscale is an **area average** ([`area_downscale`]): every output
//! pixel is the mean of the source pixels under its footprint, with
//! fractional weights at the edges. That is the definition of `INTER_AREA`,
//! and for an integer ratio it is exactly the box average the pyramid uses.
//! The `image` crate's triangle filter was tried first and rejected: it widens
//! its support with the ratio, blurs more than a box, and cost 0.02 of ZMD
//! against the goldens at 0.5x.
//!
//! An upscale is bilinear through the `image` crate's triangle filter, the
//! same kernel as `INTER_LINEAR`. Neither direction is bit-identical to
//! OpenCV (summation order, edge handling), so the tests compare with the
//! manifests' `tolerance.resampler` rather than exactly.

use image::imageops::FilterType;
use image::{ImageBuffer, Luma};
use mekiki_matching::Image;

/// A side of the template after scaling: `floor(v * s + 0.5)`.
///
/// Python's `round` is banker's rounding, so the generators spell the rule out
/// the same way. Keep the two in step.
pub fn scaled_len(v: u32, scale: f64) -> u32 {
    (f64::from(v) * scale + 0.5).floor() as u32
}

/// Resample `src` to `scale` times its size.
///
/// Returns `None` when either side would come out as 0 pixels.
pub fn resample(src: &Image<'_>, scale: f64) -> Option<Image<'static>> {
    let w = scaled_len(src.width, scale);
    let h = scaled_len(src.height, scale);
    if w == 0 || h == 0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    if (w, h) == (src.width, src.height) {
        return Some(src.clone().into_owned());
    }
    if w <= src.width && h <= src.height {
        return Some(area_downscale(src, w, h));
    }

    let buffer: ImageBuffer<Luma<f32>, Vec<f32>> =
        ImageBuffer::from_raw(src.width, src.height, src.data.to_vec())?;
    let resized = image::imageops::resize(&buffer, w, h, FilterType::Triangle);
    Some(Image::new(resized.into_raw(), w, h))
}

/// The weights of one output row or column over the source: for output
/// index `i` the source footprint is `[i * n / m, (i + 1) * n / m)`, and a
/// source pixel contributes the length of its overlap with it.
fn area_weights(src_len: u32, dst_len: u32) -> Vec<Vec<(usize, f32)>> {
    let ratio = f64::from(src_len) / f64::from(dst_len);
    (0..dst_len)
        .map(|i| {
            let start = f64::from(i) * ratio;
            let end = (f64::from(i) + 1.0) * ratio;
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(src_len as usize);
            let mut weights = Vec::with_capacity(last - first);
            for j in first..last {
                let lo = start.max(j as f64);
                let hi = end.min(j as f64 + 1.0);
                if hi > lo {
                    weights.push((j, ((hi - lo) / ratio) as f32));
                }
            }
            weights
        })
        .collect()
}

/// Shrink to `w` x `h` by averaging the source area under each output pixel.
/// Separable: rows first, then columns.
fn area_downscale(src: &Image<'_>, w: u32, h: u32) -> Image<'static> {
    let sw = src.width as usize;
    let xs = area_weights(src.width, w);
    let ys = area_weights(src.height, h);

    // Horizontal pass: src.height rows of w pixels.
    let mut rows = vec![0.0f32; w as usize * src.height as usize];
    for y in 0..src.height as usize {
        let row = &src.data[y * sw..(y + 1) * sw];
        for (x, weights) in xs.iter().enumerate() {
            rows[y * w as usize + x] = weights.iter().map(|&(j, wt)| row[j] * wt).sum();
        }
    }

    // Vertical pass.
    let mut out = vec![0.0f32; w as usize * h as usize];
    for (y, weights) in ys.iter().enumerate() {
        for x in 0..w as usize {
            out[y * w as usize + x] = weights
                .iter()
                .map(|&(j, wt)| rows[j * w as usize + x] * wt)
                .sum();
        }
    }
    Image::new(out, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_rule_rounds_half_up() {
        assert_eq!(scaled_len(16, 0.5), 8);
        assert_eq!(scaled_len(16, 2.0 / 3.0), 11); // 10.67
        assert_eq!(scaled_len(16, 0.8), 13); // 12.8
        assert_eq!(scaled_len(15, 0.5), 8); // 7.5 rounds up, not to even
        assert_eq!(scaled_len(64, 1.25), 80);
        assert_eq!(scaled_len(24, 1.25), 30);
    }

    #[test]
    fn identity_scale_is_a_copy() {
        let src = Image::new(vec![0.1, 0.2, 0.3, 0.4], 2, 2);
        let out = resample(&src, 1.0).unwrap();
        assert_eq!(out.data.as_ref(), src.data.as_ref());
    }

    #[test]
    fn downscale_averages() {
        // A 4x4 checkerboard of 0 and 1 halves to a flat 0.5.
        let data: Vec<f32> = (0..16).map(|i| ((i % 2) ^ (i / 4 % 2)) as f32).collect();
        let src = Image::new(data, 4, 4);
        let out = resample(&src, 0.5).unwrap();
        assert_eq!((out.width, out.height), (2, 2));
        for v in out.data.iter() {
            assert!((v - 0.5).abs() < 1e-5, "{v}");
        }
    }

    #[test]
    fn integer_downscale_is_the_box_average() {
        // 4x2 -> 2x1: each output is the mean of a 2x2 block.
        let src = Image::new(vec![1.0, 3.0, 5.0, 7.0, 2.0, 4.0, 6.0, 8.0], 4, 2);
        let out = resample(&src, 0.5).unwrap();
        assert_eq!((out.width, out.height), (2, 1));
        assert!((out.data[0] - 2.5).abs() < 1e-6, "{}", out.data[0]);
        assert!((out.data[1] - 6.5).abs() < 1e-6, "{}", out.data[1]);
    }

    #[test]
    fn fractional_downscale_weights_sum_to_one() {
        for (src, dst) in [(16, 11), (64, 43), (24, 19), (10, 3)] {
            for weights in area_weights(src, dst) {
                let total: f32 = weights.iter().map(|w| w.1).sum();
                assert!((total - 1.0).abs() < 1e-5, "{src}->{dst}: {total}");
            }
        }
        // A flat image stays flat under any ratio.
        let src = Image::new(vec![0.37; 64 * 24], 64, 24);
        let out = resample(&src, 2.0 / 3.0).unwrap();
        assert_eq!((out.width, out.height), (43, 16));
        for v in out.data.iter() {
            assert!((v - 0.37).abs() < 1e-5);
        }
    }

    #[test]
    fn degenerate_scales_are_refused() {
        let src = Image::new(vec![0.5; 4], 2, 2);
        assert!(resample(&src, 0.1).is_none());
        assert!(resample(&src, 0.0).is_none());
        assert!(resample(&src, -1.0).is_none());
        assert!(resample(&src, f64::NAN).is_none());
    }
}
