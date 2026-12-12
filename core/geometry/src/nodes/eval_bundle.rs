//! Geometry node evaluation: Bundle, List, and Closure data nodes (§1C parity).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::GeometryNodeGraph;
use super::*;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn eval_combine_bundle(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CombineBundle { entries } = kind else {
        unreachable!()
    };
    let mut map = BTreeMap::new();
    for (key, target) in entries {
        let val = graph.eval_node(target, external, visiting, cache)?;
        map.insert(key.clone(), val);
    }
    Ok(GeoValue::Bundle(map))
}

pub(super) fn eval_join_bundle(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::JoinBundle { bundles } = kind else {
        unreachable!()
    };
    let mut merged = BTreeMap::new();
    for b_id in bundles {
        match graph.eval_node(b_id, external, visiting, cache)? {
            GeoValue::Bundle(map) => {
                for (k, v) in map {
                    merged.insert(k, v);
                }
            }
            _ => {
                return Err(format!(
                    "[CHECK] JoinBundle '{node_id}' expected Bundle input from '{b_id}'"
                ));
            }
        }
    }
    Ok(GeoValue::Bundle(merged))
}

pub(super) fn eval_separate_bundle(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SeparateBundle { bundle, key } = kind else {
        unreachable!()
    };
    let GeoValue::Bundle(mut map) = graph.eval_node(bundle, external, visiting, cache)? else {
        return Err(format!(
            "[CHECK] SeparateBundle '{node_id}' expected Bundle input"
        ));
    };
    map.remove(key).ok_or_else(|| {
        format!("[CHECK] SeparateBundle '{node_id}': key '{key}' not found in bundle")
    })
}

pub(super) fn eval_combine_list(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CombineList { items } = kind else {
        unreachable!()
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(graph.eval_node(item, external, visiting, cache)?);
    }
    Ok(GeoValue::List(out))
}

pub(super) fn eval_get_list_item(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GetListItem { list, index } = kind else {
        unreachable!()
    };
    let GeoValue::List(items) = graph.eval_node(list, external, visiting, cache)? else {
        return Err(format!(
            "[CHECK] GetListItem '{node_id}' expected List input"
        ));
    };
    items.get(*index).cloned().ok_or_else(|| {
        format!(
            "[CHECK] GetListItem '{node_id}': index {index} out of bounds (len {})",
            items.len()
        )
    })
}

pub(super) fn eval_closure(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Closure {
        input_param,
        body_nodes,
        output_node,
    } = kind
    else {
        unreachable!()
    };
    Ok(GeoValue::Closure {
        input_param: input_param.clone(),
        body_nodes: body_nodes.clone(),
        output_node: output_node.clone(),
    })
}

pub(super) fn eval_evaluate_closure(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EvaluateClosure { closure, input } = kind else {
        unreachable!()
    };
    let GeoValue::Closure {
        input_param,
        body_nodes,
        output_node,
    } = graph.eval_node(closure, external, visiting, cache)?
    else {
        return Err(format!(
            "[CHECK] EvaluateClosure '{node_id}' expected Closure input"
        ));
    };
    let input_val = graph.eval_node(input, external, visiting, cache)?;
    let sub = GeometryNodeGraph {
        nodes: body_nodes,
        output_node: output_node.clone(),
    };
    let mut sub_cache = BTreeMap::new();
    sub_cache.insert(input_param, input_val);
    let mut sub_visiting = BTreeSet::new();
    sub.eval_node(&output_node, external, &mut sub_visiting, &mut sub_cache)
}
