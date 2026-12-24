use super::*;

fn decl_map(decls: &[DagSocketDecl], ctx: &str, what: &str) -> Result<BTreeMap<String, SocketType>, String> {
    let mut map: BTreeMap<String, SocketType> = BTreeMap::new();
    for decl in decls {
        if map.insert(decl.name.clone(), decl.socket_type).is_some() {
            return Err(format!(
                "[CHECK] Compositor DAG {ctx} duplicate {what} declaration '{}'",
                decl.name
            ));
        }
    }
    Ok(map)
}

pub(super) fn validate_template(template: &DagTemplate, ctx_node: &str) -> Result<(), String> {
    template.dag.validate_impl(true)?;
    let declared_inputs = decl_map(&template.inputs, ctx_node, "input")?;
    let declared_outputs = decl_map(&template.outputs, ctx_node, "output")?;
    let mut body_inputs: BTreeMap<String, SocketType> = BTreeMap::new();
    let mut body_outputs: BTreeMap<String, SocketType> = BTreeMap::new();
    for node in &template.dag.nodes {
        match &node.kind {
            DagNodeKind::GroupInput { name, socket_type } => {
                if body_inputs.insert(name.clone(), *socket_type).is_some() {
                    return Err(format!(
                        "[CHECK] Compositor DAG node '{ctx_node}' template duplicate group input '{name}'"
                    ));
                }
            }
            DagNodeKind::GroupOutput { name, socket_type } => {
                if body_outputs.insert(name.clone(), *socket_type).is_some() {
                    return Err(format!(
                        "[CHECK] Compositor DAG node '{ctx_node}' template duplicate group output '{name}'"
                    ));
                }
            }
            _ => {}
        }
    }
    if body_inputs != declared_inputs {
        return Err(format!(
            "[CHECK] Compositor DAG node '{ctx_node}' template input interface mismatch (declared {declared_inputs:?} vs body {body_inputs:?})"
        ));
    }
    if body_outputs != declared_outputs {
        return Err(format!(
            "[CHECK] Compositor DAG node '{ctx_node}' template output interface mismatch (declared {declared_outputs:?} vs body {body_outputs:?})"
        ));
    }
    Ok(())
}

fn resolve_linked(
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
    node_id: &str,
    socket: &str,
) -> Result<DagValue, String> {
    let link = incoming
        .get(&(node_id.to_string(), socket.to_string()))
        .ok_or_else(|| {
            format!("[CHECK] Compositor DAG node '{node_id}' input '{socket}' is not linked")
        })?;
    let key = format!("{}.{}", link.from_node, link.from_socket);
    values.get(&key).cloned().ok_or_else(|| {
        format!("[CHECK] Compositor DAG link '{key}' has no evaluated value")
    })
}

pub(super) fn eval_template_instance(
    node_id: &str,
    template: &DagTemplate,
    ctx: &DagEvalContext,
    depth: usize,
    backend: DagEvalBackend,
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
) -> Result<Vec<(String, DagValue)>, String> {
    let mut overrides: BTreeMap<String, DagValue> = BTreeMap::new();
    for decl in &template.inputs {
        let v = resolve_linked(values, incoming, node_id, &decl.name)?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' group input '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        overrides.insert(decl.name.clone(), v);
    }
    let mut sub_outputs: BTreeMap<String, DagValue> = BTreeMap::new();
    template
        .dag
        .eval_nodes(ctx, &overrides, depth + 1, true, backend, &mut sub_outputs)?;
    let mut outs: Vec<(String, DagValue)> = Vec::with_capacity(template.outputs.len());
    for decl in &template.outputs {
        let v = sub_outputs.get(&decl.name).cloned().ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' template produced no output '{}'",
                decl.name
            )
        })?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' group output '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        outs.push((decl.name.clone(), v));
    }
    Ok(outs)
}

pub(super) fn eval_repeat_zone(
    node_id: &str,
    body: &DagTemplate,
    iterations: usize,
    carried: &[String],
    ctx: &DagEvalContext,
    depth: usize,
    backend: DagEvalBackend,
    values: &BTreeMap<String, DagValue>,
    incoming: &HashMap<(String, String), &DagLink>,
) -> Result<Vec<(String, DagValue)>, String> {
    if iterations == 0 {
        return Err(format!(
            "[CHECK] Compositor DAG node '{node_id}' repeat zone iterations must be >= 1"
        ));
    }
    let mut base: BTreeMap<String, DagValue> = BTreeMap::new();
    for decl in &body.inputs {
        let v = resolve_linked(values, incoming, node_id, &decl.name)?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' repeat input '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        base.insert(decl.name.clone(), v);
    }
    let mut carried_state: BTreeMap<String, DagValue> = BTreeMap::new();
    for name in carried {
        let v = base.get(name).cloned().ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' carried socket '{name}' has no initial input value"
            )
        })?;
        carried_state.insert(name.clone(), v);
    }
    let mut last: BTreeMap<String, DagValue> = BTreeMap::new();
    for _ in 0..iterations {
        let mut overrides = base.clone();
        for (name, v) in &carried_state {
            overrides.insert(name.clone(), v.clone());
        }
        let mut sub_outputs: BTreeMap<String, DagValue> = BTreeMap::new();
        body.dag
            .eval_nodes(ctx, &overrides, depth + 1, true, backend, &mut sub_outputs)?;
        for name in carried {
            let v = sub_outputs.get(name).cloned().ok_or_else(|| {
                format!(
                    "[CHECK] Compositor DAG node '{node_id}' repeat body produced no carried output '{name}'"
                )
            })?;
            carried_state.insert(name.clone(), v);
        }
        last = sub_outputs;
    }
    let mut outs: Vec<(String, DagValue)> = Vec::with_capacity(body.outputs.len());
    for decl in &body.outputs {
        let v = last.get(&decl.name).cloned().ok_or_else(|| {
            format!(
                "[CHECK] Compositor DAG node '{node_id}' repeat body produced no output '{}'",
                decl.name
            )
        })?;
        if v.socket_type() != decl.socket_type {
            return Err(format!(
                "[CHECK] Compositor DAG node '{node_id}' repeat output '{}' expected {}, got {}",
                decl.name,
                decl.socket_type.name(),
                v.socket_type().name()
            ));
        }
        outs.push((decl.name.clone(), v));
    }
    Ok(outs)
}


