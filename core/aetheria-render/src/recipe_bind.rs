use super::*;

impl<'de> Deserialize<'de> for ScalarBind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        parse_scalar_bind(&v).map_err(serde::de::Error::custom)
    }
}

pub(super) fn parse_scalar_bind(v: &Value) -> Result<ScalarBind, String> {
    if let Some(n) = v.as_f64() {
        let f = n as f32;
        if !f.is_finite() {
            return Err("[CHECK] Binding literal value must be a finite number".into());
        }
        return Ok(ScalarBind::Literal(f));
    }
    let Some(obj) = v.as_object() else {
        return Err("[CHECK] Scalar binding must be a literal number or {p/by} object".into());
    };
    if let Some(by_val) = obj.get("by") {
        reject_nested_binding_keys(obj, &["by", "map"], "{by, map}")?;
        let by = by_val
            .as_str()
            .ok_or("[CHECK] Binding 'by' must be a string")?
            .to_string();
        let map_obj = obj
            .get("map")
            .and_then(Value::as_object)
            .ok_or("[CHECK] Binding {by} must contain a 'map' object")?;
        let mut map = BTreeMap::new();
        for (k, mv) in map_obj {
            let num = mv.as_f64().ok_or_else(|| {
                format!("[CHECK] map['{k}'] value in scalar binding must be a literal number")
            })? as f32;
            if !num.is_finite() {
                return Err(format!("[CHECK] map['{k}'] value must be finite"));
            }
            map.insert(k.clone(), num);
        }
        return Ok(ScalarBind::ChoiceMap { by, map });
    }
    let Some(p_val) = obj.get("p") else {
        return Err("[CHECK] Object binding must start with key 'p' or 'by' (arbitrary expressions rejected)".into());
    };
    let p = p_val
        .as_str()
        .ok_or("[CHECK] Binding 'p' must be a parameter name string")?
        .to_string();
    if let Some(lin_val) = obj.get("lin") {
        reject_nested_binding_keys(obj, &["p", "lin"], "{p, lin}")?;
        let arr = lin_val
            .as_array()
            .ok_or("[CHECK] 'lin' must be array [a, b]")?;
        if arr.len() != 2 {
            return Err("[CHECK] 'lin' requires exactly 2 numbers [a, b]".into());
        }
        let a = arr[0]
            .as_f64()
            .ok_or("[CHECK] 'lin[0]' must be a literal number")? as f32;
        let b = arr[1]
            .as_f64()
            .ok_or("[CHECK] 'lin[1]' must be a literal number")? as f32;
        if !a.is_finite() || !b.is_finite() {
            return Err("[CHECK] 'lin' must contain finite numbers".into());
        }
        return Ok(ScalarBind::ParamLin { p, a, b });
    }
    reject_nested_binding_keys(obj, &["p", "mul", "add"], "{p, mul?, add?}")?;
    let mul = match obj.get("mul") {
        Some(mv) => {
            mv.as_f64()
                .ok_or("[CHECK] 'mul' must be a literal number (not an expression)")? as f32
        }
        None => 1.0,
    };
    let add = match obj.get("add") {
        Some(av) => {
            av.as_f64()
                .ok_or("[CHECK] 'add' must be a literal number (not an expression)")? as f32
        }
        None => 0.0,
    };
    if !mul.is_finite() || !add.is_finite() {
        return Err("[CHECK] 'mul'/'add' must be finite".into());
    }
    Ok(ScalarBind::ParamAffine { p, mul, add })
}

impl<'de> Deserialize<'de> for StringBind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        parse_string_bind(&v).map_err(serde::de::Error::custom)
    }
}

pub(super) fn parse_string_bind(v: &Value) -> Result<StringBind, String> {
    if let Some(s) = v.as_str() {
        return Ok(StringBind::Literal(s.to_string()));
    }
    let Some(obj) = v.as_object() else {
        return Err("[CHECK] String binding must be a literal string or {by, map}".into());
    };
    reject_nested_binding_keys(obj, &["by", "map"], "{by, map}")?;
    let by = obj
        .get("by")
        .and_then(Value::as_str)
        .ok_or("[CHECK] Binding 'by' must be a string")?
        .to_string();
    let map_obj = obj
        .get("map")
        .and_then(Value::as_object)
        .ok_or("[CHECK] Binding {by} must contain a 'map' object")?;
    let mut map = BTreeMap::new();
    for (k, mv) in map_obj {
        let s = mv.as_str().ok_or_else(|| {
            format!("[CHECK] map['{k}'] value in string binding must be a literal string")
        })?;
        map.insert(k.clone(), s.to_string());
    }
    Ok(StringBind::ChoiceMap { by, map })
}

pub(super) fn parse_event_val_bind(v: &Value) -> Result<EventValBind, String> {
    if let Some(b) = v.as_bool() {
        return Ok(EventValBind::Literal(EventValue::Bool(b)));
    }
    if let Some(s) = v.as_str() {
        return Ok(EventValBind::Literal(EventValue::Str(s.to_string())));
    }
    let Some(obj) = v.as_object() else {
        return Err("[CHECK] Event value must be a bool/string literal or {by, map}".into());
    };
    reject_nested_binding_keys(obj, &["by", "map"], "{by, map}")?;
    let by = obj
        .get("by")
        .and_then(Value::as_str)
        .ok_or("[CHECK] Binding 'by' must be a string")?
        .to_string();
    let map_obj = obj
        .get("map")
        .and_then(Value::as_object)
        .ok_or("[CHECK] Binding {by} must contain a 'map' object")?;
    let mut map = BTreeMap::new();
    for (k, mv) in map_obj {
        let ev = if let Some(b) = mv.as_bool() {
            EventValue::Bool(b)
        } else if let Some(s) = mv.as_str() {
            EventValue::Str(s.to_string())
        } else {
            return Err(format!(
                "[CHECK] Event map['{k}'] value must be a bool or string literal"
            ));
        };
        map.insert(k.clone(), ev);
    }
    Ok(EventValBind::ChoiceMap { by, map })
}

impl<'de> Deserialize<'de> for RecipeKeyDef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let arr = v.as_array().ok_or_else(|| {
            serde::de::Error::custom("[CHECK] Recipe key must be tuple [t, v, ease?]")
        })?;
        if !(2..=3).contains(&arr.len()) {
            return Err(serde::de::Error::custom(
                "[CHECK] Recipe key must have 2..=3 elements",
            ));
        }
        let t = parse_scalar_bind(&arr[0]).map_err(serde::de::Error::custom)?;
        let v_b = parse_scalar_bind(&arr[1]).map_err(serde::de::Error::custom)?;
        let ease = if arr.len() == 3 && !arr[2].is_null() {
            Some(parse_string_bind(&arr[2]).map_err(serde::de::Error::custom)?)
        } else {
            None
        };
        Ok(Self { t, v: v_b, ease })
    }
}

impl<'de> Deserialize<'de> for RecipeTvDef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let arr = v
            .as_array()
            .ok_or_else(|| serde::de::Error::custom("[CHECK] Time-value tuple must be [t, v]"))?;
        if arr.len() != 2 {
            return Err(serde::de::Error::custom(
                "[CHECK] Time-value tuple must have 2 elements [t, v]",
            ));
        }
        Ok(Self {
            t: parse_scalar_bind(&arr[0]).map_err(serde::de::Error::custom)?,
            v: parse_scalar_bind(&arr[1]).map_err(serde::de::Error::custom)?,
        })
    }
}

impl<'de> Deserialize<'de> for RecipeEventDef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let arr = v.as_array().ok_or_else(|| {
            serde::de::Error::custom("[CHECK] Recipe event must be tuple [t, ch, val]")
        })?;
        if arr.len() != 3 {
            return Err(serde::de::Error::custom(
                "[CHECK] Recipe event must have exactly 3 elements [t, ch, val]",
            ));
        }
        Ok(Self {
            t: parse_scalar_bind(&arr[0]).map_err(serde::de::Error::custom)?,
            ch: parse_string_bind(&arr[1]).map_err(serde::de::Error::custom)?,
            value: parse_event_val_bind(&arr[2]).map_err(serde::de::Error::custom)?,
        })
    }
}

impl ScalarBind {
    pub(super) fn eval(&self, env: &HashMap<&str, ResolvedParam>) -> f32 {
        match self {
            Self::Literal(x) => *x,
            Self::ParamLin { p, a, b } => match env.get(p.as_str()) {
                Some(ResolvedParam::Num(val, min, max)) => {
                    let norm = if (*max - *min).abs() < 1e-6 {
                        0.0
                    } else {
                        ((*val - *min) / (*max - *min)).clamp(0.0, 1.0)
                    };
                    *a + (*b - *a) * norm
                }
                _ => *a,
            },
            Self::ParamAffine { p, mul, add } => match env.get(p.as_str()) {
                Some(ResolvedParam::Num(val, _, _)) => *val * *mul + *add,
                _ => *add,
            },
            Self::ChoiceMap { by, map } => match env.get(by.as_str()) {
                Some(ResolvedParam::Choice(opt)) => map.get(opt).copied().unwrap_or(0.0),
                _ => 0.0,
            },
        }
    }

    pub(super) fn validate_against(
        &self,
        pmap: &HashMap<&str, &RecipeParamDef>,
        ctx: &str,
    ) -> Result<(), String> {
        match self {
            Self::Literal(_) => Ok(()),
            Self::ParamLin { p, .. } | Self::ParamAffine { p, .. } => match pmap.get(p.as_str()) {
                Some(RecipeParamDef::Number { .. }) => Ok(()),
                Some(RecipeParamDef::Choice { .. }) => Err(format!("[CHECK] {ctx}: parameter '{p}' has choice type, cannot be used in numeric {{p}} binding")),
                None => Err(format!("[CHECK] {ctx}: parameter '{p}' is not defined in recipe")),
            },
            Self::ChoiceMap { by, map } => validate_choice_map(pmap, by, map.keys().map(String::as_str), ctx),
        }
    }
}

impl StringBind {
    pub(super) fn eval(&self, env: &HashMap<&str, ResolvedParam>) -> String {
        match self {
            Self::Literal(s) => s.clone(),
            Self::ChoiceMap { by, map } => match env.get(by.as_str()) {
                Some(ResolvedParam::Choice(opt)) => map.get(opt).cloned().unwrap_or_default(),
                _ => String::new(),
            },
        }
    }

    pub(super) fn all_values(&self) -> Vec<&str> {
        match self {
            Self::Literal(s) => vec![s.as_str()],
            Self::ChoiceMap { map, .. } => map.values().map(String::as_str).collect(),
        }
    }

    pub(super) fn validate_against(
        &self,
        pmap: &HashMap<&str, &RecipeParamDef>,
        ctx: &str,
    ) -> Result<(), String> {
        match self {
            Self::Literal(_) => Ok(()),
            Self::ChoiceMap { by, map } => {
                validate_choice_map(pmap, by, map.keys().map(String::as_str), ctx)
            }
        }
    }
}

impl EventValBind {
    pub(super) fn eval(&self, env: &HashMap<&str, ResolvedParam>) -> EventValue {
        match self {
            Self::Literal(v) => v.clone(),
            Self::ChoiceMap { by, map } => match env.get(by.as_str()) {
                Some(ResolvedParam::Choice(opt)) => {
                    map.get(opt).cloned().unwrap_or(EventValue::Bool(false))
                }
                _ => EventValue::Bool(false),
            },
        }
    }

    pub(super) fn validate_against(
        &self,
        pmap: &HashMap<&str, &RecipeParamDef>,
        ctx: &str,
    ) -> Result<(), String> {
        match self {
            Self::Literal(_) => Ok(()),
            Self::ChoiceMap { by, map } => {
                validate_choice_map(pmap, by, map.keys().map(String::as_str), ctx)
            }
        }
    }
}

pub(super) fn validate_choice_map<'a>(
    pmap: &HashMap<&str, &RecipeParamDef>,
    by: &str,
    keys: impl Iterator<Item = &'a str>,
    ctx: &str,
) -> Result<(), String> {
    let Some(RecipeParamDef::Choice { options, .. }) = pmap.get(by) else {
        return Err(format!(
            "[CHECK] {ctx}: choice parameter '{by}' not found or is not a choice type"
        ));
    };
    let actual: HashSet<&str> = keys.collect();
    for opt in options {
        if !actual.contains(opt.as_str()) {
            return Err(format!(
                "[CHECK] {ctx}: map on '{by}' does not cover option '{opt}'"
            ));
        }
    }
    for k in actual {
        if !options.iter().any(|o| o == k) {
            return Err(format!(
                "[CHECK] {ctx}: map on '{by}' contains unknown option '{k}'"
            ));
        }
    }
    Ok(())
}

/// Returns unique `ControlChannels` `group` names touched by this compiled overlay.
pub fn touched_channel_groups(
    compiled: &CompiledChannelMotion,
    reg: &ControlChannels,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for tr in &compiled.doc.tracks {
        if let Ok(idx) = reg.index_of(&tr.ch) {
            if let Some(def) = reg.get(idx) {
                out.insert(def.group.clone());
            }
        }
    }
    for ev in &compiled.doc.events {
        out.insert(ev.ch.clone());
    }
    out
}

impl RecipeCatalog {
    pub fn from_json_str(raw: &str, reg: &ControlChannels) -> Result<Self, String> {
        let bundle: RecipeBundle = serde_json::from_str(raw).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("[CHECK]") {
                msg
            } else {
                format!("[CHECK] Failed to parse recipe bundle: {msg}")
            }
        })?;
        if bundle.version != 1 {
            return Err(format!(
                "[CHECK] Recipe bundle version={} must be 1",
                bundle.version
            ));
        }
        let mut by_id = HashMap::with_capacity(bundle.recipes.len());
        for (i, r) in bundle.recipes.iter().enumerate() {
            r.validate(reg)?;
            if by_id.insert(r.id.clone(), i).is_some() {
                return Err(format!("[CHECK] Duplicate recipe ID '{}' in bundle", r.id));
            }
        }
        Ok(Self {
            recipes: bundle.recipes,
            by_id,
        })
    }

    pub fn load_embedded() -> &'static Self {
        static CACHE: OnceLock<RecipeCatalog> = OnceLock::new();
        CACHE.get_or_init(|| {
            let reg = ControlChannels::load_embedded();
            Self::from_json_str(include_str!("../assets/recipes/bundle.json"), reg)
                .expect("embedded recipes/bundle.json must validate")
        })
    }

    pub fn get(&self, id: &str) -> Option<&RecipeDef> {
        self.by_id.get(id).and_then(|&i| self.recipes.get(i))
    }

    pub fn ids(&self) -> Vec<&str> {
        self.recipes.iter().map(|r| r.id.as_str()).collect()
    }

    pub fn require(&self, id: &str) -> Result<&RecipeDef, String> {
        self.get(id).ok_or_else(|| {
            let valid = self.ids();
            format!(
                "[CHECK] Unknown recipe '{}' (valid recipes: [{}])",
                id,
                valid.join(", ")
            )
        })
    }
}
