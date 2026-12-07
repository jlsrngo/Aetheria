use aetheria_render::{
    emit_gltf_actor, encode_rgba_png, ensure_shared_meshes, mesh, BoneId, Camera3D, DrawKind,
    FaceState, LoadedGltfModel, RigFilmSpec, RigProportions, RigRenderer, RigScene, SkeletonPose,
    Viseme, WorldSkeleton,
};
use glam::{Mat4, Quat, Vec3};

fn build_test_anime_glb_bytes() -> Vec<u8> {
    let sphere = mesh::uv_sphere(0.32, 12, 16);
    let vcount = sphere.vertices.len();
    let mut bin = Vec::<u8>::new();
    let mut push_aligned = |bytes: &[u8]| -> (usize, usize) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(bytes);
        (off, bytes.len())
    };

    let mut pos_bytes = Vec::with_capacity(vcount * 12);
    let mut norm_bytes = Vec::with_capacity(vcount * 12);
    let mut uv_bytes = Vec::with_capacity(vcount * 8);
    let mut joint_bytes = Vec::with_capacity(vcount * 8);
    let mut weight_bytes = Vec::with_capacity(vcount * 16);
    let mut morph_bytes = Vec::with_capacity(vcount * 12);
    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];

    for v in &sphere.vertices {
        let p = [v.pos[0], v.pos[1] + 0.32, v.pos[2]];
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
            pos_bytes.extend_from_slice(&p[k].to_le_bytes());
            norm_bytes.extend_from_slice(&v.normal[k].to_le_bytes());
        }
        uv_bytes.extend_from_slice(&v.uv[0].to_le_bytes());
        uv_bytes.extend_from_slice(&v.uv[1].to_le_bytes());
        let w_head = ((p[1] - 0.16) / 0.32).clamp(0.0, 1.0);
        let w_hips = 1.0 - w_head;
        for j in [0u16, 1u16, 0u16, 0u16] {
            joint_bytes.extend_from_slice(&j.to_le_bytes());
        }
        for w in [w_hips, w_head, 0.0f32, 0.0f32] {
            weight_bytes.extend_from_slice(&w.to_le_bytes());
        }
        let dy = if p[2] > 0.15 && p[1] < 0.30 {
            -0.05f32
        } else {
            0.0
        };
        for d in [0.0f32, dy, 0.0f32] {
            morph_bytes.extend_from_slice(&d.to_le_bytes());
        }
    }
    let mut idx_bytes = Vec::with_capacity(sphere.indices.len() * 4);
    for &idx in &sphere.indices {
        idx_bytes.extend_from_slice(&idx.to_le_bytes());
    }

    // Proper inverse bind matrices: joint 0 at origin, joint 1 (Head) at y = 0.32
    let ibms = [
        Mat4::IDENTITY,
        Mat4::from_translation(Vec3::new(0.0, -0.32, 0.0)),
    ];
    let mut ibm_bytes = Vec::with_capacity(128);
    for m in ibms {
        for col in m.to_cols_array_2d() {
            for f in col {
                ibm_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    // 16x16 painted anime-palette PNG texture (teal cloak, warm skin, crimson scarf)
    let mut img_rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let i = (y * 16 + x) * 4;
            let (r, g, b) = if y < 5 {
                (44, 146, 162)
            } else if y < 11 {
                (246, 214, 188)
            } else {
                (206, 44, 48)
            };
            img_rgba[i..i + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    let png_bytes = encode_rgba_png(16, 16, img_rgba).expect("encode test png");

    let mut time_bytes = Vec::new();
    for t in [0.0f32, 1.0f32] {
        time_bytes.extend_from_slice(&t.to_le_bytes());
    }
    let mut rot_bytes = Vec::new();
    for q in [Quat::IDENTITY, Quat::from_rotation_z(0.35)] {
        for f in [q.x, q.y, q.z, q.w] {
            rot_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }

    let (bv_pos, l_pos) = push_aligned(&pos_bytes);
    let (bv_norm, l_norm) = push_aligned(&norm_bytes);
    let (bv_uv, l_uv) = push_aligned(&uv_bytes);
    let (bv_jnt, l_jnt) = push_aligned(&joint_bytes);
    let (bv_wgt, l_wgt) = push_aligned(&weight_bytes);
    let (bv_morph, l_morph) = push_aligned(&morph_bytes);
    let (bv_idx, l_idx) = push_aligned(&idx_bytes);
    let (bv_ibm, l_ibm) = push_aligned(&ibm_bytes);
    let (bv_png, l_png) = push_aligned(&png_bytes);
    let (bv_t, l_t) = push_aligned(&time_bytes);
    let (bv_r, l_r) = push_aligned(&rot_bytes);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let gltf_json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 2] }],
        "nodes": [
            { "name": "Hips", "children": [1] },
            { "name": "Head", "translation": [0.0, 0.32, 0.0] },
            { "name": "HeroMesh", "mesh": 0, "skin": 0 }
        ],
        "skins": [{ "joints": [0, 1], "inverseBindMatrices": 7 }],
        "images": [{ "bufferView": 8, "mimeType": "image/png" }],
        "textures": [{ "source": 0 }],
        "materials": [{
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "baseColorTexture": { "index": 0 }
            }
        }],
        "meshes": [{
            "extras": { "targetNames": ["aa"] },
            "primitives": [{
                "attributes": {
                    "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                    "JOINTS_0": 3, "WEIGHTS_0": 4
                },
                "targets": [{ "POSITION": 5 }],
                "indices": 6,
                "material": 0
            }]
        }],
        "animations": [{
            "name": "wave",
            "channels": [{ "sampler": 0, "target": { "node": 1, "path": "rotation" } }],
            "samplers": [{ "input": 8, "output": 9, "interpolation": "LINEAR" }]
        }],
        "extensions": {
            "VRM": {
                "humanoid": {
                    "humanBones": [
                        { "bone": "hips", "node": 0 },
                        { "bone": "head", "node": 1 }
                    ]
                }
            }
        },
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": bv_pos, "byteLength": l_pos },
            { "buffer": 0, "byteOffset": bv_norm, "byteLength": l_norm },
            { "buffer": 0, "byteOffset": bv_uv, "byteLength": l_uv },
            { "buffer": 0, "byteOffset": bv_jnt, "byteLength": l_jnt },
            { "buffer": 0, "byteOffset": bv_wgt, "byteLength": l_wgt },
            { "buffer": 0, "byteOffset": bv_morph, "byteLength": l_morph },
            { "buffer": 0, "byteOffset": bv_idx, "byteLength": l_idx },
            { "buffer": 0, "byteOffset": bv_ibm, "byteLength": l_ibm },
            { "buffer": 0, "byteOffset": bv_png, "byteLength": l_png },
            { "buffer": 0, "byteOffset": bv_t, "byteLength": l_t },
            { "buffer": 0, "byteOffset": bv_r, "byteLength": l_r }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": vcount, "type": "VEC3", "min": min_p, "max": max_p },
            { "bufferView": 1, "componentType": 5126, "count": vcount, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": vcount, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": vcount, "type": "VEC4" },
            { "bufferView": 4, "componentType": 5126, "count": vcount, "type": "VEC4" },
            { "bufferView": 5, "componentType": 5126, "count": vcount, "type": "VEC3" },
            { "bufferView": 6, "componentType": 5125, "count": sphere.indices.len(), "type": "SCALAR" },
            { "bufferView": 7, "componentType": 5126, "count": 2, "type": "MAT4" },
            { "bufferView": 9, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0] },
            { "bufferView": 10, "componentType": 5126, "count": 2, "type": "VEC4" }
        ]
    });
    let mut json_bytes = serde_json::to_vec(&gltf_json).expect("json");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(0x20);
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    glb
}

#[test]
fn glb_vrm_loads_skins_morphs_and_renders_mtoon_on_gpu() {
    let glb = build_test_anime_glb_bytes();
    let model = LoadedGltfModel::load_from_bytes(&glb, "test_anime.vrm").expect("load glb");
    assert_eq!(model.textures.len(), 1);
    assert_eq!(model.skins.len(), 1);
    assert_eq!(model.animations.len(), 1);
    assert_eq!(model.humanoid_map.get(&BoneId::Pelvis), Some(&0));
    assert_eq!(model.humanoid_map.get(&BoneId::Head), Some(&1));

    let mut renderer = RigRenderer::new().expect("wgpu init");
    ensure_shared_meshes(&mut renderer);
    let skel = WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::anime_hero(), 1.0);
    let face = FaceState {
        expr: "senang".into(),
        mouth_open: 0.8,
        viseme: Viseme::A,
        ..Default::default()
    };

    let mut items = Vec::new();
    emit_gltf_actor(
        "aria_vrm",
        &model,
        &skel,
        Vec3::ZERO,
        Vec3::new(0.0, 0.0, 1.2),
        0.0,
        1.0,
        0.5,
        0.5,
        "wave",
        None,
        &face,
        &mut renderer,
        &mut items,
    );
    assert!(items
        .iter()
        .any(|it| it.kind == DrawKind::MToon && it.texture_key.is_some()));

    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.95, 3.0),
        target: Vec3::new(0.0, 0.85, 0.0),
        fov_deg: 38.0,
        ..Default::default()
    };
    let bg = [0.88, 0.93, 0.98, 1.0];
    let rgba = renderer
        .render_frame_rgba(320, 320, bg, Vec3::new(0.6, 0.85, 0.55), &cam, &items)
        .expect("mtoon gpu render");

    if let Ok(out_p) = std::env::var("AETHERIA_GLTF_QC_OUT") {
        let png = encode_rgba_png(320, 320, rgba.clone()).expect("encode qc png");
        std::fs::write(&out_p, png).expect("write qc png");
    }

    // Count non-background textured MToon pixels (teal + warm skin + crimson) and dark ink outline
    let (mut textured_fg, mut outline) = (0usize, 0usize);
    for px in rgba.chunks_exact(4) {
        if px[0] < 95 && px[1] < 85 && px[2] < 95 {
            outline += 1;
        } else if (px[0] as i32 - 224).abs() > 14
            || (px[1] as i32 - 237).abs() > 14
            || (px[2] as i32 - 250).abs() > 14
        {
            textured_fg += 1;
        }
    }
    assert!(
        textured_fg > 15_000,
        "expected large textured MToon foreground, got {}",
        textured_fg
    );
    assert!(
        outline > 400,
        "expected crisp MToon ink outline, got {}",
        outline
    );

    // Verify full RigScene integration with isolated workspace path + anime on-2s stepped fps + traversal guard
    let tmp = std::env::temp_dir().join(format!("aetheria_glb_scene_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("models")).expect("mkdir models");
    std::fs::write(tmp.join("models").join("aria.vrm"), &glb).expect("write vrm");

    let mut spec = aetheria_render::demo_12s_film_spec();
    spec.anime_stepped_fps = Some(12);
    spec.actors[0].model_path = Some("models/aria.vrm".into());
    let mut scene = RigScene::new(spec.clone(), Some(tmp.clone())).expect("scene with vrm");
    let frame = scene
        .render_frame_rgba(&mut renderer, 0.5, 320, 180)
        .expect("render vrm scene");
    assert_eq!(frame.len(), 320 * 180 * 4);

    // Path traversal in model_path must be rejected cleanly by validation
    let mut bad_spec: RigFilmSpec = spec;
    bad_spec.actors[0].model_path = Some("../../outside.vrm".into());
    assert!(
        bad_spec.validate().is_err(),
        "model_path traversal must fail validation"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
