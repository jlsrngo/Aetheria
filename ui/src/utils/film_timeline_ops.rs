pub fn frame_to_seconds(frame: u32, fps: u32) -> f32 {
    if fps == 0 {
        return 0.0;
    }
    frame as f32 / fps as f32
}

pub fn seconds_to_frame(seconds: f32, fps: u32) -> u32 {
    (seconds.max(0.0) * fps as f32).round() as u32
}
