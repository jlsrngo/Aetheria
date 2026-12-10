//! Primitive generators: sheet (`geometry::core::model::primitives::sheet`, parity G42 split).

use super::*;
use super::tube_loft::catmull_rom_vec3;
use super::loft_refine::*;

/// Bicubic Catmull-Rom smooth parametric surface patch built from a coarse `rows x cols` control grid,
/// subdivided by `subdiv` along both U (respecting `wrap_u`) and V before watertight thickening.
pub fn make_sheet_smooth(
    grid: &[Vec<Vec3>],
    subdiv: usize,
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if subdiv <= 1 || grid.len() < 2 {
        return make_sheet(grid, thickness, wrap_u, op_id);
    }
    let rows = grid.len();
    let cols = grid[0].len();
    if rows < 2 || cols < 2 {
        return make_sheet(grid, thickness, wrap_u, op_id);
    }
    for (r, row) in grid.iter().enumerate() {
        if row.len() != cols {
            return Err(format!("sheet row {r} has {} points, expected {cols}", row.len()));
        }
    }
    let sub = subdiv.clamp(2, 8);
    // 1. Subdivide along U (columns) for each row
    let mut u_rows: Vec<Vec<Vec3>> = Vec::with_capacity(rows);
    for row in grid {
        let mut out_row = Vec::new();
        let spans = if wrap_u { cols } else { cols - 1 };
        for c in 0..spans {
            let p0 = if wrap_u { row[(c + cols - 1) % cols] } else { row[c.saturating_sub(1)] };
            let p1 = row[c];
            let p2 = row[(c + 1) % cols];
            let p3 = if wrap_u { row[(c + 2) % cols] } else { row[(c + 2).min(cols - 1)] };
            let k_end = if !wrap_u && c + 1 == spans { sub + 1 } else { sub };
            for k in 0..k_end {
                let t = k as f64 / sub as f64;
                out_row.push(catmull_rom_vec3(p0, p1, p2, p3, t));
            }
        }
        u_rows.push(out_row);
    }
    let new_cols = u_rows[0].len();
    // 2. Subdivide along V (rows) for each column
    let mut final_grid: Vec<Vec<Vec3>> = Vec::new();
    for r in 0..(rows - 1) {
        let r0 = r.saturating_sub(1);
        let r1 = r;
        let r2 = r + 1;
        let r3 = (r + 2).min(rows - 1);
        let k_end = if r + 1 == rows - 1 { sub + 1 } else { sub };
        for k in 0..k_end {
            let t = k as f64 / sub as f64;
            let mut row_pts = Vec::with_capacity(new_cols);
            for c in 0..new_cols {
                row_pts.push(catmull_rom_vec3(
                    u_rows[r0][c],
                    u_rows[r1][c],
                    u_rows[r2][c],
                    u_rows[r3][c],
                    t,
                ));
            }
            final_grid.push(row_pts);
        }
    }
    make_sheet(&final_grid, thickness, wrap_u, op_id)
}

/// Watertight thickened 3D parametric surface sheet built from a `rows x cols` grid of 3D points
/// with separable Catmull-Rom bicubic interpolation on curved grids within the default face budget.
/// When `wrap_u == false`, emits an open-edged curved cloth/panel/cape/canopy patch (genus 0)
/// sealed cleanly along all four rims. When `wrap_u == true`, wraps seamlessly around the U
/// columns to form a draped 3D mantle/poncho/skirt (genus 1) with arbitrary non-planar rims.
pub fn make_sheet(
    grid: &[Vec<Vec3>],
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    make_sheet_with_budget(grid, thickness, wrap_u, op_id, 200_000).map(|(m, _)| m)
}

/// Watertight 3D surface sheet with explicit `max_faces_per_part` budget cap, returning any
/// adaptive-budget warning alongside the built `PolyMesh`.
pub fn make_sheet_with_budget(
    grid: &[Vec<Vec3>],
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
    max_faces_per_part: usize,
) -> Result<(PolyMesh, Option<String>), String> {
    let (refined, warning) = refine_sheet_grid(grid, wrap_u, max_faces_per_part);
    let m = make_sheet_inner(&refined, thickness, wrap_u, op_id)?;
    Ok((m, warning))
}

fn make_sheet_inner(
    grid: &[Vec<Vec3>],
    thickness: f64,
    wrap_u: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let rows = grid.len();
    if rows < 2 {
        return Err("sheet requires at least 2 rows of 3D points".into());
    }
    let cols = grid[0].len();
    let min_cols = if wrap_u { 3 } else { 2 };
    if cols < min_cols {
        return Err(format!("sheet requires at least {min_cols} columns per row (got {cols})"));
    }
    if rows * cols > 65_536 {
        return Err(format!("sheet grid too large ({rows}x{cols} > 65536 vertices)"));
    }
    for (r, row) in grid.iter().enumerate() {
        if row.len() != cols {
            return Err(format!(
                "sheet row {r} has {} points, expected uniform {cols}",
                row.len()
            ));
        }
        for p in row {
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return Err("sheet grid contains non-finite coordinates".into());
            }
        }
    }
    if !thickness.is_finite() || thickness <= 1e-6 {
        return Err(format!("sheet thickness must be finite and > 0 (got {thickness})"));
    }

    let n_u = if wrap_u { cols } else { cols - 1 };
    let mut normals = vec![vec![Vec3::ZERO; cols]; rows];
    for r in 0..(rows - 1) {
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            let p00 = grid[r][c];
            let p01 = grid[r][cn];
            let p11 = grid[r + 1][cn];
            let p10 = grid[r + 1][c];
            let qn = (p01 - p00).cross(p11 - p00) + (p11 - p00).cross(p10 - p00);
            if qn.len_sq() > 1e-24 {
                normals[r][c] += qn;
                normals[r][cn] += qn;
                normals[r + 1][cn] += qn;
                normals[r + 1][c] += qn;
            }
        }
    }

    let mut any_valid_n = Vec3::Z;
    'find_valid: for row in normals.iter().take(rows) {
        for n in row.iter().take(cols) {
            if n.len_sq() > 1e-24 {
                any_valid_n = n.normalized();
                break 'find_valid;
            }
        }
    }

    let half_t = 0.5 * thickness;
    let mut m = PolyMesh::new();
    let mut front = vec![vec![0usize; cols]; rows];
    let mut back = vec![vec![0usize; cols]; rows];
    for r in 0..rows {
        for c in 0..cols {
            let n = if normals[r][c].len_sq() > 1e-24 {
                normals[r][c].normalized()
            } else {
                let mut fb = Vec3::ZERO;
                for (dr, dc) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nr = r as isize + dr;
                    let nc = c as isize + dc;
                    if nr >= 0 && nr < rows as isize && nc >= 0 && nc < cols as isize {
                        let cand = normals[nr as usize][nc as usize];
                        if cand.len_sq() > 1e-24 {
                            fb += cand.normalized();
                        }
                    }
                }
                if fb.len_sq() > 1e-24 { fb.normalized() } else { any_valid_n }
            };
            let p = grid[r][c];
            front[r][c] = m.add_vert(p + n * half_t);
            back[r][c] = m.add_vert(p - n * half_t);
        }
    }

    for r in 0..(rows - 1) {
        for c in 0..n_u {
            let cn = (c + 1) % cols;
            m.add_face(
                smallvec![front[r][c], front[r][cn], front[r + 1][cn], front[r + 1][c]],
                op_id,
                Some("front"),
            );
            m.add_face(
                smallvec![back[r][c], back[r + 1][c], back[r + 1][cn], back[r][cn]],
                op_id,
                Some("back"),
            );
        }
    }

    let last_r = rows - 1;
    for c in 0..n_u {
        let cn = (c + 1) % cols;
        m.add_face(
            smallvec![front[0][c], back[0][c], back[0][cn], front[0][cn]],
            op_id,
            Some("rim"),
        );
        m.add_face(
            smallvec![front[last_r][c], front[last_r][cn], back[last_r][cn], back[last_r][c]],
            op_id,
            Some("rim"),
        );
    }

    if !wrap_u {
        let last_c = cols - 1;
        for r in 0..(rows - 1) {
            m.add_face(
                smallvec![front[r][0], front[r + 1][0], back[r + 1][0], back[r][0]],
                op_id,
                Some("rim"),
            );
            m.add_face(
                smallvec![front[r][last_c], back[r][last_c], back[r + 1][last_c], front[r + 1][last_c]],
                op_id,
                Some("rim"),
            );
        }
    }

    m.ensure_outward_winding();
    Ok(m)
}

