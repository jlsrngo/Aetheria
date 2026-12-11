use crate::bvh::TriBvh;
use crate::math::Vec3;
use crate::mesh::generate_scan_fixture;
use crate::repair::weld;

#[test]
fn simd_ao_policy_matches_scalar_bit_exact() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..256 {
        let mut xq = [0i8; 16];
        for slot in &mut xq {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *slot = ((seed >> 56) as i8).clamp(-127, 127);
        }
        let simd = crate::ao_policy::predict_sdf_ao_quantized(&xq);
        let scalar = crate::ao_policy::predict_sdf_ao_scalar(&xq);
        assert!(
            (simd - scalar).abs() < 1e-12,
            "SIMD AO mismatch vs scalar: simd={simd} scalar={scalar} xq={xq:?}"
        );
    }
}

#[test]
fn bvh4_simd_ray_and_closest_point_match_bruteforce_including_far_origin() {
    let mut m = generate_scan_fixture("statue", 7, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    let shift = Vec3::new(50_000.0, -30_000.0, 12_000.0);
    for v in &mut m.verts {
        *v = *v + shift;
    }
    let bvh = TriBvh::build(&m);
    let bb = m.aabb();
    let center = (bb.min + bb.max) * 0.5;
    let sz = bb.size();

    // 1) Closest-point check vs brute force
    for i in 0..24 {
        let a = i as f64 * 0.43;
        let p = center
            + Vec3::new(
                a.cos() * sz.x * 0.7,
                a.sin() * sz.y * 0.7,
                (a * 1.7).sin() * sz.z * 0.6,
            );
        let (_, _, _, _, bvh_d2) = bvh.closest_point_bary(p).expect("bvh4 closest point");
        let mut bf_d2 = f64::INFINITY;
        for &t in &m.tris {
            let (q, _, _, _) =
                crate::bvh::closest_pt_on_tri(p, m.verts[t[0]], m.verts[t[1]], m.verts[t[2]]);
            bf_d2 = bf_d2.min((q - p).len_sq());
        }
        assert!(
            (bvh_d2 - bf_d2).abs() < 1e-7 * (1.0 + bf_d2),
            "BVH4 closest_point mismatch at far origin: bvh={bvh_d2} bf={bf_d2}"
        );
    }

    // 2) Raycast & any_hit consistency on rays piercing the shifted mesh
    let mut hits = 0usize;
    for i in 0..32 {
        let a = i as f64 * 0.37;
        let orig = center
            + Vec3::new(
                a.cos() * sz.x * 1.5,
                a.sin() * sz.y * 1.5,
                (a * 0.9).sin() * sz.z * 0.3,
            );
        let dir = (center - orig).norm();
        let rh = bvh.ray_hit_bary(orig, dir, 1e-4, 100.0);
        let ah = bvh.any_hit(orig, dir, 1e-4, 100.0);
        assert_eq!(rh.is_some(), ah, "any_hit and ray_hit_bary must agree");
        if let Some((t, _, _, bary)) = rh {
            hits += 1;
            let bsum = bary[0] + bary[1] + bary[2];
            assert!((bsum - 1.0).abs() < 1e-5, "barycentrics sum={bsum}");
            assert!(t > 0.0 && t < 100.0);
        }
    }
    assert!(
        hits >= 20,
        "expected most center-aimed rays to hit shifted statue, got {hits}"
    );
}

#[cfg(all(feature = "gpu", target_os = "macos"))]
#[test]
fn metal_gpu_fast_sdf_and_raytrace_ao_match_cpu() {
    assert!(
        crate::gpu::gpu_available(),
        "Apple Metal GPU must be available on macOS with --features gpu"
    );
    let dev = crate::gpu::gpu_device_name().unwrap_or_default();
    assert!(!dev.is_empty(), "Metal device name should be non-empty");

    let mut m = generate_scan_fixture("statue", 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.6), true, true);
    unwrap_and_pack_uvs(&mut m, 45.0, 0.01);

    let cpu_sdf = crate::bake::bake_pbr_maps_with_options(
        &m,
        &m,
        256,
        16,
        crate::bake::AoMode::FastSdf,
        false,
    )
    .unwrap();
    let gpu_sdf = crate::bake::bake_pbr_maps_with_options(
        &m,
        &m,
        256,
        16,
        crate::bake::AoMode::FastSdf,
        true,
    )
    .unwrap();
    assert!(
        (cpu_sdf.mean_ao - gpu_sdf.mean_ao).abs() < 0.015,
        "Metal FastSdf AO mismatch: cpu={:.4} vs gpu={:.4} on {dev}",
        cpu_sdf.mean_ao,
        gpu_sdf.mean_ao
    );

    let cpu_rt = crate::bake::bake_pbr_maps_with_options(
        &m,
        &m,
        256,
        32,
        crate::bake::AoMode::Raytrace,
        false,
    )
    .unwrap();
    let gpu_rt = crate::bake::bake_pbr_maps_with_options(
        &m,
        &m,
        256,
        32,
        crate::bake::AoMode::Raytrace,
        true,
    )
    .unwrap();
    assert!(
        (cpu_rt.mean_ao - gpu_rt.mean_ao).abs() < 0.015,
        "Metal Raytrace AO mismatch: cpu={:.4} vs gpu={:.4} on {dev}",
        cpu_rt.mean_ao,
        gpu_rt.mean_ao
    );
}
