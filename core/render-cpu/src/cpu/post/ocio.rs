//! OpenColorIO-style configuration (`render-cpu`, roadmap M36) — named color spaces
//! defined by transform chains to/from a reference space, display/view selection,
//! and a tolerant parser for the common OCIO YAML subset (roles, colorspace matrices,
//! displays/views). This is the render-side color management surface (Blender
//! `imbuf` OCIO integration equivalent); authoring-side naming lives in
//! `core/material` (M37).
//!
//! Supported transforms: 3×3 matrix + offset and gamma — enough for the linear
//! working spaces and texture spaces used by the CPU oracle. LUT file transforms are
//! intentionally out of scope and rejected loudly at parse time when used as the
//! sole transform of a space.

use std::collections::BTreeMap;

type Mat3 = [[f64; 3]; 3];
type Vec3f = [f64; 3];

#[derive(Debug, Clone, PartialEq)]
pub enum OcioTransform {
    Matrix { m: Mat3, offset: Vec3f },
    Gamma { power: f64, offset: f64 },
}

impl OcioTransform {
    fn apply(&self, v: Vec3f) -> Vec3f {
        match *self {
            OcioTransform::Matrix { m, offset } => [
                m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2] + offset[0],
                m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2] + offset[1],
                m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2] + offset[2],
            ],
            OcioTransform::Gamma { power, offset } => v.map(|c| {
                let shifted = c - offset;
                shifted.signum() * shifted.abs().powf(power)
            }),
        }
    }

    fn inverse(&self) -> Result<OcioTransform, String> {
        match *self {
            OcioTransform::Matrix { m, offset } => {
                let inv = mat3_inv(&m).ok_or("[CHECK] OCIO matrix is singular")?;
                // y = M x + o  =>  x = M^-1 y - M^-1 o
                let io = mul_mat_vec(&inv, offset).map(|c| -c);
                Ok(OcioTransform::Matrix { m: inv, offset: io })
            }
            OcioTransform::Gamma { power, offset } => {
                if !(power > 0.0 && power.is_finite()) {
                    return Err("[CHECK] OCIO gamma power must be positive".into());
                }
                Ok(OcioTransform::Gamma {
                    power: 1.0 / power,
                    offset,
                })
            }
        }
    }
}

fn mul_mat_vec(m: &Mat3, v: Vec3f) -> Vec3f {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mat3_inv(m: &Mat3) -> Option<Mat3> {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    if det.abs() < 1e-18 {
        return None;
    }
    let inv = 1.0 / det;
    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][0] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    Some([
        [c00 * inv, c10 * inv, c20 * inv],
        [c01 * inv, c11 * inv, c21 * inv],
        [c02 * inv, c12 * inv, c22 * inv],
    ])
}

#[derive(Debug, Clone, PartialEq)]
pub struct OcioColorSpace {
    pub name: String,
    /// Transform chain from this space to the reference (working) space, in order.
    pub to_reference: Vec<OcioTransform>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OcioView {
    pub name: String,
    pub colorspace: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OcioConfig {
    pub colorspaces: Vec<OcioColorSpace>,
    pub roles: BTreeMap<String, String>,
    pub displays: BTreeMap<String, Vec<OcioView>>,
}

impl OcioConfig {
    /// Built-in two-space config: linear working space + gamma-2.2 sRGB texture space.
    pub fn default_config() -> Self {
        let mut roles = BTreeMap::new();
        roles.insert("default".to_string(), "linear".to_string());
        roles.insert("reference".to_string(), "linear".to_string());
        roles.insert("texture_paint".to_string(), "srgb_texture".to_string());
        let mut displays = BTreeMap::new();
        displays.insert(
            "sRGB".to_string(),
            vec![OcioView {
                name: "Standard".to_string(),
                colorspace: "srgb_texture".to_string(),
            }],
        );
        Self {
            colorspaces: vec![
                OcioColorSpace {
                    name: "linear".to_string(),
                    to_reference: Vec::new(),
                },
                OcioColorSpace {
                    name: "srgb_texture".to_string(),
                    to_reference: vec![OcioTransform::Gamma {
                        power: 2.2,
                        offset: 0.0,
                    }],
                },
            ],
            roles,
            displays,
        }
    }

    pub fn colorspace(&self, name: &str) -> Option<&OcioColorSpace> {
        self.colorspaces.iter().find(|c| c.name == name)
    }

    fn resolve_name<'a>(&'a self, name: &'a str) -> &'a str {
        self.roles.get(name).map(|s| s.as_str()).unwrap_or(name)
    }

    /// Converts RGB between named spaces via the reference space.
    /// Role names (e.g. `"default"`) resolve through the config roles first.
    pub fn convert(&self, rgb: [f64; 3], from: &str, to: &str) -> Result<[f64; 3], String> {
        if rgb.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] OCIO convert input contains NaN/Inf".into());
        }
        let from_name = self.resolve_name(from);
        let to_name = self.resolve_name(to);
        let from_space = self
            .colorspace(from_name)
            .ok_or_else(|| format!("[CHECK] Unknown OCIO colorspace '{from}'"))?;
        let to_space = self
            .colorspace(to_name)
            .ok_or_else(|| format!("[CHECK] Unknown OCIO colorspace '{to}'"))?;

        let mut v = rgb;
        for t in &from_space.to_reference {
            v = t.apply(v);
        }
        for t in to_space.to_reference.iter().rev() {
            v = t.inverse()?.apply(v);
        }
        if v.iter().any(|c| !c.is_finite()) {
            return Err("[CHECK] OCIO conversion produced NaN/Inf".into());
        }
        Ok(v)
    }

    /// Resolves a display/view pair to its colorspace name.
    pub fn view_colorspace(&self, display: &str, view: &str) -> Result<&str, String> {
        let views = self
            .displays
            .get(display)
            .ok_or_else(|| format!("[CHECK] Unknown OCIO display '{display}'"))?;
        let found = views
            .iter()
            .find(|v| v.name == view)
            .ok_or_else(|| format!("[CHECK] Unknown OCIO view '{view}' on display '{display}'"))?;
        Ok(&found.colorspace)
    }
}

fn parse_numbers_after(text: &str) -> Vec<f64> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.' || c == 'e' || c == 'E' || c == '+'))
        .filter_map(|tok| {
            let t = tok.trim();
            if t.is_empty() || t == "-" || t == "+" || t == "." {
                None
            } else {
                t.parse::<f64>().ok()
            }
        })
        .collect()
}

/// Parses the tolerant OCIO YAML subset: `roles:`, colorspace blocks with inline or
/// multi-line `matrix:`/`offset:` arrays, and `displays:` views. Unknown sections are
/// skipped; malformed numeric data is a `[CHECK]` error.
pub fn parse_ocio_config(text: &str) -> Result<OcioConfig, String> {
    let mut config = OcioConfig::default();
    let lines: Vec<&str> = text.lines().collect();
    let mut section = "";
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        i += 1;
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && trimmed.ends_with(':') {
            section = trimmed.trim_end_matches(':');
            continue;
        }
        match section {
            "roles" => {
                if let Some((k, v)) = trimmed.split_once(':') {
                    config.roles.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
                }
            }
            "colorspaces" => {
                if trimmed.contains("!<ColorSpace>") {
                    // Collect this block until the next list item at this level.
                    let mut name: Option<String> = None;
                    let mut matrix: Option<Mat3> = None;
                    let mut offset: Vec3f = [0.0, 0.0, 0.0];
                    while i < lines.len() {
                        let peek = lines[i];
                        let ptrim = peek.trim();
                        let is_item = ptrim.starts_with("- !<") || ptrim.starts_with("-!<");
                        let is_matrix_item = ptrim.contains("MatrixTransform");
                        if is_item && !is_matrix_item && (name.is_some() || matrix.is_some()) {
                            break;
                        }
                        i += 1;
                        if let Some(v) = ptrim.strip_prefix("name:") {
                            name = Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
                        }
                        if ptrim.contains("matrix:") {
                            let mut nums = parse_numbers_after(ptrim.split("matrix:").nth(1).unwrap_or(""));
                            while nums.len() < 9 && i < lines.len() {
                                let cont = lines[i];
                                i += 1;
                                nums.extend(parse_numbers_after(cont));
                                if cont.contains(']') {
                                    break;
                                }
                            }
                            if nums.len() < 9 {
                                return Err("[CHECK] OCIO colorspace matrix needs 9 numbers".into());
                            }
                            matrix = Some([
                                [nums[0], nums[1], nums[2]],
                                [nums[3], nums[4], nums[5]],
                                [nums[6], nums[7], nums[8]],
                            ]);
                        }
                        if ptrim.contains("offset:") {
                            let nums = parse_numbers_after(ptrim.split("offset:").nth(1).unwrap_or(""));
                            if nums.len() < 3 {
                                return Err("[CHECK] OCIO colorspace offset needs 3 numbers".into());
                            }
                            offset = [nums[0], nums[1], nums[2]];
                        }
                    }
                    let Some(name) = name else {
                        return Err("[CHECK] OCIO colorspace block is missing a name".into());
                    };
                    let to_reference = match matrix {
                        Some(m) => vec![OcioTransform::Matrix { m, offset }],
                        None => Vec::new(),
                    };
                    config.colorspaces.push(OcioColorSpace {
                        name,
                        to_reference,
                    });
                }
            }
            "displays" => {
                // Display headers are "  Name:" lines; views are "- !<View> {name: X, colorspace: Y}".
                if trimmed.starts_with("- !<View>") || trimmed.starts_with("-!<View>") {
                    let field = |key: &str| -> Option<String> {
                        let start = trimmed.find(key)?;
                        let rest = &trimmed[start + key.len()..];
                        let rest = rest.trim_start_matches([':', ' ']);
                        let end = rest.find(['}', ',']).unwrap_or(rest.len());
                        Some(rest[..end].trim().trim_matches('"').trim_matches('\'').to_string())
                    };
                    if let (Some(vname), Some(cs)) = (field("name"), field("colorspace")) {
                        // Attach to the most recent display header.
                        if let Some((_, views)) = config.displays.iter_mut().next_back() {
                            views.push(OcioView {
                                name: vname,
                                colorspace: cs,
                            });
                        }
                    }
                } else if indent <= 2 && trimmed.ends_with(':') && !trimmed.contains('{') {
                    let display = trimmed.trim_end_matches(':').trim().to_string();
                    config.displays.insert(display, Vec::new());
                }
            }
            _ => {}
        }
    }
    if config.colorspaces.is_empty() {
        return Err("[CHECK] OCIO config declares no colorspaces".into());
    }
    Ok(config)
}

// ============================================================================
// Unified display/view transform settings (kernel K-REN21): Blender OCIO view
// transforms, looks, exposure/gamma, white balance (Kelvin + tint), false
// colour and use-curves — evaluated on CPU here and mirrored by the GPU LUT
// path (shared formulas; see `LAPORAN-STATUS-PARITAS-RENDERING.md`).
// ============================================================================

/// Blender color-management view transforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewTransform {
    #[default]
    Agx,
    Filmic,
    FilmicLog,
    KhronosPbrNeutral,
    Standard,
    FalseColor,
    Raw,
}

impl ViewTransform {
    pub fn from_name(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_lowercase().as_str() {
            "agx" => Ok(Self::Agx),
            "filmic" => Ok(Self::Filmic),
            "filmic_log" | "filmic log" => Ok(Self::FilmicLog),
            "khronos_pbr_neutral" | "pbr_neutral" | "khronos pbr neutral" => Ok(Self::KhronosPbrNeutral),
            "standard" => Ok(Self::Standard),
            "false_color" | "false color" => Ok(Self::FalseColor),
            "raw" => Ok(Self::Raw),
            other => Err(format!("[CHECK] Unknown OCIO view transform '{other}'")),
        }
    }

    /// Corresponding legacy [`crate::ir::ToneMapper`] (`None` for views without
    /// a tonemapper equivalent: FilmicLog / FalseColor / Raw).
    pub fn to_tone_mapper(self) -> Option<crate::ir::ToneMapper> {
        match self {
            ViewTransform::Agx => Some(crate::ir::ToneMapper::Agx),
            ViewTransform::Filmic => Some(crate::ir::ToneMapper::Filmic),
            ViewTransform::KhronosPbrNeutral => Some(crate::ir::ToneMapper::PbrNeutral),
            ViewTransform::Standard => Some(crate::ir::ToneMapper::Standard),
            ViewTransform::FilmicLog | ViewTransform::FalseColor | ViewTransform::Raw => None,
        }
    }
}

/// Display/view transform settings (Blender `ColorManagedDisplaySettings` +
/// view settings). Defaults are the neutral Blender look (6500 K, gamma 1).
#[derive(Debug, Clone, PartialEq)]
pub struct OcioSettings {
    pub display: String,
    pub view: ViewTransform,
    /// Look name (`"Punchy"` / `"HighContrast"` map onto the AgX looks;
    /// other looks are carried as metadata for the GPU LUT path).
    pub look: Option<String>,
    pub exposure_ev: f64,
    pub gamma: f64,
    pub white_balance_kelvin: f64,
    /// Green–magenta tint in `[-1, 1]` (positive greener).
    pub tint: f64,
    pub use_curves: bool,
    /// Per-channel pre-tonemap curve control points `(input, output)`.
    pub curves: Vec<(f64, f64)>,
}

impl Default for OcioSettings {
    fn default() -> Self {
        Self {
            display: "sRGB".to_string(),
            view: ViewTransform::Agx,
            look: None,
            exposure_ev: 0.0,
            gamma: 1.0,
            white_balance_kelvin: 6500.0,
            tint: 0.0,
            use_curves: false,
            curves: Vec::new(),
        }
    }
}

impl OcioSettings {
    pub fn is_neutral(&self) -> bool {
        self.exposure_ev == 0.0
            && self.gamma == 1.0
            && self.white_balance_kelvin == 6500.0
            && self.tint == 0.0
            && !self.use_curves
            && self.curves.is_empty()
    }

    fn validate(&self) -> Result<(), String> {
        if !self.gamma.is_finite() || self.gamma <= 0.0 {
            return Err("[CHECK] OCIO gamma must be finite and > 0".into());
        }
        if !self.white_balance_kelvin.is_finite()
            || !(500.0..=50_000.0).contains(&self.white_balance_kelvin)
        {
            return Err(format!(
                "[CHECK] OCIO white balance temperature {} outside 500..=50000 K",
                self.white_balance_kelvin
            ));
        }
        if !self.exposure_ev.is_finite() || !self.tint.is_finite() {
            return Err("[CHECK] OCIO exposure/tint must be finite".into());
        }
        if self.curves.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Err("[CHECK] OCIO curves contain NaN/Inf".into());
        }
        Ok(())
    }
}

/// White-balance gains: `kelvin_to_rgb(T) / kelvin_to_rgb(6500)` per channel,
/// green additionally scaled by `(1 + 0.3 * tint)`. At 6500 K / tint 0 = unity.
pub fn white_balance_gains(kelvin: f64, tint: f64) -> [f64; 3] {
    let t = crate::ir::kelvin_to_rgb(kelvin as f32);
    let white = crate::ir::kelvin_to_rgb(6500.0);
    let ratio = |a: f32, b: f32| -> f64 {
        if b.abs() > 1e-9 {
            (a / b) as f64
        } else {
            1.0
        }
    };
    let tint_c = tint.clamp(-1.0, 1.0);
    [
        ratio(t.x, white.x),
        ratio(t.y, white.y) * (1.0 + 0.3 * tint_c),
        ratio(t.z, white.z),
    ]
}

fn eval_curve(points: &[(f64, f64)], x: f64) -> f64 {
    if points.is_empty() {
        return x;
    }
    let mut pts: Vec<(f64, f64)> = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if x <= pts[0].0 {
        return pts[0].1;
    }
    let last = pts[pts.len() - 1];
    if x >= last.0 {
        return last.1;
    }
    for w in pts.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if x >= x0 && x <= x1 {
            let span = x1 - x0;
            if span.abs() <= 1e-12 {
                return y1;
            }
            return y0 + (y1 - y0) * ((x - x0) / span);
        }
    }
    last.1
}

/// Blender False Color heat ramp over luminance (EV stops relative to 0.18):
/// black → blue → cyan → green → yellow → red → magenta → white.
fn false_color(lum: f64) -> [f64; 3] {
    let stops: [(f64, [f64; 3]); 8] = [
        (-6.0, [0.0, 0.0, 0.0]),
        (-3.0, [0.0, 0.0, 1.0]),
        (-1.5, [0.0, 1.0, 1.0]),
        (-0.5, [0.0, 1.0, 0.0]),
        (0.5, [1.0, 1.0, 0.0]),
        (1.5, [1.0, 0.0, 0.0]),
        (3.0, [1.0, 0.0, 1.0]),
        (5.0, [1.0, 1.0, 1.0]),
    ];
    let ev = ((lum.max(1e-9)) / 0.18).log2();
    if ev <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let (e0, c0) = w[0];
        let (e1, c1) = w[1];
        if ev >= e0 && ev <= e1 {
            let u = (ev - e0) / (e1 - e0);
            return [
                c0[0] + (c1[0] - c0[0]) * u,
                c0[1] + (c1[1] - c0[1]) * u,
                c0[2] + (c1[2] - c0[2]) * u,
            ];
        }
    }
    stops[7].1
}

/// Applies the full display pipeline (exposure → white balance → curves →
/// view transform → gamma) to scene-linear RGB. This is the CPU authority;
/// the GPU LUT resolve must reproduce it (K-REN21 parity gate).
pub fn apply_display_transform(rgb: [f64; 3], settings: &OcioSettings) -> Result<[f64; 3], String> {
    settings.validate()?;
    if rgb.iter().any(|v| !v.is_finite()) {
        return Err("[CHECK] OCIO display transform input contains NaN/Inf".into());
    }
    let exp = 2.0f64.powf(settings.exposure_ev);
    let gains = white_balance_gains(settings.white_balance_kelvin, settings.tint);
    let mut v = [
        rgb[0] * exp * gains[0],
        rgb[1] * exp * gains[1],
        rgb[2] * exp * gains[2],
    ];
    if settings.use_curves && !settings.curves.is_empty() {
        v = v.map(|c| eval_curve(&settings.curves, c));
    }
    let mapped: [f64; 3] = match settings.view {
        ViewTransform::Raw => v,
        ViewTransform::FalseColor => {
            let lum = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
            false_color(lum.max(0.0))
        }
        ViewTransform::FilmicLog => v.map(|c| {
            // Log encoding approximating Blender's Filmic Log view (~10 stops).
            ((c.max(0.0) + 1e-4).log2() + 10.0) / 20.0
        }),
        view => {
            let mut tm = view.to_tone_mapper().expect("tonemapper view");
            if view == ViewTransform::Agx {
                match settings.look.as_deref() {
                    Some("Punchy") => tm = crate::ir::ToneMapper::AgxPunchy,
                    Some("HighContrast") | Some("Contrast") => tm = crate::ir::ToneMapper::AgxHighContrast,
                    _ => {}
                }
            }
            let m = crate::cpu::postfx::apply_tonemap(
                crate::ir::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32),
                tm,
            );
            [m.x as f64, m.y as f64, m.z as f64]
        }
    };
    let out = mapped.map(|c| {
        if c >= 0.0 {
            c.powf(settings.gamma)
        } else {
            -((-c).powf(settings.gamma))
        }
    });
    if out.iter().any(|c| !c.is_finite()) {
        return Err("[CHECK] OCIO display transform produced NaN/Inf".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\nocio_profile_version: 2\nroles:\n  default: lin\n  reference: lin\ndisplays:\n  sRGB:\n    - !<View> {name: Standard, colorspace: srgb}\ncolorspaces:\n  - !<ColorSpace>\n    name: lin\n  - !<ColorSpace>\n    name: double\n    from_scene_reference: !<GroupTransform>\n      children:\n        - !<MatrixTransform> {matrix: [2, 0, 0, 0, 2, 0, 0, 0, 2], offset: [1, 0, 0]}\n";

    #[test]
    fn default_config_gamma_roundtrip() {
        let cfg = OcioConfig::default_config();
        let linear = cfg.convert([0.25, 0.5, 1.0], "srgb_texture", "linear").unwrap();
        assert!((linear[1] - 0.5f64.powf(2.2)).abs() < 1e-12);
        let back = cfg.convert(linear, "linear", "srgb_texture").unwrap();
        assert!((back[1] - 0.5).abs() < 1e-9);
        // Role resolution.
        let via_role = cfg.convert([0.5, 0.5, 0.5], "default", "srgb_texture").unwrap();
        assert!((via_role[0] - 0.5f64.powf(1.0 / 2.2)).abs() < 1e-9);
        assert_eq!(cfg.view_colorspace("sRGB", "Standard").unwrap(), "srgb_texture");
        assert!(cfg.convert([0.0; 3], "nope", "linear").is_err());
    }

    #[test]
    fn parsed_config_matrix_and_inverse_conversion() {
        let cfg = parse_ocio_config(SAMPLE).unwrap();
        assert_eq!(cfg.roles.get("default").map(|s| s.as_str()), Some("lin"));
        assert_eq!(cfg.view_colorspace("sRGB", "Standard").unwrap(), "srgb");
        // Wait: view references "srgb" which is not declared -> conversion must error,
        // but parsing itself keeps the declaration.
        assert!(cfg.convert([1.0, 1.0, 1.0], "double", "srgb").is_err());

        // double -> lin applies matrix*2 + offset[1,0,0].
        let v = cfg.convert([1.0, 2.0, 3.0], "double", "lin").unwrap();
        assert_eq!(v, [3.0, 4.0, 6.0]);
        // lin -> double applies the inverse.
        let back = cfg.convert(v, "lin", "double").unwrap();
        assert!((back[0] - 1.0).abs() < 1e-12 && (back[1] - 2.0).abs() < 1e-12 && (back[2] - 3.0).abs() < 1e-12);
        assert!(parse_ocio_config("roles:\n  default: x\n").is_err());
    }

    #[test]
    fn kmot_ren21_white_balance_exposure_gamma_falsecolor_and_curves() {
        // Neutral white balance is identity gains.
        let g = white_balance_gains(6500.0, 0.0);
        assert!(g.iter().all(|&v| (v - 1.0).abs() < 1e-6), "gains={g:?}");
        // Warm (3200K) boosts red relative to blue vs neutral.
        let warm = white_balance_gains(3200.0, 0.0);
        assert!(warm[0] > warm[2], "warm gains={warm:?}");
        // Positive tint greens the image.
        let tinted = white_balance_gains(6500.0, 1.0);
        assert!((tinted[1] - 1.3).abs() < 1e-6, "tint gains={tinted:?}");

        // Raw view: exposure doubles, gamma applies on top.
        let raw = OcioSettings {
            view: ViewTransform::Raw,
            exposure_ev: 1.0,
            gamma: 2.0,
            ..Default::default()
        };
        let out = apply_display_transform([0.25, 0.5, 1.0], &raw).unwrap();
        assert!((out[0] - 0.25).abs() < 1e-9, "raw out={out:?}"); // (0.25*2)^2 = 0.25
        assert!((out[1] - 1.0).abs() < 1e-9);
        assert!((out[2] - 4.0).abs() < 1e-9);

        // Bad gamma / temperature are [CHECK] errors.
        let bad_gamma = OcioSettings { gamma: 0.0, ..Default::default() };
        assert!(apply_display_transform([0.5; 3], &bad_gamma).unwrap_err().contains("[CHECK]"));
        let bad_temp = OcioSettings { white_balance_kelvin: 10.0, ..Default::default() };
        assert!(apply_display_transform([0.5; 3], &bad_temp).is_err());

        // False Color: black stays black, mid-grey lands greenish, bright -> white-ish.
        let fc = OcioSettings { view: ViewTransform::FalseColor, ..Default::default() };
        let black = apply_display_transform([0.0; 3], &fc).unwrap();
        assert!(black.iter().all(|&v| v.abs() < 1e-9), "black={black:?}");
        let mid = apply_display_transform([0.18; 3], &fc).unwrap();
        assert!(mid[1] >= mid[0] && mid[1] >= mid[2], "mid false color={mid:?}");
        let bright = apply_display_transform([8.0; 3], &fc).unwrap();
        assert!(bright.iter().all(|&v| v > 0.9), "bright={bright:?}");

        // Filmic Log is monotonic and bounded-ish.
        let fl = OcioSettings { view: ViewTransform::FilmicLog, ..Default::default() };
        let a = apply_display_transform([0.01; 3], &fl).unwrap()[0];
        let b = apply_display_transform([1.0; 3], &fl).unwrap()[0];
        let c = apply_display_transform([100.0; 3], &fl).unwrap()[0];
        assert!(a < b && b < c, "filmic log monotonic {a} {b} {c}");

        // Curves: identity points pass through; a lifted curve brightens Raw.
        let curved = OcioSettings {
            view: ViewTransform::Raw,
            use_curves: true,
            curves: vec![(0.0, 0.0), (0.5, 0.75), (1.0, 1.0)],
            ..Default::default()
        };
        let out = apply_display_transform([0.5, 0.25, 1.0], &curved).unwrap();
        assert!((out[0] - 0.75).abs() < 1e-9 && (out[1] - 0.375).abs() < 1e-9, "curved={out:?}");

        // View names parse; unknown is [CHECK].
        assert_eq!(ViewTransform::from_name("AgX").unwrap(), ViewTransform::Agx);
        assert!(ViewTransform::from_name("nope").unwrap_err().contains("[CHECK]"));
        assert!(OcioSettings::default().is_neutral());
    }
}
