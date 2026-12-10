//! VSE-style strip stack (`scene_core::sequencer::strips`, roadmap M19).
//!
//! Full strip taxonomy mirroring Blender's `DNA_sequence_types.h`
//! (`STRIP_TYPE_IMAGE/META/SCENE/MOVIE/SOUND/MOVIECLIP/MASK/CROSS/ADD/SUB/…`):
//! nested meta strips, sound/movieclip/mask strips, channel ordering, blend modes,
//! opacity/mute inheritance through meta nesting, and per-strip speed retiming.
//!
//! The shot-camera timeline in `super` remains the 3D scene sequencing authority;
//! this module is the editorial strip layer used to assemble shots, audio, and
//! overlays on a frame timeline.

use serde::{Deserialize, Serialize};

/// Strip kind (Blender `StripType` taxonomy, verified in `DNA_sequence_types.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StripKind {
    Image,
    /// Nesting meta strip: contains child strips evaluated in meta-local time.
    Meta,
    Scene,
    Movie,
    Sound,
    MovieClip,
    Mask,
    /// Transition/generator strip (cross/add/subtract family lives in `StripBlend`).
    Transition,
}

/// How a strip blends into the channels below it (Blender strip blend modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StripBlend {
    #[default]
    AlphaOver,
    Cross,
    Add,
    Subtract,
    Multiply,
}

/// One editorial strip. Meta strips nest children evaluated in meta-local time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Strip {
    pub id: String,
    pub name: String,
    pub kind: StripKind,
    pub channel: i32,
    pub start_frame: i32,
    pub end_frame: i32,
    #[serde(default)]
    pub blend: StripBlend,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub mute: bool,
    /// Retime factor applied to source-frame mapping (`1.0` = real time).
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// Nested strips (meta strips only; ignored for leaf kinds).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Strip>,
}

fn default_opacity() -> f32 {
    1.0
}

fn default_speed() -> f32 {
    1.0
}

impl Strip {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: StripKind,
        channel: i32,
        start_frame: i32,
        end_frame: i32,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            channel,
            start_frame,
            end_frame,
            blend: StripBlend::AlphaOver,
            opacity: 1.0,
            mute: false,
            speed: 1.0,
            children: Vec::new(),
        }
    }

    pub fn meta(
        id: impl Into<String>,
        name: impl Into<String>,
        channel: i32,
        start_frame: i32,
        end_frame: i32,
        children: Vec<Strip>,
    ) -> Self {
        Self {
            kind: StripKind::Meta,
            children,
            ..Strip::new(id, name, StripKind::Meta, channel, start_frame, end_frame)
        }
    }

    fn validate(&self, seen: &mut Vec<String>) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[CHECK] Strip id must not be empty".into());
        }
        if self.end_frame < self.start_frame {
            return Err(format!(
                "[CHECK] Strip '{}' end frame {} is before start frame {}",
                self.id, self.end_frame, self.start_frame
            ));
        }
        if !self.opacity.is_finite() || !(self.speed > 0.0 && self.speed.is_finite()) {
            return Err(format!("[CHECK] Strip '{}' has invalid opacity/speed", self.id));
        }
        if seen.contains(&self.id) {
            return Err(format!("[CHECK] Duplicate strip id '{}'", self.id));
        }
        seen.push(self.id.clone());
        for child in &self.children {
            child.validate(seen)?;
        }
        Ok(())
    }

    fn is_active_at(&self, axis_frame: f32) -> bool {
        !self.mute && axis_frame >= self.start_frame as f32 && axis_frame <= self.end_frame as f32
    }

    /// Source frame mapped from a timeline-axis frame through this strip's retiming.
    fn source_frame_at(&self, axis_frame: f32) -> i32 {
        self.start_frame + ((axis_frame - self.start_frame as f32) * self.speed).round() as i32
    }
}

/// A leaf strip resolved at one timeline frame (meta groups flattened away).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedStrip {
    pub id: String,
    pub kind: StripKind,
    pub channel: i32,
    /// Source frame after retiming through every ancestor meta strip.
    pub source_frame: i32,
    /// Opacity accumulated through meta ancestors (product), clamped `0..=1`.
    pub opacity: f32,
    pub blend: StripBlend,
}

/// Ordered strip stack (the editorial timeline document).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StripStack {
    pub strips: Vec<Strip>,
}

impl StripStack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a strip after validating the whole tree (ids unique, ranges sane).
    pub fn add_strip(&mut self, strip: Strip) -> Result<(), String> {
        let mut seen = Vec::new();
        for existing in &self.strips {
            existing.validate(&mut seen)?;
        }
        strip.validate(&mut seen)?;
        self.strips.push(strip);
        Ok(())
    }

    /// Overall frame span across top-level strips, if any.
    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let mut first: Option<i32> = None;
        let mut last: Option<i32> = None;
        for s in &self.strips {
            first = Some(first.map_or(s.start_frame, |f| f.min(s.start_frame)));
            last = Some(last.map_or(s.end_frame, |l| l.max(s.end_frame)));
        }
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    /// Leaf strips active at `frame`, flattened through metas and sorted by
    /// `(channel, start_frame, id)` — the order a compositor consumes them.
    pub fn strips_at(&self, frame: i32) -> Vec<ResolvedStrip> {
        let mut out = Vec::new();
        for strip in &self.strips {
            collect_active(strip, frame as f32, 1.0, &mut out);
        }
        out.sort_by(|a, b| {
            a.channel
                .cmp(&b.channel)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }
}

fn collect_active(strip: &Strip, axis_frame: f32, opacity_product: f32, out: &mut Vec<ResolvedStrip>) {
    if !strip.is_active_at(axis_frame) {
        return;
    }
    let opacity = (opacity_product * strip.opacity).clamp(0.0, 1.0);
    if strip.kind == StripKind::Meta {
        // Children live in meta-local time: remap the axis frame through meta retiming.
        let meta_local = strip.source_frame_at(axis_frame) as f32;
        for child in &strip.children {
            collect_active(child, meta_local, opacity, out);
        }
        return;
    }
    out.push(ResolvedStrip {
        id: strip.id.clone(),
        kind: strip.kind,
        channel: strip.channel,
        source_frame: strip.source_frame_at(axis_frame),
        opacity,
        blend: strip.blend,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_nesting_opacity_and_retiming_flatten_correctly() {
        let mut stack = StripStack::new();
        let mut inner = Strip::new("shot1", "Shot 1", StripKind::Scene, 1, 0, 47);
        inner.speed = 2.0;
        let mut meta = Strip::meta("seq", "Main Sequence", 2, 10, 57, vec![inner]);
        meta.opacity = 0.5;
        stack.add_strip(meta).unwrap();
        stack
            .add_strip(Strip::new("vo", "Voiceover", StripKind::Sound, 3, 10, 57))
            .unwrap();
        stack
            .add_strip(Strip::new("title", "Title", StripKind::Image, 4, 20, 29))
            .unwrap();

        // Frame 20 (global): meta active (10..=57); meta-local frame = 20 at speed 1;
        // child (0..=47, speed 2) source frame = 0 + (20-0)*2 = 40.
        let at20 = stack.strips_at(20);
        assert_eq!(at20.len(), 3);
        assert_eq!(at20[0].id, "shot1");
        assert_eq!(at20[0].source_frame, 40);
        assert!((at20[0].opacity - 0.5).abs() < 1e-6, "meta opacity multiplies through");
        assert_eq!(at20[1].id, "vo");
        assert_eq!(at20[1].kind, StripKind::Sound);
        assert_eq!(at20[2].id, "title");

        // Before the meta starts, nothing resolves.
        assert!(stack.strips_at(9).is_empty());
        assert_eq!(stack.frame_range(), Some((10, 57)));
    }

    #[test]
    fn validation_rejects_bad_ranges_and_duplicate_ids() {
        let mut stack = StripStack::new();
        assert!(stack
            .add_strip(Strip::new("bad", "Bad", StripKind::Image, 1, 10, 5))
            .is_err());
        stack
            .add_strip(Strip::new("a", "A", StripKind::Image, 1, 0, 10))
            .unwrap();
        assert!(stack
            .add_strip(Strip::new("a", "Dup", StripKind::Image, 1, 0, 10))
            .is_err());

        // Duplicate nested inside a meta is also rejected.
        let meta = Strip::meta(
            "m",
            "M",
            1,
            0,
            10,
            vec![Strip::new("a", "Nested dup", StripKind::Scene, 1, 0, 5)],
        );
        assert!(stack.add_strip(meta).is_err());
    }

    #[test]
    fn muted_strips_and_muted_meta_hide_children() {
        let mut stack = StripStack::new();
        let mut muted = Strip::new("m", "Muted", StripKind::Movie, 1, 0, 100);
        muted.mute = true;
        stack.add_strip(muted).unwrap();
        let mut meta = Strip::meta(
            "g",
            "Group",
            2,
            0,
            100,
            vec![Strip::new("kid", "Kid", StripKind::Scene, 2, 0, 100)],
        );
        meta.mute = true;
        stack.add_strip(meta).unwrap();
        assert!(stack.strips_at(50).is_empty());
    }
}
