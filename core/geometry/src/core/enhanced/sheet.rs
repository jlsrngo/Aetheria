//! E2 — Enhanced Bicubic Interpolative Sheet Refinement (`enhanced/sheet.rs`).
//!
//! Separable Catmull-Rom bicubic interpolation with periodic `wrap_u` support.
//! Returns the original grid bit-identically for planar/ruled/bilinear grids (E2b),
//! preserves every original control grid point exactly, and obeys the D3 face budget.

use crate::enhanced::adaptive_face_budget;
use crate::math::Vec3;

#[inline]
fn catmull_rom_vec3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    let a = p1 * 2.0;
    let b = (p2 - p0) * t;
    let c = (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2;
    let d = (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3;
    (a + b + c + d) * 0.5
}

fn is_bilinear_grid(grid: &[Vec<Vec3>], wrap_u: bool) -> bool {
    let rows = grid.len();
    if rows < 2 {
        return true;
    }
    let cols = grid[0].len();
    if cols < 2 {
        return true;
    }
    if wrap_u && cols >= 3 {
        // Periodic wrapped cylinder/tube is curved along u unless degenerate
        return false;
    }
    // Check 2nd finite differences along columns (u) and rows (v)
    for row in grid {
        for c in 1..(cols.saturating_sub(1)) {
            let mid = (row[c - 1] + row[c + 1]) * 0.5;
            if (row[c] - mid).len() > 1e-9 {
                return false;
            }
        }
    }
    for r in 1..(rows.saturating_sub(1)) {
        for c in 0..cols {
            let mid = (grid[r - 1][c] + grid[r + 1][c]) * 0.5;
            if (grid[r][c] - mid).len() > 1e-9 {
                return false;
            }
        }
    }
    true
}

/// Refines a 3D sheet control grid with separable bicubic Catmull-Rom interpolation within D3 budget.
pub fn refine_sheet_grid_enhanced(
    grid: &[Vec<Vec3>],
    wrap_u: bool,
    max_faces_per_part: usize,
) -> (Vec<Vec<Vec3>>, Option<String>) {
    let rows = grid.len();
    if rows < 2 || grid[0].len() < 2 || is_bilinear_grid(grid, wrap_u) {
        return (grid.to_vec(), None);
    }
    let cols = grid[0].len();
    if grid.iter().any(|r| r.len() != cols) {
        return (grid.to_vec(), None);
    }

    let u_spans = if wrap_u { cols } else { cols - 1 };
    let v_spans = rows - 1;
    let upstream_quads = u_spans * v_spans;
    // Sheet has front + back + rim faces; 2x subdivision in both u & v = 4x quads (right at D3 4x budget)
    let upstream_faces = 2 * upstream_quads + 2 * (u_spans + v_spans);
    let budget = adaptive_face_budget(upstream_faces, max_faces_per_part);

    // Measure curvature ratio along u vs v so budget goes where the surface actually bends
    let mut u_bend = 0.0f64;
    for row in grid {
        for c in 0..u_spans {
            if !wrap_u && (c == 0 || c + 1 >= cols) {
                continue;
            }
            let prev = row[(c + cols - 1) % cols];
            let next = row[(c + 1) % cols];
            u_bend = u_bend.max((row[c] - (prev + next) * 0.5).len());
        }
    }
    let mut v_bend = 0.0f64;
    for r in 1..(rows.saturating_sub(1)) {
        for c in 0..cols {
            v_bend = v_bend.max((grid[r][c] - (grid[r - 1][c] + grid[r + 1][c]) * 0.5).len());
        }
    }

    let fits = |su: usize, sv: usize| -> bool {
        let q = (u_spans * su) * (v_spans * sv);
        let rim = if wrap_u { 2 * (u_spans * su) } else { 2 * (u_spans * su + v_spans * sv) };
        2 * q + rim <= budget
    };

    let (sub_u, sub_v, warning) = if v_bend < 1e-6 && u_bend >= 1e-6 {
        // Purely curved along u (e.g. cylindrical/draped wrap_u cloth): put full budget into u
        let mut su = 4usize;
        while su > 1 && !fits(su, 1) {
            su -= 1;
        }
        (su, 1usize, None)
    } else if u_bend < 1e-6 && v_bend >= 1e-6 {
        let mut sv = 4usize;
        while sv > 1 && !fits(1, sv) {
            sv -= 1;
        }
        (1usize, sv, None)
    } else if fits(2, 2) {
        (2usize, 2usize, None)
    } else if fits(2, 1) {
        (
            2,
            1,
            Some(format!(
                "sheet(Enhanced): bicubic refinement capped to 2x1 within budget {budget}"
            )),
        )
    } else {
        (
            1,
            1,
            Some(format!(
                "sheet(Enhanced): skipped refinement to stay within budget {budget}"
            )),
        )
    };

    if sub_u == 1 && sub_v == 1 {
        return (grid.to_vec(), warning);
    }

    // Step 1: Refine along u (columns)
    let mut row_refined: Vec<Vec<Vec3>> = Vec::with_capacity(rows);
    for row in grid {
        let mut new_row = Vec::with_capacity(if wrap_u {
            cols * sub_u
        } else {
            (cols - 1) * sub_u + 1
        });
        for c in 0..u_spans {
            // Exact original control point
            new_row.push(row[c]);
            let p0 = if wrap_u {
                row[(c + cols - 1) % cols]
            } else if c == 0 {
                if cols >= 3 {
                    row[0] * 3.0 - row[1] * 3.0 + row[2]
                } else {
                    row[0] * 2.0 - row[1]
                }
            } else {
                row[c - 1]
            };
            let p1 = row[c];
            let p2 = row[(c + 1) % cols];
            let p3 = if wrap_u {
                row[(c + 2) % cols]
            } else if c + 2 >= cols {
                if cols >= 3 {
                    row[cols - 1] * 3.0 - row[cols - 2] * 3.0 + row[cols - 3]
                } else {
                    row[cols - 1] * 2.0 - row[cols - 2]
                }
            } else {
                row[c + 2]
            };
            for s in 1..sub_u {
                let t = (s as f64) / (sub_u as f64);
                new_row.push(catmull_rom_vec3(p0, p1, p2, p3, t));
            }
        }
        if !wrap_u {
            new_row.push(row[cols - 1]);
        }
        row_refined.push(new_row);
    }

    if sub_v == 1 {
        return (row_refined, warning);
    }

    // Step 2: Refine along v (rows)
    let new_cols = row_refined[0].len();
    let mut out: Vec<Vec<Vec3>> = Vec::with_capacity((rows - 1) * sub_v + 1);
    for r in 0..v_spans {
        out.push(row_refined[r].clone());
        for s in 1..sub_v {
            let t = (s as f64) / (sub_v as f64);
            let mut interp_row = Vec::with_capacity(new_cols);
            for c in 0..new_cols {
                let p0 = if r == 0 {
                    if rows >= 3 {
                        row_refined[0][c] * 3.0 - row_refined[1][c] * 3.0 + row_refined[2][c]
                    } else {
                        row_refined[0][c] * 2.0 - row_refined[1][c]
                    }
                } else {
                    row_refined[r - 1][c]
                };
                let p1 = row_refined[r][c];
                let p2 = row_refined[r + 1][c];
                let p3 = if r + 2 >= rows {
                    if rows >= 3 {
                        row_refined[rows - 1][c] * 3.0 - row_refined[rows - 2][c] * 3.0
                            + row_refined[rows - 3][c]
                    } else {
                        row_refined[rows - 1][c] * 2.0 - row_refined[rows - 2][c]
                    }
                } else {
                    row_refined[r + 2][c]
                };
                interp_row.push(catmull_rom_vec3(p0, p1, p2, p3, t));
            }
            out.push(interp_row);
        }
    }
    out.push(row_refined[rows - 1].clone());

    (out, warning)
}
