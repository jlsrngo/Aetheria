use crate::math::Vec3;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

use super::extremum::evaluate_extremum;
use super::section::evaluate_section_stat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeasureAxis {
    X,
    Y,
    Z,
}

impl MeasureAxis {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "x" => Ok(Self::X),
            "y" => Ok(Self::Y),
            "z" => Ok(Self::Z),
            other => Err(format!("unknown axis '{other}' (expected x|y|z)")),
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    pub fn coord(self, v: Vec3) -> f64 {
        match self {
            Self::X => v.x,
            Self::Y => v.y,
            Self::Z => v.z,
        }
    }

    pub fn set_coord(self, v: Vec3, value: f64) -> Vec3 {
        match self {
            Self::X => Vec3::new(value, v.y, v.z),
            Self::Y => Vec3::new(v.x, value, v.z),
            Self::Z => Vec3::new(v.x, v.y, value),
        }
    }

    pub fn mirror_point(self, v: Vec3, plane_coord: f64) -> Vec3 {
        self.set_coord(v, 2.0 * plane_coord - self.coord(v))
    }

    pub fn default_transverse(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y | Self::Z => Self::X,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeasureDir {
    Min,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionStatKind {
    Center,
    Min,
    Max,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnchorRule {
    Extremum {
        axis: MeasureAxis,
        dir: MeasureDir,
    },
    Centroid,
    SectionStat {
        axis: MeasureAxis,
        at: f64,
        #[serde(default)]
        stat_axis: Option<MeasureAxis>,
        stat: SectionStatKind,
    },
    BBoxCorner {
        x: MeasureDir,
        y: MeasureDir,
        z: MeasureDir,
    },
}

pub fn mesh_centroid(mesh: &PolyMesh) -> Result<Vec3, String> {
    if mesh.verts.is_empty() {
        return Err("cannot compute centroid of empty mesh".into());
    }
    let mut area_sum = 0.0_f64;
    let mut weighted = Vec3::ZERO;
    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[f.verts[0]];
        for k in 1..(f.verts.len() - 1) {
            let b = mesh.verts[f.verts[k]];
            let c = mesh.verts[f.verts[k + 1]];
            let area = 0.5 * (b - a).cross(c - a).len();
            if area > 1e-18 {
                let tri_c = (a + b + c) * (1.0 / 3.0);
                weighted = weighted + tri_c * area;
                area_sum += area;
            }
        }
    }
    if area_sum > 1e-15 {
        return Ok(weighted * (1.0 / area_sum));
    }
    let mut sum = Vec3::ZERO;
    for &v in &mesh.verts {
        sum = sum + v;
    }
    Ok(sum * (1.0 / mesh.verts.len() as f64))
}

pub fn evaluate_anchor(mesh: &PolyMesh, rule: &AnchorRule) -> Result<Vec3, String> {
    if mesh.verts.is_empty() {
        return Err("cannot evaluate anchor on empty mesh".into());
    }
    match *rule {
        AnchorRule::Extremum { axis, dir } => evaluate_extremum(mesh, axis, dir),
        AnchorRule::Centroid => mesh_centroid(mesh),
        AnchorRule::SectionStat {
            axis,
            at,
            stat_axis,
            stat,
        } => evaluate_section_stat(mesh, axis, at, stat_axis, stat),
        AnchorRule::BBoxCorner { x, y, z } => {
            let bb = mesh.aabb();
            Ok(Vec3::new(
                match x {
                    MeasureDir::Min => bb.min.x,
                    MeasureDir::Max => bb.max.x,
                },
                match y {
                    MeasureDir::Min => bb.min.y,
                    MeasureDir::Max => bb.max.y,
                },
                match z {
                    MeasureDir::Min => bb.min.z,
                    MeasureDir::Max => bb.max.z,
                },
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_box, make_cylinder, make_sphere};

    #[test]
    fn analytic_anchors_match_box_sphere_and_cylinder_within_1e6() {
        let mut bx = make_box(2.0, 4.0, 6.0, 1);
        bx.translate(Vec3::new(1.0, -2.0, 3.0));
        let c = evaluate_anchor(&bx, &AnchorRule::Centroid).unwrap();
        assert!((c - Vec3::new(1.0, -2.0, 3.0)).len() <= 1e-6);

        let corner = evaluate_anchor(
            &bx,
            &AnchorRule::BBoxCorner {
                x: MeasureDir::Max,
                y: MeasureDir::Min,
                z: MeasureDir::Max,
            },
        )
        .unwrap();
        assert!((corner - Vec3::new(2.0, -4.0, 6.0)).len() <= 1e-6);

        let mut sp = make_sphere(1.5, 32, 24, 1);
        sp.translate(Vec3::new(0.25, -0.5, 2.0));
        let sp_c = evaluate_anchor(&sp, &AnchorRule::Centroid).unwrap();
        assert!((sp_c - Vec3::new(0.25, -0.5, 2.0)).len() <= 1e-6);

        let cyl = make_cylinder(0.8, 3.0, 48, 1);
        let cyl_c = evaluate_anchor(&cyl, &AnchorRule::Centroid).unwrap();
        assert!((cyl_c - Vec3::new(0.0, 0.0, 0.0)).len() <= 1e-6);
    }
}
