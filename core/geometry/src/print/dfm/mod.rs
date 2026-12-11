//! Pure-Rust Design for Manufacturing (DFM) audit covering 9 physical printability
//! checks with per-face severity classification (`FaceSeverity`).

mod audit;
mod geom2d;
mod patch;
mod prelude;
mod scene;
mod self_hit;
mod slice;
mod types;

#[cfg(test)]
mod tests;

pub use audit::audit_mesh;
pub use scene::audit_scene;
pub use types::{
    CompactDfmIssue, CompactDfmReport, DfmCheckStatus, DfmIssue, DfmOptions, DfmReport,
    FaceSeverity, PrintStats, SummaryDfmReport,
};

pub(crate) use audit::bump;
pub(crate) use geom2d::*;
pub(crate) use patch::*;
pub(crate) use scene::*;
pub(crate) use self_hit::*;
pub(crate) use slice::*;
