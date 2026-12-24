use crate::ir::{Aabb, Mat4, Material, Texture2D, Vec2, Vec3, PI};

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<[u32; 3]>,
    pub tri_materials: Vec<u32>,
    pub bounds: Aabb,
}

impl Mesh {
    pub fn recompute_bounds(&mut self) {
        let mut b = Aabb::EMPTY;
        for &p in &self.positions {
            b.grow_point(p);
        }
        self.bounds = b;
    }

    pub fn ensure_normals(&mut self) {
        if self.normals.len() == self.positions.len() && !self.normals.is_empty() {
            return;
        }
        let mut acc = vec![Vec3::ZERO; self.positions.len()];
        for &[i0, i1, i2] in &self.indices {
            let (p0, p1, p2) = (
                self.positions[i0 as usize],
                self.positions[i1 as usize],
                self.positions[i2 as usize],
            );
            let fn_ = (p1 - p0).cross(p2 - p0);
            acc[i0 as usize] += fn_;
            acc[i1 as usize] += fn_;
            acc[i2 as usize] += fn_;
        }
        self.normals = acc.into_iter().map(|n| n.normalize()).collect();
    }

    pub fn ensure_uvs(&mut self) {
        if self.uvs.len() == self.positions.len() && !self.uvs.is_empty() {
            return;
        }
        self.uvs = self.positions.iter().enumerate().map(|(i, &p)| {
            let n = self.normals.get(i).copied().unwrap_or(Vec3::Z).abs();
            if n.z >= n.x && n.z >= n.y {
                Vec2::new(p.x, p.y)
            } else if n.x >= n.y {
                Vec2::new(p.y, p.z)
            } else {
                Vec2::new(p.x, p.z)
            }
        }).collect();
    }

    pub fn ensure_tangents(&mut self) {
        if self.tangents.len() == self.positions.len() && !self.tangents.is_empty() {
            return;
        }
        self.ensure_normals();
        self.ensure_uvs();
        let n_verts = self.positions.len();
        let mut tan1 = vec![Vec3::ZERO; n_verts];
        let mut tan2 = vec![Vec3::ZERO; n_verts];
        for &[i0, i1, i2] in &self.indices {
            let (i0, i1, i2) = (i0 as usize, i1 as usize, i2 as usize);
            let e1 = self.positions[i1] - self.positions[i0];
            let e2 = self.positions[i2] - self.positions[i0];
            let du1 = self.uvs[i1].x - self.uvs[i0].x;
            let dv1 = self.uvs[i1].y - self.uvs[i0].y;
            let du2 = self.uvs[i2].x - self.uvs[i0].x;
            let dv2 = self.uvs[i2].y - self.uvs[i0].y;
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() > 1e-10 {
                let r = 1.0 / det;
                let sdir = (e1 * dv2 - e2 * dv1) * r;
                let tdir = (e2 * du1 - e1 * du2) * r;
                tan1[i0] += sdir; tan1[i1] += sdir; tan1[i2] += sdir;
                tan2[i0] += tdir; tan2[i1] += tdir; tan2[i2] += tdir;
            }
        }
        self.tangents = (0..n_verts).map(|i| {
            let n = self.normals[i];
            let t = tan1[i];
            let ortho = (t - n * n.dot(t)).try_normalize().unwrap_or_else(|| {
                let up = if n.z.abs() < 0.999 { Vec3::Z } else { Vec3::X };
                up.cross(n).normalize()
            });
            let w = if n.cross(t).dot(tan2[i]) < 0.0 { -1.0 } else { 1.0 };
            [ortho.x, ortho.y, ortho.z, w]
        }).collect();
    }

    pub fn tri_count(&self) -> usize { self.indices.len() }
}

pub mod ray_visibility {
    pub const CAMERA: u32 = 1 << 0;
    pub const DIFFUSE: u32 = 1 << 1;
    pub const GLOSSY: u32 = 1 << 2;
    pub const TRANSMISSION: u32 = 1 << 3;
    pub const VOLUME_SCATTER: u32 = 1 << 4;
    pub const SHADOW: u32 = 1 << 5;
    pub const ALL: u32 = CAMERA | DIFFUSE | GLOSSY | TRANSMISSION | VOLUME_SCATTER | SHADOW;
}

#[derive(Clone, Debug)]
pub struct SceneObject {
    pub id: u32,
    pub name: String,
    pub mesh_idx: usize,
    pub transform: Mat4,
    pub inv_transform: Mat4,
    pub material_override: Option<u32>,
    pub is_hero: bool,
    pub is_shadow_catcher: bool,
    pub shadow_catcher_approximate: bool,
    pub holdout: bool,
    pub ray_visibility: u32,
    pub receiver_lights: Option<Vec<String>>,
    pub blocker_lights: Option<Vec<String>>,
    pub visible: bool,
    pub casts_shadow: bool,
    pub is_collision_hull: bool,
    pub lod_level: u8,
}

impl SceneObject {
    pub fn new(id: u32, name: impl Into<String>, mesh_idx: usize) -> Self {
        Self {
            id,
            name: name.into(),
            mesh_idx,
            transform: Mat4::IDENTITY,
            inv_transform: Mat4::IDENTITY,
            material_override: None,
            is_hero: true,
            is_shadow_catcher: false,
            shadow_catcher_approximate: false,
            holdout: false,
            ray_visibility: ray_visibility::ALL,
            receiver_lights: None,
            blocker_lights: None,
            visible: true,
            casts_shadow: true,
            is_collision_hull: false,
            lod_level: 0,
        }
    }

    pub fn ray_visible(&self, flag: u32) -> bool {
        self.visible && (self.ray_visibility & flag) != 0
    }

    pub fn accepts_light(&self, light_name: &str) -> bool {
        match &self.receiver_lights {
            None => true,
            Some(names) => names.iter().any(|n| n == light_name),
        }
    }

    pub fn blocks_light(&self, light_name: &str) -> bool {
        match &self.blocker_lights {
            None => false,
            Some(names) => names.iter().any(|n| n == light_name),
        }
    }

    pub fn set_transform(&mut self, m: Mat4) {
        self.transform = m;
        self.inv_transform = m.inverse();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CameraProjection {
    Perspective,
    Orthographic { ortho_scale: f32 },
    Panoramic(PanoramaKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanoramaKind {
    Equirectangular,
    FisheyeEquidistant,
    FisheyeEquisolid,
    FisheyePolynomial,
    Mirrorball,
    CentralCylindrical,
    EquiangularCubemapFace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StereoMode {
    OffAxis,
    Parallel,
    ToeIn,
    Spherical,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y_deg: f32,
    pub focal_length_mm: f32,
    pub sensor_width_mm: f32,
    pub shift_x: f32,
    pub shift_y: f32,
    pub f_stop: f32,
    pub focus_distance: f32,
    pub aperture_blades: u32,
    pub aperture_rotation: f32,
    pub aperture_ratio: f32,
    pub z_near: f32,
    pub z_far: f32,
    pub projection: CameraProjection,
    pub panorama_fov_deg: f32,
    pub fisheye_coeffs: [f32; 4],
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pos: Vec3::new(3.0, -4.0, 2.4),
            target: Vec3::new(0.0, 0.0, 0.5),
            up: Vec3::Z,
            fov_y_deg: 40.0,
            focal_length_mm: 50.0,
            sensor_width_mm: 36.0,
            shift_x: 0.0,
            shift_y: 0.0,
            f_stop: 0.0,
            focus_distance: 5.0,
            aperture_blades: 0,
            aperture_rotation: 0.0,
            aperture_ratio: 1.0,
            z_near: 0.05,
            z_far: 1000.0,
            projection: CameraProjection::Perspective,
            panorama_fov_deg: 180.0,
            fisheye_coeffs: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

impl Camera {
    pub fn aperture_radius(&self) -> f32 {
        if matches!(self.projection, CameraProjection::Perspective)
            && self.f_stop > 0.01 && self.focus_distance > 0.05 {
            0.0005 * self.focal_length_mm / self.f_stop
        } else {
            0.0
        }
    }

    pub fn panorama_direction(&self, ndc: Vec2) -> Option<Vec3> {
        let CameraProjection::Panoramic(kind) = self.projection else {
            return None;
        };
        let (r, u, f) = self.basis();
        let fov_rad = (self.panorama_fov_deg.clamp(1.0, 360.0) * PI / 180.0).min(PI);
        let dir = match kind {
            PanoramaKind::Equirectangular => {
                let az = ndc.x * PI;
                let el = ndc.y * fov_rad * 0.5;
                f * (el.cos() * az.cos()) + r * (el.cos() * az.sin()) + u * el.sin()
            }
            PanoramaKind::CentralCylindrical => {
                let az = ndc.x * PI;
                let el = ndc.y * fov_rad * 0.5;
                f * az.cos() + r * az.sin() + u * el.tan()
            }
            PanoramaKind::EquiangularCubemapFace => {
                let t = (PI * 0.25).tan();
                f + r * (ndc.x * t) + u * (ndc.y * t)
            }
            PanoramaKind::FisheyeEquidistant
            | PanoramaKind::FisheyeEquisolid
            | PanoramaKind::FisheyePolynomial
            | PanoramaKind::Mirrorball => {
                let rr = ndc.x.hypot(ndc.y).min(1.5);
                let az = ndc.y.atan2(ndc.x);
                let theta = match kind {
                    PanoramaKind::FisheyeEquidistant => rr * fov_rad * 0.5,
                    PanoramaKind::FisheyeEquisolid => {
                        let ff = 1.0 / (2.0 * (fov_rad * 0.25).sin());
                        2.0 * (rr / (2.0 * ff)).clamp(0.0, 1.0).asin()
                    }
                    PanoramaKind::FisheyePolynomial => {
                        let [c1, c2, c3, c4] = self.fisheye_coeffs;
                        let r2 = rr * rr;
                        (fov_rad * 0.5)
                            * (c1 * rr + c2 * rr * r2 + c3 * rr * r2 * r2 + c4 * rr * r2 * r2 * r2)
                    }
                    PanoramaKind::Mirrorball => (1.0 - rr * rr).clamp(-1.0, 1.0).acos(),
                    _ => unreachable!(),
                }
                .clamp(0.0, PI);
                f * theta.cos() + (r * az.cos() + u * az.sin()) * theta.sin()
            }
        };
        Some(dir.normalize())
    }

    pub fn stereo_pair(&self, mode: StereoMode, separation: f32) -> (Camera, Camera) {
        let (r, _u, f) = self.basis();
        let half = separation.max(0.0) * 0.5;
        let focus_pt = self.pos + f * self.focus_distance.max(0.05);
        let mk = |sign: f32| -> Camera {
            let mut c = *self;
            c.pos = self.pos + r * (sign * half);
            match mode {
                StereoMode::Parallel => {
                    c.target = self.target + r * (sign * half);
                }
                StereoMode::ToeIn | StereoMode::Spherical => {
                    c.target = focus_pt;
                }
                StereoMode::OffAxis => {
                    c.target = self.target;
                    let denom = (self.focus_distance.max(0.05) * (self.fov_y_deg * 0.5 * PI / 180.0).tan() * 2.0).max(1e-4);
                    c.shift_x = self.shift_x - sign * half / denom;
                }
            }
            c
        };
        (mk(-1.0), mk(1.0))
    }

    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.pos).normalize();
        let up_ref = if forward.dot(self.up).abs() > 0.999 { Vec3::Y } else { self.up };
        let right = forward.cross(up_ref).normalize();
        let up = right.cross(forward).normalize();
        (right, up, forward)
    }

    pub fn set_lens_mm(&mut self, focal_mm: f32, sensor_width_mm: f32, aspect: f32) {
        self.focal_length_mm = focal_mm.max(1.0);
        self.sensor_width_mm = sensor_width_mm.max(1.0);
        let fov_x = 2.0 * (0.5 * self.sensor_width_mm / self.focal_length_mm).atan();
        let fov_y = 2.0 * ((fov_x * 0.5).tan() / aspect.max(0.01)).atan();
        self.fov_y_deg = fov_y * (180.0 / PI);
    }

    pub fn frame_aabb(&mut self, bounds: Aabb, fill: f32, az_deg: f32, el_deg: f32, aspect: f32) {
        if !bounds.is_valid() { return; }
        let center = bounds.center();
        let ext = bounds.extent();
        let radius = (ext.len() * 0.5).max(0.01);
        let az = az_deg * (PI / 180.0);
        let el = el_deg * (PI / 180.0);
        let dir_from_target = Vec3::new(
            az.sin() * el.cos(),
            -az.cos() * el.cos(),
            el.sin(),
        ).normalize();
        let half_fov_y = (self.fov_y_deg * 0.5 * PI / 180.0).max(0.05);
        let half_fov_x = (half_fov_y.tan() * aspect.max(0.1)).atan();
        let min_half_fov = half_fov_y.min(half_fov_x);
        let fill_clamped = fill.clamp(0.15, 0.92);
        let dist = radius / (min_half_fov.sin() * fill_clamped);
        self.target = center;
        self.pos = center + dir_from_target * dist;
        self.up = Vec3::Z;
        self.focus_distance = dist;
    }

    pub fn project_point(&self, p: Vec3, aspect: f32) -> Option<(f32, f32, f32)> {
        let (right, up, forward) = self.basis();
        let rel = p - self.pos;
        if let CameraProjection::Panoramic(kind) = self.projection {
            let dist = rel.len();
            if dist <= self.z_near || dist < 1e-9 {
                return None;
            }
            let d = rel / dist;
            let fov_rad = (self.panorama_fov_deg.clamp(1.0, 360.0) * PI / 180.0).min(PI);
            let (ndc_x, ndc_y) = match kind {
                PanoramaKind::Equirectangular => {
                    let az = d.dot(right).atan2(d.dot(forward));
                    let el = d.dot(up).clamp(-1.0, 1.0).asin();
                    (az / PI, el / (fov_rad * 0.5))
                }
                PanoramaKind::FisheyeEquidistant => {
                    let theta = d.dot(forward).clamp(-1.0, 1.0).acos();
                    let rr = theta / (fov_rad * 0.5);
                    if rr > 1.0 + 1e-4 {
                        return None;
                    }
                    let s = theta.sin();
                    if s < 1e-6 {
                        (0.0, 0.0)
                    } else {
                        (d.dot(right) / s * rr, d.dot(up) / s * rr)
                    }
                }
                PanoramaKind::CentralCylindrical | PanoramaKind::EquiangularCubemapFace => {
                    let az = d.dot(right).atan2(d.dot(forward));
                    let el = d.dot(up).clamp(-1.0, 1.0).asin();
                    (az / PI, el / (fov_rad * 0.5))
                }
                PanoramaKind::FisheyeEquisolid
                | PanoramaKind::FisheyePolynomial
                | PanoramaKind::Mirrorball => return None,
            };
            let _ = aspect;
            return Some((0.5 * (ndc_x + 1.0), 0.5 * (1.0 - ndc_y), dist));
        }
        let z = rel.dot(forward);
        if z <= self.z_near { return None; }
        let x = rel.dot(right);
        let y = rel.dot(up);
        match self.projection {
            CameraProjection::Perspective => {
                let half_h = (self.fov_y_deg * 0.5 * PI / 180.0).tan();
                let half_w = half_h * aspect;
                let ndc_x = x / (z * half_w) - 2.0 * self.shift_x;
                let ndc_y = y / (z * half_h) - 2.0 * self.shift_y;
                Some((0.5 * (ndc_x + 1.0), 0.5 * (1.0 - ndc_y), z))
            }
            CameraProjection::Orthographic { ortho_scale } => {
                let half_w = ortho_scale * 0.5;
                let half_h = half_w / aspect.max(0.01);
                let ndc_x = x / half_w - 2.0 * self.shift_x;
                let ndc_y = y / half_h - 2.0 * self.shift_y;
                Some((0.5 * (ndc_x + 1.0), 0.5 * (1.0 - ndc_y), z))
            }
            CameraProjection::Panoramic(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum LightKind {
    AreaRect { size_x: f32, size_y: f32, spread_rad: f32 },
    AreaDisk { radius: f32, spread_rad: f32 },
    Sun { angular_diameter_rad: f32 },
    Point { radius: f32 },
    Spot { radius: f32, outer_angle_rad: f32, blend: f32 },
}

#[derive(Clone, Debug)]
pub struct Light {
    pub mesh_emitter: bool,
    pub angular_profile: Option<(u32, f32)>,
    pub visible_camera: bool,
    pub name: String,
    pub kind: LightKind,
    pub pos: Vec3,
    pub dir: Vec3,
    pub up: Vec3,
    pub color: Vec3,
    pub power: f32,
    pub falloff_smooth: f32,
}

impl Light {
    pub fn area_rect(name: impl Into<String>, pos: Vec3, target: Vec3, size_x: f32, size_y: f32, color: Vec3, power: f32) -> Self {
        let dir = (target - pos).normalize();
        let up = if dir.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z };
        Self {
            name: name.into(),
            mesh_emitter: false,
            angular_profile: None,
            falloff_smooth: 0.0,
            visible_camera: false,
            kind: LightKind::AreaRect { size_x: size_x.max(0.01), size_y: size_y.max(0.01), spread_rad: PI },
            pos,
            dir,
            up,
            color,
            power,
        }
    }

    pub fn area_disk(name: impl Into<String>, pos: Vec3, target: Vec3, radius: f32, color: Vec3, power: f32) -> Self {
        let dir = (target - pos).normalize();
        let up = if dir.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z };
        Self {
            name: name.into(),
            mesh_emitter: false,
            angular_profile: None,
            falloff_smooth: 0.0,
            visible_camera: false,
            kind: LightKind::AreaDisk { radius: radius.max(0.005), spread_rad: PI },
            pos,
            dir,
            up,
            color,
            power,
        }
    }

    pub fn sun(name: impl Into<String>, dir_to_sun: Vec3, color: Vec3, irradiance: f32, angle_deg: f32) -> Self {
        Self {
            name: name.into(),
            mesh_emitter: false,
            angular_profile: None,
            falloff_smooth: 0.0,
            visible_camera: false,
            kind: LightKind::Sun { angular_diameter_rad: (angle_deg.max(0.05)) * PI / 180.0 },
            pos: Vec3::ZERO,
            dir: (-dir_to_sun).normalize(),
            up: Vec3::Z,
            color,
            power: irradiance,
        }
    }

    pub fn point(name: impl Into<String>, pos: Vec3, color: Vec3, power: f32, radius: f32) -> Self {
        Self {
            name: name.into(),
            mesh_emitter: false,
            angular_profile: None,
            falloff_smooth: 0.0,
            visible_camera: false,
            kind: LightKind::Point { radius: radius.max(0.0) },
            pos,
            dir: Vec3::new(0.0, 0.0, -1.0),
            up: Vec3::Y,
            color,
            power,
        }
    }

    pub fn spot(
        name: impl Into<String>,
        pos: Vec3,
        dir: Vec3,
        color: Vec3,
        power: f32,
        outer_angle_rad: f32,
        blend: f32,
        radius: f32,
    ) -> Self {
        let d = dir.normalize();
        let up = if d.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z };
        Self {
            name: name.into(),
            mesh_emitter: false,
            angular_profile: None,
            falloff_smooth: 0.0,
            visible_camera: false,
            kind: LightKind::Spot {
                radius: radius.max(0.0),
                outer_angle_rad: outer_angle_rad.clamp(0.02, PI),
                blend: blend.clamp(0.0, 1.0),
            },
            pos,
            dir: d,
            up,
            color,
            power,
        }
    }

    pub fn area_frame(&self) -> (Vec3, Vec3, Vec3) {
        let n = self.dir.normalize();
        let ref_up = if n.dot(self.up).abs() > 0.99 { Vec3::Y } else { self.up };
        let right = n.cross(ref_up).normalize();
        let up = right.cross(n).normalize();
        (right, up, n)
    }

    pub fn emitted_radiance(&self, direction: Vec3, textures: &[Texture2D]) -> Vec3 {
        let Some((id, scale)) = self.angular_profile else { return self.radiance() };
        let axis = if self.dir.z.abs() < 0.99 { Vec3::Z } else { Vec3::X };
        let tangent = self.dir.cross(axis).normalize();
        let azimuth = direction.dot(self.dir.cross(tangent)).atan2(direction.dot(tangent));
        let cosine = direction.dot(self.dir).clamp(0.0, 1.0);
        let image = &textures[id as usize];
        let half_texel = 0.5 / image.height as f32;
        let v = (1.0 - cosine * cosine).clamp(half_texel, 1.0 - half_texel);
        image.sample_bilinear(azimuth / std::f32::consts::TAU, v).xyz() * scale
    }

    pub fn radiance(&self) -> Vec3 {
        match self.kind {
            LightKind::AreaRect { size_x, size_y, .. } => self.color * (self.power / (size_x * size_y * PI).max(1e-6)),
            LightKind::AreaDisk { radius, .. } => self.color * (self.power / (PI * radius * radius * PI).max(1e-6)),
            LightKind::Sun { .. } => self.color * self.power,
            LightKind::Point { .. } | LightKind::Spot { .. } => self.color * (self.power / (4.0 * PI)),
        }
    }
}

#[derive(Clone, Debug)]
pub enum EnvPreset {
    StudioSoft,
    Studio3Point,
    ProductDarkRim,
    ArchOvercast,
    ClearDaySky,
    GoldenHourSky,
    PhysicalSky {
        sun_elevation_deg: f32,
        sun_azimuth_deg: f32,
        air_density: f32,
        dust_density: f32,
        ozone_density: f32,
        altitude_m: f32,
    },
    Solid(Vec3),
    Hdri(Texture2D),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldVolume {
    pub density: f32,
    pub color: Vec3,
    pub anisotropy: f32,
    pub height_falloff: f32,
    pub height_base: f32,
    pub max_distance: f32,
    pub emission: Vec3,
    pub phase_kind: VolumePhaseKind,
    pub ff_backscatter: f32,
    pub ff_ior: f32,
    pub draine_alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VolumePhaseKind {
    #[default]
    HenyeyGreenstein,
    FournierForand,
    Draine,
    Rayleigh,
}

impl Default for WorldVolume {
    fn default() -> Self {
        Self {
            density: 0.0,
            color: Vec3::new(0.85, 0.88, 0.92),
            anisotropy: 0.65,
            height_falloff: 0.0,
            height_base: 0.0,
            max_distance: 0.0,
            emission: Vec3::ZERO,
            phase_kind: VolumePhaseKind::HenyeyGreenstein,
            ff_backscatter: 0.25,
            ff_ior: 1.33,
            draine_alpha: 0.5,
        }
    }
}

impl WorldVolume {
    #[inline(always)]
    pub fn is_active(&self) -> bool {
        self.density > 1e-6
    }

    #[inline(always)]
    pub fn effective_max_distance(&self) -> f32 {
        if self.max_distance > 0.0 { self.max_distance } else { 60.0 }
    }

    #[inline(always)]
    pub fn clamped_anisotropy(&self) -> f32 {
        self.anisotropy.clamp(-0.95, 0.95)
    }

    #[inline(always)]
    pub fn clamped_color(&self) -> Vec3 {
        self.color.clamp(0.0, 1.0)
    }

    #[inline(always)]
    pub fn density_at(&self, z: f32) -> f32 {
        if self.height_falloff <= 1e-5 {
            self.density
        } else {
            let h = (z - self.height_base).max(0.0);
            self.density * (-self.height_falloff * h).exp()
        }
    }

    #[inline]
    pub fn optical_depth(&self, o: Vec3, d: Vec3, t: f32) -> f32 {
        if !self.is_active() || t <= 0.0 {
            return 0.0;
        }
        let k = self.height_falloff;
        if k <= 1e-5 {
            return self.density * t;
        }
        let z0 = self.height_base;
        let za = o.z;
        let zb = o.z + d.z * t;
        let above_piece = |z_start: f32, z_end: f32, len: f32| -> f32 {
            let dz_k = k * (z_end - z_start);
            if dz_k.abs() < 1e-4 {
                let zm = 0.5 * (z_start + z_end);
                self.density * (-k * (zm - z0).max(0.0)).exp() * len
            } else {
                let ea = (-k * (z_start - z0).max(0.0)).exp();
                let eb = (-k * (z_end - z0).max(0.0)).exp();
                self.density * len * (ea - eb) / dz_k
            }
        };
        if za <= z0 && zb <= z0 {
            self.density * t
        } else if za >= z0 && zb >= z0 {
            above_piece(za, zb, t)
        } else {
            let t_cross = ((z0 - za) / d.z).clamp(0.0, t);
            if za < z0 {
                self.density * t_cross + above_piece(z0, zb, t - t_cross)
            } else {
                above_piece(za, z0, t_cross) + self.density * (t - t_cross)
            }
        }
    }

    #[inline]
    pub fn sample_free_flight(&self, o: Vec3, d: Vec3, t_seg: f32, u: f32) -> Option<f32> {
        if !self.is_active() || t_seg <= 1e-6 {
            return None;
        }
        let xi = -(1.0 - u.clamp(0.0, 0.999_999)).ln();
        let tau_tot = self.optical_depth(o, d, t_seg);
        if xi >= tau_tot {
            return None;
        }
        let k = self.height_falloff;
        if k <= 1e-5 {
            return Some((xi / self.density).clamp(1e-5, t_seg));
        }
        let z0 = self.height_base;
        let invert_above = |z_start: f32, dz: f32, target_tau: f32, max_len: f32| -> f32 {
            let rho_a = self.density * (-k * (z_start - z0).max(0.0)).exp();
            if rho_a <= 1e-9 {
                return max_len;
            }
            let kd = k * dz;
            if kd.abs() < 1e-5 {
                (target_tau / rho_a).clamp(1e-5, max_len)
            } else {
                let arg = (1.0 - target_tau * kd / rho_a).max(1e-7);
                (-arg.ln() / kd).clamp(1e-5, max_len)
            }
        };
        let za = o.z;
        let zb = o.z + d.z * t_seg;
        let t_vol = if za <= z0 && zb <= z0 {
            xi / self.density
        } else if za >= z0 && zb >= z0 {
            invert_above(za, d.z, xi, t_seg)
        } else {
            let t_cross = ((z0 - za) / d.z).clamp(0.0, t_seg);
            if za < z0 {
                let tau1 = self.density * t_cross;
                if xi <= tau1 {
                    xi / self.density
                } else {
                    t_cross + invert_above(z0, d.z, xi - tau1, t_seg - t_cross)
                }
            } else {
                let tau1 = self.optical_depth(o, d, t_cross);
                if xi <= tau1 {
                    invert_above(za, d.z, xi, t_cross)
                } else {
                    t_cross + (xi - tau1) / self.density
                }
            }
        };
        Some(t_vol.clamp(1e-5, t_seg))
    }

    #[inline(always)]
    pub fn eval_hg(cos_theta: f32, g: f32) -> f32 {
        let g = g.clamp(-0.95, 0.95);
        let g2 = g * g;
        let denom = (1.0 + g2 - 2.0 * g * cos_theta.clamp(-1.0, 1.0)).max(1e-5);
        (1.0 - g2) / (4.0 * PI * denom * denom.sqrt())
    }

    #[inline]
    pub fn sample_hg(ray_dir: Vec3, g: f32, u: Vec2) -> Vec3 {
        let g = g.clamp(-0.95, 0.95);
        let cos_t = if g.abs() < 1e-3 {
            1.0 - 2.0 * u.x
        } else {
            let s = (1.0 - g * g) / (1.0 - g + 2.0 * g * u.x).max(1e-5);
            ((1.0 + g * g - s * s) / (2.0 * g)).clamp(-1.0, 1.0)
        };
        let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
        let phi = crate::ir::TAU * u.y;
        let w = ray_dir.normalize();
        let up = if w.z.abs() < 0.999 { Vec3::Z } else { Vec3::X };
        let t = up.cross(w).normalize();
        let b = w.cross(t);
        (t * (sin_t * phi.cos()) + b * (sin_t * phi.sin()) + w * cos_t).normalize()
    }

    #[inline(always)]
    pub fn eval_rayleigh(cos_theta: f32) -> f32 {
        0.1875f32 / PI * (1.0 + cos_theta * cos_theta)
    }

    pub fn eval_draine(cos_theta: f32, g: f32, alpha: f32) -> f32 {
        let g = g.clamp(-0.95, 0.95);
        let alpha = alpha.clamp(0.0, 1.0);
        if g.abs() < 1e-3 && alpha > 0.999 {
            return Self::eval_rayleigh(cos_theta);
        }
        if alpha < 1e-3 {
            return Self::eval_hg(cos_theta, g);
        }
        let g2 = g * g;
        let fac = (1.0 + g2 - 2.0 * g * cos_theta).max(1e-9);
        ((1.0 - g2) * (1.0 + alpha * cos_theta * cos_theta))
            / ((1.0 + alpha * (1.0 + 2.0 * g2) / 3.0) * 4.0 * PI * fac * fac.sqrt())
    }

    fn ff_delta(n: f32, sin_htheta_sqr: f32) -> f32 {
        let u = 4.0 * sin_htheta_sqr;
        u / (3.0 * (n - 1.0) * (n - 1.0))
    }

    pub fn ff_coeffs(backscatter: f32, ior: f32) -> (f32, f32, f32) {
        let b = backscatter.abs().min(0.5 - 1e-3);
        let n = ior.max(1.0 + 1e-3);
        let d90 = Self::ff_delta(n, 0.5);
        let d180 = Self::ff_delta(n, 1.0);
        let v = -(2.0 * b * (d90 - 1.0) + 1.0).ln() / d90.ln();
        (n, v, (d180.powf(-v) - 1.0) / (d180 - 1.0))
    }

    pub fn eval_fournier_forand(cos_theta: f32, backscatter: f32, ior: f32) -> f32 {
        if cos_theta.abs() >= 1.0 {
            return 0.0;
        }
        let (n, v, pf_coeff_raw) = Self::ff_coeffs(backscatter, ior);
        let pf_coeff = pf_coeff_raw / (16.0 * PI);
        Self::ff_eval_impl(cos_theta, n, v, pf_coeff)
    }

    fn ff_eval_impl(cos_theta: f32, n: f32, v: f32, pf_coeff: f32) -> f32 {
        let sin_htheta_sqr = 0.5 * (1.0 - cos_theta);
        let delta = Self::ff_delta(n, sin_htheta_sqr);
        let pow_delta_v = delta.max(1e-9).powf(v);
        let m_delta = 1.0 - delta;
        let m_pow = 1.0 - pow_delta_v;
        let mut pf = if m_delta.abs() < 1e-3 {
            let s = sin_htheta_sqr.max(1e-9);
            v * ((v - 1.0) - (v + 1.0) / s) * (1.0 / (8.0 * PI))
                + v * (v + 1.0) * m_delta * (2.0 * (v - 1.0) - (2.0 * v + 1.0) / s) * (1.0 / (24.0 * PI))
        } else {
            (v * m_delta - m_pow + (delta * m_pow - v * m_delta) / sin_htheta_sqr.max(1e-9))
                / (4.0 * PI * m_delta * m_delta * pow_delta_v)
        };
        pf += pf_coeff * (3.0 * cos_theta * cos_theta - 1.0);
        pf.max(0.0)
    }

    pub fn eval_phase(&self, cos_theta: f32) -> f32 {
        match self.phase_kind {
            VolumePhaseKind::HenyeyGreenstein => Self::eval_hg(cos_theta, self.clamped_anisotropy()),
            VolumePhaseKind::Rayleigh => Self::eval_rayleigh(cos_theta),
            VolumePhaseKind::Draine => {
                Self::eval_draine(cos_theta, self.clamped_anisotropy(), self.draine_alpha)
            }
            VolumePhaseKind::FournierForand => {
                Self::eval_fournier_forand(cos_theta, self.ff_backscatter, self.ff_ior)
            }
        }
    }

    pub fn sample_phase_cos(&self, u: f32) -> f32 {
        let u = u.clamp(0.0, 0.999_999);
        match self.phase_kind {
            VolumePhaseKind::HenyeyGreenstein => {
                let g = self.clamped_anisotropy();
                if g.abs() < 1e-3 {
                    1.0 - 2.0 * u
                } else {
                    let s = (1.0 - g * g) / (1.0 - g + 2.0 * g * u).max(1e-5);
                    ((1.0 + g * g - s * s) / (2.0 * g)).clamp(-1.0, 1.0)
                }
            }
            VolumePhaseKind::Rayleigh => {
                let a = 2.0 - 4.0 * u;
                let inv_u = -1.0 / ((1.0 + a * a).sqrt() + a).cbrt();
                if inv_u.abs() < 1e-9 {
                    1.0
                } else {
                    (1.0 / inv_u - inv_u).clamp(-1.0, 1.0)
                }
            }
            VolumePhaseKind::Draine | VolumePhaseKind::FournierForand => {
                const BINS: usize = 256;
                let mut cum = [0.0f32; BINS + 1];
                let dmu = 2.0 / BINS as f32;
                for i in 0..BINS {
                    let mu = -1.0 + (i as f32 + 0.5) * dmu;
                    cum[i + 1] = cum[i] + self.eval_phase(mu) * dmu;
                }
                let total = cum[BINS].max(1e-12);
                let target = u * total;
                let bin = cum.partition_point(|&c| c < target).saturating_sub(1).min(BINS - 1);
                let seg = (cum[bin + 1] - cum[bin]).max(1e-12);
                let frac = ((target - cum[bin]) / seg).clamp(0.0, 1.0);
                (-1.0 + (bin as f32 + frac) * dmu).clamp(-1.0 + 1e-4, 1.0 - 1e-4)
            }
        }
    }

    pub fn sample_phase(&self, ray_dir: Vec3, u: Vec2) -> Vec3 {
        let cos_t = self.sample_phase_cos(u.x);
        let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
        let phi = crate::ir::TAU * u.y;
        let w = ray_dir.normalize();
        let up = if w.z.abs() < 0.999 { Vec3::Z } else { Vec3::X };
        let t = up.cross(w).normalize();
        let b = w.cross(t);
        (t * (sin_t * phi.cos()) + b * (sin_t * phi.sin()) + w * cos_t).normalize()
    }
}

#[derive(Clone, Debug)]
pub struct EnvConfig {
    pub preset: EnvPreset,
    pub exposure_ev: f32,
    pub rotation_deg: f32,
    pub bg_blur: f32,
    pub bg_exposure_ev: f32,
}

impl Default for EnvConfig {
    fn default() -> Self {
        Self {
            preset: EnvPreset::StudioSoft,
            exposure_ev: 0.0,
            rotation_deg: 0.0,
            bg_blur: 0.0,
            bg_exposure_ev: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneMapper {
    Agx,
    AgxPunchy,
    AgxHighContrast,
    PbrNeutral,
    AcesFitted,
    Filmic,
    Standard,
}

impl ToneMapper {
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "agx" => Some(Self::Agx),
            "agx_punchy" | "agx-punchy" | "punchy" => Some(Self::AgxPunchy),
            "agx_high_contrast" | "agx-high-contrast" | "high_contrast" => Some(Self::AgxHighContrast),
            "pbr_neutral" | "pbr-neutral" | "neutral" | "khronos" => Some(Self::PbrNeutral),
            "aces" | "aces_fitted" => Some(Self::AcesFitted),
            "filmic" => Some(Self::Filmic),
            "standard" | "srgb" | "none" => Some(Self::Standard),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderEngineKind {
    Fast,
    Realtime,
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenoiseMode {
    Off,
    Fast3x3,
    Atrous5x5,
    OidnQuality,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DenoisePrefilter {
    None,
    Fast,
    #[default]
    Accurate,
}

impl DenoisePrefilter {
    pub fn passes(self) -> u32 {
        match self {
            DenoisePrefilter::None => 0,
            DenoisePrefilter::Fast => 1,
            DenoisePrefilter::Accurate => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DenoiseQuality {
    Fast,
    #[default]
    Balanced,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DenoiseSettings {
    pub prefilter: DenoisePrefilter,
    pub quality: DenoiseQuality,
    pub upscale_factor: f32,
    pub start_sample: u32,
}

impl Default for DenoiseSettings {
    fn default() -> Self {
        Self {
            prefilter: DenoisePrefilter::Accurate,
            quality: DenoiseQuality::Balanced,
            upscale_factor: 1.0,
            start_sample: 0,
        }
    }
}

impl DenoiseSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !self.upscale_factor.is_finite() || !(0.5..=4.0).contains(&self.upscale_factor) {
            return Err(format!(
                "[CHECK] denoise upscale_factor {} outside [0.5..=4.0]",
                self.upscale_factor
            ));
        }
        Ok(())
    }

    pub fn effective_mode(&self, requested: DenoiseMode) -> DenoiseMode {
        if requested == DenoiseMode::Off {
            return DenoiseMode::Off;
        }
        match self.quality {
            DenoiseQuality::Fast => DenoiseMode::Fast3x3,
            DenoiseQuality::Balanced => DenoiseMode::Atrous5x5,
            DenoiseQuality::High => DenoiseMode::OidnQuality,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderConfig {
    pub width: u32,
    pub height: u32,
    pub engine: RenderEngineKind,
    pub spp: u32,
    pub max_bounces: u32,
    pub adaptive_threshold: f32,
    pub denoise: DenoiseMode,
    pub tonemap: ToneMapper,
    pub exposure_ev: f32,
    pub auto_exposure: bool,
    pub bloom_strength: f32,
    pub ssr_enabled: bool,
    pub ssilvb_enabled: bool,
    pub sdf_ao_enabled: bool,
    pub taa_frames: u32,
    pub csm_cascades: u32,
    pub fxaa_enabled: bool,
    pub rt_render_scale: f32,
    pub rt_sharpen: f32,
    pub shadow_samples: u32,
    pub seed: u32,
    pub strict: bool,
    pub include_collision_hulls: bool,
    pub lod_level: u8,
    pub transparent_bg: bool,
    pub indirect_clamp: f32,
    pub filter_glossy: bool,
    pub caustics_enabled: bool,
    pub border: Option<[f32; 4]>,
    pub time_limit_s: f32,
    pub white_balance_kelvin: f32,
    pub tint: f32,
    pub view_gamma: f32,
    pub false_color: bool,
    pub mist_start: f32,
    pub mist_depth: f32,
    pub mist_falloff: f32,
    pub guiding_enabled: bool,
    pub guiding_weight: f32,
    pub denoise_settings: DenoiseSettings,
}

impl RenderConfig {
    pub fn in_border(&self, px: usize, py: usize) -> bool {
        let Some([x0, y0, x1, y1]) = self.border else {
            return true;
        };
        let w = self.width.max(1) as f32;
        let h = self.height.max(1) as f32;
        let fx = (px as f32 + 0.5) / w;
        let fy = (py as f32 + 0.5) / h;
        fx >= x0 && fx <= x1 && fy >= y0 && fy <= y1
    }
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: 512,
            height: 512,
            engine: RenderEngineKind::Fast,
            spp: 16,
            max_bounces: 6,
            adaptive_threshold: 0.02,
            denoise: DenoiseMode::Atrous5x5,
            tonemap: ToneMapper::Agx,
            exposure_ev: 0.0,
            auto_exposure: false,
            bloom_strength: 0.03,
            ssr_enabled: true,
            ssilvb_enabled: true,
            sdf_ao_enabled: false,
            taa_frames: 1,
            csm_cascades: 3,
            fxaa_enabled: true,
            rt_render_scale: 1.0,
            rt_sharpen: 0.35,
            shadow_samples: 0,
            seed: 42,
            strict: true,
            include_collision_hulls: false,
            lod_level: 0,
            transparent_bg: false,
            indirect_clamp: 10.0,
            filter_glossy: true,
            caustics_enabled: true,
            border: None,
            time_limit_s: 0.0,
            white_balance_kelvin: 6500.0,
            tint: 0.0,
            view_gamma: 1.0,
            false_color: false,
            mist_start: 0.0,
            mist_depth: 10.0,
            mist_falloff: 1.0,
            guiding_enabled: false,
            guiding_weight: 0.96,
            denoise_settings: DenoiseSettings::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CyclesSampling {
    pub max_bounces: u32,
    pub direct_clamp: f32,
    pub indirect_clamp: f32,
    pub diffuse_bounces: u32,
    pub glossy_bounces: u32,
    pub transmission_bounces: u32,
    pub volume_bounces: u32,
    pub transparent_max_bounces: u32,
    pub transparent_min_bounces: u32,
    pub filter_glossy_threshold: f32,
    pub light_sampling_threshold: f32,
    pub ao_bounces: u32,
    pub ao_factor: f32,
    pub ao_distance: f32,
    pub ao_additive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BounceClass {
    Diffuse,
    Glossy,
    Transmission,
    Volume,
    Transparent,
}

impl BounceClass {
    pub fn index(self) -> usize {
        match self {
            BounceClass::Diffuse => 0,
            BounceClass::Glossy => 1,
            BounceClass::Transmission => 2,
            BounceClass::Volume => 3,
            BounceClass::Transparent => 4,
        }
    }
}

impl CyclesSampling {
    pub fn clamp(self, c: Vec3, bounce: u32) -> Vec3 {
        let limit = if bounce == 0 { self.direct_clamp } else { self.indirect_clamp };
        let mean = (c.x.abs() + c.y.abs() + c.z.abs()) / 3.0;
        if limit > 0.0 && mean > limit { c * (limit / mean) } else { c }
    }

    pub fn limit_for(&self, class: BounceClass) -> u32 {
        match class {
            BounceClass::Diffuse => self.diffuse_bounces,
            BounceClass::Glossy => self.glossy_bounces,
            BounceClass::Transmission => self.transmission_bounces,
            BounceClass::Volume => self.volume_bounces,
            BounceClass::Transparent => self.transparent_max_bounces,
        }
    }

    pub fn allows(&self, class: BounceClass, count: u32) -> bool {
        if class == BounceClass::Transparent && count <= self.transparent_min_bounces {
            return true;
        }
        let limit = self.limit_for(class);
        limit == 0 || count <= limit
    }
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub meshes: Vec<std::sync::Arc<Mesh>>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture2D>,
    pub objects: Vec<SceneObject>,
    pub lights: Vec<Light>,
    pub camera: Camera,
    pub camera_from_asset: bool,
    pub view_transform: Option<ToneMapper>,
    pub exposure_ev: Option<f32>,
    pub cycles_sampling: Option<CyclesSampling>,
    pub env: EnvConfig,
    pub volume: WorldVolume,
    pub volume_grids: Vec<crate::cpu::volume::VolumeGridBox>,
    pub warnings: Vec<String>,
    pub preflight_errors: Vec<String>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            meshes: Vec::new(),
            materials: vec![Material::default()],
            textures: Vec::new(),
            objects: Vec::new(),
            lights: Vec::new(),
            camera: Camera::default(),
            camera_from_asset: false,
            view_transform: None,
            exposure_ev: None,
            cycles_sampling: None,
            env: EnvConfig::default(),
            volume: WorldVolume::default(),
            volume_grids: Vec::new(),
            warnings: Vec::new(),
            preflight_errors: Vec::new(),
        }
    }
}

impl Scene {
    pub fn add_material(&mut self, mat: Material) -> u32 {
        let idx = self.materials.len() as u32;
        self.materials.push(mat);
        idx
    }

    pub fn add_texture(&mut self, tex: Texture2D) -> u32 {
        let idx = self.textures.len() as u32;
        self.textures.push(tex);
        idx
    }

    pub fn add_mesh(&mut self, mut mesh: Mesh) -> usize {
        mesh.ensure_normals();
        mesh.ensure_uvs();
        mesh.ensure_tangents();
        mesh.recompute_bounds();
        let idx = self.meshes.len();
        self.meshes.push(std::sync::Arc::new(mesh));
        idx
    }

    pub fn add_object(&mut self, mut obj: SceneObject) -> usize {
        obj.id = (self.objects.len() + 1) as u32;
        let idx = self.objects.len();
        self.objects.push(obj);
        idx
    }

    pub fn hero_bounds(&self, include_hulls: bool, lod_level: u8) -> Aabb {
        let mut b = Aabb::EMPTY;
        for obj in &self.objects {
            if !obj.visible || !obj.is_hero { continue; }
            if obj.is_collision_hull && !include_hulls { continue; }
            if obj.lod_level != lod_level { continue; }
            if let Some(m) = self.meshes.get(obj.mesh_idx) {
                b.grow_aabb(m.bounds.transform(obj.transform));
            }
        }
        if !b.is_valid() {
            for obj in &self.objects {
                if !obj.visible { continue; }
                if obj.is_collision_hull && !include_hulls { continue; }
                if let Some(m) = self.meshes.get(obj.mesh_idx) {
                    b.grow_aabb(m.bounds.transform(obj.transform));
                }
            }
        }
        b
    }

    pub fn object_bounds(&self, obj_idx: usize) -> Aabb {
        let Some(obj) = self.objects.get(obj_idx) else { return Aabb::EMPTY; };
        let Some(m) = self.meshes.get(obj.mesh_idx) else { return Aabb::EMPTY; };
        m.bounds.transform(obj.transform)
    }

    pub fn find_object(&self, name: &str) -> Option<usize> {
        self.objects.iter().position(|o| o.name == name)
    }
}

#[cfg(test)]
mod volume_tests {
    use super::*;

    #[test]
    fn world_volume_optical_depth_and_free_flight_match_quadrature() {
        let vol = WorldVolume {
            density: 0.25,
            color: Vec3::new(0.8, 0.85, 0.9),
            anisotropy: 0.72,
            height_falloff: 0.4,
            height_base: 1.5,
            max_distance: 30.0,
            emission: Vec3::ZERO,
            ..Default::default()
        };
        for &(o, d, t) in &[
            (Vec3::new(0.0, 0.0, 0.5), Vec3::new(0.3, 0.2, 0.6).normalize(), 8.0f32),
            (Vec3::new(0.0, 0.0, 4.0), Vec3::new(0.1, -0.2, -0.8).normalize(), 6.0f32),
            (Vec3::new(0.0, 0.0, 2.5), Vec3::new(1.0, 0.0, 0.0), 5.0f32),
        ] {
            let analytic = vol.optical_depth(o, d, t);
            let n = 4096;
            let dt = t / n as f32;
            let mut quad = 0.0f32;
            for i in 0..n {
                let s = (i as f32 + 0.5) * dt;
                quad += vol.density_at(o.z + d.z * s) * dt;
            }
            assert!(
                (analytic - quad).abs() < 1e-4,
                "optical_depth mismatch: analytic={analytic} quad={quad}"
            );

            for &u in &[0.1f32, 0.35, 0.65] {
                if let Some(tv) = vol.sample_free_flight(o, d, t, u) {
                    let tau_tv = vol.optical_depth(o, d, tv);
                    let expected_tau = -(1.0 - u).ln();
                    assert!(
                        (tau_tv - expected_tau).abs() < 1e-3,
                        "free-flight inverse CDF mismatch at u={u}: tau(tv)={tau_tv} expected={expected_tau}"
                    );
                }
            }
        }

        for &g in &[0.0f32, 0.72, -0.5] {
            let n = 4096;
            let dmu = 2.0 / n as f32;
            let mut sum = 0.0f32;
            for i in 0..n {
                let mu = -1.0 + (i as f32 + 0.5) * dmu;
                sum += WorldVolume::eval_hg(mu, g) * (2.0 * PI) * dmu;
            }
            assert!((sum - 1.0).abs() < 1e-3, "HG integral for g={g} was {sum}");
        }
    }

    #[test]
    fn kmot_ren7_object_visibility_and_light_linking_predicates() {
        let mut obj = SceneObject::new(7, "hero", 0);
        for flag in [
            ray_visibility::CAMERA,
            ray_visibility::DIFFUSE,
            ray_visibility::GLOSSY,
            ray_visibility::TRANSMISSION,
            ray_visibility::VOLUME_SCATTER,
            ray_visibility::SHADOW,
        ] {
            assert!(obj.ray_visible(flag));
        }
        assert!(obj.accepts_light("anything"));
        assert!(!obj.blocks_light("anything"));
        assert!(!obj.holdout && !obj.shadow_catcher_approximate);

        obj.ray_visibility = ray_visibility::DIFFUSE | ray_visibility::SHADOW;
        assert!(!obj.ray_visible(ray_visibility::CAMERA));
        assert!(obj.ray_visible(ray_visibility::DIFFUSE));
        obj.visible = false;
        assert!(!obj.ray_visible(ray_visibility::DIFFUSE), "visible=false overrides flags");

        obj.receiver_lights = Some(vec!["key".to_string(), "rim".to_string()]);
        assert!(obj.accepts_light("key"));
        assert!(!obj.accepts_light("fill"));
        obj.blocker_lights = Some(vec!["sun".to_string()]);
        assert!(obj.blocks_light("sun"));
        assert!(!obj.blocks_light("key"));
    }

    #[test]
    fn kmot_ren6_phase_functions_normalize_and_sample() {
        let integral = |f: &dyn Fn(f32) -> f32| -> f32 {
            let n = 4096;
            let dmu = 2.0 / n as f32;
            let mut sum = 0.0f32;
            for i in 0..n {
                let mu = -1.0 + (i as f32 + 0.5) * dmu;
                sum += f(mu) * (2.0 * PI) * dmu;
            }
            sum
        };
        assert!((integral(&WorldVolume::eval_rayleigh) - 1.0).abs() < 1e-3);
        assert!((WorldVolume::eval_rayleigh(0.5) - WorldVolume::eval_rayleigh(-0.5)).abs() < 1e-7);
        for &mu in &[-0.7f32, -0.2, 0.3, 0.9] {
            assert!((WorldVolume::eval_draine(mu, 0.6, 0.0) - WorldVolume::eval_hg(mu, 0.6)).abs() < 1e-6);
            assert!((WorldVolume::eval_draine(mu, 0.0, 1.0) - WorldVolume::eval_rayleigh(mu)).abs() < 1e-6);
        }
        assert!((integral(&|mu| WorldVolume::eval_draine(mu, 0.4, 0.7)) - 1.0).abs() < 2e-3);
        assert!((integral(&|mu| WorldVolume::eval_fournier_forand(mu, 0.25, 1.33)) - 1.0).abs() < 5e-3);
        let fwd = WorldVolume::eval_fournier_forand(0.9, 0.25, 1.33);
        let back = WorldVolume::eval_fournier_forand(-0.9, 0.25, 1.33);
        assert!(fwd > back, "FF fwd={fwd} back={back}");

        let mut vol = WorldVolume::default();
        vol.anisotropy = 0.65;
        let n = 512;
        let mean: f32 = (0..n).map(|i| vol.sample_phase_cos(i as f32 / n as f32)).sum::<f32>() / n as f32;
        assert!((mean - 0.65).abs() < 0.04, "HG sample mean cos={mean}");
        vol.phase_kind = VolumePhaseKind::Draine;
        vol.draine_alpha = 0.7;
        for i in 0..16 {
            let c = vol.sample_phase_cos(i as f32 / 16.0);
            assert!((-1.0..=1.0).contains(&c) && vol.eval_phase(c) > 0.0);
        }
        vol.phase_kind = VolumePhaseKind::FournierForand;
        for i in 0..16 {
            let c = vol.sample_phase_cos(i as f32 / 16.0);
            assert!(
                (-1.0..=1.0).contains(&c) && vol.eval_phase(c) > 0.0,
                "FF sample i={i} cos={c} eval={}",
                vol.eval_phase(c)
            );
        }
        vol.phase_kind = VolumePhaseKind::Rayleigh;
        let d = vol.sample_phase(Vec3::Z, Vec2::new(0.3, 0.6));
        assert!((d.len() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn kmot_ren4_per_type_bounce_limits_and_transparent_minimum() {
        let s = CyclesSampling {
            max_bounces: 12,
            direct_clamp: 0.0,
            indirect_clamp: 0.0,
            diffuse_bounces: 4,
            glossy_bounces: 2,
            transmission_bounces: 0,
            volume_bounces: 1,
            transparent_max_bounces: 3,
            transparent_min_bounces: 2,
            filter_glossy_threshold: 0.0,
            light_sampling_threshold: 0.0,
            ao_bounces: 0,
            ao_factor: 0.0,
            ao_distance: 0.0,
            ao_additive: false,
        };
        assert!(s.allows(BounceClass::Diffuse, 4));
        assert!(!s.allows(BounceClass::Diffuse, 5));
        assert!(s.allows(BounceClass::Glossy, 2));
        assert!(!s.allows(BounceClass::Glossy, 3));
        assert!(s.allows(BounceClass::Transmission, 10_000));
        assert!(s.allows(BounceClass::Volume, 1));
        assert!(!s.allows(BounceClass::Volume, 2));
        assert!(s.allows(BounceClass::Transparent, 2));
        assert!(s.allows(BounceClass::Transparent, 3));
        assert!(!s.allows(BounceClass::Transparent, 4));
        let s2 = CyclesSampling { transparent_min_bounces: 5, ..s };
        assert!(s2.allows(BounceClass::Transparent, 5));
        assert!(!s2.allows(BounceClass::Transparent, 6));
    }

    #[test]
    fn kmot_ren8_panoramic_directions_stereo_and_inverse_projection() {
        let mut cam = Camera::default();
        cam.pos = Vec3::ZERO;
        cam.target = Vec3::new(0.0, 1.0, 0.0);
        cam.up = Vec3::Z;
        let (_r, _u, f) = cam.basis();

        cam.projection = CameraProjection::Panoramic(PanoramaKind::Equirectangular);
        let centre = cam.panorama_direction(Vec2::new(0.0, 0.0)).expect("equirectangular centre");
        assert!(centre.dot(f) > 0.999, "centre={centre:?} f={f:?}");
        let rim = cam.panorama_direction(Vec2::new(0.5, 0.0)).expect("equirectangular rim");
        assert!(rim.dot(f).abs() < 1e-4 && rim.len() > 0.999, "rim={rim:?}");
        let back = cam.project_point(Vec3::new(0.0, -10.0, 0.0), 1.0).expect("back point projects");
        assert!(back.2 > 9.9 && back.0 > 0.99, "back={back:?}");

        cam.projection = CameraProjection::Panoramic(PanoramaKind::FisheyeEquidistant);
        cam.panorama_fov_deg = 180.0;
        let edge = cam.panorama_direction(Vec2::new(1.0, 0.0)).expect("equidistant edge");
        assert!(edge.dot(f).abs() < 1e-4, "equidistant rim dot f={}", edge.dot(f));
        cam.projection = CameraProjection::Panoramic(PanoramaKind::FisheyeEquisolid);
        let edge2 = cam.panorama_direction(Vec2::new(1.0, 0.0)).expect("equisolid edge");
        assert!(edge2.dot(f).abs() < 1e-3, "equisolid rim dot f={}", edge2.dot(f));
        cam.projection = CameraProjection::Panoramic(PanoramaKind::FisheyePolynomial);
        let mid_poly = cam.panorama_direction(Vec2::new(0.5, 0.0)).expect("polynomial mid");
        cam.projection = CameraProjection::Panoramic(PanoramaKind::FisheyeEquidistant);
        let mid_eq = cam.panorama_direction(Vec2::new(0.5, 0.0)).expect("equidistant mid");
        assert!(mid_poly.dot(mid_eq) > 0.9999);
        cam.projection = CameraProjection::Panoramic(PanoramaKind::Mirrorball);
        let mb = cam.panorama_direction(Vec2::new(1.0, 0.0)).expect("mirrorball rim");
        assert!(mb.dot(f).abs() < 1e-3, "mirrorball rim={mb:?}");
        cam.projection = CameraProjection::Panoramic(PanoramaKind::EquiangularCubemapFace);
        let cc = cam.panorama_direction(Vec2::new(1.0, 1.0)).expect("cubemap corner");
        assert!(cc.dot(f) > 0.3 && cc.dot(f) < 0.6, "cubemap corner dot f={}", cc.dot(f));

        cam.projection = CameraProjection::Panoramic(PanoramaKind::FisheyeEquidistant);
        let orig = cam.panorama_direction(Vec2::new(0.3, -0.4)).expect("equidistant orig");
        let p = cam.pos + orig * 7.0;
        let (u, v, _d) = cam.project_point(p, 1.0).expect("project point");
        let back_dir = cam
            .panorama_direction(Vec2::new(2.0 * u - 1.0, 1.0 - 2.0 * v))
            .expect("roundtrip direction");
        assert!(back_dir.dot(orig) > 0.9999, "roundtrip dot={}", back_dir.dot(orig));

        cam.projection = CameraProjection::Perspective;
        cam.focus_distance = 4.0;
        let (l, r) = cam.stereo_pair(StereoMode::Parallel, 0.12);
        assert!(((l.pos - cam.pos).len() - 0.06).abs() < 1e-6, "left eye offset={}", (l.pos - cam.pos).len());
        assert!(((r.pos - cam.pos).len() - 0.06).abs() < 1e-6, "right eye offset={}", (r.pos - cam.pos).len());
        assert!((l.target - r.target).len() > 0.1, "parallel targets stay offset");
        let (lt, rt) = cam.stereo_pair(StereoMode::ToeIn, 0.12);
        assert!((lt.target - rt.target).len() < 1e-6, "toe-in targets converge");
        let (_r2, _u2, f2) = cam.basis();
        let focus_pt = cam.pos + f2 * 4.0;
        assert!((lt.target - focus_pt).len() < 1e-5);
    }
}
