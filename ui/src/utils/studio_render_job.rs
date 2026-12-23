use crate::types::StudioRenderJob;

pub fn progress_percent(job: &StudioRenderJob) -> u32 {
    if job.total_frames == 0 {
        return 0;
    }
    ((job.rendered_frames as f32 / job.total_frames as f32) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32
}
