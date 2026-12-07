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
            return Err("[PERIKSA] Nilai literal pengikatan harus angka finite".into());
        }
        return Ok(ScalarBind::Literal(f));
    }
    let Some(obj) = v.as_object() else {
        return Err("[PERIKSA] Pengikatan skalar harus angka literal atau objek {p/by}".into());
    };
    if let Some(by_val) = obj.get("by") {
        reject_nested_binding_keys(obj, &["by", "map"], "{by, map}")?;
        let by = by_val
            .as_str()
            .ok_or("[PERIKSA] Pengikatan 'by' harus string")?
            .to_string();
        let map_obj = obj
            .get("map")
            .and_then(Value::as_object)
            .ok_or("[PERIKSA] Pengikatan {by} wajib punya objek 'map'")?;
        let mut map = BTreeMap::new();
        for (k, mv) in map_obj {
            let num = mv.as_f64().ok_or_else(|| {
                format!("[PERIKSA] Nilai map['{k}'] pada pengikatan skalar harus literal angka")
            })? as f32;
            if !num.is_finite() {
                return Err(format!("[PERIKSA] Nilai map['{k}'] harus finite"));
            }
            map.insert(k.clone(), num);
        }
        return Ok(ScalarBind::ChoiceMap { by, map });
    }
    let Some(p_val) = obj.get("p") else {
        return Err("[PERIKSA] Pengikatan objek harus diawali kunci 'p' atau 'by' (ekspresi arbitrer ditolak)".into());
    };
    let p = p_val
        .as_str()
        .ok_or("[PERIKSA] Pengikatan 'p' harus string nama parameter")?
        .to_string();
    if let Some(lin_val) = obj.get("lin") {
        reject_nested_binding_keys(obj, &["p", "lin"], "{p, lin}")?;
        let arr = lin_val
            .as_array()
            .ok_or("[PERIKSA] 'lin' harus array [a, b]")?;
        if arr.len() != 2 {
            return Err("[PERIKSA] 'lin' wajib tepat 2 angka [a, b]".into());
        }
        let a = arr[0]
            .as_f64()
            .ok_or("[PERIKSA] 'lin[0]' harus literal angka")? as f32;
        let b = arr[1]
            .as_f64()
            .ok_or("[PERIKSA] 'lin[1]' harus literal angka")? as f32;
        if !a.is_finite() || !b.is_finite() {
            return Err("[PERIKSA] 'lin' harus berisi angka finite".into());
        }
        return Ok(ScalarBind::ParamLin { p, a, b });
    }
    reject_nested_binding_keys(obj, &["p", "mul", "add"], "{p, mul?, add?}")?;
    let mul = match obj.get("mul") {
        Some(mv) => {
            mv.as_f64()
                .ok_or("[PERIKSA] 'mul' harus literal angka (bukan ekspresi)")? as f32
        }
        None => 1.0,
    };
    let add = match obj.get("add") {
        Some(av) => {
            av.as_f64()
                .ok_or("[PERIKSA] 'add' harus literal angka (bukan ekspresi)")? as f32
        }
        None => 0.0,
    };
    if !mul.is_finite() || !add.is_finite() {
        return Err("[PERIKSA] 'mul'/'add' harus finite".into());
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
        return Err("[PERIKSA] Pengikatan string harus string literal atau {by, map}".into());
    };
    reject_nested_binding_keys(obj, &["by", "map"], "{by, map}")?;
    let by = obj
        .get("by")
        .and_then(Value::as_str)
        .ok_or("[PERIKSA] Pengikatan 'by' harus string")?
        .to_string();
    let map_obj = obj
        .get("map")
        .and_then(Value::as_object)
        .ok_or("[PERIKSA] Pengikatan {by} wajib punya objek 'map'")?;
    let mut map = BTreeMap::new();
    for (k, mv) in map_obj {
        let s = mv.as_str().ok_or_else(|| {
            format!("[PERIKSA] Nilai map['{k}'] pada pengikatan string harus literal string")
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
        return Err("[PERIKSA] Nilai event harus bool/string literal atau {by, map}".into());
    };
    reject_nested_binding_keys(obj, &["by", "map"], "{by, map}")?;
    let by = obj
        .get("by")
        .and_then(Value::as_str)
        .ok_or("[PERIKSA] Pengikatan 'by' harus string")?
        .to_string();
    let map_obj = obj
        .get("map")
        .and_then(Value::as_object)
        .ok_or("[PERIKSA] Pengikatan {by} wajib punya objek 'map'")?;
    let mut map = BTreeMap::new();
    for (k, mv) in map_obj {
        let ev = if let Some(b) = mv.as_bool() {
            EventValue::Bool(b)
        } else if let Some(s) = mv.as_str() {
            EventValue::Str(s.to_string())
        } else {
            return Err(format!(
                "[PERIKSA] Nilai map['{k}'] event harus bool atau string literal"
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
            serde::de::Error::custom("[PERIKSA] Key resep harus tuple [t, v, ease?]")
        })?;
        if !(2..=3).contains(&arr.len()) {
            return Err(serde::de::Error::custom(
                "[PERIKSA] Key resep harus punya 2..=3 elemen",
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
            .ok_or_else(|| serde::de::Error::custom("[PERIKSA] Tuple waktu-nilai harus [t, v]"))?;
        if arr.len() != 2 {
            return Err(serde::de::Error::custom(
                "[PERIKSA] Tuple waktu-nilai harus 2 elemen [t, v]",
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
            serde::de::Error::custom("[PERIKSA] Event resep harus tuple [t, ch, val]")
        })?;
        if arr.len() != 3 {
            return Err(serde::de::Error::custom(
                "[PERIKSA] Event resep harus tepat 3 elemen [t, ch, val]",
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
                Some(RecipeParamDef::Choice { .. }) => Err(format!("[PERIKSA] {ctx}: parameter '{p}' bertipe choice, tidak bisa dipakai dalam pengikatan numerik {{p}}")),
                None => Err(format!("[PERIKSA] {ctx}: parameter '{p}' tidak didefinisikan dalam resep")),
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
            "[PERIKSA] {ctx}: parameter choice '{by}' tidak ditemukan atau bukan tipe choice"
        ));
    };
    let actual: HashSet<&str> = keys.collect();
    for opt in options {
        if !actual.contains(opt.as_str()) {
            return Err(format!(
                "[PERIKSA] {ctx}: map pada '{by}' tidak menutup opsi '{opt}'"
            ));
        }
    }
    for k in actual {
        if !options.iter().any(|o| o == k) {
            return Err(format!(
                "[PERIKSA] {ctx}: map pada '{by}' memuat opsi tak dikenal '{k}'"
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
            if msg.contains("[PERIKSA]") {
                msg
            } else {
                format!("[PERIKSA] Gagal parse bundel resep: {msg}")
            }
        })?;
        if bundle.version != 1 {
            return Err(format!(
                "[PERIKSA] Bundel resep version={} harus 1",
                bundle.version
            ));
        }
        let mut by_id = HashMap::with_capacity(bundle.recipes.len());
        for (i, r) in bundle.recipes.iter().enumerate() {
            r.validate(reg)?;
            if by_id.insert(r.id.clone(), i).is_some() {
                return Err(format!("[PERIKSA] ID resep ganda '{}' dalam bundel", r.id));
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
                "[PERIKSA] Resep '{}' tidak dikenal (resep valid: [{}])",
                id,
                valid.join(", ")
            )
        })
    }
}
