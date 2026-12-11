//! Software preview shading lens selection.

/// Export crisp 2Ã—2 4-View Studio PNG (zero GPU, zero deps):
/// Top-Left: Conditioned Visual Mesh Iso | Top-Right: Color-Coded Convex Collision Hulls Iso
/// Bottom-Left: Front Elevation Profile   | Bottom-Right: Packed UV Atlas `[0, 1]^2`
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StudioLens {
    StudioClay,
    Zebra,
    ContactAo,
    CurvatureH,
}
