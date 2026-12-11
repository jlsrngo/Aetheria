//! Godot 4 .tscn exporter.
use crate::io::prelude::*;

/// Export pure-Rust Godot 4 `.tscn` (`StaticBody3D` + `ConvexPolygonShape3D` collision hulls, Y-up meters).
/// For multi-part articulated assemblies (`decompose(per_part=true)`), creates a root `Node3D`
/// with one `StaticBody3D` child per named sub-part and parents each part's collision shapes under it.
pub fn export_godot_tscn(asset: &AssetState) -> String {
    let to_yup = |p: Vec3| -> (f64, f64, f64) { (p.x, p.z, -p.y) };
    let mut sub_res = String::new();
    let mut nodes = String::new();
    let mut sub_id = 0usize;

    let has_per_part = asset
        .hull_report
        .as_ref()
        .map_or(false, |hr| hr.hulls.iter().any(|h| h.part_name.is_some()));

    if has_per_part {
        nodes.push_str("[node name=\"Asset\" type=\"Node3D\"]\n\n");
        let mut emitted_parts: Vec<String> = Vec::new();
        if let Some(ref hr) = asset.hull_report {
            for h in &hr.hulls {
                sub_id += 1;
                let coords: Vec<String> = h
                    .verts
                    .iter()
                    .map(|&v| {
                        let (x, y, z) = to_yup(v);
                        format!("{x:.4}, {y:.4}, {z:.4}")
                    })
                    .collect();
                let _ = writeln!(
                    sub_res,
                    "[sub_resource type=\"ConvexPolygonShape3D\" id=\"Hull_{sub_id}\"]\npoints = PackedVector3Array({})\n",
                    coords.join(", ")
                );
                let parent = if let Some(ref pn) = h.part_name {
                    if !emitted_parts.contains(pn) {
                        emitted_parts.push(pn.clone());
                        let _ = writeln!(
                            nodes,
                            "[node name=\"{pn}\" type=\"StaticBody3D\" parent=\".\"]\n"
                        );
                    }
                    pn.as_str()
                } else {
                    "."
                };
                let _ = writeln!(
                    nodes,
                    "[node name=\"{}\" type=\"CollisionShape3D\" parent=\"{parent}\"]\nshape = SubResource(\"Hull_{sub_id}\")\n",
                    h.name
                );
            }
        }
    } else {
        nodes.push_str("[node name=\"Asset\" type=\"StaticBody3D\"]\n\n");
        if let Some(ref hr) = asset.hull_report {
            for h in &hr.hulls {
                sub_id += 1;
                let coords: Vec<String> = h
                    .verts
                    .iter()
                    .map(|&v| {
                        let (x, y, z) = to_yup(v);
                        format!("{x:.4}, {y:.4}, {z:.4}")
                    })
                    .collect();
                let _ = writeln!(
                    sub_res,
                    "[sub_resource type=\"ConvexPolygonShape3D\" id=\"Hull_{sub_id}\"]\npoints = PackedVector3Array({})\n",
                    coords.join(", ")
                );
                let _ = writeln!(
                    nodes,
                    "[node name=\"{}\" type=\"CollisionShape3D\" parent=\".\"]\nshape = SubResource(\"Hull_{sub_id}\")\n",
                    h.name
                );
            }
        }
    }
    format!(
        "[gd_scene load_steps={} format=3]\n\n{sub_res}{nodes}",
        sub_id + 1
    )
}
