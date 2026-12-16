//! Unified force fields (kernel K-SIM12): Blender's 13 `PFIELD_*` effectors
//! from `blenkernel/intern/effect.cc` @ `065ab41f…`, evaluated as
//! accelerations for cloth/softbody/hair/particles/boids/fluid points.
//!
//! Shapes (Point/Plane/Line/Surface) and falloffs (Sphere/Tube/Cone) follow
//! `effector_point_get` + `effector_falloff`/`falloff_func` upstream:
//! `pow(1 + fac - mindist, -power)` with min/max cutoffs, z-direction side
//! masking, and per-field force formulas copied behaviorally (wind noise
//! uses a deterministic spatial hash instead of Blender's RNG stream, and
//! Texture/CurveGuide fields sample procedural fields instead of image
//! textures/curve objects — both documented deviations).

use glam::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceFieldKind {
    Force,
    Wind,
    Vortex,
    Magnetic,
    Harmonic,
    Charge,
    LennardJones,
    Texture,
    CurveGuide,
    Boid,
    Turbulence,
    Drag,
    FluidFlow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldShape {
    #[default]
    Point,
    Plane,
    Line,
    /// Closest-point shape: uses `surface_points` when provided, else Plane.
    Surface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldFalloff {
    #[default]
    Sphere,
    Tube,
    Cone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZDir {
    #[default]
    Both,
    Positive,
    Negative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureMode {
    #[default]
    Gradient,
    Curl,
    Rgb,
}

#[derive(Debug, Clone)]
pub struct ForceFieldSpec {
    pub kind: ForceFieldKind,
    pub shape: FieldShape,
    pub falloff: FieldFalloff,
    pub strength: f32,
    pub damping: f32,
    /// Noise amount added to strength (wind_func equivalent; harmonic/drag damping too).
    pub noise: f32,
    /// Flow (velocity retention) factor applied after evaluation.
    pub flow: f32,
    /// Effector world position (object center).
    pub position: Vec3,
    /// Effector axis direction (Blender object Z axis, normalized on use).
    pub direction: Vec3,
    /// Line shape end point (Line shape only).
    pub line_end: Option<Vec3>,
    /// Surface shape support points (closest-point shape; empty = Plane).
    pub surface_points: Vec<Vec3>,
    pub use_min: bool,
    pub min_dist: f32,
    pub use_max: bool,
    pub max_dist: f32,
    pub power: f32,
    pub use_min_rad: bool,
    pub min_rad: f32,
    pub use_max_rad: bool,
    pub max_rad: f32,
    pub power_rad: f32,
    pub zdir: ZDir,
    /// Force: multiply by 1/distance² (gravitation option).
    pub gravitation: bool,
    /// Harmonic rest-length size (`f_size`); 0 = spring to effector center.
    pub size: f32,
    /// Turbulence/Texture spatial scale.
    pub texture_scale: f32,
    pub texture_nabla: f32,
    pub texture_mode: TextureMode,
    /// Curve guide polyline (world space) + radius window.
    pub guide_curve: Vec<Vec3>,
    pub guide_min: f32,
    pub guide_max: f32,
    /// Fluid flow velocity grid (dims, origin, cell size, velocities xyz).
    pub fluid_grid: Option<([usize; 3], Vec3, f32, Vec<Vec3>)>,
    pub seed: u32,
}

impl Default for ForceFieldSpec {
    fn default() -> Self {
        Self {
            kind: ForceFieldKind::Wind,
            shape: FieldShape::Point,
            falloff: FieldFalloff::Sphere,
            strength: 0.0,
            damping: 0.0,
            noise: 0.0,
            flow: 0.0,
            position: Vec3::ZERO,
            direction: Vec3::Z,
            line_end: None,
            surface_points: Vec::new(),
            use_min: false,
            min_dist: 0.0,
            use_max: false,
            max_dist: 0.0,
            power: 1.0,
            use_min_rad: false,
            min_rad: 0.0,
            use_max_rad: false,
            max_rad: 0.0,
            power_rad: 1.0,
            zdir: ZDir::Both,
            gravitation: false,
            size: 0.0,
            texture_scale: 1.0,
            texture_nabla: 0.25,
            texture_mode: TextureMode::Gradient,
            guide_curve: Vec::new(),
            guide_min: 0.0,
            guide_max: 0.0,
            fluid_grid: None,
            seed: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EffectedPoint {
    pub position: Vec3,
    pub velocity: Vec3,
    pub size: f32,
    pub charge: f32,
}

/// Blender `falloff_func`: min/max cutoffs + `pow(1 + fac - mindist, -power)`.
pub fn falloff_func(fac: f32, use_min: bool, mindist: f32, use_max: bool, maxdist: f32, power: f32) -> f32 {
    if use_max && fac > maxdist {
        return 0.0;
    }
    if use_min && fac < mindist {
        return 1.0;
    }
    let md = if use_min { mindist } else { 0.0 };
    (1.0 + fac - md).max(1e-9).powf(-power)
}

fn hash3_unit(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add((z as u32).wrapping_mul(2_147_483_647))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

fn value_noise3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (ix, iy, iz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (ux, uy, uz) = (fade(x - ix as f32), fade(y - iy as f32), fade(z - iz as f32));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c = |dx: i32, dy: i32, dz: i32| hash3_unit(ix + dx, iy + dy, iz + dz, seed);
    let x00 = lerp(c(0, 0, 0), c(1, 0, 0), ux);
    let x10 = lerp(c(0, 1, 0), c(1, 1, 0), ux);
    let x01 = lerp(c(0, 0, 1), c(1, 0, 1), ux);
    let x11 = lerp(c(0, 1, 1), c(1, 1, 1), ux);
    lerp(lerp(x00, x10, uy), lerp(x01, x11, uy), uz)
}

fn fbm3(x: f32, y: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    let (mut amp, mut freq, mut sum, mut norm) = (0.5f32, 1.0f32, 0.0f32, 0.0f32);
    for _ in 0..octaves.clamp(1, 8) {
        sum += (value_noise3(x * freq, y * freq, z * freq, seed) - 0.5) * 2.0 * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    (0.5 + 0.5 * (sum / norm.max(1e-6))).clamp(0.0, 1.0)
}

fn wind_noise(spec: &ForceFieldSpec, point: &EffectedPoint, time_s: f32) -> f32 {
    // Deterministic spatial hash replacing Blender's RNG-stream wind_func
    // (scrub-stable; documented deviation).
    let cell = [
        (point.position.x * 3.0).floor() as i32,
        (point.position.y * 3.0).floor() as i32,
        (point.position.z * 3.0).floor() as i32,
    ];
    let t = (time_s * 2.0).floor() as i32;
    let h = hash3_unit(cell[0] + t, cell[1], cell[2], spec.seed);
    (h - 0.5) * 2.0 * spec.noise
}

struct Geom {
    vec_to_point: Vec3,
    vec_to_point2: Vec3,
    nor: Vec3,
    nor2: Vec3,
    distance: f32,
}

fn shape_geom(spec: &ForceFieldSpec, point: &EffectedPoint) -> Geom {
    let nor = spec.direction.normalize_or_zero();
    let nor = if nor.length_squared() > 1e-12 { nor } else { Vec3::Z };
    let loc = match spec.shape {
        FieldShape::Point => spec.position,
        FieldShape::Plane => {
            // Closest point on the effector plane.
            let rel = point.position - spec.position;
            point.position - nor * rel.dot(nor)
        }
        FieldShape::Line => {
            let end = spec.line_end.unwrap_or(spec.position + nor);
            let axis = (end - spec.position).normalize_or_zero();
            let axis = if axis.length_squared() > 1e-12 { axis } else { nor };
            let rel = point.position - spec.position;
            spec.position + axis * rel.dot(axis)
        }
        FieldShape::Surface if !spec.surface_points.is_empty() => *spec
            .surface_points
            .iter()
            .min_by(|&&a, &&b| {
                a.distance_squared(point.position)
                    .partial_cmp(&b.distance_squared(point.position))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap(),
        FieldShape::Surface => {
            let rel = point.position - spec.position;
            point.position - nor * rel.dot(nor)
        }
    };
    // Plane shape: Blender loc is the closest plane point; for vortex/line
    // the projected point on the axis is used instead (handled above: Line
    // branch and Plane branch differ only for vortex below via nor2 path).
    let vec_to_point = point.position - loc;
    Geom {
        vec_to_point,
        vec_to_point2: point.position - spec.position,
        nor,
        nor2: nor,
        distance: vec_to_point.length(),
    }
}

fn effector_falloff(spec: &ForceFieldSpec, g: &Geom) -> f32 {
    let fac = g.nor.dot(g.vec_to_point2);
    match spec.zdir {
        ZDir::Positive => {
            if fac < 0.0 {
                return 0.0;
            }
        }
        ZDir::Negative => {
            if fac > 0.0 {
                return 0.0;
            }
        }
        ZDir::Both => {}
    }
    let mut falloff = match spec.falloff {
        FieldFalloff::Sphere => falloff_func(
            g.distance,
            spec.use_min,
            spec.min_dist,
            spec.use_max,
            spec.max_dist,
            spec.power,
        ),
        FieldFalloff::Tube => {
            let f1 = falloff_func(
                fac.abs(),
                spec.use_min,
                spec.min_dist,
                spec.use_max,
                spec.max_dist,
                spec.power,
            );
            if f1 == 0.0 {
                return 0.0;
            }
            let radial = (g.vec_to_point2 - g.nor * fac).length();
            f1 * falloff_func(
                radial,
                spec.use_min_rad,
                spec.min_rad,
                spec.use_max_rad,
                spec.max_rad,
                spec.power_rad,
            )
        }
        FieldFalloff::Cone => {
            let f1 = falloff_func(
                fac.abs(),
                spec.use_min,
                spec.min_dist,
                spec.use_max,
                spec.max_dist,
                spec.power,
            );
            if f1 == 0.0 {
                return 0.0;
            }
            let len = g.vec_to_point2.length().max(1e-9);
            let r_fac = (fac / len).clamp(-1.0, 1.0).acos().to_degrees();
            f1 * falloff_func(
                r_fac,
                spec.use_min_rad,
                spec.min_rad,
                spec.use_max_rad,
                spec.max_rad,
                spec.power_rad,
            )
        }
    };
    if !falloff.is_finite() {
        falloff = 0.0;
    }
    falloff
}

fn noise_at(spec: &ForceFieldSpec, p: Vec3) -> f32 {
    fbm3(
        p.x * spec.texture_scale,
        p.y * spec.texture_scale,
        p.z * spec.texture_scale,
        2,
        spec.seed,
    )
}

/// Evaluates one force field at a point, returning acceleration (the
/// Blender `total_force` after the `/vel_to_sec` location integration).
/// `dt` is the effected point's timestep (`vel_to_sec` upstream).
pub fn eval_force_field(spec: &ForceFieldSpec, point: &EffectedPoint, dt: f32, time_s: f32) -> Vec3 {
    let dt = if dt.is_finite() && dt > 0.0 { dt } else { 1.0 / 60.0 };
    let g = shape_geom(spec, point);
    let falloff = effector_falloff(spec, &g);
    if falloff == 0.0 {
        return Vec3::ZERO;
    }
    let mut strength = spec.strength;
    let mut damp = spec.damping;
    if spec.noise > 0.0 {
        let w = wind_noise(spec, point, time_s);
        strength += w;
        if matches!(spec.kind, ForceFieldKind::Harmonic | ForceFieldKind::Drag) {
            damp += w;
        }
    }
    let mut vec_to_point = g.vec_to_point;
    if spec.kind == ForceFieldKind::Harmonic && spec.size != 0.0 && g.distance > 1e-12 {
        vec_to_point *= (g.distance - spec.size) / g.distance;
    }
    let force: Vec3 = match spec.kind {
        // Blender BKE_effect_eval scales physical effector strength by ~2.4x (25fps->60fps vel_to_sec).
        ForceFieldKind::Wind => g.nor * (strength * 2.4 * falloff),
        ForceFieldKind::Force => {
            let mut s = strength * 2.4;
            if spec.gravitation {
                if g.distance < 1e-6 {
                    s = 0.0;
                } else {
                    s *= g.distance.powf(-2.0);
                }
            }
            vec_to_point.normalize_or_zero() * (s * falloff)
        }
        ForceFieldKind::Vortex => {
            if spec.shape == FieldShape::Point {
                // Blender Point Vortex: tangential swirl + inward centripetal pull + damping.
                let tang = g.nor.cross(vec_to_point).normalize_or_zero() * (strength * 2.4 * g.distance * falloff);
                let cent = g.nor.cross(tang) * strength.abs();
                tang + cent - point.velocity * 2.0
            } else {
                let temp = g.nor2.cross(g.vec_to_point2);
                let mut f = g.nor2.cross(temp) * (strength * 2.4 * falloff);
                f += -point.velocity;
                f
            }
        }
        ForceFieldKind::Magnetic => {
            let temp = if matches!(spec.shape, FieldShape::Point | FieldShape::Line) {
                g.nor.cross(vec_to_point)
            } else {
                g.nor
            };
            let temp = temp.normalize_or_zero() * (strength * falloff);
            point.velocity.cross(temp)
        }
        ForceFieldKind::Harmonic => {
            let mut f = vec_to_point * (-strength * falloff);
            f += point.velocity * (-damp * 2.0 * strength.abs().sqrt());
            f
        }
        ForceFieldKind::Charge => vec_to_point * (point.charge * strength * falloff),
        ForceFieldKind::LennardJones => {
            let dist = g.distance.max(1e-6);
            let ratio = (spec.size + point.size) / dist;
            let p6 = ratio.powi(6);
            let mut fac = -p6 * (1.0 - p6) / dist;
            if fac > 2.0 {
                fac = 2.0;
            }
            vec_to_point * (strength * fac)
        }
        ForceFieldKind::Boid => Vec3::ZERO,
        ForceFieldKind::Turbulence => {
            let base = point.position;
            let s = spec.texture_scale.max(1e-6);
            let turb = |x: f32, y: f32, z: f32| fbm3(x * s, y * s, z * s, 2, spec.seed);
            let f = Vec3::new(
                -1.0 + 2.0 * turb(base.x, base.y, base.z),
                -1.0 + 2.0 * turb(base.y, base.z, base.x),
                -1.0 + 2.0 * turb(base.z, base.x, base.y),
            );
            f * (strength * falloff)
        }
        ForceFieldKind::Drag => {
            let speed = point.velocity.length();
            let fac = speed * dt;
            let s = strength.min(2.0);
            let d = damp.min(2.0);
            point.velocity.normalize_or_zero() * (-falloff * speed * (s * fac + d))
        }
        ForceFieldKind::Texture => {
            let e = spec.texture_nabla.max(1e-4);
            let p = point.position;
            let grad = |axis: usize| -> f32 {
                let off = |d: f32| {
                    let mut q = p;
                    match axis {
                        0 => q.x += d,
                        1 => q.y += d,
                        _ => q.z += d,
                    }
                    q
                };
                (noise_at(spec, off(e)) - noise_at(spec, off(-e))) / (2.0 * e)
            };
            let f = match spec.texture_mode {
                TextureMode::Gradient => Vec3::new(grad(0), grad(1), grad(2)),
                TextureMode::Curl => {
                    // Axis-permuted gradient curl approximation (documented):
                    // components cycle axes like Blender's turbulence force.
                    Vec3::new(grad(1) - grad(2), grad(2) - grad(0), grad(0) - grad(1))
                }
                TextureMode::Rgb => Vec3::new(
                    noise_at(spec, p) * 2.0 - 1.0,
                    noise_at(spec, Vec3::new(p.y, p.z, p.x)) * 2.0 - 1.0,
                    noise_at(spec, Vec3::new(p.z, p.x, p.y)) * 2.0 - 1.0,
                ),
            };
            f * (strength * falloff)
        }
        ForceFieldKind::CurveGuide => {
            match nearest_on_polyline(&spec.guide_curve, point.position) {
                Some((closest, tangent)) => {
                    let d = closest.distance(point.position);
                    let w = falloff_func(d, spec.guide_min > 0.0, spec.guide_min, spec.guide_max > 0.0, spec.guide_max, 1.0);
                    tangent.normalize_or_zero() * (strength * falloff * w)
                }
                None => Vec3::ZERO,
            }
        }
        ForceFieldKind::FluidFlow => match &spec.fluid_grid {
            Some((dims, origin, cell, velocities)) => {
                let p = (point.position - *origin) / cell.max(1e-6);
                let (ix, iy, iz) = (p.x.floor() as i64, p.y.floor() as i64, p.z.floor() as i64);
                if ix < 0 || iy < 0 || iz < 0 || ix >= dims[0] as i64 || iy >= dims[1] as i64 || iz >= dims[2] as i64 {
                    Vec3::ZERO
                } else {
                    let idx = ((iz as usize) * dims[1] + iy as usize) * dims[0] + ix as usize;
                    velocities.get(idx).copied().unwrap_or(Vec3::ZERO) * (strength * falloff)
                }
            }
            None => Vec3::ZERO,
        },
    };
    let mut accel = force;
    if spec.flow != 0.0 && !matches!(spec.kind, ForceFieldKind::Harmonic | ForceFieldKind::Drag) {
        accel += point.velocity * (-spec.flow * falloff);
    }
    if accel.is_finite() { accel } else { Vec3::ZERO }
}

fn nearest_on_polyline(points: &[Vec3], p: Vec3) -> Option<(Vec3, Vec3)> {
    if points.len() < 2 {
        return points.first().map(|&c| (c, Vec3::ZERO));
    }
    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ab = b - a;
        let len2 = ab.length_squared().max(1e-12);
        let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
        let q = a + ab * t;
        let d = q.distance_squared(p);
        if best.as_ref().map(|(bd, _, _)| d < *bd).unwrap_or(true) {
            best = Some((d, q, ab / len2.sqrt()));
        }
    }
    best.map(|(_, q, t)| (q, t))
}

/// Sums accelerations from a field stack (scene Force Field entities).
pub fn eval_force_fields(fields: &[ForceFieldSpec], point: &EffectedPoint, dt: f32, time_s: f32) -> Vec3 {
    fields.iter().fold(Vec3::ZERO, |acc, f| acc + eval_force_field(f, point, dt, time_s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(pos: Vec3, vel: Vec3) -> EffectedPoint {
        EffectedPoint { position: pos, velocity: vel, size: 0.0, charge: 1.0 }
    }

    #[test]
    fn kmot_sim12_field_formula_oracles() {
        // Wind: direction * strength * 2.4 (Blender scale) * falloff(=0.25 at dist=3, power=1).
        let wind = ForceFieldSpec { kind: ForceFieldKind::Wind, strength: 10.0, ..Default::default() };
        let a = eval_force_field(&wind, &pt(Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        assert!((a.z - 6.0).abs() < 1e-5, "wind accel z: {a}");

        // Force with gravitation: 2.4 * strength / d^2 * falloff(1/(1+d)).
        let grav = ForceFieldSpec {
            kind: ForceFieldKind::Force,
            strength: 8.0,
            gravitation: true,
            ..Default::default()
        };
        let a = eval_force_field(&grav, &pt(Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        assert!((a.x - 1.6).abs() < 1e-5, "grav force: {a}");

        // Vortex point: tangential (+Y) + inward centripetal (-X) at (1,0,0).
        let vort = ForceFieldSpec { kind: ForceFieldKind::Vortex, strength: 2.0, ..Default::default() };
        let a = eval_force_field(&vort, &pt(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        // tang=(0, 2*2.4*1*0.5, 0)=(0, 2.4, 0); cent=Z x tang * 2 = (-4.8, 0, 0)
        assert!((a.y - 2.4).abs() < 1e-5 && (a.x + 4.8).abs() < 1e-5, "vortex: {a}");

        // Harmonic rest length: size=1 at dist 3 -> vec scaled (3-1)/3; force=-s*falloff*vec
        let harm = ForceFieldSpec {
            kind: ForceFieldKind::Harmonic,
            strength: 4.0,
            size: 1.0,
            ..Default::default()
        };
        let a = eval_force_field(&harm, &pt(Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        // vec=(2,0,0) after rest scaling; falloff=1/4; f=-4*0.25*2=-2 along x (toward effector)
        assert!((a.x + 2.0).abs() < 1e-5, "harmonic: {a}");

        // Drag opposes velocity and reduces speed over steps.
        let drag = ForceFieldSpec { kind: ForceFieldKind::Drag, strength: 0.5, damping: 0.5, ..Default::default() };
        let mut p = pt(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0));
        for _ in 0..60 {
            let a = eval_force_field(&drag, &p, 1.0 / 60.0, 0.0);
            p.velocity += a * (1.0 / 60.0);
        }
        assert!(p.velocity.x < 1.9, "drag must slow the point: {}", p.velocity.x);

        // Lennard-Jones at zero separation clamps fac to 2 (repulsive bounded).
        let lj = ForceFieldSpec {
            kind: ForceFieldKind::LennardJones,
            strength: 1.0,
            size: 1.0,
            ..Default::default()
        };
        let a = eval_force_field(&lj, &pt(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        assert!(a.x.abs() < 1e-6, "LJ at sigma (dist=size sum) equilibrium must be ~0: {a}");
        let a_close = eval_force_field(&lj, &pt(Vec3::new(0.5, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        assert!(a_close.x > a.x, "LJ must repel harder when closer: {a_close} vs {a}");

        // Falloff cutoffs: use_max beyond 5 -> zero.
        let capped = ForceFieldSpec {
            kind: ForceFieldKind::Wind,
            strength: 10.0,
            use_max: true,
            max_dist: 5.0,
            ..Default::default()
        };
        let a = eval_force_field(&capped, &pt(Vec3::new(10.0, 0.0, 0.0), Vec3::ZERO), 1.0, 0.0);
        assert_eq!(a, Vec3::ZERO, "beyond maxdist must be zero");

        // ZDir negative side masks positive side.
        let sided = ForceFieldSpec {
            kind: ForceFieldKind::Wind,
            strength: 10.0,
            zdir: ZDir::Positive,
            ..Default::default()
        };
        let behind = eval_force_field(&sided, &pt(Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO), 1.0, 0.0);
        assert_eq!(behind, Vec3::ZERO);
    }

    #[test]
    fn kmot_sim12_turbulence_and_curve_guide() {
        let turb = ForceFieldSpec {
            kind: ForceFieldKind::Turbulence,
            strength: 5.0,
            texture_scale: 2.0,
            ..Default::default()
        };
        let a = eval_force_field(&turb, &pt(Vec3::new(0.7, 0.2, 0.1), Vec3::ZERO), 1.0, 0.0);
        let b = eval_force_field(&turb, &pt(Vec3::new(0.7, 0.2, 0.1), Vec3::ZERO), 1.0, 0.0);
        assert_eq!(a, b, "turbulence must be deterministic (scrub-stable)");
        assert!(a.length() > 0.01, "turbulence field should be nonzero here: {a}");

        let guide = ForceFieldSpec {
            kind: ForceFieldKind::CurveGuide,
            strength: 10.0,
            guide_curve: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)],
            guide_max: 0.0,
            ..Default::default()
        };
        let a = eval_force_field(&guide, &pt(Vec3::new(1.0, 0.3, 0.0), Vec3::ZERO), 1.0, 0.0);
        assert!(a.x > 0.5, "curve guide must pull along +X tangent: {a}");
    }
}
