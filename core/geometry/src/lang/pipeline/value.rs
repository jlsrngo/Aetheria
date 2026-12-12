//! Pipeline value type and typed accessors.
use super::prelude::*;

#[derive(Debug, Clone)]
pub(crate) enum Val {
    Num(f64),
    Bool(bool),
    Str(String),
    List(Vec<Val>),
    Mesh(PolyMesh),
}

impl Val {
    pub(crate) fn as_num(&self, ctx: &str) -> Result<f64, String> {
        match self {
            Val::Num(n) => Ok(*n),
            _ => Err(format!("{ctx}: expected number")),
        }
    }
    pub(crate) fn as_bool(&self, ctx: &str) -> Result<bool, String> {
        match self {
            Val::Bool(b) => Ok(*b),
            Val::Num(n) => Ok(*n != 0.0),
            _ => Err(format!("{ctx}: expected bool")),
        }
    }
    pub(crate) fn as_str(&self, ctx: &str) -> Result<&str, String> {
        match self {
            Val::Str(s) => Ok(s.as_str()),
            _ => Err(format!("{ctx}: expected string")),
        }
    }
    pub(crate) fn as_vec3(&self, ctx: &str) -> Result<Vec3, String> {
        match self {
            Val::List(v) if v.len() == 3 => Ok(Vec3::new(
                v[0].as_num(ctx)?,
                v[1].as_num(ctx)?,
                v[2].as_num(ctx)?,
            )),
            _ => Err(format!("{ctx}: expected 3-tuple (x, y, z)")),
        }
    }
    pub(crate) fn as_rgba(&self, ctx: &str) -> Result<[f32; 4], String> {
        match self {
            Val::List(v) if v.len() == 3 => Ok([
                v[0].as_num(ctx)? as f32,
                v[1].as_num(ctx)? as f32,
                v[2].as_num(ctx)? as f32,
                1.0,
            ]),
            Val::List(v) if v.len() == 4 => Ok([
                v[0].as_num(ctx)? as f32,
                v[1].as_num(ctx)? as f32,
                v[2].as_num(ctx)? as f32,
                v[3].as_num(ctx)? as f32,
            ]),
            _ => Err(format!(
                "{ctx}: expected RGB (r, g, b) or RGBA (r, g, b, a) tuple"
            )),
        }
    }
    pub(crate) fn as_vec3_list(&self, ctx: &str) -> Result<Vec<Vec3>, String> {
        match self {
            Val::List(v) if v.len() == 3 && matches!(v[0], Val::Num(_)) => {
                Ok(vec![self.as_vec3(ctx)?])
            }
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    out.push(it.as_vec3(ctx)?);
                }
                Ok(out)
            }
            _ => Err(format!("{ctx}: expected (x,y,z) or [(x,y,z), ...]")),
        }
    }
    pub(crate) fn as_vec2_list(&self, ctx: &str) -> Result<Vec<(f64, f64)>, String> {
        match self {
            Val::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    match it {
                        Val::List(p) if p.len() == 2 => {
                            out.push((p[0].as_num(ctx)?, p[1].as_num(ctx)?));
                        }
                        _ => return Err(format!("{ctx}: expected list of (a, b) pairs")),
                    }
                }
                Ok(out)
            }
            _ => Err(format!("{ctx}: expected list of (a, b) pairs")),
        }
    }
    pub(crate) fn as_usize_list(&self, ctx: &str) -> Result<Vec<usize>, String> {
        let parse_one = |v: &Val| -> Result<usize, String> {
            let n = v.as_num(ctx)?;
            if !n.is_finite() || n < 0.0 || n.fract().abs() > 1e-9 {
                return Err(format!("{ctx}: indices must be non-negative whole numbers"));
            }
            Ok(n.round() as usize)
        };
        match self {
            Val::Num(_) => Ok(vec![parse_one(self)?]),
            Val::List(items) => items.iter().map(parse_one).collect(),
            _ => Err(format!("{ctx}: expected index or list of indices")),
        }
    }
    pub(crate) fn as_u32_list(&self, ctx: &str) -> Result<Vec<u32>, String> {
        self.as_usize_list(ctx)?
            .into_iter()
            .map(|i| u32::try_from(i).map_err(|_| format!("{ctx}: index {i} exceeds u32")))
            .collect()
    }
    pub(crate) fn as_mesh(&self, ctx: &str) -> Result<PolyMesh, String> {
        match self {
            Val::Mesh(m) => Ok(m.clone()),
            _ => Err(format!("{ctx}: expected mesh")),
        }
    }
}
