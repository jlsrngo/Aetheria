
use render_cpu::cpu::encode::{decode_png_rgba, encode_png_rgba};
use render_cpu::cpu::fixtures::{make_box, make_sphere};
use render_cpu::cpu::render_scene;
use render_cpu::ir::{
    DenoiseMode, EnvPreset, Light, Mat4, Material, OpenPbrParams, RenderConfig, RenderEngineKind,
    Scene, SceneObject, ToneMapper, Vec3,
};
use std::path::PathBuf;

const WIDTH: u32 = 128;
const HEIGHT: u32 = 128;
const SPP: u32 = 64;
const MAX_BOUNCES: u32 = 4;

fn golden_dir() -> PathBuf {
    std::env::var_os("AETHERIA_BLENDER_RENDERING_GOLDEN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir()
                .join("aetheria")
                .join("blender_rendering_golden")
        })
}

fn actual_dir() -> PathBuf {
    let dir = std::env::temp_dir()
        .join("aetheria")
        .join("blender_rendering_actual");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgba_to_lab(px: &[u8]) -> [f64; 3] {
    let a = px[3] as f64 / 255.0;
    let r = srgb_to_linear((px[0] as f64 / 255.0) * a);
    let g = srgb_to_linear((px[1] as f64 / 255.0) * a);
    let b = srgb_to_linear((px[2] as f64 / 255.0) * a);

    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;

    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn ciede2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let (l1, a1, b1) = (lab1[0], lab1[1], lab1[2]);
    let (l2, a2, b2) = (lab2[0], lab2[1], lab2[2]);
    let avg_l = 0.5 * (l1 + l2);
    let c1 = (a1 * a1 + b1 * b1).sqrt();
    let c2 = (a2 * a2 + b2 * b2).sqrt();
    let avg_c = 0.5 * (c1 + c2);
    let avg_c7 = avg_c.powi(7);
    let g = 0.5 * (1.0 - (avg_c7 / (avg_c7 + 25.0_f64.powi(7))).sqrt());
    let a1p = a1 * (1.0 + g);
    let a2p = a2 * (1.0 + g);
    let c1p = (a1p * a1p + b1 * b1).sqrt();
    let c2p = (a2p * a2p + b2 * b2).sqrt();
    let avg_cp = 0.5 * (c1p + c2p);

    let hp = |ap: f64, b: f64| -> f64 {
        if ap.abs() < 1e-12 && b.abs() < 1e-12 {
            0.0
        } else {
            let mut h = b.atan2(ap).to_degrees();
            if h < 0.0 {
                h += 360.0;
            }
            h
        }
    };
    let h1p = hp(a1p, b1);
    let h2p = hp(a2p, b2);

    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp_deg = if c1p * c2p < 1e-12 {
        0.0
    } else {
        let diff = h2p - h1p;
        if diff.abs() <= 180.0 {
            diff
        } else if diff > 180.0 {
            diff - 360.0
        } else {
            diff + 360.0
        }
    };
    let dhp = 2.0 * (c1p * c2p).sqrt() * (dhp_deg * 0.5).to_radians().sin();

    let avg_hp = if c1p * c2p < 1e-12 {
        h1p + h2p
    } else if (h1p - h2p).abs() > 180.0 {
        0.5 * (h1p + h2p + if h1p + h2p < 360.0 { 360.0 } else { -360.0 })
    } else {
        0.5 * (h1p + h2p)
    };

    let t = 1.0 - 0.17 * (avg_hp - 30.0).to_radians().cos()
        + 0.24 * (2.0 * avg_hp).to_radians().cos()
        + 0.32 * (3.0 * avg_hp + 6.0).to_radians().cos()
        - 0.20 * (4.0 * avg_hp - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((avg_hp - 275.0) / 25.0).powi(2)).exp();
    let avg_cp7 = avg_cp.powi(7);
    let rc = 2.0 * (avg_cp7 / (avg_cp7 + 25.0_f64.powi(7))).sqrt();
    let l50_sq = (avg_l - 50.0).powi(2);
    let sl = 1.0 + (0.015 * l50_sq) / (20.0 + l50_sq).sqrt();
    let sc = 1.0 + 0.045 * avg_cp;
    let sh = 1.0 + 0.015 * avg_cp * t;
    let rt = -(2.0 * d_theta).to_radians().sin() * rc;

    let dl = dlp / sl;
    let dc = dcp / sc;
    let dh = dhp / sh;
    (dl * dl + dc * dc + dh * dh + rt * dc * dh).sqrt()
}

fn luminance(px: &[u8]) -> f64 {
    let a = px[3] as f64 / 255.0;
    (0.2126 * (px[0] as f64 / 255.0)
        + 0.7152 * (px[1] as f64 / 255.0)
        + 0.0722 * (px[2] as f64 / 255.0))
        * a
}

fn ssim_rgba(a: &[u8], b: &[u8], width: u32, height: u32) -> f64 {
    let w = width as usize;
    let h = height as usize;
    let la: Vec<f64> = a.chunks_exact(4).map(luminance).collect();
    let lb: Vec<f64> = b.chunks_exact(4).map(luminance).collect();
    let kw = w.min(8);
    let kh = h.min(8);
    let sigma = 1.5_f64;
    let cx = (kw as f64 - 1.0) * 0.5;
    let cy = (kh as f64 - 1.0) * 0.5;
    let mut kernel = vec![0.0_f64; kw * kh];
    let mut ksum = 0.0_f64;
    for dy in 0..kh {
        for dx in 0..kw {
            let rx = dx as f64 - cx;
            let ry = dy as f64 - cy;
            let wt = (-(rx * rx + ry * ry) / (2.0 * sigma * sigma)).exp();
            kernel[dy * kw + dx] = wt;
            ksum += wt;
        }
    }
    for wt in &mut kernel {
        *wt /= ksum;
    }
    let c1 = 0.01_f64.powi(2);
    let c2 = 0.03_f64.powi(2);
    let mut ssim_sum = 0.0_f64;
    let mut count = 0usize;
    for y in 0..=(h - kh) {
        for x in 0..=(w - kw) {
            let (mut mu_a, mut mu_b) = (0.0, 0.0);
            for dy in 0..kh {
                for dx in 0..kw {
                    let wt = kernel[dy * kw + dx];
                    let idx = (y + dy) * w + (x + dx);
                    mu_a += wt * la[idx];
                    mu_b += wt * lb[idx];
                }
            }
            let (mut va, mut vb, mut cov) = (0.0, 0.0, 0.0);
            for dy in 0..kh {
                for dx in 0..kw {
                    let wt = kernel[dy * kw + dx];
                    let idx = (y + dy) * w + (x + dx);
                    let da = la[idx] - mu_a;
                    let db = lb[idx] - mu_b;
                    va += wt * da * da;
                    vb += wt * db * db;
                    cov += wt * da * db;
                }
            }
            let num = (2.0 * mu_a * mu_b + c1) * (2.0 * cov + c2);
            let den = (mu_a * mu_a + mu_b * mu_b + c1) * (va + vb + c2);
            ssim_sum += num / den;
            count += 1;
        }
    }
    if count == 0 {
        1.0
    } else {
        ssim_sum / count as f64
    }
}

fn diffuse_mat(name: &str, rgb: [f32; 3]) -> Material {
    let mut pbr = OpenPbrParams::default();
    pbr.base_color = rgb;
    pbr.base_weight = 1.0;
    pbr.base_metalness = 0.0;
    pbr.specular_weight = 0.0;
    pbr.specular_roughness = 1.0;
    pbr.emission_luminance = 0.0;
    pbr.recompute_flags();
    Material {
        name: name.into(),
        pbr,
        textures: Default::default(),
        svm: Vec::new(),
        svm_consts: Vec::new(),
    }
}

fn emissive_mat(name: &str, rgb: [f32; 3], strength: f32) -> Material {
    let mut pbr = OpenPbrParams::default();
    pbr.base_color = [0.0, 0.0, 0.0];
    pbr.base_weight = 0.0;
    pbr.specular_weight = 0.0;
    pbr.emission_color = rgb;
    pbr.emission_luminance = strength;
    pbr.recompute_flags();
    Material {
        name: name.into(),
        pbr,
        textures: Default::default(),
        svm: Vec::new(),
        svm_consts: Vec::new(),
    }
}

fn set_cam(scene: &mut Scene, pos: Vec3, target: Vec3, lens_mm: f32, sensor_w: f32) {
    scene.camera.pos = pos;
    scene.camera.target = target;
    scene.camera.up = Vec3::Z;
    scene.camera.focal_length_mm = lens_mm;
    scene.camera.sensor_width_mm = sensor_w;
    scene.camera.fov_y_deg = (2.0 * ((sensor_w * 0.5) / lens_mm).atan()).to_degrees();
}

fn base_cfg() -> RenderConfig {
    let mut cfg = RenderConfig::default();
    cfg.width = WIDTH;
    cfg.height = HEIGHT;
    cfg.engine = RenderEngineKind::Path;
    cfg.spp = SPP;
    cfg.max_bounces = MAX_BOUNCES;
    cfg.adaptive_threshold = 0.0;
    cfg.denoise = DenoiseMode::Off;
    cfg.tonemap = ToneMapper::Standard;
    cfg.exposure_ev = 0.0;
    cfg.auto_exposure = false;
    cfg.bloom_strength = 0.0;
    cfg.indirect_clamp = 0.0;
    cfg.filter_glossy = false;
    cfg.seed = 42;
    cfg
}

fn compare_scene(id: &str, scene: &Scene) -> (f64, f64, f64, f64, f64) {
    let cfg = base_cfg();
    let out = render_scene(scene, &cfg);
    let actual_path = actual_dir().join(format!("{id}.actual.png"));
    let _ = std::fs::write(&actual_path, encode_png_rgba(WIDTH, HEIGHT, &out.rgba8));

    let golden_path = golden_dir().join(format!("{id}.blender.png"));
    let golden_bytes = std::fs::read(&golden_path).unwrap_or_else(|e| {
        panic!(
            "missing Blender Cycles golden PNG at {} ({e}); run scripts/generate-blender-rendering-golden.py",
            golden_path.display()
        )
    });
    let (gw, gh, golden_rgba) = decode_png_rgba(&golden_bytes).expect("decode golden png");
    assert_eq!((gw, gh), (WIDTH, HEIGHT), "{id} resolution mismatch");

    let npix = (WIDTH * HEIGHT) as usize;
    let mut mse = 0.0_f64;
    let mut des = Vec::with_capacity(npix);
    for i in 0..npix {
        let a = &out.rgba8[i * 4..i * 4 + 4];
        let b = &golden_rgba[i * 4..i * 4 + 4];
        for c in 0..3 {
            let d = (a[c] as f64 - b[c] as f64) / 255.0;
            mse += d * d;
        }
        des.push(ciede2000(rgba_to_lab(a), rgba_to_lab(b)));
    }
    let rmse = (mse / (npix * 3) as f64).sqrt();
    let ssim = ssim_rgba(&out.rgba8, &golden_rgba, WIDTH, HEIGHT);
    des.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let mean_de = des.iter().sum::<f64>() / npix as f64;
    let p95_de = des[((npix as f64 * 0.95) as usize).min(npix - 1)];
    let max_de = *des.last().unwrap();
    let mean_lum_a = out.rgba8.chunks_exact(4).map(luminance).sum::<f64>() / npix as f64;
    let mean_lum_b = golden_rgba.chunks_exact(4).map(luminance).sum::<f64>() / npix as f64;
    println!(
        "[rendering_parity:{id}] RMSE={rmse:.5} SSIM={ssim:.5} mean_dE={mean_de:.3} p95_dE={p95_de:.3} max_dE={max_de:.3} | mean_lum ours={mean_lum_a:.4} blender={mean_lum_b:.4}"
    );
    (rmse, ssim, mean_de, p95_de, max_de)
}

#[test]
fn rendering_non_ignored_path_sanity() {
    let mut scene = Scene::default();
    scene.env.preset = EnvPreset::Solid(Vec3::new(0.1, 0.1, 0.1));
    let m = scene.add_mesh(make_box("floor", 4.0, 4.0, 0.02));
    let mut obj = SceneObject::new(0, "floor", m);
    obj.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.0, -0.01)));
    let fm = scene.add_material(diffuse_mat("floor_m", [0.6, 0.6, 0.6]));
    obj.material_override = Some(fm);
    scene.add_object(obj);
    set_cam(&mut scene, Vec3::new(0.0, -3.0, 1.5), Vec3::ZERO, 35.0, 36.0);
    let mut cfg = base_cfg();
    cfg.width = 32;
    cfg.height = 32;
    cfg.spp = 2;
    let out = render_scene(&scene, &cfg);
    assert_eq!(out.rgba8.len(), 32 * 32 * 4);
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_RENDERING_GOLDEN_DIR from Blender 5.3.1 Cycles CPU"]
fn blender_cycles_pixel_parity_suite() {
    {
        let mut s = Scene::default();
        s.env.preset = EnvPreset::Solid(Vec3::ZERO);
        set_cam(&mut s, Vec3::new(0.0, -3.8, 1.5), Vec3::new(0.15, 0.0, 0.5), 35.0, 36.0);

        let fm = s.add_mesh(make_box("floor", 12.0, 12.0, 0.02));
        let mut f = SceneObject::new(0, "floor", fm);
        f.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.0, -0.01)));
        f.material_override = Some(s.add_material(diffuse_mat("floor_m", [0.6, 0.6, 0.6])));
        s.add_object(f);

        let sm = s.add_mesh(make_sphere("hero_sphere", 0.5, 32, 16));
        let mut sph = SceneObject::new(1, "hero_sphere", sm);
        sph.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.0, 0.5)));
        sph.material_override = Some(s.add_material(diffuse_mat("terra", [0.75, 0.25, 0.15])));
        s.add_object(sph);

        let em = s.add_mesh(make_sphere("emit_sphere", 0.25, 32, 16));
        let mut es = SceneObject::new(2, "emit_sphere", em);
        es.set_transform(Mat4::from_translation(Vec3::new(1.1, 0.2, 0.35)));
        es.material_override = Some(s.add_material(emissive_mat("emit", [1.0, 0.85, 0.6], 4.0)));
        s.add_object(es);

        s.lights.push(Light::point("key_pt", Vec3::new(-1.6, -1.8, 2.5), Vec3::ONE, 120.0, 0.0));
        let (rmse, ssim, mean_de, _, _) = compare_scene("01_emissive_and_diffuse_point", &s);
        assert!(ssim > 0.96 && rmse < 0.025 && mean_de < 1.5, "01 delta: rmse={rmse} ssim={ssim} mean_de={mean_de}");
    }

    {
        let mut s = Scene::default();
        s.env.preset = EnvPreset::Solid(Vec3::new(0.08, 0.10, 0.14));
        set_cam(&mut s, Vec3::new(0.0, -4.4, 1.8), Vec3::new(0.0, 0.0, 0.45), 35.0, 36.0);

        let fm = s.add_mesh(make_box("floor", 14.0, 14.0, 0.02));
        let mut f = SceneObject::new(0, "floor", fm);
        f.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.0, -0.01)));
        f.material_override = Some(s.add_material(diffuse_mat("floor_m", [0.55, 0.55, 0.58])));
        s.add_object(f);

        let brm = s.add_mesh(make_box("box_r", 0.7, 0.7, 0.8));
        let mut br = SceneObject::new(1, "box_r", brm);
        br.set_transform(Mat4::from_translation(Vec3::new(-1.1, 0.0, 0.4)));
        br.material_override = Some(s.add_material(diffuse_mat("red_m", [0.80, 0.15, 0.15])));
        s.add_object(br);

        let sgm = s.add_mesh(make_sphere("sph_g", 0.45, 32, 16));
        let mut sg = SceneObject::new(2, "sph_g", sgm);
        sg.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.0, 0.45)));
        sg.material_override = Some(s.add_material(diffuse_mat("green_m", [0.15, 0.70, 0.25])));
        s.add_object(sg);

        let bbm = s.add_mesh(make_box("box_b", 0.7, 0.7, 0.8));
        let mut bb = SceneObject::new(3, "box_b", bbm);
        bb.set_transform(Mat4::from_translation(Vec3::new(1.1, 0.0, 0.4)));
        bb.material_override = Some(s.add_material(diffuse_mat("blue_m", [0.18, 0.32, 0.82])));
        s.add_object(bb);

        s.lights.push(Light::sun(
            "sun",
            Vec3::new(-0.45, -0.55, 0.7).normalize(),
            Vec3::new(1.0, 0.98, 0.94),
            3.0,
            1.0,
        ));
        let (rmse, ssim, mean_de, _, _) = compare_scene("02_sun_and_three_materials", &s);
        assert!(ssim > 0.98 && rmse < 0.015 && mean_de < 1.5, "02 delta: rmse={rmse} ssim={ssim} mean_de={mean_de}");
    }

    {
        let mut s = Scene::default();
        s.env.preset = EnvPreset::Solid(Vec3::ZERO);
        set_cam(&mut s, Vec3::new(0.0, -3.6, 1.15), Vec3::new(0.0, 0.4, 0.85), 32.0, 36.0);

        let fm = s.add_mesh(make_box("floor", 3.2, 4.0, 0.02));
        let mut f = SceneObject::new(0, "floor", fm);
        f.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.0, -0.01)));
        f.material_override = Some(s.add_material(diffuse_mat("floor_m", [0.65, 0.65, 0.65])));
        s.add_object(f);

        let bwm = s.add_mesh(make_box("back", 3.2, 0.02, 2.8));
        let mut bw = SceneObject::new(1, "back", bwm);
        bw.set_transform(Mat4::from_translation(Vec3::new(0.0, 2.01, 1.4)));
        bw.material_override = Some(s.add_material(diffuse_mat("white_m", [0.75, 0.75, 0.75])));
        s.add_object(bw);

        let lwm = s.add_mesh(make_box("left", 0.02, 4.0, 2.8));
        let mut lw = SceneObject::new(2, "left", lwm);
        lw.set_transform(Mat4::from_translation(Vec3::new(-1.61, 0.0, 1.4)));
        lw.material_override = Some(s.add_material(diffuse_mat("left_m", [0.75, 0.12, 0.12])));
        s.add_object(lw);

        let rwm = s.add_mesh(make_box("right", 0.02, 4.0, 2.8));
        let mut rw = SceneObject::new(3, "right", rwm);
        rw.set_transform(Mat4::from_translation(Vec3::new(1.61, 0.0, 1.4)));
        rw.material_override = Some(s.add_material(diffuse_mat("right_m", [0.12, 0.70, 0.18])));
        s.add_object(rw);

        let cm = s.add_mesh(make_box("center_cube", 0.7, 0.7, 0.7));
        let mut c = SceneObject::new(4, "center_cube", cm);
        c.set_transform(Mat4::from_translation(Vec3::new(0.0, 0.3, 0.35)));
        c.material_override = Some(s.add_material(diffuse_mat("cube_m", [0.78, 0.78, 0.78])));
        s.add_object(c);

        s.lights.push(Light::point("warm_key", Vec3::new(-0.8, -0.7, 2.1), Vec3::new(1.0, 0.88, 0.72), 90.0, 0.0));
        s.lights.push(Light::point("cool_fill", Vec3::new(0.9, -1.0, 1.6), Vec3::new(0.70, 0.82, 1.0), 40.0, 0.0));
        let (rmse, ssim, mean_de, _, _) = compare_scene("03_two_point_lights_cornell", &s);
        assert!(ssim > 0.84 && rmse < 0.035 && mean_de < 3.5, "03 delta: rmse={rmse} ssim={ssim} mean_de={mean_de}");
    }
}
