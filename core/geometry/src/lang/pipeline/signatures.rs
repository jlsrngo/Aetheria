use super::prelude::*;
use super::*;

pub(crate) fn max_call_positional(name: &str) -> Option<usize> {
    Some(match name {
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad" => 1,
        "atan2" => 2,
        "floor" | "ceil" | "round" => 1,
        "pow" | "rand" => 2,
        "clamp" => 3,
        "bezier" => 2,
        "superellipse" => 3,
        "project_curve" | "surface_point" | "surface_frame" => 3,
        "head_landmark" => 1,
        "head_form" => 1,
        "nurbs" | "bspline" => 3,
        "clearance" | "section" => 2,
        "features" | "facts" => 1,
        "checkpoint" | "rollback" | "del" | "remove" | "units" | "unit" => 1,
        "undo" => 0,
        "box" => 3,
        "cyl" | "cylinder" | "prism" => 4,
        "cone" | "frustum" => 4,
        "sphere" => 2,
        "hair_lock" => 3,
        "poly_mesh" | "facets" => 3,
        "skin_graph" | "skin" => 3,
        "pleat_ring" => 3,
        "quadsphere" => 2,
        "conformal_patch" => 3,
        "torus" => 3,
        "revolve" => 2,
        "arc_tube" => 7,
        "tube" => 3,
        "extrude2d" => 3,
        "pipe" | "hollow_cyl" => 5,
        "loft" => 3,
        "sheet" => 3,
        "thread" | "helix" => 5,
        "sweep" => 2,
        "text3d" | "text" => 3,
        "gear" => 5,
        "load_scene" | "load_solid" => 2,
        "load" | "import" => 2,
        "pivot" => 2,
        "smooth" => 3,
        "flat" => 1,
        _ => return None,
    })
}

pub(crate) fn max_pipe_positional(op_name: &str) -> Option<usize> {
    Some(match op_name {
        "add" | "union" | "cut" | "sub" | "diff" | "intersect" => 1,
        "bevel" => 3,
        "shell" | "extrude" | "subsurf" | "subdiv" => 2,
        "inset" => 3,
        "move" | "translate" | "rot" | "rotate" | "scale" => 3,
        "color" => 4,
        "align_z0" => 1,
        "align" => 3,
        "on" | "place_on" => 2,
        "mat" | "material" => 5,
        "mirror" => 2,
        "pattern_linear" | "array" | "pattern_radial" | "radial" => 3,
        "decimate" | "lod" | "remesh" | "group" => 1,
        "repair" => 2,
        "bridge" => 4,
        "knife" => 1,
        "join_triangles" => 2,
        "dissolve_limited" => 2,
        "subdivide_edgering" => 2,
        "subdivide_fractal" => 4,
        "sculpt" => 3,
        "extract_face_set" => 1,
        "laplacian_deform" => 3,
        "flat" => 0,
        "pivot" => 1,
        "smooth" | "unwrap" | "uv" => 2,
        "vcolor" | "bake_color" => 1,
        "solidify" | "wrap_shell" | "ffd" | "ellipsoid_recess" | "halfspace_profile"
        | "dyntopo" | "shrinkwrap" | "deform" | "bisect" => 3,
        _ => return None,
    })
}

pub(crate) fn check_positional_count(
    n: usize,
    max: Option<usize>,
    allowed_kw: Option<&[&str]>,
    ctx: &str,
) -> Result<(), String> {
    let Some(max) = max else { return Ok(()) };
    if n <= max {
        return Ok(());
    }
    let kws = match allowed_kw {
        Some(k) if !k.is_empty() => format!("; keywords: {}", k.join(", ")),
        _ => String::new(),
    };
    Err(format!(
        "{ctx}: takes at most {max} positional argument(s), got {n}{kws}"
    ))
}

pub(crate) fn check_positional_slots(
    n: usize,
    slots: &[&str],
    kw: &HashMap<String, Val>,
    ctx: &str,
) -> Result<(), String> {
    if n > slots.len() {
        return Err(format!(
            "{ctx}: takes at most {} positional argument(s) ({}), got {n}",
            slots.len(),
            slots.join(", ")
        ));
    }
    match slots[..n].iter().find(|s| kw.contains_key(**s)) {
        Some(s) => Err(format!(
            "{ctx}: parameter '{s}' passed both positionally and by keyword (positional order: {})",
            slots.join(", ")
        )),
        None => Ok(()),
    }
}

pub(crate) const CALL_NAMES: &[&str] = &[
    "box",
    "cyl",
    "cylinder",
    "prism",
    "cone",
    "frustum",
    "sphere",
    "hair_lock",
    "poly_mesh",
    "facets",
    "skin_graph",
    "skin",
    "pleat_ring",
    "quadsphere",
    "head_form",
    "conformal_patch",
    "torus",
    "revolve",
    "arc_tube",
    "tube",
    "extrude2d",
    "pipe",
    "hollow_cyl",
    "loft",
    "sheet",
    "thread",
    "helix",
    "sweep",
    "text3d",
    "text",
    "gear",
    "load",
    "import",
    "load_scene",
    "load_solid",
    "bezier",
    "superellipse",
    "project_curve",
    "surface_point",
    "surface_frame",
    "head_landmark",
    "nurbs",
    "bspline",
    "clearance",
    "section",
    "features",
    "facts",
    "checkpoint",
    "rollback",
    "undo",
    "units",
    "unit",
    "del",
    "remove",
    "group",
    "inst",
    "instance",
    "sqrt",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "abs",
    "deg",
    "rad",
    "floor",
    "ceil",
    "round",
    "min",
    "max",
    "clamp",
    "pow",
    "rand",
];

pub(crate) const PIPE_OP_NAMES: &[&str] = &[
    "add",
    "union",
    "cut",
    "sub",
    "diff",
    "intersect",
    "bevel",
    "shell",
    "extrude",
    "inset",
    "subsurf",
    "subdiv",
    "move",
    "translate",
    "rot",
    "rotate",
    "scale",
    "align_z0",
    "align",
    "on",
    "place_on",
    "mat",
    "material",
    "color",
    "mirror",
    "pattern_linear",
    "array",
    "pattern_radial",
    "radial",
    "decimate",
    "lod",
    "smooth",
    "flat",
    "solidify",
    "wrap_shell",
    "ffd",
    "ellipsoid_recess",
    "halfspace_profile",
    "dyntopo",
    "shrinkwrap",
    "deform",
    "unwrap",
    "uv",
    "vcolor",
    "bake_color",
    "remesh",
    "bisect",
    "pivot",
    "group",
    "repair",
    "bridge",
    "knife",
    "join_triangles",
    "dissolve_limited",
    "subdivide_edgering",
    "subdivide_fractal",
    "sculpt",
    "extract_face_set",
    "laplacian_deform",
];

pub(crate) fn unknown_name_hint(name: &str, known: &[&str]) -> String {
    let lower = name.to_lowercase();
    let best = known.iter().map(|k| (edit_distance(&lower, k), *k)).min();
    let suggestion = match best {
        Some((d, k)) if d <= 2.max(name.len() / 3) => format!(" (did you mean '{k}'?)"),
        _ => String::new(),
    };
    format!("{suggestion}; accepted: {}", known.join(", "))
}

pub(crate) fn attach_topic_usage_hint(name: &str, err: String) -> String {
    if let Some(usage) = crate::lang::op_usage_hint(name) {
        if !err.contains("usage:") {
            return format!("{err} (usage: {usage})");
        }
    }
    err
}

pub(crate) fn is_reserved_constant(name: &str) -> bool {
    matches!(name, "true" | "True" | "false" | "False" | "pi" | "PI")
}

pub(crate) fn is_bare_selector_kw(id: &str) -> bool {
    matches!(
        id,
        "vertical"
            | "horizontal"
            | "top_rim"
            | "bottom_rim"
            | "outer_rim"
            | "rim"
            | "sharp"
            | "boundary"
            | "all"
            | "top"
            | "bottom"
            | "front"
            | "back"
            | "left"
            | "right"
            | "sides"
            | "side"
            | "x"
            | "y"
            | "z"
            | "min"
            | "center"
            | "mid"
            | "max"
    )
}

pub(crate) fn is_builtin_name(name: &str) -> bool {
    CALL_NAMES.contains(&name)
        || PIPE_OP_NAMES.contains(&name)
        || matches!(name, "def" | "for" | "in" | "range")
        || is_reserved_constant(name)
}

pub(crate) fn allowed_call_kwargs(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "abs" | "deg" | "rad" => &["x"],
        "atan2" => &["y", "x"],
        "floor" | "ceil" | "round" => &["x"],
        "min" | "max" => &[],
        "clamp" => &["x", "lo", "hi"],
        "pow" => &["base", "exp"],
        "rand" => &["i", "seed"],
        "bezier" => &["points", "pts", "segs", "segments"],
        "superellipse" => &[
            "rx", "w", "width", "ry", "rf", "front", "d", "ry_back", "rb", "back",
            "y_off", "offset_y", "power", "p", "back_power", "front_flat", "flat",
            "lobe_amp", "lobe", "lobe_pos", "lobe_width", "front_bulge", "segs", "segments",
        ],
        "project_curve" => &["target", "other", "points", "pts", "offset", "max_dist", "dist", "dir"],
        "surface_point" | "surface_frame" => &["target", "other", "at", "point", "offset", "max_dist", "dist", "dir"],
        "head_landmark" => &[
            "name",
            "height",
            "width_ratio",
            "depth_ratio",
            "cranium_ratio",
            "jaw_width",
            "chin_width",
            "chin_height",
            "jaw_angle_z",
            "cheek_fullness",
            "face_flatness",
            "brow_prominence",
            "eye_line",
            "eye_spacing",
            "socket_depth",
            "socket_width",
            "socket_height",
            "nose_length",
            "nose_projection",
            "nose_width",
            "mouth_line",
            "mouth_width",
            "lip_fullness",
            "mouth_curve",
            "ear_line",
            "sculpt_features",
        ],
        "nurbs" | "bspline" => &[
            "points", "pts", "degree", "deg", "segs", "segments", "weights", "resolution",
        ],
        "clearance" => &["a", "b"],
        "section" => &["part", "p", "z"],
        "features" | "facts" => &["part", "p"],
        "checkpoint" | "rollback" | "del" | "remove" => &["name", "tag"],
        "group" => &["path", "name", "parts", "children"],
        "inst" | "instance" => &[
            "part", "mesh", "proto", "at", "pos", "rot", "rotate", "scale", "group", "parent",
            "name",
        ],
        "units" | "unit" => &["name", "unit"],
        "undo" => &[],
        "box" => &[
            "sx", "x", "w", "width", "sy", "y", "d", "depth", "sz", "z", "h", "height", "rot",
            "rotate", "at", "center", "z0",
        ],
        "cyl" | "cylinder" | "prism" => &[
            "r", "radius", "h", "height", "len", "length", "segs", "segments", "sides", "axis",
            "rot", "rotate", "at", "center", "z0",
        ],
        "cone" | "frustum" => &[
            "r0", "r_bot", "r_bottom", "r1", "r_top", "h", "height", "segs", "segments", "axis",
            "rot", "rotate", "at", "center", "z0",
        ],
        "sphere" => &[
            "r", "radius", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0",
        ],
        "torus" => &[
            "R", "major", "r", "minor", "segs", "segments", "rings", "rot", "rotate", "at",
            "center", "z0",
        ],
        "revolve" => &[
            "profile", "points", "pts", "segs", "segments", "rot", "rotate", "at", "center", "z0",
        ],
        "arc_tube" => &[
            "center",
            "at",
            "rx",
            "r_x",
            "rz",
            "r_z",
            "start",
            "start_deg",
            "a0",
            "end",
            "end_deg",
            "a1",
            "r",
            "tube_r",
            "radius",
            "segs",
            "segments",
            "arc_segs",
            "rot",
            "rotate",
            "z0",
        ],
        "tube" => &[
            "points", "pts", "r", "radius", "r_start", "r0", "r_end", "r1", "mid_scale", "aspect",
            "segs", "segments", "closed", "rot", "rotate", "at", "center", "z0",
        ],
        "extrude2d" => &[
            "points", "pts", "z0", "z1", "holes", "rot", "rotate", "at", "center",
        ],
        "pipe" | "hollow_cyl" => &[
            "r_out", "ro", "outer", "r", "r_in", "ri", "inner", "h", "height", "len", "length",
            "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0",
        ],
        "loft" => &[
            "sections",
            "profiles",
            "segs",
            "segments",
            "thickness",
            "t",
            "wall",
            "align",
            "smooth",
            "v_segs",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "sheet" => &[
            "rows",
            "grid",
            "points",
            "pts",
            "thickness",
            "t",
            "wall",
            "wrap_u",
            "closed",
            "smooth",
            "subdiv",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "thread" | "helix" => &[
            "r_minor", "r_min", "r_in", "r0", "r", "r_major", "r_maj", "r_out", "r1", "pitch", "p",
            "turns", "n", "segs", "segments", "rot", "rotate", "at", "center", "z0",
        ],
        "sweep" => &[
            "profile",
            "profiles",
            "path",
            "closed",
            "scale_end",
            "taper",
            "scales",
            "taper_curve",
            "twist",
            "twist_deg",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "text3d" | "text" => &[
            "text", "size", "h", "height", "depth", "d", "t", "rot", "rotate", "at", "center", "z0",
        ],
        "gear" => &[
            "teeth",
            "z",
            "n",
            "module",
            "m",
            "h",
            "height",
            "pressure_angle",
            "pa",
            "bore",
            "bore_r",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "load_scene" | "load_solid" => &["path", "yup"],
        "hair_lock" => &[
            "points",
            "pts",
            "curve",
            "width",
            "w",
            "thickness",
            "t",
            "taper",
            "root_taper",
            "peak_t",
            "ridge",
            "segs",
            "segments",
            "flutes",
            "groove",
            "twist",
            "twist_deg",
            "out_dir",
            "normal",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "poly_mesh" | "facets" => &[
            "verts",
            "vertices",
            "faces",
            "creases",
            "auto_orient",
            "orient",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "skin_graph" | "skin" => &[
            "nodes",
            "edges",
            "smooth",
            "blend",
            "voxel_size",
            "voxel",
            "smooth_iters",
            "iters",
            "mirror_x",
            "mirror",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "pleat_ring" => &[
            "r_top", "top", "r_bot", "bot", "height", "h", "count", "pleats",
            "depth", "amp", "thickness", "t", "ry_ratio", "aspect",
            "top_depth_ratio", "top_depth", "rows", "segs_per_pleat", "spp",
            "flare_pow", "flare", "profile", "mode",
            "rot", "rotate", "at", "center", "z0",
        ],
        "quadsphere" => &["r", "radius", "sub", "subdivs", "subdivisions", "rot", "rotate", "at", "center", "z0"],
        "head_form" => &[
            "height",
            "width_ratio",
            "depth_ratio",
            "cranium_ratio",
            "jaw_width",
            "chin_width",
            "chin_height",
            "jaw_angle_z",
            "cheek_fullness",
            "face_flatness",
            "brow_prominence",
            "eye_line",
            "eye_spacing",
            "socket_depth",
            "socket_width",
            "socket_height",
            "nose_length",
            "nose_projection",
            "nose_width",
            "mouth_line",
            "mouth_width",
            "lip_fullness",
            "mouth_curve",
            "ear_line",
            "sculpt_features",
            "sub",
            "subdivs",
            "subdivisions",
            "rot",
            "rotate",
            "at",
            "center",
            "z0",
        ],
        "conformal_patch" => &[
            "r", "radius", "yaw_deg", "yaw", "pitch_deg", "pitch",
            "segs_u", "su", "segs_v", "sv", "radial_scale", "scale_r",
            "thickness", "t", "rot", "rotate", "at", "center", "z0",
        ],
        "load" | "import" => &["path", "file", "yup", "rot", "rotate", "at", "center", "z0"],
        "pivot" => &["mode", "at"],
        "smooth" => &["angle", "weighted"],
        "flat" => &[],
        _ => return None,
    })
}

pub(crate) fn allowed_pipe_kwargs(op_name: &str) -> Option<&'static [&'static str]> {
    Some(match op_name {
        "add" | "union" | "cut" | "sub" | "diff" | "intersect" => {
            &["other", "at", "smooth", "blend", "voxel_size"]
        }
        "bevel" => &[
            "edges",
            "verts",
            "w",
            "width",
            "r",
            "radius",
            "segs",
            "segments",
            "profile",
            "super_r",
            "miter_outer",
            "miter_inner",
            "clamp_overlap",
            "vertex_only",
            "mark_sharp",
        ],
        "shell" => &["t", "thickness", "wall", "open_top"],
        "extrude" => &["faces", "dist", "d", "individual"],
        "inset" => &[
            "faces",
            "amt",
            "amount",
            "depth",
            "individual",
            "even",
            "even_offset",
            "relative",
            "relative_offset",
        ],
        "subsurf" | "subdiv" => &["levels", "level", "n", "crease"],
        "move" | "translate" | "rot" | "rotate" | "scale" | "align_z0" | "flat" => &[],
        "color" => &["alpha", "opacity", "a", "faces", "tag"],
        "align" => &["axis", "mode", "val", "to"],
        "on" | "place_on" => &["base", "gap"],
        "mat" | "material" => &[
            "name",
            "color",
            "metallic",
            "m",
            "roughness",
            "r",
            "alpha",
            "opacity",
            "a",
            "emissive",
            "emissive_strength",
            "transmission",
            "ior",
            "double_sided",
            "faces",
            "tag",
            "texture",
            "map",
            "albedo",
        ],
        "mirror" => &["axis", "union"],
        "pattern_linear" | "array" => &["count", "n", "step", "union"],
        "pattern_radial" | "radial" => &["count", "n", "r", "radius", "axis", "union"],
        "decimate" | "lod" => &["ratio", "faces", "target_faces"],
        "smooth" => &["angle", "weighted"],
        "pivot" => &["mode", "at"],
        "solidify" => &["t", "thickness", "offset", "open_top", "even", "even_thickness", "rim_crease", "crease"],
        "wrap_shell" => &[
            "z_min", "z_max", "x_min", "x_max", "y_min", "y_max",
            "offset", "thickness", "t", "smooth_iters", "smooth", "crease_rim", "crease",
        ],
        "ffd" => &[
            "res", "resolution", "interp", "interpolation", "offsets", "deltas",
            "min", "max", "mirror_x", "mirror",
        ],
        "ellipsoid_recess" => &[
            "center", "at", "radii", "r", "dir", "depth", "mirror_x", "mirror",
        ],
        "halfspace_profile" => &[
            "origin", "normal", "offset", "clamp_ratio", "ratio", "opposite_scale", "scale",
        ],
        "dyntopo" => &[
            "max_edge", "max_edge_length", "edge", "voxel_size", "voxel",
            "at", "center", "radius", "r", "mirror_x", "mirror",
        ],
        "shrinkwrap" => &[
            "mode", "target", "other", "offset", "strength", "factor",
            "max_dist", "dist", "dir", "r", "radius", "min_radius", "center", "at",
            "preserve_thickness", "keep_thickness",
        ],
        "deform" => &[
            "mode", "axis", "path", "corners", "angle", "factor", "subdivs", "at", "center",
            "radius", "r", "strength", "dir", "scale", "amp", "octaves", "seed", "ridge",
        ],
        "unwrap" | "uv" => &["angle", "margin", "mode", "axis", "only_front", "front_only"],
        "vcolor" | "bake_color" => &[
            "color", "low", "high", "axis", "sun", "shadow", "ambient", "steps", "ao", "faces",
            "multiply", "at", "center", "radius", "r", "strength", "factor", "mirror_x",
        ],
        "remesh" => &["voxel_size", "size", "smooth"],
        "bisect" => &["normal", "offset", "clear_inner"],
        "group" => &["path", "name"],
        "repair" => &["weld", "tol", "smooth"],
        "bridge" => &[
            "a", "b", "edges_a", "edges_b", "verts_a", "verts_b",
            "segs", "segments", "profile", "use_merge", "merge", "merge_factor", "twist", "twist_offset",
        ],
        "knife" => &["points", "pts"],
        "join_triangles" => &["edges", "faces", "max_face_angle", "max_shape_angle", "material", "uv", "sharp", "seam"],
        "dissolve_limited" => &["edges", "faces", "angle", "angle_limit_deg", "material", "uv"],
        "subdivide_edgering" => &["edges", "cuts"],
        "subdivide_fractal" => &["faces", "iterations", "iters", "noise", "seed"],
        "sculpt" => &[
            "mode", "at", "center", "path", "radius", "r", "strength", "factor", "dir", "subdivs",
            "falloff", "cavity", "cavity_automask", "cavity_invert", "pinch",
            "crease_pinch_factor", "mirror_x", "dyntopo", "max_edge", "max_edge_length",
            "voxel_size", "voxel",
        ],
        "extract_face_set" => &["id", "ids", "set_id"],
        "laplacian_deform" => &["anchors", "offsets", "targets", "iterations", "repeat"],
        _ => return None,
    })
}
