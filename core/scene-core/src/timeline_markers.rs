//! Timeline markers + named camera objects + deterministic camera
//! switching (`scene_core::timeline_markers`, K-WF8).
//!
//! Wraps the motion crate's `TimelineMarker` (seconds-based) with
//! the 12 editor operations (add / add-at-frame / delete / delete-
//! by-name / duplicate / move / rename / select-nearest / bind-to-
//! camera / link-to-scene / sorted listing / camera switch), plus
//! scene link metadata (`scene_id` per marker, which the motion
//! marker type does not carry). `active_camera_at` is the
//! deterministic `scene_camera_switch_update`: the latest
//! CameraCut marker at or before the queried time wins.

use motion::{MarkerKind, TimelineMarker};
use serde::{Deserialize, Serialize};

/// One named 3D camera object (K-WF8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneCamera {
    pub id: String,
    pub name: String,
    /// Focal length in millimeters (> 0).
    pub focal_length_mm: f32,
    /// Sensor width in millimeters (> 0, default 36).
    #[serde(default = "default_sensor_width")]
    pub sensor_width_mm: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_distance_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f_stop: Option<f32>,
}

fn default_sensor_width() -> f32 {
    36.0
}

impl SceneCamera {
    pub fn new(id: impl Into<String>, name: impl Into<String>, focal_length_mm: f32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            focal_length_mm,
            sensor_width_mm: 36.0,
            focus_distance_m: None,
            f_stop: None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[CHECK] camera id must not be empty".into());
        }
        if !(self.focal_length_mm > 0.0 && self.focal_length_mm.is_finite()) {
            return Err(format!("[CHECK] camera '{}' focal length must be finite and > 0", self.id));
        }
        if !(self.sensor_width_mm > 0.0 && self.sensor_width_mm.is_finite()) {
            return Err(format!("[CHECK] camera '{}' sensor width must be finite and > 0", self.id));
        }
        if let Some(f) = self.f_stop {
            if !(f > 0.0 && f.is_finite()) {
                return Err(format!("[CHECK] camera '{}' f-stop must be finite and > 0", self.id));
            }
        }
        Ok(())
    }

    /// Horizontal field of view in degrees from focal + sensor width.
    pub fn horizontal_fov_deg(&self) -> f32 {
        2.0 * (self.sensor_width_mm * 0.5 / self.focal_length_mm).atan().to_degrees()
    }
}

/// A marker plus its scene link (K-WF8 `link-to-scene` op).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerEntry {
    pub marker: TimelineMarker,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
}

/// Ordered marker set with the 12 editing operations (K-WF8).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TimelineMarkers {
    pub entries: Vec<MarkerEntry>,
}

fn check_marker(m: &TimelineMarker) -> Result<(), String> {
    if m.name.trim().is_empty() {
        return Err("[CHECK] marker name must not be empty".into());
    }
    if !m.time_s.is_finite() || m.time_s < 0.0 {
        return Err(format!("[CHECK] marker '{}' time must be finite and >= 0 (got {})", m.name, m.time_s));
    }
    Ok(())
}

impl TimelineMarkers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn resort(&mut self) {
        self.entries.sort_by(|a, b| {
            a.marker
                .time_s
                .partial_cmp(&b.marker.time_s)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.marker.name.cmp(&b.marker.name))
        });
    }

    /// Add (op 1): duplicate `(time, name)` is `[CHECK]`.
    pub fn add(&mut self, marker: TimelineMarker) -> Result<usize, String> {
        check_marker(&marker)?;
        if self
            .entries
            .iter()
            .any(|e| e.marker.time_s == marker.time_s && e.marker.name == marker.name)
        {
            return Err(format!("[CHECK] duplicate marker '{}' at {}", marker.name, marker.time_s));
        }
        self.entries.push(MarkerEntry {
            marker,
            scene_id: None,
        });
        self.resort();
        Ok(self.entries.len() - 1)
    }

    /// Add at a timeline frame (op 2): converts `frame / fps`.
    pub fn add_at_frame(
        &mut self,
        frame: i32,
        fps: f32,
        name: impl Into<String>,
        kind: MarkerKind,
        camera_id: Option<String>,
    ) -> Result<usize, String> {
        if !fps.is_finite() || fps <= 0.0 {
            return Err(format!("[CHECK] marker fps must be finite and > 0 (got {fps})"));
        }
        if frame < 0 {
            return Err(format!("[CHECK] marker frame must be >= 0 (got {frame})"));
        }
        self.add(TimelineMarker {
            time_s: frame as f32 / fps,
            name: name.into(),
            kind,
            camera_id,
        })
    }

    /// Delete by sorted index (op 3).
    pub fn delete(&mut self, index: usize) -> Result<MarkerEntry, String> {
        if index >= self.entries.len() {
            return Err(format!("[CHECK] marker index {index} out of range (len {})", self.entries.len()));
        }
        Ok(self.entries.remove(index))
    }

    /// Delete all markers with a name (op 4); returns the count.
    pub fn delete_by_name(&mut self, name: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| e.marker.name != name);
        before - self.entries.len()
    }

    /// Duplicate a marker (op 5): copy named `"{name} copy"` at the
    /// same time; returns the new sorted index.
    pub fn duplicate(&mut self, index: usize) -> Result<usize, String> {
        let src = self
            .entries
            .get(index)
            .ok_or_else(|| format!("[CHECK] marker index {index} out of range"))?
            .clone();
        let mut copy = src;
        copy.marker.name = format!("{} copy", copy.marker.name);
        // Bypass the duplicate check for the name-based copy by
        // inserting directly, then resorting.
        self.entries.push(copy);
        self.resort();
        Ok(self
            .entries
            .iter()
            .position(|e| e.marker.name.ends_with(" copy") && e.marker.time_s == self.entries[index].marker.time_s)
            .unwrap_or(self.entries.len() - 1))
    }

    /// Move a marker to a new time (op 6).
    pub fn move_marker(&mut self, index: usize, new_time_s: f32) -> Result<(), String> {
        if !new_time_s.is_finite() || new_time_s < 0.0 {
            return Err(format!("[CHECK] marker move time must be finite and >= 0 (got {new_time_s})"));
        }
        let entry = self
            .entries
            .get_mut(index)
            .ok_or_else(|| format!("[CHECK] marker index {index} out of range"))?;
        entry.marker.time_s = new_time_s;
        self.resort();
        Ok(())
    }

    /// Rename a marker (op 7).
    pub fn rename(&mut self, index: usize, new_name: impl Into<String>) -> Result<(), String> {
        let new_name = new_name.into();
        if new_name.trim().is_empty() {
            return Err("[CHECK] marker name must not be empty".into());
        }
        let entry = self
            .entries
            .get_mut(index)
            .ok_or_else(|| format!("[CHECK] marker index {index} out of range"))?;
        entry.marker.name = new_name;
        self.resort();
        Ok(())
    }

    /// Nearest marker within half a frame of `frame` (op 8 select).
    pub fn select_at_frame(&self, frame: i32, fps: f32) -> Option<usize> {
        if !fps.is_finite() || fps <= 0.0 || frame < 0 {
            return None;
        }
        let t = frame as f32 / fps;
        let tol = 0.5 / fps;
        let mut best: Option<(usize, f32)> = None;
        for (i, e) in self.entries.iter().enumerate() {
            let d = (e.marker.time_s - t).abs();
            if d <= tol && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Bind a marker to a camera (op 9): sets CameraCut kind.
    pub fn bind_camera(&mut self, index: usize, camera_id: impl Into<String>) -> Result<(), String> {
        let entry = self
            .entries
            .get_mut(index)
            .ok_or_else(|| format!("[CHECK] marker index {index} out of range"))?;
        entry.marker.kind = MarkerKind::CameraCut;
        entry.marker.camera_id = Some(camera_id.into());
        Ok(())
    }

    /// Link a marker to a scene (op 10).
    pub fn link_to_scene(&mut self, index: usize, scene_id: impl Into<String>) -> Result<(), String> {
        let entry = self
            .entries
            .get_mut(index)
            .ok_or_else(|| format!("[CHECK] marker index {index} out of range"))?;
        entry.scene_id = Some(scene_id.into());
        Ok(())
    }

    /// Entries linked to one scene (op 11 filter), in time order.
    pub fn for_scene(&self, scene_id: &str) -> Vec<&MarkerEntry> {
        self.entries
            .iter()
            .filter(|e| e.scene_id.as_deref() == Some(scene_id))
            .collect()
    }

    /// Plain motion markers in time order (scene timeline export).
    pub fn to_motion_markers(&self) -> Vec<TimelineMarker> {
        self.entries.iter().map(|e| e.marker.clone()).collect()
    }

    /// Deterministic camera switch (op 12): latest CameraCut at or
    /// before `time_s`; ties resolve to the later entry in time
    /// order (stable by construction).
    pub fn camera_at_time(&self, time_s: f32) -> Option<String> {
        let mut current: Option<String> = None;
        for e in &self.entries {
            if e.marker.kind == MarkerKind::CameraCut && e.marker.time_s <= time_s {
                current = e.marker.camera_id.clone();
            }
        }
        current
    }
}

/// Active camera id at a timeline frame (K-WF8 switch update):
/// validates the bound camera exists in `cameras`.
pub fn active_camera_at(
    cameras: &[SceneCamera],
    markers: &TimelineMarkers,
    frame: i32,
    fps: f32,
) -> Result<Option<String>, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] camera switch fps must be finite and > 0 (got {fps})"));
    }
    if frame < 0 {
        return Err(format!("[CHECK] camera switch frame must be >= 0 (got {frame})"));
    }
    for c in cameras {
        c.validate()?;
    }
    let Some(cam_id) = markers.camera_at_time(frame as f32 / fps) else {
        return Ok(None);
    };
    if cameras.iter().any(|c| c.id == cam_id) {
        Ok(Some(cam_id))
    } else {
        Err(format!("[CHECK] camera cut references unknown camera '{cam_id}'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TimelineMarkers {
        let mut m = TimelineMarkers::new();
        m.add_at_frame(50, 25.0, "camB cut", MarkerKind::CameraCut, Some("camB".into())).unwrap();
        m.add_at_frame(0, 25.0, "start", MarkerKind::Event, None).unwrap();
        m.add_at_frame(25, 25.0, "camA cut", MarkerKind::CameraCut, Some("camA".into())).unwrap();
        m
    }

    #[test]
    fn marker_ops_twelve() {
        let mut m = sample();
        assert_eq!(m.len(), 3);
        // Sorted by time regardless of insertion order.
        assert_eq!(m.entries[0].marker.name, "start");
        // Duplicate (time,name) rejected.
        assert!(m.add(TimelineMarker::new(0.0, "start")).is_err());
        assert!(m.add_at_frame(-1, 25.0, "x", MarkerKind::Event, None).is_err());
        assert!(m.add_at_frame(0, 0.0, "x", MarkerKind::Event, None).is_err());
        // Duplicate op creates a " copy" at the same time.
        let at = m.duplicate(0).unwrap();
        assert!(m.entries[at].marker.name.ends_with(" copy"));
        assert_eq!(m.len(), 4);
        // Rename + move + delete-by-name.
        m.rename(at, "start copy").unwrap();
        m.move_marker(at, 0.04).unwrap();
        assert_eq!(m.delete_by_name("start copy"), 1);
        assert_eq!(m.len(), 3);
        // Select nearest within half frame (fps 25: tol 0.02s).
        assert_eq!(m.select_at_frame(25, 25.0), Some(1));
        assert_eq!(m.select_at_frame(30, 25.0), None);
        // Bind + scene link.
        m.bind_camera(0, "camA").unwrap();
        m.link_to_scene(0, "shot_010").unwrap();
        assert_eq!(m.for_scene("shot_010").len(), 1);
        assert_eq!(m.for_scene("other").len(), 0);
        // Delete by index out of range.
        assert!(m.delete(99).is_err());
        assert_eq!(m.to_motion_markers().len(), m.len());
    }

    #[test]
    fn camera_switching_deterministic() {
        let cameras = vec![
            SceneCamera::new("camA", "Wide", 35.0),
            SceneCamera { f_stop: Some(2.8), focus_distance_m: Some(3.0), ..SceneCamera::new("camB", "Close", 85.0) },
        ];
        // FOV: 35mm on 36mm sensor = 2*atan(18/35) ~ 54.4 deg.
        assert!((cameras[0].horizontal_fov_deg() - 54.43).abs() < 0.1);
        assert!(SceneCamera::new("x", "X", 0.0).validate().is_err());
        assert!(SceneCamera::new("x", "X", 35.0).validate().is_ok());

        let markers = sample();
        // Before first cut (t=0 is "start" Event, cut at 1.0s): none at frame 12 (0.48s).
        assert_eq!(active_camera_at(&cameras, &markers, 12, 25.0).unwrap(), None);
        // t=1.0 exactly -> camA.
        assert_eq!(active_camera_at(&cameras, &markers, 25, 25.0).unwrap().as_deref(), Some("camA"));
        // t=3.0 -> camB (latest cut at 2.0s).
        assert_eq!(active_camera_at(&cameras, &markers, 75, 25.0).unwrap().as_deref(), Some("camB"));
        // Unknown camera binding is a [CHECK].
        let mut bad = TimelineMarkers::new();
        bad.add_at_frame(0, 25.0, "cut", MarkerKind::CameraCut, Some("ghost".into())).unwrap();
        assert!(active_camera_at(&cameras, &bad, 0, 25.0).unwrap_err().contains("ghost"));
        assert!(active_camera_at(&cameras, &markers, -1, 25.0).is_err());
    }
}
