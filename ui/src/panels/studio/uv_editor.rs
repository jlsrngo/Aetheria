use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UvTriangle {
    pub uv: [[f32; 2]; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UvBounds {
    pub min_u: f32,
    pub min_v: f32,
    pub max_u: f32,
    pub max_v: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UvUnwrapMethod {
    Lscm,
    Smart,
}

impl UvUnwrapMethod {
    pub fn label(self) -> &'static str {
        match self {
            UvUnwrapMethod::Lscm => "LSCM",
            UvUnwrapMethod::Smart => "Smart UV",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UvSculptBrush {
    Grab,
    Pinch,
    Relax,
}

impl UvSculptBrush {
    pub fn label(self) -> &'static str {
        match self {
            UvSculptBrush::Grab => "Grab",
            UvSculptBrush::Pinch => "Pinch",
            UvSculptBrush::Relax => "Relax",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UvAlignMode {
    Auto,
    X,
    Y,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UvIslandTransform {
    pub translate: [f32; 2],
    pub rotate_deg: f32,
    pub scale: f32,
}

impl Default for UvIslandTransform {
    fn default() -> Self {
        Self {
            translate: [0.0, 0.0],
            rotate_deg: 0.0,
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UvAction {
    Unwrap {
        method: UvUnwrapMethod,
    },
    PackExact,
    Arrange,
    Align {
        mode: UvAlignMode,
    },
    Sculpt {
        brush: UvSculptBrush,
        radius: f32,
        strength: f32,
    },
    MarkSeam,
    ExportLayout {
        format: String,
    },
}

pub fn uv_bounds(tris: &[UvTriangle]) -> Option<UvBounds> {
    let mut min_u = f32::INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut seen = false;
    for tri in tris {
        for [u, v] in tri.uv {
            seen = true;
            min_u = min_u.min(u);
            min_v = min_v.min(v);
            max_u = max_u.max(u);
            max_v = max_v.max(v);
        }
    }
    if seen {
        Some(UvBounds {
            min_u,
            min_v,
            max_u,
            max_v,
        })
    } else {
        None
    }
}

fn quantize_key(u: f32, v: f32) -> (i64, i64) {
    ((u * 10000.0).round() as i64, (v * 10000.0).round() as i64)
}

fn uf_find(parent: &mut [usize], a: usize) -> usize {
    let mut root = a;
    while parent[root] != root {
        root = parent[root];
    }
    let mut cur = a;
    while parent[cur] != root {
        let next = parent[cur];
        parent[cur] = root;
        cur = next;
    }
    root
}

fn uf_union(parent: &mut [usize], a: usize, b: usize) {
    let ra = uf_find(parent, a);
    let rb = uf_find(parent, b);
    if ra != rb {
        parent[rb] = ra;
    }
}

pub fn uv_islands(tris: &[UvTriangle]) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..tris.len()).collect();
    let mut edge_owners: HashMap<((i64, i64), (i64, i64)), usize> = HashMap::new();

    for (tri_idx, tri) in tris.iter().enumerate() {
        for i in 0..3 {
            let a = tri.uv[i];
            let b = tri.uv[(i + 1) % 3];
            let ka = quantize_key(a[0], a[1]);
            let kb = quantize_key(b[0], b[1]);
            let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
            if let Some(&owner) = edge_owners.get(&key) {
                uf_union(&mut parent, owner, tri_idx);
            } else {
                edge_owners.insert(key, tri_idx);
            }
        }
    }

    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..tris.len() {
        let root = uf_find(&mut parent, i);
        groups.entry(root).or_default().push(i);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().collect();
    out.sort_by(|a, b| b.len().cmp(&a.len()));
    out
}

pub fn transform_uv_island(
    tris: &[UvTriangle],
    island: &[usize],
    transform: &UvIslandTransform,
) -> Vec<UvTriangle> {
    let selected: HashSet<usize> = island.iter().copied().collect();
    let subset: Vec<UvTriangle> = island
        .iter()
        .filter_map(|&idx| tris.get(idx).cloned())
        .collect();
    let (pivot_u, pivot_v) = uv_bounds(&subset)
        .map(|b| ((b.min_u + b.max_u) * 0.5, (b.min_v + b.max_v) * 0.5))
        .unwrap_or((0.0, 0.0));
    let angle = transform.rotate_deg.to_radians();
    let (sin, cos) = angle.sin_cos();
    let scale = transform.scale;
    let [du, dv] = transform.translate;

    tris.iter()
        .enumerate()
        .map(|(idx, tri)| {
            if !selected.contains(&idx) {
                return tri.clone();
            }
            let mut next = [[0.0f32; 2]; 3];
            for (k, [u, v]) in tri.uv.iter().enumerate() {
                let dx = (u - pivot_u) * scale;
                let dy = (v - pivot_v) * scale;
                let rx = dx * cos - dy * sin;
                let ry = dx * sin + dy * cos;
                next[k] = [pivot_u + rx + du, pivot_v + ry + dv];
            }
            UvTriangle { uv: next }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UvEditorState {
    pub triangles: Vec<UvTriangle>,
    pub selected_island: Option<usize>,
    pub method: UvUnwrapMethod,
    pub sculpt_brush: UvSculptBrush,
    pub sculpt_radius: f32,
    pub sculpt_strength: f32,
    pub last_action: Option<String>,
}

impl Default for UvEditorState {
    fn default() -> Self {
        Self {
            triangles: Vec::new(),
            selected_island: None,
            method: UvUnwrapMethod::Lscm,
            sculpt_brush: UvSculptBrush::Grab,
            sculpt_radius: 0.15,
            sculpt_strength: 0.5,
            last_action: None,
        }
    }
}

impl UvEditorState {
    pub fn island_count(&self) -> usize {
        uv_islands(&self.triangles).len()
    }

    pub fn bounds(&self) -> Option<UvBounds> {
        uv_bounds(&self.triangles)
    }

    pub fn record_action(&mut self, action: UvAction) {
        let label = match action {
            UvAction::Unwrap { method } => format!("Unwrap ({})", method.label()),
            UvAction::PackExact => "Pack Exact".to_string(),
            UvAction::Arrange => "Arrange".to_string(),
            UvAction::Align { mode } => format!("Align ({mode:?})"),
            UvAction::Sculpt {
                brush,
                radius,
                strength,
            } => format!("Sculpt {} r={radius:.2} s={strength:.2}", brush.label()),
            UvAction::MarkSeam => "Mark Seam".to_string(),
            UvAction::ExportLayout { format } => format!("Export {}", format.to_ascii_uppercase()),
        };
        self.last_action = Some(label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_connected_uv_islands_and_transforms_pivot() {
        let tris = vec![
            UvTriangle {
                uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            },
            UvTriangle {
                uv: [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            },
            UvTriangle {
                uv: [[2.0, 0.0], [3.0, 0.0], [2.5, 1.0]],
            },
        ];
        let islands = uv_islands(&tris);
        assert_eq!(islands.len(), 2);
        assert_eq!(islands[0].len(), 2);
        assert_eq!(islands[1].len(), 1);

        let moved = transform_uv_island(
            &tris,
            &islands[1],
            &UvIslandTransform {
                translate: [1.0, 0.5],
                rotate_deg: 0.0,
                scale: 1.0,
            },
        );
        assert!((moved[2].uv[0][0] - 3.0).abs() < 1e-5);
        assert!((moved[2].uv[0][1] - 0.5).abs() < 1e-5);
        assert_eq!(moved[0], tris[0]);
    }
}
