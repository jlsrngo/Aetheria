//! Small mesh AABB, UV, and depsgraph helpers.
use super::prelude::*;
use super::*;

pub(crate) fn poly_has_uvs(poly: &PolyMesh) -> bool {
    !poly.faces.is_empty()
        && poly
            .faces
            .iter()
            .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len())
}

pub(crate) fn build_initial_depsgraph(
    entities: &BTreeMap<String, SceneEntity>,
    session: &FormaSession,
) -> SceneDepsgraph {
    let mut dg = SceneDepsgraph::new();
    for (id, ent) in entities {
        if let Ok(poly) = session.get_poly_part(&ent.forma_part) {
            let hash = mesh_deterministic_hash(&poly);
            dg.register_entity(id, hash, poly_has_uvs(&poly));
        }
    }
    dg
}

pub(crate) fn poly_bbox(mesh: &PolyMesh) -> ([f64; 3], [f64; 3]) {
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for v in &mesh.verts {
        mn[0] = mn[0].min(v.x);
        mn[1] = mn[1].min(v.y);
        mn[2] = mn[2].min(v.z);
        mx[0] = mx[0].max(v.x);
        mx[1] = mx[1].max(v.y);
        mx[2] = mx[2].max(v.z);
    }
    if !mn[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (mn, mx)
    }
}
