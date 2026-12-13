//! VSE proxies & timecodes (`scene_core::sequencer::proxy`, K-CMP14.1).
//!
//! Proxy playback scales: Blender renders preview proxies at
//! 25 %/50 %/75 %/100 % of the strip resolution. Generation here is a
//! box-average downscale of the decoded source image; preview
//! evaluation upscales back to the accumulator canvas when one
//! exists (documented v1 — no on-disk proxy files yet).
//!
//! Timecodes: Record Run counts from the sequence start frame,
//! Free Run from frame zero. Non-drop-frame counting only in v1
//! (NTSC drop-frame is deferred; the `:` separator signals non-drop).

use crate::compositor::FloatImage;
use serde::{Deserialize, Serialize};

/// Proxy resolution scale (K-CMP14.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyScale {
    P25,
    P50,
    P75,
    #[default]
    Full,
}

impl ProxyScale {
    /// Linear fraction of the source dimensions.
    pub fn fraction(&self) -> f32 {
        match self {
            ProxyScale::P25 => 0.25,
            ProxyScale::P50 => 0.5,
            ProxyScale::P75 => 0.75,
            ProxyScale::Full => 1.0,
        }
    }

    /// Blender-style percentage label.
    pub fn label(&self) -> &'static str {
        match self {
            ProxyScale::P25 => "25%",
            ProxyScale::P50 => "50%",
            ProxyScale::P75 => "75%",
            ProxyScale::Full => "100%",
        }
    }
}

/// Target dimension for a proxy axis: `round(dim * fraction)`, min 1.
fn proxy_dim(dim: u32, scale: ProxyScale) -> u32 {
    ((dim as f32 * scale.fraction()).round() as u32).max(1)
}

/// Box-average downscale to the proxy size (K-CMP14.1). Each output
/// pixel averages its source box (edge boxes are clamped). `Full`
/// returns a clone.
pub fn downscale_box(img: &FloatImage, scale: ProxyScale) -> FloatImage {
    if scale == ProxyScale::Full || img.width == 0 || img.height == 0 {
        return img.clone();
    }
    let dw = proxy_dim(img.width, scale).min(img.width);
    let dh = proxy_dim(img.height, scale).min(img.height);
    let mut data = vec![0.0f32; (dw as usize) * (dh as usize) * 4];
    for y in 0..dh {
        let y0 = (y * img.height / dh) as usize;
        let y1 = (((y + 1) * img.height / dh) as usize).max(y0 + 1).min(img.height as usize);
        for x in 0..dw {
            let x0 = (x * img.width / dw) as usize;
            let x1 = (((x + 1) * img.width / dw) as usize).max(x0 + 1).min(img.width as usize);
            let mut acc = [0.0f32; 4];
            let mut n = 0.0f32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let si = (sy * img.width as usize + sx) * 4;
                    for ch in 0..4 {
                        acc[ch] += img.data[si + ch];
                    }
                    n += 1.0;
                }
            }
            let di = ((y * dw + x) * 4) as usize;
            if n > 0.0 {
                for ch in 0..4 {
                    data[di + ch] = acc[ch] / n;
                }
            }
        }
    }
    FloatImage {
        width: dw,
        height: dh,
        data,
    }
}

/// Bilinear upscale to an exact target size (K-CMP14.1 preview
/// restore): pixel-center mapping with edge clamping.
pub fn upscale_bilinear(img: &FloatImage, width: u32, height: u32) -> FloatImage {
    if img.width == width && img.height == height {
        return img.clone();
    }
    let mut data = vec![0.0f32; (width as usize) * (height as usize) * 4];
    if img.width == 0 || img.height == 0 || width == 0 || height == 0 {
        return FloatImage {
            width,
            height,
            data,
        };
    }
    for y in 0..height {
        let sy = ((y as f32 + 0.5) * img.height as f32 / height as f32 - 0.5)
            .clamp(0.0, (img.height - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min((img.height - 1) as usize);
        let fy = sy - y0 as f32;
        for x in 0..width {
            let sx = ((x as f32 + 0.5) * img.width as f32 / width as f32 - 0.5)
                .clamp(0.0, (img.width - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min((img.width - 1) as usize);
            let fx = sx - x0 as f32;
            let mut px = [0.0f32; 4];
            for (cx, cy, w) in [
                (x0, y0, (1.0 - fx) * (1.0 - fy)),
                (x1, y0, fx * (1.0 - fy)),
                (x0, y1, (1.0 - fx) * fy),
                (x1, y1, fx * fy),
            ] {
                let si = (cy * img.width as usize + cx) * 4;
                for ch in 0..4 {
                    px[ch] += img.data[si + ch] * w;
                }
            }
            let di = ((y * width + x) * 4) as usize;
            data[di..di + 4].copy_from_slice(&px);
        }
    }
    FloatImage {
        width,
        height,
        data,
    }
}

/// Timecode counting mode (K-CMP14.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimecodeMode {
    /// Counts from the sequence start frame (reference passed in).
    RecordRun,
    /// Counts from timeline frame zero (absolute).
    #[default]
    FreeRun,
}

/// Broken-down non-drop-frame timecode (K-CMP14.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timecode {
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub frames: u32,
}

impl Timecode {
    /// `HH:MM:SS:FF` (colon before frames = non-drop, v1).
    pub fn to_display(&self) -> String {
        format!(
            "{:02}:{:02}:{:02}:{:02}",
            self.hours, self.minutes, self.seconds, self.frames
        )
    }
}

/// Converts a timeline frame to a timecode (K-CMP14.1). `fps` is
/// rounded to the nearest integer frame rate and must be in
/// `1..=1000`. Record Run subtracts `reference_start_frame` first;
/// results before zero are `[CHECK]`.
pub fn frame_to_timecode(
    frame: i64,
    fps: f32,
    mode: TimecodeMode,
    reference_start_frame: i64,
) -> Result<Timecode, String> {
    if !fps.is_finite() {
        return Err(format!("[CHECK] timecode fps must be finite (got {fps})"));
    }
    let fps_i = fps.round() as i64;
    if fps_i < 1 || fps_i > 1000 {
        return Err(format!(
            "[CHECK] timecode fps must round into 1..=1000 (got {fps})"
        ));
    }
    let counted = match mode {
        TimecodeMode::FreeRun => frame,
        TimecodeMode::RecordRun => frame - reference_start_frame,
    };
    if counted < 0 {
        return Err(format!(
            "[CHECK] timecode frame {frame} is before the {} reference {reference_start_frame}",
            match mode {
                TimecodeMode::FreeRun => "free-run",
                TimecodeMode::RecordRun => "record-run",
            }
        ));
    }
    let total_seconds = counted / fps_i;
    Ok(Timecode {
        hours: (total_seconds / 3600) as u32,
        minutes: ((total_seconds % 3600) / 60) as u32,
        seconds: (total_seconds % 60) as u32,
        frames: (counted % fps_i) as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img1x(values: &[f32]) -> FloatImage {
        let mut data = Vec::new();
        for &v in values {
            data.extend_from_slice(&[v, 0.0, 0.0, 1.0]);
        }
        FloatImage {
            width: values.len() as u32,
            height: 1,
            data,
        }
    }

    #[test]
    fn proxy_downscale_box_averages() {
        let src = img1x(&[0.0, 0.25, 0.5, 0.75]);
        let out = downscale_box(&src, ProxyScale::P50);
        assert_eq!((out.width, out.height), (2, 1));
        assert!((out.data[0] - 0.125).abs() < 1e-6, "pair mean 0: {}", out.data[0]);
        assert!((out.data[4] - 0.625).abs() < 1e-6, "pair mean 1: {}", out.data[4]);
        assert!((out.data[3] - 1.0).abs() < 1e-6, "alpha preserved");
        // Full returns a clone.
        assert_eq!(downscale_box(&src, ProxyScale::Full), src);
        // 4x4 constant stays constant at 25%.
        let c = FloatImage {
            width: 4,
            height: 4,
            data: vec![0.3, 0.6, 0.9, 1.0].repeat(16),
        };
        let small = downscale_box(&c, ProxyScale::P25);
        assert_eq!((small.width, small.height), (1, 1));
        assert!((small.data[0] - 0.3).abs() < 1e-6);
        assert_eq!(ProxyScale::P50.label(), "50%");
        assert_eq!(ProxyScale::P25.fraction(), 0.25);
    }

    #[test]
    fn proxy_upscale_bilinear_centers() {
        let src = img1x(&[0.0, 1.0]);
        let out = upscale_bilinear(&src, 4, 1);
        assert_eq!(out.width, 4);
        let expected = [0.0, 0.25, 0.75, 1.0];
        for (i, e) in expected.iter().enumerate() {
            assert!((out.data[i * 4] - e).abs() < 1e-6, "px{i}: {} != {e}", out.data[i * 4]);
        }
    }

    #[test]
    fn timecode_modes_and_validation() {
        let tc = frame_to_timecode(3723, 25.0, TimecodeMode::FreeRun, 0).unwrap();
        assert_eq!(tc.to_display(), "00:02:28:23");
        assert_eq!((tc.hours, tc.minutes, tc.seconds, tc.frames), (0, 2, 28, 23));
        // Record run counts relative to the sequence start.
        let rec = frame_to_timecode(1125, 25.0, TimecodeMode::RecordRun, 100).unwrap();
        assert_eq!(rec.to_display(), "00:00:41:00");
        let free = frame_to_timecode(1125, 25.0, TimecodeMode::FreeRun, 100).unwrap();
        assert_eq!(free.to_display(), "00:00:45:00");
        // Hours roll over.
        let h = frame_to_timecode(90_000, 25.0, TimecodeMode::FreeRun, 0).unwrap();
        assert_eq!(h.to_display(), "01:00:00:00");
        // Validation.
        assert!(frame_to_timecode(-1, 25.0, TimecodeMode::FreeRun, 0).is_err());
        assert!(frame_to_timecode(10, 25.0, TimecodeMode::RecordRun, 100).is_err());
        assert!(frame_to_timecode(10, 0.0, TimecodeMode::FreeRun, 0).is_err());
        assert!(frame_to_timecode(10, f32::NAN, TimecodeMode::FreeRun, 0).is_err());
    }
}
