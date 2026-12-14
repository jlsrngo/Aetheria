//! GPU Pipeline — forward/G-buffer renderers, cascade shadow maps, light probes,
//! screen-space GI/SSR, volumetrics, and NPR render settings.

pub mod compositor_pass;
pub mod csm_shadows;
pub mod curves;
pub mod gbuffer_pass;
pub mod gp_fx;
pub mod gp_strokes;
pub mod gsplat;
pub mod light_probes;
pub mod render_settings;
pub mod renderer;
pub mod sim_render;
pub mod ssgi_ssr;
pub mod volumetric;
pub mod wavefront;
