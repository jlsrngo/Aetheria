use geometry::core::enhanced::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::primitives::make_sphere;
use geometry::core::uv::unwrap_lscm_with_policy;
use geometry::core::uv_policy::UvPolicy;
use material::{
    bake_anchored_visage_on_mesh, linear_to_srgb, BakeParams, FacialSurfaceParams,
};

fn build_scaled_head(rx: f64, ry: f64, rz: f64, cz: f64) -> PolyMesh {
    let mut head = make_sphere(1.0, 28, 20, 1);
    for v in &mut head.verts {
        v.x *= rx;
        v.y *= ry;
        v.z = v.z * rz + cz;
    }
    unwrap_lscm_with_policy(&mut head, 45.0, 0.015, UvPolicy::baseline())
        .expect("lscm unwrap head");
    head
}

fn srgb_sample(tex: &material::TextureRgba, uv: [f32; 2]) -> [f32; 3] {
    let x = ((uv[0].clamp(0.0, 1.0) * tex.width as f32 - 0.5).round() as isize)
        .clamp(0, tex.width as isize - 1) as u32;
    let y = ((uv[1].clamp(0.0, 1.0) * tex.height as f32 - 0.5).round() as isize)
        .clamp(0, tex.height as isize - 1) as u32;
    let idx = ((y * tex.width + x) * 4) as usize;
    [
        tex.pixels[idx] as f32 / 255.0,
        tex.pixels[idx + 1] as f32 / 255.0,
        tex.pixels[idx + 2] as f32 / 255.0,
    ]
}

fn verify_head_landmarks(name: &str, rx: f64, ry: f64, rz: f64, cz: f64) {
    let head = build_scaled_head(rx, ry, rz, cz);
    let head_height = (2.0 * rz) as f32;
    let scale = [(2.0 * rx * 0.42) as f32, (2.0 * rz * 0.45) as f32];
    let anchor_point = [0.0, -ry as f32, cz as f32];
    let base_lin = [0.98, 0.87, 0.80];

    let fparams = FacialSurfaceParams {
        base_color: Some(base_lin),
        iris_color: Some([0.16, 0.45, 0.85]),
        brow_color: Some([0.18, 0.14, 0.16]),
        blush_strength: Some(0.0), // isolate structural landmarks cleanly
        anchor_point: Some(anchor_point),
        anchor_up: Some([0.0, 0.0, 1.0]),
        anchor_normal: Some([0.0, -1.0, 0.0]),
        anchor_scale: Some(scale),
        ..FacialSurfaceParams::default()
    };
    let signals = compute_surface_signals(&head, Vec3::Z, &SurfaceSignalBudget::default());
    let bparams = BakeParams {
        texels_per_meter: 1024.0,
        min_res: 256,
        max_res: 512,
        padding: 8,
        normal_strength: 1.0,
    };
    let maps = bake_anchored_visage_on_mesh(name, &head, &signals, &fparams, &bparams)
        .expect("bake anchored visage");

    let base_srgb = [
        linear_to_srgb(base_lin[0]),
        linear_to_srgb(base_lin[1]),
        linear_to_srgb(base_lin[2]),
    ];

    // Sample front-facing mesh triangles densely in 3D + UV and measure pigment centroids
    let mut sum_w = [0.0f32; 4]; // left eye, right eye, nose, mouth
    let mut sum_p = [[0.0f32; 3]; 4];

    for face in &head.faces {
        if face.verts.len() < 3 || face.uvs.len() != face.verts.len() {
            continue;
        }
        for i in 1..(face.verts.len() - 1) {
            let p0 = head.verts[face.verts[0]];
            let p1 = head.verts[face.verts[i]];
            let p2 = head.verts[face.verts[i + 1]];
            let tri_n = (p1 - p0).cross(p2 - p0).normalized();
            if tri_n.y > -0.35 {
                continue;
            }
            let uv0 = face.uvs[0];
            let uv1 = face.uvs[i];
            let uv2 = face.uvs[i + 1];

            for a in 0..=4 {
                for b in 0..=(4 - a) {
                    let b0 = a as f32 / 4.0;
                    let b1 = b as f32 / 4.0;
                    let b2 = 1.0 - b0 - b1;
                    let p = p0 * b0 as f64 + p1 * b1 as f64 + p2 * b2 as f64;
                    let uv = [
                        uv0[0] * b0 + uv1[0] * b1 + uv2[0] * b2,
                        uv0[1] * b0 + uv1[1] * b1 + uv2[1] * b2,
                    ];
                    let c = srgb_sample(&maps.albedo, uv);
                    let delta = ((c[0] - base_srgb[0]).powi(2)
                        + (c[1] - base_srgb[1]).powi(2)
                        + (c[2] - base_srgb[2]).powi(2))
                    .sqrt();
                    if delta < 0.08 {
                        continue;
                    }
                    // Normalized local coords: lx = -x/sx, ly = -(z - cz)/sy
                    let lx = -(p.x as f32) / scale[0];
                    let ly = -((p.z as f32) - cz as f32) / scale[1];

                    let iris_chroma = (c[2] - c[0]).max(0.0);
                    let bucket = if lx < -0.18 && ly > -0.18 && ly < 0.12 && iris_chroma > 0.06 {
                        Some((0, iris_chroma)) // left iris
                    } else if lx > 0.18 && ly > -0.18 && ly < 0.12 && iris_chroma > 0.06 {
                        Some((1, iris_chroma)) // right iris
                    } else if lx.abs() < 0.08 && ly > 0.04 && ly < 0.25 {
                        Some((2, delta)) // nose
                    } else if lx.abs() < 0.18 && ly > 0.30 && ly < 0.50 {
                        Some((3, delta)) // mouth
                    } else {
                        None
                    };

                    if let Some((bi, signal)) = bucket {
                        let w = signal * signal;
                        sum_w[bi] += w;
                        sum_p[bi][0] += (p.x as f32) * w;
                        sum_p[bi][2] += (p.z as f32) * w;
                    }
                }
            }
        }
    }

    // Expected 3D XZ landmark targets projected via right=[-1,0,0], up=[0,0,1]
    let targets = [
        ("eye_l", [0.38 * scale[0], cz as f32 + 0.025 * scale[1]]),
        ("eye_r", [-0.38 * scale[0], cz as f32 + 0.025 * scale[1]]),
        ("nose", [-0.007 * scale[0], cz as f32 - 0.14 * scale[1]]),
        ("mouth", [0.0, cz as f32 - 0.39 * scale[1]]),
    ];

    for (bi, (label, [tx, tz])) in targets.iter().enumerate() {
        assert!(
            sum_w[bi] > 1e-4,
            "{name}: missing baked pigment for landmark {label}"
        );
        let mx = sum_p[bi][0] / sum_w[bi];
        let mz = sum_p[bi][2] / sum_w[bi];
        let err_frac = ((mx - tx).hypot(mz - tz)) / head_height;
        assert!(
            err_frac <= 0.02,
            "{name} landmark {label}: error {:.2}% exceeds 2.0% of head height (measured=({mx:.4},{mz:.4}), target=({tx:.4},{tz:.4}))",
            err_frac * 100.0
        );
    }
}

#[test]
fn d9_anchored_visage_landmarks_accurate_within_2pct_on_two_head_shapes() {
    verify_head_landmarks("tall_anime_head", 0.11, 0.11, 0.14, 1.50);
    verify_head_landmarks("wide_chibi_head", 0.16, 0.14, 0.11, 1.08);
}
