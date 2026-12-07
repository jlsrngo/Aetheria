use aetheria_render::parametric::domains::evaluate_generator;
use aetheria_render::parametric::generator::{
    GeneratorRegistry, ParametricFamily, ParametricGeneratorSpec,
};
use aetheria_render::parametric::qa_loop::lint_parametric_mesh;
use aetheria_render::renderer::RigRenderer;
use aetheria_render::schema::{CameraBeat, PropSpec, RigFilmSpec, StageSpec};
use aetheria_render::RigScene;
use std::path::Path;

fn main() {
    let out_dir = Path::new("scratch");
    std::fs::create_dir_all(out_dir).expect("create scratch");

    let reg = GeneratorRegistry::new();
    let prop_defs: Vec<(&str, ParametricFamily, [f32; 3], &str, [f32; 3])> = vec![
        (
            "building_01",
            ParametricFamily::Building,
            [-4.0, 0.0, -3.0],
            "#cbd5e1",
            [5.0, 6.5, 4.5],
        ),
        (
            "road_01",
            ParametricFamily::Road,
            [0.0, 0.0, 1.5],
            "#475569",
            [3.5, 0.12, 14.0],
        ),
        (
            "tree_01",
            ParametricFamily::Tree,
            [3.8, 0.0, -2.5],
            "#16a34a",
            [2.0, 4.2, 2.0],
        ),
        (
            "vehicle_01",
            ParametricFamily::Vehicle,
            [0.0, 0.0, 1.5],
            "#ef4444",
            [1.8, 1.35, 3.8],
        ),
        (
            "furniture_01",
            ParametricFamily::Furniture,
            [-2.5, 0.0, 3.8],
            "#d97706",
            [1.2, 0.76, 0.75],
        ),
        (
            "machine_01",
            ParametricFamily::Machine,
            [3.2, 0.0, 3.6],
            "#38bdf8",
            [1.3, 1.2, 1.3],
        ),
    ];

    let mut props = Vec::new();
    for (id, family, pos, color, dims) in prop_defs {
        let gen = ParametricGeneratorSpec {
            id: id.to_string(),
            family,
            seed: 42,
            dimensions: Some(dims),
            ..Default::default()
        };
        let mesh = evaluate_generator(&gen, &reg).expect(id);
        let qa = lint_parametric_mesh(&gen, &mesh, 0.0, false);
        assert!(qa.ok, "QA failed for {}: {:?}", id, qa.findings);
        props.push(PropSpec {
            id: id.to_string(),
            kind: "parametric".to_string(),
            pos,
            color: Some(color.to_string()),
            generator: Some(gen),
            ..Default::default()
        });
    }

    let mut film = RigFilmSpec::default();
    film.fps = 24;
    film.width = 480;
    film.height = 360;
    film.stage = StageSpec {
        props,
        ..Default::default()
    };
    film.camera = vec![CameraBeat {
        t: [0.0, 1.0],
        eye_pos: Some([9.5, 6.0, 11.5]),
        target_pos: Some([0.0, 1.5, 0.5]),
        ..Default::default()
    }];

    let mut scene = RigScene::new(film, None).expect("RigScene");
    let mut renderer = RigRenderer::new().expect("RigRenderer");
    let rgba = scene
        .render_frame_rgba(&mut renderer, 0.0, 960, 540)
        .expect("render");
    let img = image::RgbaImage::from_raw(960, 540, rgba).expect("RgbaImage");
    let out_path = out_dir.join("parametric_showcase.png");
    img.save(&out_path).expect("save png");
    println!("SAVED {}", out_path.display());
}
