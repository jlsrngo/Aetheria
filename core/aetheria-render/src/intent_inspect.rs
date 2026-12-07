use super::*;

/// Inspects raw `rig-film.json` Value: flags all unknown keys with struct-derived `didYouMean`,
/// checks identity fields strictly (zero case folding), normalizes closed vocabs/numeric strings
/// in-memory, and builds numeric/shape/range RFC 6902 patches for repairable defects.
pub fn inspect_rig_film_raw(raw_val: &Value) -> TolerantInspection {
    let tables = SchemaKeyTables::build();
    let reg = ControlChannels::load_embedded();
    let recipes = RecipeCatalog::load_embedded();
    let char_presets = crate::character::list_character_presets();
    let char_cat = CharacterCatalog::load_embedded();
    let palette_slots: Vec<String> = char_cat
        .characters
        .iter()
        .flat_map(|c| c.palette.keys().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let meta = CatalogMeta::load_embedded();
    let clip_ids: Vec<String> = MotionLibrary::load_embedded()
        .map(|l| l.clips.into_iter().map(|c| c.id).collect())
        .unwrap_or_default();

    let mut norm_doc = raw_val.clone();
    let mut out = TolerantInspection::default();
    let Some(root) = norm_doc.as_object_mut() else {
        out.normalized_doc = norm_doc;
        out.suggestions.push(FeedbackSuggestion {
            code: "INVALID_ROOT".into(),
            path: "/".into(),
            message: "[PERIKSA] Dokumen harus berupa objek JSON".into(),
            candidates: vec![],
            patch: None,
        });
        return out;
    };

    check_unknown_obj_keys(root, &tables.film, "", &mut out.unknown_keys);
    for (k, v) in root.iter_mut() {
        if tables.film_numeric.contains(k) {
            normalize_str_number(v, &format!("/{k}"), &mut out.normalized);
        }
    }
    if let Some(fps_v) = root.get("fps").and_then(Value::as_u64) {
        if fps_v == 0 || fps_v > 120 {
            let fixed = fps_v.clamp(1, 120);
            out.suggestions.push(FeedbackSuggestion {
                code: "OUT_OF_RANGE".into(),
                path: "/fps".into(),
                message: format!("[PERIKSA] fps={fps_v} di luar [1..=120]"),
                candidates: vec![fixed.to_string()],
                patch: Some(vec![Rfc6902Op {
                    op: "replace".into(),
                    path: "/fps".into(),
                    value: Some(json!(fixed)),
                }]),
            });
        }
    }

    let mut prop_ids: Vec<String> = Vec::new();
    let mut actor_ids: Vec<String> = Vec::new();
    if let Some(stage_val) = root.get_mut("stage") {
        if let Some(st) = stage_val.as_object_mut() {
            check_unknown_obj_keys(st, &tables.stage, "/stage", &mut out.unknown_keys);
            if let Some(Value::Array(props)) = st.get_mut("props") {
                for (pi, pv) in props.iter_mut().enumerate() {
                    if let Some(po) = pv.as_object() {
                        check_unknown_obj_keys(
                            po,
                            &tables.prop,
                            &format!("/stage/props/{pi}"),
                            &mut out.unknown_keys,
                        );
                        if let Some(pid) = po.get("id").and_then(Value::as_str) {
                            prop_ids.push(pid.to_string());
                        }
                    }
                }
            }
        }
    }

    let valid_preset_refs: Vec<&str> = char_presets.iter().map(|c| c.id.as_str()).collect();
    if let Some(Value::Array(actors)) = root.get_mut("actors") {
        for (ai, av) in actors.iter_mut().enumerate() {
            let ap = format!("/actors/{ai}");
            let Some(ao) = av.as_object_mut() else {
                continue;
            };
            check_unknown_obj_keys(ao, &tables.actor, &ap, &mut out.unknown_keys);
            match ao.get("id").and_then(Value::as_str) {
                Some(id) if !id.trim().is_empty() => actor_ids.push(id.to_string()),
                _ => out.suggestions.push(FeedbackSuggestion {
                    code: "MISSING_REQUIRED".into(),
                    path: format!("{ap}/id"),
                    message: format!("[PERIKSA] {ap}/id wajib diisi"),
                    candidates: vec![],
                    patch: None,
                }),
            }
            if let Some(preset) = ao.get("preset").and_then(Value::as_str) {
                if !valid_preset_refs.contains(&preset) {
                    let cands = closest_candidates(preset, valid_preset_refs.iter().copied(), 3);
                    let patch = cands.first().map(|b| {
                        vec![Rfc6902Op {
                            op: "replace".into(),
                            path: format!("{ap}/preset"),
                            value: Some(Value::String(b.clone())),
                        }]
                    });
                    out.suggestions.push(FeedbackSuggestion {
                        code: "UNKNOWN_CHARACTER".into(),
                        path: format!("{ap}/preset"),
                        message: format!(
                            "[PERIKSA] Karakter '{preset}' tidak dikenal (valid: [{}])",
                            valid_preset_refs.join(", ")
                        ),
                        candidates: cands,
                        patch,
                    });
                }
            }
            if let Some(so) = ao.get_mut("styleOverride").and_then(Value::as_object_mut) {
                check_unknown_obj_keys(
                    so,
                    &tables.style_override,
                    &format!("{ap}/styleOverride"),
                    &mut out.unknown_keys,
                );
                if let Some(pal) = so.get("palette").and_then(Value::as_object) {
                    let slot_refs: Vec<&str> = palette_slots.iter().map(String::as_str).collect();
                    for (sk, sv) in pal {
                        if !palette_slots.iter().any(|p| p == sk) {
                            let cands = closest_candidates(sk, slot_refs.iter().copied(), 3);
                            let kp = format!("{ap}/styleOverride/palette/{sk}");
                            let patch = cands.first().map(|b| {
                                vec![
                                    Rfc6902Op {
                                        op: "add".into(),
                                        path: format!("{ap}/styleOverride/palette/{b}"),
                                        value: Some(sv.clone()),
                                    },
                                    Rfc6902Op {
                                        op: "remove".into(),
                                        path: kp.clone(),
                                        value: None,
                                    },
                                ]
                            });
                            out.suggestions.push(FeedbackSuggestion {
                                code: "UNKNOWN_SLOT".into(),
                                path: kp,
                                message: format!("[PERIKSA] Slot palet '{sk}' tidak dikenal"),
                                candidates: cands,
                                patch,
                            });
                        }
                    }
                }
            }
            if let Some(Value::Array(crk)) = ao.get("controlRigKeys") {
                for (ki, kv) in crk.iter().enumerate() {
                    if let Some(ko) = kv.as_object() {
                        check_unknown_obj_keys(
                            ko,
                            &tables.control_rig_key,
                            &format!("{ap}/controlRigKeys/{ki}"),
                            &mut out.unknown_keys,
                        );
                        for arm in ["armL", "armR"] {
                            if let Some(arm_o) = ko.get(arm).and_then(Value::as_object) {
                                check_unknown_obj_keys(
                                    arm_o,
                                    &tables.arm_ctrl,
                                    &format!("{ap}/controlRigKeys/{ki}/{arm}"),
                                    &mut out.unknown_keys,
                                );
                            }
                        }
                        for leg in ["legL", "legR"] {
                            if let Some(leg_o) = ko.get(leg).and_then(Value::as_object) {
                                check_unknown_obj_keys(
                                    leg_o,
                                    &tables.leg_ctrl,
                                    &format!("{ap}/controlRigKeys/{ki}/{leg}"),
                                    &mut out.unknown_keys,
                                );
                            }
                        }
                    }
                }
            }
            if let Some(icm) = ao.get_mut("inlineChannelMotion") {
                inspect_channel_doc_value(
                    icm,
                    &format!("{ap}/inlineChannelMotion"),
                    &tables,
                    reg,
                    &mut out,
                );
            }
        }
    }

    let valid_targets: Vec<&str> = prop_ids
        .iter()
        .chain(actor_ids.iter())
        .map(String::as_str)
        .collect();
    let valid_props: Vec<&str> = prop_ids.iter().map(String::as_str).collect();
    let valid_clips: Vec<&str> = clip_ids.iter().map(String::as_str).collect();
    let ease_refs: Vec<&str> = meta.fcurve_presets.iter().map(String::as_str).collect();
    let hand_poses = ["relaxed", "open", "fist", "grip", "point", "peace", "clasp"];
    let reach_hands = ["left", "right", "both"];

    if let Some(Value::Array(timeline)) = root.get_mut("timeline") {
        for (bi, bv) in timeline.iter_mut().enumerate() {
            let bp = format!("/timeline/{bi}");
            let Some(bo) = bv.as_object_mut() else {
                continue;
            };
            check_unknown_obj_keys(bo, &tables.timeline_beat, &bp, &mut out.unknown_keys);
            if bo
                .get("actor")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                out.suggestions.push(FeedbackSuggestion {
                    code: "MISSING_REQUIRED".into(),
                    path: format!("{bp}/actor"),
                    message: format!("[PERIKSA] {bp}/actor wajib diisi"),
                    candidates: actor_ids.clone(),
                    patch: None,
                });
            }
            match bo.get("t") {
                None => out.suggestions.push(FeedbackSuggestion {
                    code: "MISSING_REQUIRED".into(),
                    path: format!("{bp}/t"),
                    message: format!("[PERIKSA] {bp}/t [t0, t1] wajib diisi"),
                    candidates: vec![],
                    patch: None,
                }),
                Some(Value::Number(n)) => {
                    let t0 = n.as_f64().unwrap_or(0.0);
                    out.suggestions.push(FeedbackSuggestion {
                        code: "BAD_TUPLE".into(),
                        path: format!("{bp}/t"),
                        message: format!("[PERIKSA] {bp}/t harus array [t0, t1]"),
                        candidates: vec![],
                        patch: Some(vec![Rfc6902Op {
                            op: "replace".into(),
                            path: format!("{bp}/t"),
                            value: Some(json!([t0, t0 + 2.0])),
                        }]),
                    });
                }
                Some(Value::Array(arr)) if arr.len() == 2 => {
                    if let (Some(a), Some(b)) = (arr[0].as_f64(), arr[1].as_f64()) {
                        if b < a {
                            out.suggestions.push(FeedbackSuggestion {
                                code: "NON_MONOTONIC_TIME".into(),
                                path: format!("{bp}/t"),
                                message: format!("[PERIKSA] {bp}/t=[{a}, {b}] mundur (t1 < t0)"),
                                candidates: vec![],
                                patch: Some(vec![Rfc6902Op {
                                    op: "replace".into(),
                                    path: format!("{bp}/t"),
                                    value: Some(json!([b, a])),
                                }]),
                            });
                        }
                    }
                }
                Some(Value::Array(arr)) if arr.len() == 1 => {
                    let t0 = arr[0].as_f64().unwrap_or(0.0);
                    out.suggestions.push(FeedbackSuggestion {
                        code: "BAD_TUPLE".into(),
                        path: format!("{bp}/t"),
                        message: format!("[PERIKSA] {bp}/t butuh 2 elemen [t0, t1]"),
                        candidates: vec![],
                        patch: Some(vec![Rfc6902Op {
                            op: "replace".into(),
                            path: format!("{bp}/t"),
                            value: Some(json!([t0, t0 + 2.0])),
                        }]),
                    });
                }
                _ => {}
            }
            if let Some(iv) = bo.get("intent") {
                if iv.is_object() {
                    out.suggestions.push(FeedbackSuggestion {
                        code: "BAD_SHAPE".into(),
                        path: format!("{bp}/intent"),
                        message: format!("[PERIKSA] {bp}/intent harus array [...]"),
                        candidates: vec![],
                        patch: Some(vec![Rfc6902Op {
                            op: "replace".into(),
                            path: format!("{bp}/intent"),
                            value: Some(Value::Array(vec![iv.clone()])),
                        }]),
                    });
                }
            }
            if let Some(ease_v) = bo.get_mut("ease") {
                normalize_closed_str(
                    ease_v,
                    &ease_refs,
                    &format!("{bp}/ease"),
                    &mut out.normalized,
                    &mut out.suggestions,
                    "ease",
                );
            }
            for hp in ["handPose", "handLPose", "handRPose"] {
                if let Some(hv) = bo.get_mut(hp) {
                    normalize_closed_str(
                        hv,
                        &hand_poses,
                        &format!("{bp}/{hp}"),
                        &mut out.normalized,
                        &mut out.suggestions,
                        hp,
                    );
                }
            }
            if let Some(rh) = bo.get_mut("reachHand") {
                normalize_closed_str(
                    rh,
                    &reach_hands,
                    &format!("{bp}/reachHand"),
                    &mut out.normalized,
                    &mut out.suggestions,
                    "reachHand",
                );
            }
            for (fld, pool) in [
                ("focusTarget", &valid_targets),
                ("targetProp", &valid_props),
                ("reachProp", &valid_props),
                ("clipId", &valid_clips),
            ] {
                if let Some(val) = bo
                    .get(fld)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if !pool.contains(&val) {
                        let cands = closest_candidates(val, pool.iter().copied(), 3);
                        let p = format!("{bp}/{fld}");
                        let patch = cands.first().map(|b| {
                            vec![Rfc6902Op {
                                op: "replace".into(),
                                path: p.clone(),
                                value: Some(Value::String(b.clone())),
                            }]
                        });
                        out.suggestions.push(FeedbackSuggestion {
                            code: "UNKNOWN_ID".into(),
                            path: p,
                            message: format!(
                                "[PERIKSA] {fld}='{val}' tidak dikenal (valid: [{}])",
                                pool.join(", ")
                            ),
                            candidates: cands,
                            patch,
                        });
                    }
                }
            }

            if let Some(Value::Array(intents)) = bo.get_mut("intent") {
                let recipe_ids = recipes.ids();
                for (ii, itv) in intents.iter_mut().enumerate() {
                    let ip = format!("{bp}/intent/{ii}");
                    let Some(io) = itv.as_object_mut() else {
                        continue;
                    };
                    check_unknown_obj_keys(io, &tables.beat_intent, &ip, &mut out.unknown_keys);
                    let rname = io
                        .get("recipe")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if rname.is_empty() {
                        out.suggestions.push(FeedbackSuggestion {
                            code: "MISSING_REQUIRED".into(),
                            path: format!("{ip}/recipe"),
                            message: format!("[PERIKSA] {ip}/recipe wajib diisi"),
                            candidates: recipe_ids.iter().map(|s| (*s).into()).collect(),
                            patch: None,
                        });
                        continue;
                    }
                    let Some(rdef) = recipes.get(&rname) else {
                        let cands = closest_candidates(&rname, recipe_ids.iter().copied(), 3);
                        let p = format!("{ip}/recipe");
                        let patch = cands.first().map(|b| {
                            vec![Rfc6902Op {
                                op: "replace".into(),
                                path: p.clone(),
                                value: Some(Value::String(b.clone())),
                            }]
                        });
                        out.suggestions.push(FeedbackSuggestion {
                            code: "UNKNOWN_RECIPE".into(),
                            path: p,
                            message: format!(
                                "[PERIKSA] Resep '{rname}' tidak dikenal (resep valid: [{}])",
                                recipe_ids.join(", ")
                            ),
                            candidates: cands,
                            patch,
                        });
                        continue;
                    };
                    if let Some(Value::Object(pm)) = io.get_mut("params") {
                        let valid_p: Vec<&str> = rdef.params.iter().map(|p| p.name()).collect();
                        let pkeys: Vec<String> = pm.keys().cloned().collect();
                        for pk in pkeys {
                            let pp = format!("{ip}/params/{pk}");
                            let Some(pdef) = rdef.params.iter().find(|p| p.name() == pk) else {
                                let val_cloned = pm.get(&pk).cloned();
                                let cands = closest_candidates(&pk, valid_p.iter().copied(), 3);
                                let patch = cands.first().and_then(|b| {
                                    val_cloned.map(|vv| {
                                        vec![
                                            Rfc6902Op {
                                                op: "add".into(),
                                                path: format!("{ip}/params/{b}"),
                                                value: Some(vv),
                                            },
                                            Rfc6902Op {
                                                op: "remove".into(),
                                                path: pp.clone(),
                                                value: None,
                                            },
                                        ]
                                    })
                                });
                                out.unknown_keys.push(FeedbackSuggestion {
                                    code: "UNKNOWN_PARAM".into(), path: pp,
                                    message: format!("[PERIKSA] Parameter '{pk}' tidak dikenal pada resep '{rname}'"), candidates: cands, patch,
                                });
                                continue;
                            };
                            match pdef {
                                crate::recipe::RecipeParamDef::Number { min, max, .. } => {
                                    if let Some(pv) = pm.get_mut(&pk) {
                                        normalize_str_number(pv, &pp, &mut out.normalized);
                                        if let Some(n) = pv.as_f64() {
                                            let f = n as f32;
                                            if !f.is_finite() || f < *min || f > *max {
                                                let fixed = if f > *max
                                                    && *max <= 1.01
                                                    && f > 1.0
                                                    && f <= 100.0
                                                {
                                                    (f / 100.0).clamp(*min, *max)
                                                } else {
                                                    f.clamp(*min, *max)
                                                };
                                                out.suggestions.push(FeedbackSuggestion {
                                                    code: "PARAM_OUT_OF_RANGE".into(), path: pp.clone(),
                                                    message: format!("[PERIKSA] Parameter {rname}.{pk}={f} di luar [{min}..={max}]; pakai {fixed:.3}"),
                                                    candidates: vec![format!("{fixed:.3}")],
                                                    patch: Some(vec![Rfc6902Op { op: "replace".into(), path: pp, value: Some(json!((fixed * 1000.0).round() / 1000.0)) }]),
                                                });
                                            }
                                        }
                                    }
                                }
                                crate::recipe::RecipeParamDef::Choice { options, .. } => {
                                    let opt_refs: Vec<&str> =
                                        options.iter().map(String::as_str).collect();
                                    if let Some(pv) = pm.get_mut(&pk) {
                                        normalize_closed_str(
                                            pv,
                                            &opt_refs,
                                            &pp,
                                            &mut out.normalized,
                                            &mut out.suggestions,
                                            &pk,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(Value::Array(cams)) = root.get_mut("camera") {
        for (ci, cv) in cams.iter_mut().enumerate() {
            if let Some(co) = cv.as_object_mut() {
                check_unknown_obj_keys(
                    co,
                    &tables.camera_beat,
                    &format!("/camera/{ci}"),
                    &mut out.unknown_keys,
                );
                if let Some(mv) = co.get_mut("mode") {
                    normalize_closed_str(
                        mv,
                        &["static", "track", "orbit", "union_fit"],
                        &format!("/camera/{ci}/mode"),
                        &mut out.normalized,
                        &mut out.suggestions,
                        "camera.mode",
                    );
                }
            }
        }
    }
    out.normalized_doc = norm_doc;
    out
}

fn inspect_channel_doc_value(
    doc_val: &mut Value,
    base_path: &str,
    tables: &SchemaKeyTables,
    reg: &ControlChannels,
    out: &mut TolerantInspection,
) {
    let Some(doc_obj) = doc_val.as_object_mut() else {
        return;
    };
    check_unknown_obj_keys(
        doc_obj,
        &tables.channel_doc,
        base_path,
        &mut out.unknown_keys,
    );
    let ch_ids: Vec<&str> = reg.channels.iter().map(|c| c.id.as_str()).collect();
    if let Some(Value::Array(tracks)) = doc_obj.get_mut("tracks") {
        for (ti, tv) in tracks.iter_mut().enumerate() {
            let tp = format!("{base_path}/tracks/{ti}");
            let Some(to) = tv.as_object_mut() else {
                continue;
            };
            check_unknown_obj_keys(to, &tables.channel_track, &tp, &mut out.unknown_keys);
            let ch_name = to
                .get("ch")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let bounds = if let Ok(idx) = reg.index_of(&ch_name) {
                reg.get(idx)
                    .map(|c| (c.min, c.max, c.wrap, c.unit.as_str()))
            } else if !ch_name.is_empty() {
                let cands = closest_candidates(&ch_name, ch_ids.iter().copied(), 3);
                let cp = format!("{tp}/ch");
                let patch = cands.first().map(|b| {
                    vec![Rfc6902Op {
                        op: "replace".into(),
                        path: cp.clone(),
                        value: Some(Value::String(b.clone())),
                    }]
                });
                out.suggestions.push(FeedbackSuggestion {
                    code: "UNKNOWN_CHANNEL".into(),
                    path: cp,
                    message: format!("[PERIKSA] Kanal '{ch_name}' tidak dikenal"),
                    candidates: cands,
                    patch,
                });
                None
            } else {
                None
            };
            if let Some(Value::Array(keys)) = to.get("keys") {
                let mut prev_t = f64::NEG_INFINITY;
                let mut times_ok = true;
                for (ki, kv) in keys.iter().enumerate() {
                    if let Some(ko) = kv.as_object() {
                        if let (Some(tt), Some(vv)) = (
                            ko.get("t").and_then(Value::as_f64),
                            ko.get("v").and_then(Value::as_f64),
                        ) {
                            out.suggestions.push(FeedbackSuggestion {
                                code: "BAD_TUPLE".into(),
                                path: format!("{tp}/keys/{ki}"),
                                message: format!("[PERIKSA] {tp}/keys/{ki} harus tuple [t, v]"),
                                candidates: vec![],
                                patch: Some(vec![Rfc6902Op {
                                    op: "replace".into(),
                                    path: format!("{tp}/keys/{ki}"),
                                    value: Some(json!([tt, vv])),
                                }]),
                            });
                        }
                    } else if let Some(arr) = kv.as_array() {
                        if let Some(kt) = arr.first().and_then(Value::as_f64) {
                            if kt < prev_t {
                                times_ok = false;
                            }
                            prev_t = kt;
                        }
                        if let (Some((bmin, bmax, wrap, unit)), Some(v)) =
                            (bounds, arr.get(1).and_then(Value::as_f64))
                        {
                            if !wrap && ((v as f32) < bmin || (v as f32) > bmax) {
                                let fv = v as f32;
                                let fixed =
                                    if unit == "norm" && fv > 1.0 && fv <= 100.0 && bmax <= 1.01 {
                                        (fv / 100.0).clamp(bmin, bmax)
                                    } else {
                                        fv.clamp(bmin, bmax)
                                    };
                                out.suggestions.push(FeedbackSuggestion {
                                    code: "VALUE_OUT_OF_RANGE".into(), path: format!("{tp}/keys/{ki}/1"),
                                    message: format!("[PERIKSA] {ch_name} keys[{ki}]={fv:.3} di luar [{bmin}..={bmax}]; pakai {fixed:.3}"),
                                    candidates: vec![format!("{fixed:.3}")],
                                    patch: Some(vec![Rfc6902Op { op: "replace".into(), path: format!("{tp}/keys/{ki}/1"), value: Some(json!((fixed * 1000.0).round() / 1000.0)) }]),
                                });
                            }
                        }
                    }
                }
                if !times_ok {
                    let mut sorted = keys.clone();
                    sorted.sort_by(|a, b| {
                        let ta = a
                            .as_array()
                            .and_then(|x| x.first())
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        let tb = b
                            .as_array()
                            .and_then(|x| x.first())
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        ta.total_cmp(&tb)
                    });
                    out.suggestions.push(FeedbackSuggestion {
                        code: "NON_MONOTONIC_KEYS".into(),
                        path: format!("{tp}/keys"),
                        message: format!("[PERIKSA] Waktu pada {tp}/keys tidak menaik"),
                        candidates: vec![],
                        patch: Some(vec![Rfc6902Op {
                            op: "replace".into(),
                            path: format!("{tp}/keys"),
                            value: Some(Value::Array(sorted)),
                        }]),
                    });
                }
            }
        }
    }
}
