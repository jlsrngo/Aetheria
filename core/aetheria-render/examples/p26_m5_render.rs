use aetheria_render::cloth_sim::ClothMeshSpec;
use aetheria_render::renderer::RigRenderer;
use aetheria_render::rigid_body::{
    PhysicsBodySpec, PhysicsSceneSpec, PhysicsShapeSpec,
};
use aetheria_render::schema::{
    ActorSpec, CameraBeat, ClothMeshSceneSpec, ClothPinBinding, ParticleEmitterAtSpec,
    ParticleEmitterInstanceSpec, PropSpec, RigFilmSpec, StageSpec, TimelineBeat,
};
use aetheria_render::RigScene;
use std::path::Path;

fn build_stairs_mesh(steps: usize, step_h: f32, step_d: f32, half_w: f32) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for i in 0..steps {
        let y0 = i as f32 * step_h;
        let y1 = (i + 1) as f32 * step_h;
        let z0 = i as f32 * step_d;
        let z1 = (i + 1) as f32 * step_d;
        let base = vertices.len() as u32;
        vertices.extend_from_slice(&[
            [-half_w, y0, z0],
            [half_w, y0, z0],
            [half_w, y1, z0],
            [-half_w, y1, z0],
            [-half_w, y1, z1],
            [half_w, y1, z1],
        ]);
        indices.push([base, base + 1, base + 2]);
        indices.push([base, base + 2, base + 3]);
        indices.push([base + 3, base + 2, base + 5]);
        indices.push([base + 3, base + 5, base + 4]);
    }
    (vertices, indices)
}

fn render_strip(
    renderer: &mut RigRenderer,
    mut scene: RigScene,
    times: &[f32],
    out_path: &Path,
) {
    let pw = 480u32;
    let ph = 360u32;
    let total_w = pw * times.len() as u32;
    let mut strip = vec![0u8; (total_w * ph * 4) as usize];

    for (ti, &t) in times.iter().enumerate() {
        let frame = scene
            .render_frame_rgba(renderer, t, pw, ph)
            .expect("render_frame_rgba");
        for y in 0..ph {
            let src_off = (y * pw * 4) as usize;
            let dst_off = ((y * total_w + ti as u32 * pw) * 4) as usize;
            strip[dst_off..dst_off + (pw * 4) as usize]
                .copy_from_slice(&frame[src_off..src_off + (pw * 4) as usize]);
        }
    }
    let img = image::RgbaImage::from_raw(total_w, ph, strip).expect("RgbaImage");
    img.save(out_path).expect("save strip png");
}

fn main() {
    let out_dir = Path::new("scratch/p26_m5");
    std::fs::create_dir_all(out_dir).expect("create scratch/p26_m5");
    let mut renderer = RigRenderer::new().expect("RigRenderer");

    // -------------------------------------------------------------------------
    // Scene 1: Lari berjubah (running actor with bone-pinned cape + capsule colliders)
    // -------------------------------------------------------------------------
    let mut pinned_bindings = Vec::new();
    for c in 0..10usize {
        let x_off = (c as f32 - 4.5) * 0.04;
        pinned_bindings.push(ClothPinBinding {
            index: c,
            bone: "chest".to_string(),
            offset_local: [x_off, 0.14, -0.10],
        });
    }
    let mut s1 = RigFilmSpec::default();
    s1.fps = 24;
    s1.width = 480;
    s1.height = 360;
    s1.actors = vec![ActorSpec {
        id: "runner".to_string(),
        preset: "aria".to_string(),
        start_pos: [0.0, 0.0, -0.5],
        start_yaw: 35.0,
        scale: 1.0,
        cloth_meshes: vec![ClothMeshSceneSpec {
            id: "cape".to_string(),
            spec: ClothMeshSpec {
                cols: 10,
                rows: 10,
                spacing_m: 0.045,
                origin: [0.0, 1.3, -0.6],
                pinned_indices: (0..10).collect(),
                wind_accel: [0.0, 0.1, -2.8],
                friction: 0.25,
                xpbd_compliance: Some(0.0004),
                ..Default::default()
            },
            color: Some("#dc2626".to_string()),
            floor_y: Some(0.0),
            capsules: Vec::new(),
            sample_fps: Some(24.0),
            pinned_bindings,
            colliders_from: Some("anime_humanoid".to_string()),
        }],
        ..Default::default()
    }];
    s1.timeline = vec![TimelineBeat {
        t: [0.0, 1.8],
        actor: "runner".to_string(),
        base: "run".to_string(),
        move_to: Some([0.8, 0.0, 0.8]),
        ..Default::default()
    }];
    s1.camera = vec![CameraBeat {
        t: [0.0, 1.8],
        eye_pos: Some([2.4, 1.4, 1.8]),
        target_pos: Some([0.3, 0.9, 0.1]),
        ..Default::default()
    }];
    let scene1 = RigScene::new(s1, None).expect("scene1");
    render_strip(&mut renderer, scene1, &[0.1, 0.6, 1.1, 1.6], &out_dir.join("m5_1_cape_run.png"));
    println!("SAVED m5_1_cape_run.png");

    // -------------------------------------------------------------------------
    // Scene 2: Bola di tangga (ball bouncing down 4-step TriMesh staircase)
    // -------------------------------------------------------------------------
    let (stair_v, stair_i) = build_stairs_mesh(4, 0.22, 0.45, 0.9);
    let mut stairs_body = PhysicsBodySpec::fixed_floor("stairs", 0.0);
    stairs_body.shape = PhysicsShapeSpec::TriMesh {
        vertices: stair_v,
        indices: stair_i,
    };
    stairs_body.restitution = 0.7;
    stairs_body.friction = 0.5;

    let mut ball_body = PhysicsBodySpec::sphere("ball", 1.0, 0.14);
    ball_body.position = [0.0, 1.55, 1.55];
    ball_body.linear_velocity = [0.0, 0.0, -1.1];
    ball_body.restitution = 0.65;
    ball_body.enable_ccd = true;

    let mut s2 = RigFilmSpec::default();
    s2.fps = 30;
    s2.width = 480;
    s2.height = 360;
    s2.stage = StageSpec {
        props: vec![
            PropSpec {
                id: "ball".to_string(),
                kind: "sphere".to_string(),
                pos: [0.0, 1.55, 1.55],
                scale: 0.28,
                color: Some("#f59e0b".to_string()),
                ..Default::default()
            },
            PropSpec {
                id: "step0".to_string(),
                kind: "crate".to_string(),
                pos: [0.0, 0.11, 0.225],
                scale: 0.45,
                color: Some("#64748b".to_string()),
                ..Default::default()
            },
            PropSpec {
                id: "step1".to_string(),
                kind: "crate".to_string(),
                pos: [0.0, 0.33, 0.675],
                scale: 0.45,
                color: Some("#64748b".to_string()),
                ..Default::default()
            },
            PropSpec {
                id: "step2".to_string(),
                kind: "crate".to_string(),
                pos: [0.0, 0.55, 1.125],
                scale: 0.45,
                color: Some("#64748b".to_string()),
                ..Default::default()
            },
            PropSpec {
                id: "step3".to_string(),
                kind: "crate".to_string(),
                pos: [0.0, 0.77, 1.575],
                scale: 0.45,
                color: Some("#64748b".to_string()),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    s2.physics = Some(PhysicsSceneSpec {
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), stairs_body, ball_body],
        ..Default::default()
    });
    s2.timeline = Vec::new();
    s2.camera = vec![CameraBeat {
        t: [0.0, 2.0],
        eye_pos: Some([2.8, 1.5, 1.8]),
        target_pos: Some([0.0, 0.6, 0.8]),
        ..Default::default()
    }];
    let scene2 = RigScene::new(s2, None).expect("scene2");
    render_strip(&mut renderer, scene2, &[0.1, 0.55, 1.0, 1.6], &out_dir.join("m5_2_ball_stairs.png"));
    println!("SAVED m5_2_ball_stairs.png");

    // -------------------------------------------------------------------------
    // Scene 3: Hujan + debu (3D anime_rain + footstep_dust emitters on actor)
    // -------------------------------------------------------------------------
    let mut s3 = RigFilmSpec::default();
    s3.fps = 24;
    s3.width = 480;
    s3.height = 360;
    s3.actors = vec![ActorSpec {
        id: "hero".to_string(),
        preset: "aria".to_string(),
        start_pos: [0.0, 0.0, 0.0],
        scale: 1.0,
        ..Default::default()
    }];
    s3.timeline = vec![TimelineBeat {
        t: [0.0, 1.8],
        actor: "hero".to_string(),
        base: "run".to_string(),
        ..Default::default()
    }];
    s3.emitters = vec![
        ParticleEmitterInstanceSpec {
            emitter: "anime_rain".to_string(),
            at: ParticleEmitterAtSpec::World { pos: [0.0, 2.6, 0.0] },
            t: [0.0, 1.8],
            intensity: 1.2,
            seed: Some(303),
        },
        ParticleEmitterInstanceSpec {
            emitter: "footstep_dust".to_string(),
            at: ParticleEmitterAtSpec::ActorBone {
                actor: "hero".to_string(),
                bone: "foot_l".to_string(),
                offset: [0.0, 0.03, 0.0],
            },
            t: [0.2, 1.5],
            intensity: 1.4,
            seed: Some(101),
        },
    ];
    s3.camera = vec![CameraBeat {
        t: [0.0, 1.8],
        eye_pos: Some([2.2, 1.3, 2.4]),
        target_pos: Some([0.0, 0.95, 0.0]),
        ..Default::default()
    }];
    let scene3 = RigScene::new(s3, None).expect("scene3");
    render_strip(&mut renderer, scene3, &[0.25, 0.55, 0.95, 1.35], &out_dir.join("m5_3_rain_dust.png"));
    println!("SAVED m5_3_rain_dust.png");
}
