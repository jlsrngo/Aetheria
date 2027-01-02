use crate::construction::ir::{
    ComponentNode, ConstructionIr, GeometryIntent, MaterialSpec, SpatialRelation,
};
use crate::construction::measure_doc::{apply_measure_doc_to_ir, MeasureDoc};
use geometry::core::PolyMesh;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const EMBEDDED_PARAMETRIC_MAPS_JSON: &str = include_str!("../../assets/parametric_maps.json");

fn default_scale() -> f64 {
    1.0
}

fn default_round_decimals() -> u32 {
    3
}

fn default_part_id() -> String {
    "subject".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricRule {
    pub param: String,
    pub source: String,
    #[serde(default)]
    pub pre_offset: f64,
    #[serde(default = "default_scale")]
    pub scale: f64,
    #[serde(default)]
    pub offset: f64,
    pub min: f64,
    pub max: f64,
    #[serde(default)]
    pub fallback_source: Option<String>,
    #[serde(default = "default_scale")]
    pub fallback_scale: f64,
    #[serde(default)]
    pub fallback_min: Option<f64>,
    #[serde(default)]
    pub fallback_max: Option<f64>,
    #[serde(default)]
    pub divide_by: Option<String>,
    #[serde(default)]
    pub divide_min: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricMaterialDefaults {
    pub name: String,
    pub fallback_color: [f64; 3],
    pub metallic: f64,
    pub roughness: f64,
    pub alpha: f64,
    pub double_sided: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormaDerivedVar {
    pub name: String,
    pub expr: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormaPipeRecipe {
    #[serde(default = "default_part_id")]
    pub output_part: String,
    #[serde(default)]
    pub defaults: BTreeMap<String, f64>,
    #[serde(default)]
    pub derived_vars: Vec<FormaDerivedVar>,
    pub script_lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricBuilderMap {
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub morph_rules: Vec<ParametricRule>,
    #[serde(default)]
    pub measure_rules: Vec<ParametricRule>,
    #[serde(default)]
    pub measure_defaults: Map<String, Value>,
    #[serde(default = "default_round_decimals")]
    pub round_decimals: u32,
    #[serde(default = "default_part_id")]
    pub default_part_id: String,
    #[serde(default)]
    pub default_material: Option<ParametricMaterialDefaults>,
    #[serde(default)]
    pub forma_pipe_recipe: Option<FormaPipeRecipe>,
}

impl ParametricBuilderMap {
    pub fn matches_id(&self, query: &str) -> bool {
        let q = query.trim().to_ascii_lowercase();
        self.id.eq_ignore_ascii_case(&q)
            || self.aliases.iter().any(|a| a.eq_ignore_ascii_case(&q))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricMapCatalog {
    pub version: u32,
    pub builders: Vec<ParametricBuilderMap>,
}

impl ParametricMapCatalog {
    pub fn load_embedded() -> Self {
        serde_json::from_str(EMBEDDED_PARAMETRIC_MAPS_JSON)
            .expect("embedded parametric_maps.json must parse")
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        serde_json::from_str(raw)
            .map_err(|e| format!("[CHECK] Invalid parametric map catalog JSON: {e}"))
    }

    pub fn find(&self, builder_id: &str) -> Option<&ParametricBuilderMap> {
        self.builders.iter().find(|b| b.matches_id(builder_id))
    }

    pub fn list_ids(&self) -> Vec<String> {
        self.builders.iter().map(|b| b.id.clone()).collect()
    }

    pub fn register(&mut self, map: ParametricBuilderMap) {
        if let Some(pos) = self.builders.iter().position(|b| b.id == map.id) {
            self.builders[pos] = map;
        } else {
            self.builders.push(map);
        }
    }
}

fn clamp_bounds(val: f64, lo: f64, hi: f64) -> f64 {
    if val < lo {
        lo
    } else if val > hi {
        hi
    } else {
        val
    }
}

fn lookup_dotted_f64(root: &Value, path: &str) -> Option<f64> {
    let mut cur = root;
    for seg in path.split('.') {
        cur = cur.get(seg)?;
    }
    cur.as_f64().filter(|v| v.is_finite())
}

pub fn apply_morph_rules(spec: &Value, map: &ParametricBuilderMap) -> Value {
    let mut out = spec.as_object().cloned().unwrap_or_default();
    for rule in &map.morph_rules {
        if let Some(raw) = lookup_dotted_f64(spec, &rule.source) {
            let mapped = clamp_bounds(
                (raw + rule.pre_offset) * rule.scale + rule.offset,
                rule.min,
                rule.max,
            );
            if let Some(num) = serde_json::Number::from_f64(mapped) {
                out.insert(rule.param.clone(), Value::Number(num));
            }
        }
    }
    Value::Object(out)
}

fn slice_width_near(doc: &MeasureDoc, target_z: f64) -> Option<f64> {
    doc.slice_widths
        .iter()
        .min_by(|a, b| {
            (a.z_frac - target_z)
                .abs()
                .total_cmp(&(b.z_frac - target_z).abs())
        })
        .map(|s| s.width_ratio)
}

fn resolve_measure_source(doc: &MeasureDoc, source: &str) -> Option<f64> {
    if let Some(z_str) = source.strip_prefix("slice_width@") {
        let z_frac = z_str.parse::<f64>().ok()?;
        return slice_width_near(doc, z_frac);
    }
    match source {
        "reference_height_m" => Some(doc.reference_height_m),
        "aspect_ratio" => Some(doc.aspect_ratio),
        "depth_ratio" => doc.depth_ratio,
        "symmetry_x" => doc.symmetry_x,
        _ => None,
    }
}

fn round_decimals(v: f64, decimals: u32) -> f64 {
    let factor = 10_f64.powi(decimals as i32);
    (v * factor).round() / factor
}

pub fn derive_spec_from_measure(
    doc: &MeasureDoc,
    map: &ParametricBuilderMap,
    overrides: Option<&Value>,
) -> Value {
    let mut out = map.measure_defaults.clone();
    for rule in &map.measure_rules {
        let primary = resolve_measure_source(doc, &rule.source);
        let base_val = match primary {
            Some(v) => Some(v),
            None => rule.fallback_source.as_deref().and_then(|fb| {
                let raw_fb = resolve_measure_source(doc, fb)? * rule.fallback_scale;
                let clamped = match (rule.fallback_min, rule.fallback_max) {
                    (Some(lo), Some(hi)) => clamp_bounds(raw_fb, lo, hi),
                    _ => raw_fb,
                };
                Some(clamped)
            }),
        };
        let Some(mut val) = base_val else {
            continue;
        };
        if let Some(div_src) = rule.divide_by.as_deref() {
            if let Some(div_raw) = resolve_measure_source(doc, div_src) {
                let denom = match rule.divide_min {
                    Some(dmin) => div_raw.max(dmin),
                    None => div_raw,
                };
                if denom.abs() > 1e-12 {
                    val /= denom;
                }
            }
        }
        let mapped = clamp_bounds(
            (val + rule.pre_offset) * rule.scale + rule.offset,
            rule.min,
            rule.max,
        );
        let rounded = round_decimals(mapped, map.round_decimals);
        if let Some(num) = serde_json::Number::from_f64(rounded) {
            out.insert(rule.param.clone(), Value::Number(num));
        }
    }

    if let Some(ov) = overrides.and_then(Value::as_object) {
        for (k, v) in ov {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

pub fn build_parametric_ir_from_measure(
    object_id: &str,
    builder_id: &str,
    doc: &MeasureDoc,
    overrides: Option<&Value>,
    catalog: &ParametricMapCatalog,
) -> Result<ConstructionIr, String> {
    let map = catalog.find(builder_id).ok_or_else(|| {
        format!(
            "[CHECK] Unknown parametric builder '{}' (registered: {:?})",
            builder_id,
            catalog.list_ids()
        )
    })?;
    let spec = derive_spec_from_measure(doc, map, overrides);
    let mut materials = BTreeMap::new();
    let mat_name = if let Some(ref dm) = map.default_material {
        let color = doc
            .palette
            .first()
            .map(|s| s.rgb)
            .unwrap_or(dm.fallback_color);
        materials.insert(
            dm.name.clone(),
            MaterialSpec {
                color,
                metallic: dm.metallic,
                roughness: dm.roughness,
                alpha: dm.alpha,
                double_sided: dm.double_sided,
            },
        );
        Some(dm.name.clone())
    } else {
        None
    };

    let part_id = map.default_part_id.clone();
    let mut ir = ConstructionIr {
        object_id: object_id.to_string(),
        description: format!(
            "Parametric builder '{}' compiled from MeasureDoc ({})",
            map.id, doc.source
        ),
        unit: "m".to_string(),
        materials,
        components: vec![ComponentNode {
            id: part_id.clone(),
            role: part_id.clone(),
            parent: None,
            geometry: GeometryIntent::ParametricSpec {
                builder: map.id.clone(),
                spec,
                include_attachments: None,
            },
            modifiers: vec![],
            placement: SpatialRelation::default(),
            material: mat_name,
            rig_group: None,
        }],
        ..ConstructionIr::default()
    };

    apply_measure_doc_to_ir(&mut ir, doc, &part_id, &BTreeMap::new())?;
    Ok(ir)
}

struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    vars: &'a BTreeMap<String, f64>,
}

impl<'a> ExprParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_add(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            match self.bytes[self.pos] {
                b'+' => {
                    self.pos += 1;
                    lhs += self.parse_mul()?;
                }
                b'-' => {
                    self.pos += 1;
                    lhs -= self.parse_mul()?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            match self.bytes[self.pos] {
                b'*' => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                b'/' => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs.abs() < 1e-12 {
                        return Err("[CHECK] recipe expression division by zero".into());
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        self.skip_ws();
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'-' {
            self.pos += 1;
            return Ok(-self.parse_unary()?);
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'+' {
            self.pos += 1;
            return self.parse_unary();
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return Err("[CHECK] unexpected end of recipe expression".into());
        }
        if self.bytes[self.pos] == b'(' {
            self.pos += 1;
            let v = self.parse_add()?;
            self.skip_ws();
            if self.pos >= self.bytes.len() || self.bytes[self.pos] != b')' {
                return Err("[CHECK] missing ')' in recipe expression".into());
            }
            self.pos += 1;
            return Ok(v);
        }
        let start = self.pos;
        if self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'.' {
            while self.pos < self.bytes.len()
                && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'.')
            {
                self.pos += 1;
            }
            let s = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|e| format!("[CHECK] utf8 error in recipe expr: {e}"))?;
            return s
                .parse::<f64>()
                .map_err(|e| format!("[CHECK] invalid number '{s}' in recipe expr: {e}"));
        }
        if self.bytes[self.pos].is_ascii_alphabetic() || self.bytes[self.pos] == b'_' {
            while self.pos < self.bytes.len()
                && (self.bytes[self.pos].is_ascii_alphanumeric() || self.bytes[self.pos] == b'_')
            {
                self.pos += 1;
            }
            let ident = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|e| format!("[CHECK] utf8 error in recipe ident: {e}"))?;
            return self
                .vars
                .get(ident)
                .copied()
                .ok_or_else(|| format!("[CHECK] unknown variable '{ident}' in recipe expression"));
        }
        Err(format!(
            "[CHECK] unexpected token '{}' in recipe expression",
            self.bytes[self.pos] as char
        ))
    }
}

pub fn eval_recipe_expr(expr: &str, vars: &BTreeMap<String, f64>) -> Result<f64, String> {
    let mut parser = ExprParser {
        bytes: expr.as_bytes(),
        pos: 0,
        vars,
    };
    let val = parser.parse_add()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "[CHECK] trailing tokens in recipe expression '{expr}'"
        ));
    }
    if !val.is_finite() {
        return Err(format!(
            "[CHECK] non-finite value from recipe expression '{expr}'"
        ));
    }
    Ok(val)
}

pub fn render_forma_pipe_recipe(
    recipe: &FormaPipeRecipe,
    mapped_spec: &Value,
) -> Result<String, String> {
    let mut vars: BTreeMap<String, f64> = recipe.defaults.clone();
    if let Some(obj) = mapped_spec.as_object() {
        for (k, v) in obj {
            if let Some(n) = v.as_f64() {
                if n.is_finite() {
                    vars.insert(k.clone(), n);
                }
            } else if let Some(b) = v.as_bool() {
                vars.insert(k.clone(), if b { 1.0 } else { 0.0 });
            }
        }
    }
    for dv in &recipe.derived_vars {
        let val = eval_recipe_expr(&dv.expr, &vars)?;
        vars.insert(dv.name.clone(), val);
    }

    let mut rendered_lines = Vec::with_capacity(recipe.script_lines.len());
    for line in &recipe.script_lines {
        let mut out = String::with_capacity(line.len() + 32);
        let mut rest = line.as_str();
        while let Some(open) = rest.find("{{") {
            out.push_str(&rest[..open]);
            let after_open = &rest[open + 2..];
            let Some(close) = after_open.find("}}") else {
                return Err(format!("[CHECK] unclosed '{{{{' in recipe line: {line}"));
            };
            let key = after_open[..close].trim();
            let val = vars.get(key).copied().ok_or_else(|| {
                format!("[CHECK] unresolved placeholder '{{{{{key}}}}}' in recipe line: {line}")
            })?;
            let formatted = if (val - val.round()).abs() < 1e-9 && val.abs() < 1e9 {
                format!("{}", val.round() as i64)
            } else {
                format!("{val:.6}")
            };
            out.push_str(&formatted);
            rest = &after_open[close + 2..];
        }
        out.push_str(rest);
        rendered_lines.push(out);
    }
    Ok(rendered_lines.join("\n"))
}

pub fn materialize_forma_pipe_recipe(
    recipe: &FormaPipeRecipe,
    mapped_spec: &Value,
) -> Result<PolyMesh, String> {
    let script = render_forma_pipe_recipe(recipe, mapped_spec)?;
    let mut scene = geometry::lang::session::new_sandboxed_forma_scene();
    scene.strict_manifold = false;
    geometry::lang::pipeline::eval_pipe(&mut scene, &script)
        .map_err(|e| format!("[CHECK] formaPipeRecipe eval failed: {e}\nscript:\n{script}"))?;
    if !recipe.output_part.trim().is_empty() {
        if let Ok(mesh) = scene.get_part(recipe.output_part.trim()) {
            return Ok((**mesh).clone());
        }
    }
    scene
        .merged_scene_mesh()
        .map_err(|e| format!("[CHECK] formaPipeRecipe produced no mesh: {e}"))
}

pub type ParametricBuilderFn = Box<dyn Fn(&Value, u32) -> Result<PolyMesh, String> + Send + Sync>;

pub struct ParametricBuilderRegistry {
    catalog: ParametricMapCatalog,
    custom_builders: BTreeMap<String, ParametricBuilderFn>,
}

impl ParametricBuilderRegistry {
    pub fn with_embedded_catalog() -> Self {
        Self {
            catalog: ParametricMapCatalog::load_embedded(),
            custom_builders: BTreeMap::new(),
        }
    }

    pub fn catalog(&self) -> &ParametricMapCatalog {
        &self.catalog
    }

    pub fn register_builder<F>(&mut self, map: ParametricBuilderMap, builder_fn: F)
    where
        F: Fn(&Value, u32) -> Result<PolyMesh, String> + Send + Sync + 'static,
    {
        let canonical = map.id.to_ascii_lowercase();
        self.catalog.register(map);
        self.custom_builders.insert(canonical, Box::new(builder_fn));
    }

    pub fn materialize(
        &self,
        builder_id: &str,
        spec: &Value,
        op_id: u32,
    ) -> Result<PolyMesh, String> {
        let Some(map) = self.catalog.find(builder_id) else {
            return Err(format!(
                "[CHECK] Unsupported ParametricSpec builder '{}' (registered: {:?})",
                builder_id,
                self.catalog.list_ids()
            ));
        };
        let mapped = apply_morph_rules(spec, map);
        let canonical = map.id.to_ascii_lowercase();
        if let Some(custom) = self.custom_builders.get(&canonical) {
            return custom(&mapped, op_id);
        }
        if let Some(ref recipe) = map.forma_pipe_recipe {
            return materialize_forma_pipe_recipe(recipe, &mapped);
        }
        geometry::core::primitives::build_registered_parametric(&map.id, &mapped, op_id)
            .map_err(|e| format!("[CHECK] {e}"))
    }
}

pub fn materialize_parametric_spec(
    builder_id: &str,
    spec: &Value,
    op_id: u32,
) -> Result<PolyMesh, String> {
    ParametricBuilderRegistry::with_embedded_catalog().materialize(builder_id, spec, op_id)
}
