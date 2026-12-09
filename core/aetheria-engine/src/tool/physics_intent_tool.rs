//! Agent tool exposing declarative physics intent simulation (`physics_intent`, Blender G-06).
//!
//! Accepts physical parameters only (`intent`, `object`, `physics`, `objects`, `impulses`, `constraints`);
//! strictly rejects any hand-authored `frames`, `channels`, or `manualPoses` via `[CHECK]`.

use serde_json::{json, Value};

pub fn physics_intent_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "physics_intent",
            "description": "Simulate deterministic 3D rigid-body physics, collisions, and joint constraints (hinge/slider/fixed/distance/spring) from high-level physical intent parameters (`drop`, `push`, `pendulum`, `stack`, `scene`). Rejects manual `frames`, `channels`, or `manualPoses` fields — the JoltPhysics solver (`motion-core`) computes all frames.",
            "parameters": {
                "type": "object",
                "properties": {
                    "intent": {
                        "type": "string",
                        "enum": ["drop", "push", "pendulum", "stack", "scene"],
                        "description": "High-level physical intent."
                    },
                    "object": {
                        "type": "string",
                        "description": "Primary object ID (for single-object drop/push/pendulum)."
                    },
                    "physics": {
                        "type": "object",
                        "description": "Object properties: `{ massKg, restitution, friction, shape: { type, radiusM|halfExtentsM }, initial: { pos, vel } }`."
                    },
                    "objects": {
                        "type": "array",
                        "description": "Optional multiple bodies `[{ id, massKg, restitution, friction, shape, initial }]` for stack/scene."
                    },
                    "impulse": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "Optional linear impulse `[x, y, z]` N*s for `push` intent."
                    },
                    "atSec": {
                        "type": "number",
                        "description": "Timestamp in seconds to apply top-level `impulse`."
                    },
                    "impulses": {
                        "type": "array",
                        "description": "List of timed impulses `[{ atSec, object, impulse, torqueImpulse }]`."
                    },
                    "constraints": {
                        "type": "array",
                        "description": "Physics joints `[{ id, bodyA, bodyB, anchorA, anchorB, kind }]`."
                    },
                    "floor": {
                        "type": "boolean",
                        "description": "Include fixed floor plane at floorY (default true)."
                    },
                    "durationSec": {
                        "type": "number",
                        "description": "Simulation duration in seconds (default 2.0, max 120.0)."
                    },
                    "fps": {
                        "type": "number",
                        "description": "Sample frame rate (default 30.0)."
                    }
                },
                "required": ["intent"]
            }
        }
    })
}

pub fn execute_physics_intent(_workspace_dir: &str, arguments: &Value) -> Value {
    match crate::engine::physics_bridge::evaluate_intent_with_shared_cache(arguments.clone()) {
        Ok(val) => {
            let mut obj = match val {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            obj.insert("success".to_string(), Value::Bool(true));
            Value::Object(obj)
        }
        Err(err) => json!({ "success": false, "error": err }),
    }
}
