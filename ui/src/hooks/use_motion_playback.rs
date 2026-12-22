use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionPlaybackState {
    pub playing: bool,
    pub current_frame: u32,
    pub total_frames: u32,
    pub fps: u32,
    pub looping: bool,
}

impl Default for MotionPlaybackState {
    fn default() -> Self {
        Self {
            playing: false,
            current_frame: 0,
            total_frames: 240,
            fps: 24,
            looping: true,
        }
    }
}

impl MotionPlaybackState {
    pub fn toggle_play(&mut self) {
        self.playing = !self.playing;
    }

    pub fn step(&mut self) {
        if self.current_frame + 1 < self.total_frames {
            self.current_frame += 1;
        } else if self.looping {
            self.current_frame = 0;
        } else {
            self.playing = false;
        }
    }
}
