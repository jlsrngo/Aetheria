use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VseStrip {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub channel: i32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub mute: bool,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VseChannelHeader {
    pub index: i32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StripRect {
    pub id: String,
    pub x: f32,
    pub width: f32,
    pub lane: usize,
    pub channel: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioPeak {
    pub min: f32,
    pub max: f32,
}

pub fn frame_to_x(frame: i32, px_per_frame: f32, origin_x: f32) -> f32 {
    origin_x + frame as f32 * px_per_frame
}

pub fn x_to_frame(x: f32, px_per_frame: f32, origin_x: f32, min_frame: i32) -> i32 {
    if !(px_per_frame > 0.0) {
        return min_frame;
    }
    ((x - origin_x) / px_per_frame).floor().max(min_frame as f32) as i32
}

pub fn fit_px_per_frame(start: i32, end: i32, viewport_width: f32) -> f32 {
    let span = (end - start).max(1) as f32;
    (viewport_width / span).max(0.01)
}

pub fn timeline_lanes(strips: &[VseStrip]) -> Vec<i32> {
    let mut set = BTreeSet::new();
    for s in strips {
        set.insert(s.channel);
    }
    set.into_iter().rev().collect()
}

pub fn layout_strip_rects(strips: &[VseStrip], px_per_frame: f32, origin_x: f32) -> Vec<StripRect> {
    let lanes = timeline_lanes(strips);
    let lane_of: HashMap<i32, usize> = lanes.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    strips
        .iter()
        .map(|s| StripRect {
            id: s.id.clone(),
            x: frame_to_x(s.start_frame, px_per_frame, origin_x),
            width: ((s.end_frame - s.start_frame + 1) as f32 * px_per_frame).max(2.0),
            lane: lane_of.get(&s.channel).copied().unwrap_or(0),
            channel: s.channel,
        })
        .collect()
}

pub fn snap_targets(strips: &[VseStrip], playhead_frame: i32) -> Vec<i32> {
    let mut set = BTreeSet::new();
    set.insert(playhead_frame);
    for s in strips {
        set.insert(s.start_frame);
        set.insert(s.end_frame);
    }
    set.into_iter().collect()
}

pub fn snap_frame(frame: i32, targets: &[i32], threshold_frames: i32) -> i32 {
    let mut best: Option<i32> = None;
    let mut best_d = threshold_frames;
    for &t in targets {
        let d = (t - frame).abs();
        if d <= best_d {
            best_d = d;
            best = Some(t);
        }
    }
    best.unwrap_or(frame)
}

pub fn clamp_playhead(frame: i32, min_frame: i32, max_frame: i32) -> i32 {
    if max_frame < min_frame {
        return min_frame;
    }
    frame.clamp(min_frame, max_frame)
}

pub fn format_timecode(frame: i32, fps: f32) -> String {
    let fps_i = (fps.round() as i32).max(1);
    let mut total = frame.max(0);
    let f = total % fps_i;
    total /= fps_i;
    let s = total % 60;
    let m = (total / 60) % 60;
    let h = total / 3600;
    format!("{h:02}:{m:02}:{s:02}:{f:02}")
}

pub fn waveform_buckets(samples: &[f32], buckets: usize) -> Vec<AudioPeak> {
    if buckets == 0 {
        return Vec::new();
    }
    if samples.is_empty() {
        return vec![AudioPeak { min: 0.0, max: 0.0 }; buckets];
    }
    let mut out = Vec::with_capacity(buckets);
    let len = samples.len();
    for b in 0..buckets {
        let start = (b * len) / buckets;
        let end = (((b + 1) * len) / buckets).max(start + 1).min(len);
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &v in &samples[start..end] {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        out.push(AudioPeak { min: lo, max: hi });
    }
    out
}

pub fn channel_label(channel: i32, headers: &[VseChannelHeader]) -> String {
    headers
        .iter()
        .find(|h| h.index == channel && !h.name.is_empty())
        .map(|h| h.name.clone())
        .unwrap_or_else(|| format!("CH{channel}"))
}

pub fn visible_strips_at_frame(strips: &[VseStrip], frame: i32) -> Vec<&VseStrip> {
    let mut active: Vec<&VseStrip> = strips
        .iter()
        .filter(|s| !s.mute && frame >= s.start_frame && frame <= s.end_frame)
        .collect();
    active.sort_by(|a, b| {
        a.channel
            .cmp(&b.channel)
            .then_with(|| a.start_frame.cmp(&b.start_frame))
            .then_with(|| a.id.cmp(&b.id))
    });
    active
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VseState {
    pub strips: Vec<VseStrip>,
    pub channel_headers: Vec<VseChannelHeader>,
    pub audio_peaks: Vec<AudioPeak>,
    pub playhead_frame: i32,
    pub fps: f32,
    pub selected_strip_id: Option<String>,
}

impl Default for VseState {
    fn default() -> Self {
        Self {
            strips: Vec::new(),
            channel_headers: Vec::new(),
            audio_peaks: Vec::new(),
            playhead_frame: 0,
            fps: 24.0,
            selected_strip_id: None,
        }
    }
}

impl VseState {
    pub fn frame_range(&self) -> (i32, i32) {
        if self.strips.is_empty() {
            return (0, 96);
        }
        let min_f = self.strips.iter().map(|s| s.start_frame).min().unwrap_or(0);
        let max_f = self.strips.iter().map(|s| s.end_frame).max().unwrap_or(96);
        (min_f, max_f)
    }

    pub fn seek(&mut self, frame: i32) {
        let (min_f, max_f) = self.frame_range();
        self.playhead_frame = clamp_playhead(frame, min_f, max_f);
    }

    pub fn toggle_selected_mute(&mut self) {
        if let Some(id) = self.selected_strip_id.as_deref() {
            if let Some(strip) = self.strips.iter_mut().find(|s| s.id == id) {
                strip.mute = !strip.mute;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vse_timecode_lanes_snapping_and_visibility() {
        assert_eq!(format_timecode(0, 24.0), "00:00:00:00");
        assert_eq!(format_timecode(25, 24.0), "00:00:01:01");

        let strips = vec![
            VseStrip {
                id: "s1".to_string(),
                name: "Shot 1".to_string(),
                kind: "video".to_string(),
                channel: 2,
                start_frame: 0,
                end_frame: 48,
                mute: false,
                locked: false,
            },
            VseStrip {
                id: "a1".to_string(),
                name: "VO".to_string(),
                kind: "audio".to_string(),
                channel: 1,
                start_frame: 12,
                end_frame: 36,
                mute: false,
                locked: false,
            },
            VseStrip {
                id: "m1".to_string(),
                name: "Muted".to_string(),
                kind: "audio".to_string(),
                channel: 3,
                start_frame: 0,
                end_frame: 48,
                mute: true,
                locked: false,
            },
        ];

        assert_eq!(timeline_lanes(&strips), vec![3, 2, 1]);
        let vis = visible_strips_at_frame(&strips, 20);
        assert_eq!(vis.len(), 2);
        assert_eq!(vis[0].id, "a1");
        assert_eq!(vis[1].id, "s1");

        let targets = snap_targets(&strips, 24);
        assert_eq!(snap_frame(14, &targets, 3), 12);
        assert_eq!(snap_frame(40, &targets, 2), 40);

        let peaks = waveform_buckets(&[-0.5, 0.25, 0.8, -0.2], 2);
        assert_eq!(peaks.len(), 2);
        assert_eq!(peaks[0], AudioPeak { min: -0.5, max: 0.25 });
        assert_eq!(peaks[1], AudioPeak { min: -0.2, max: 0.8 });
    }
}
