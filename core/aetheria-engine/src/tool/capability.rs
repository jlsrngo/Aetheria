//! Machine-Readable Tool Capabilities, Pre-Execution Validation, Structured Result,
//! Dynamic Domain Skill Selector & Execution Audit (`Pilar 10 + 12` — Fase 2).

use crate::paths::{contains_path, now_ms};
use crate::session::agent_turn::project_context::{
    compute_workspace_revision, ProjectContextSlice, ProjectContextSnapshot,
};
use crate::tool::profiles::{is_tool_allowed_in_role, McpScope};
#[cfg(test)]
use crate::tool::profiles::ToolProfile;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkillDomain {
    Character,
    Object,
    Camera,
    MotionGraphics,
    Vfx,
    Composition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolDomain {
    Context,
    Scene,
    Rig,
    Camera,
    MotionGraphics,
    Audio,
    Reference,
    Render,
    Files,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    ReadProjectAsset,
    ModifySceneAnimationCamera,
    RenderExport,
    DestructiveDelete,
    ShellNetwork,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Precondition {
    ActiveProjectOpen,
    TargetExists,
    ValidSceneOrRig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SideEffect {
    None,
    WritesWorkspaceFiles,
    GeneratesAssets,
    SpawnsSubprocess,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCapability {
    pub id: String,
    pub name: String,
    pub description: String,
    pub domain: ToolDomain,
    pub input_schema: Value,
    pub output_schema: Value,
    pub required_permissions: Vec<Permission>,
    pub preconditions: Vec<Precondition>,
    pub side_effects: Vec<SideEffect>,
    pub error_conditions: Vec<String>,
    pub reversible: bool,
    pub cancellable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolValidationError {
    UnknownTool(String),
    MissingParam(String),
    UnknownField(String),
    InvalidType {
        field: String,
        expected: String,
    },
    InvalidEnum {
        field: String,
        value: String,
    },
    OutOfRange {
        field: String,
        min: f64,
        max: f64,
    },
    LengthOutOfRange {
        field: String,
        min: usize,
        max: usize,
    },
    UnknownEntity {
        kind: String,
        id: String,
    },
    PreconditionFailed(String),
    PermissionDenied(String),
    DomainMismatch(String),
}

impl ToolValidationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownTool(_) => "UNKNOWN_TOOL",
            Self::MissingParam(_) => "MISSING_PARAM",
            Self::UnknownField(_) => "UNKNOWN_FIELD",
            Self::InvalidType { .. } => "INVALID_TYPE",
            Self::InvalidEnum { .. } => "INVALID_ENUM",
            Self::OutOfRange { .. } => "OUT_OF_RANGE",
            Self::LengthOutOfRange { .. } => "LENGTH_OUT_OF_RANGE",
            Self::UnknownEntity { .. } => "UNKNOWN_ENTITY",
            Self::PreconditionFailed(_) => "PRECONDITION_FAILED",
            Self::PermissionDenied(_) => "PERMISSION_DENIED",
            Self::DomainMismatch(_) => "DOMAIN_MISMATCH",
        }
    }
}

impl std::fmt::Display for ToolValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownTool(name) => write!(f, "UnknownTool: '{}'", name),
            Self::MissingParam(p) => write!(f, "MissingParam: '{}'", p),
            Self::UnknownField(field) => write!(f, "UnknownField: '{}'", field),
            Self::InvalidType { field, expected } => {
                write!(f, "InvalidType: field '{}' must be {}", field, expected)
            }
            Self::InvalidEnum { field, value } => {
                write!(f, "InvalidEnum: field '{}' rejected value {}", field, value)
            }
            Self::OutOfRange { field, min, max } => {
                write!(
                    f,
                    "OutOfRange: '{}' must be within [{}, {}]",
                    field, min, max
                )
            }
            Self::LengthOutOfRange { field, min, max } => {
                write!(
                    f,
                    "LengthOutOfRange: '{}' length must be within [{}, {}]",
                    field, min, max
                )
            }
            Self::UnknownEntity { kind, id } => {
                write!(
                    f,
                    "UnknownEntity: {} '{}' not found in project context",
                    kind, id
                )
            }
            Self::PreconditionFailed(msg) => write!(f, "PreconditionFailed: {}", msg),
            Self::PermissionDenied(msg) => write!(f, "PermissionDenied: {}", msg),
            Self::DomainMismatch(msg) => write!(f, "DomainMismatch: {}", msg),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRecord {
    pub path: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolErrorInfo {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub ok: bool,
    pub operation_id: String,
    pub tool: String,
    pub changed: Vec<ChangeRecord>,
    pub output: Value,
    pub warnings: Vec<String>,
    pub error: Option<ToolErrorInfo>,
    pub retryable: bool,
    pub project_revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub domain: SkillDomain,
    pub requires_context: Vec<String>,
    pub tools: Vec<String>,
    pub constraints: Vec<String>,
    pub planning_guidelines: Vec<String>,
    pub output_contract: String,
    pub validation_rules: Vec<String>,
    pub failure_conditions: Vec<String>,
    pub version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSelection {
    pub selected: Vec<SkillManifest>,
    pub rejected: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolAudit {
    pub timestamp_ms: u64,
    pub turn_id: String,
    pub tool: String,
    pub scope: String,
    pub ok: bool,
    pub duration_ms: u64,
    pub project_revision_before: u64,
    pub project_revision_after: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn classify_tool_meta(
    name: &str,
) -> (
    ToolDomain,
    Vec<Permission>,
    Vec<Precondition>,
    Vec<SideEffect>,
    bool,
    bool,
) {
    match name {
        "get_project_context"
        | "get_reference"
        | "get_style_rules"
        | "visual_search"
        | "search_references"
        | "read_filmstrip"
        | "inspect_ref_frame"
        | "sample_ref_region" => (
            ToolDomain::Context,
            vec![Permission::ReadProjectAsset],
            vec![],
            vec![SideEffect::None],
            false,
            true,
        ),
        "read" | "glob" | "grep" | "lsp" => (
            ToolDomain::Files,
            vec![Permission::ReadProjectAsset],
            vec![Precondition::ActiveProjectOpen],
            vec![SideEffect::None],
            false,
            true,
        ),
        "write" | "edit" | "apply_patch" | "snapshot" => (
            ToolDomain::Files,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![SideEffect::WritesWorkspaceFiles],
            true,
            true,
        ),
        "film_scaffold" | "produce_video" => (
            ToolDomain::Scene,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![SideEffect::WritesWorkspaceFiles],
            true,
            true,
        ),
        "universal_motion" | "physics_intent" => (
            ToolDomain::MotionGraphics,
            vec![Permission::ModifySceneAnimationCamera],
            vec![],
            vec![SideEffect::WritesWorkspaceFiles],
            true,
            true,
        ),
        "mesh_process" => (
            ToolDomain::Scene,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![
                SideEffect::WritesWorkspaceFiles,
                SideEffect::GeneratesAssets,
            ],
            false,
            false,
        ),
        "rig_studio" => (
            ToolDomain::Rig,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![
                SideEffect::WritesWorkspaceFiles,
                SideEffect::GeneratesAssets,
            ],
            true,
            true,
        ),
        "film_audio" | "voicebox_speak" | "generate_smart_sfx" => (
            ToolDomain::Audio,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![
                SideEffect::WritesWorkspaceFiles,
                SideEffect::GeneratesAssets,
            ],
            false,
            true,
        ),
        "generate_image"
        | "image_to_3d"
        | "add_reference"
        | "set_reference_info"
        | "extract_video_reference" => (
            ToolDomain::Reference,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![
                SideEffect::GeneratesAssets,
                SideEffect::WritesWorkspaceFiles,
            ],
            true,
            true,
        ),
        "capture_film_preview" => (
            ToolDomain::Camera,
            vec![Permission::ReadProjectAsset],
            vec![Precondition::ActiveProjectOpen],
            vec![SideEffect::GeneratesAssets],
            false,
            true,
        ),
        "render_video" => (
            ToolDomain::Render,
            vec![Permission::RenderExport],
            vec![Precondition::ActiveProjectOpen],
            vec![SideEffect::GeneratesAssets, SideEffect::SpawnsSubprocess],
            false,
            true,
        ),
        "bash" | "codemode" | "webfetch" | "websearch" => (
            ToolDomain::System,
            vec![Permission::ShellNetwork],
            vec![],
            vec![SideEffect::SpawnsSubprocess],
            false,
            true,
        ),
        "manage_operational_tasks" => (
            ToolDomain::System,
            vec![Permission::ModifySceneAnimationCamera],
            vec![Precondition::ActiveProjectOpen],
            vec![SideEffect::WritesWorkspaceFiles],
            true,
            true,
        ),
        "todowrite" | "question" => (
            ToolDomain::System,
            vec![Permission::ReadProjectAsset],
            vec![],
            vec![SideEffect::None],
            true,
            true,
        ),
        "task" => (
            ToolDomain::System,
            vec![Permission::ShellNetwork],
            vec![],
            vec![SideEffect::SpawnsSubprocess],
            false,
            true,
        ),
        _ => (
            ToolDomain::System,
            vec![Permission::ReadProjectAsset],
            vec![],
            vec![SideEffect::None],
            false,
            true,
        ),
    }
}

/// Derives machine-readable `ToolCapability` records directly from `catalog::build_tool_definitions()`
/// so schemas are never duplicated.
pub fn capability_catalog() -> Vec<ToolCapability> {
    let defs = crate::tool::catalog::build_tool_definitions();
    let default_out_schema = json!({
        "type": "object",
        "properties": {
            "ok": { "type": "boolean" },
            "error": { "type": "string" }
        }
    });
    defs.into_iter()
        .filter_map(|def| {
            let func = def.get("function")?;
            let name = func.get("name")?.as_str()?.to_string();
            let description = func
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let input_schema = func.get("parameters").cloned().unwrap_or_else(|| json!({}));
            let (
                domain,
                required_permissions,
                preconditions,
                side_effects,
                reversible,
                cancellable,
            ) = classify_tool_meta(&name);
            Some(ToolCapability {
                id: format!("tool.{}", name),
                name,
                description,
                domain,
                input_schema,
                output_schema: default_out_schema.clone(),
                required_permissions,
                preconditions,
                side_effects,
                error_conditions: vec![
                    "MissingParam".to_string(),
                    "UnknownField".to_string(),
                    "InvalidType".to_string(),
                    "InvalidEnum".to_string(),
                    "OutOfRange".to_string(),
                    "LengthOutOfRange".to_string(),
                    "PermissionDenied".to_string(),
                    "PreconditionFailed".to_string(),
                ],
                reversible,
                cancellable,
            })
        })
        .collect()
}

pub fn permission_allowed_in_scope(perm: Permission, scope: McpScope) -> bool {
    match perm {
        Permission::ReadProjectAsset => true,
        Permission::ModifySceneAnimationCamera => {
            matches!(scope, McpScope::StudioAuthor | McpScope::StudioRender)
        }
        Permission::RenderExport => matches!(scope, McpScope::StudioRender),
        Permission::DestructiveDelete => false,
        Permission::ShellNetwork => false,
    }
}

fn check_type_matches(expected: &str, val: &Value) -> bool {
    match expected {
        "string" => val.is_string(),
        "boolean" => val.is_boolean(),
        "integer" => val.is_i64() || val.is_u64(),
        "number" => val.is_number(),
        "array" => val.is_array(),
        "object" => val.is_object(),
        _ => true,
    }
}

fn alias_keys_for(key: &str) -> &'static [&'static str] {
    match key {
        "filePath" => &["filePath", "path", "file", "target"],
        "path" => &["path", "source", "filePath"],
        "patchText" => &["patchText", "patch"],
        _ => &[],
    }
}

fn validate_schema_value(
    field: &str,
    schema: &Value,
    val: &Value,
) -> Result<(), ToolValidationError> {
    if val.is_null() {
        return Ok(());
    }
    for combiner in ["oneOf", "anyOf"] {
        if let Some(options) = schema.get(combiner).and_then(Value::as_array) {
            let mut fallback: Option<ToolValidationError> = None;
            for option in options {
                match validate_schema_value(field, option, val) {
                    Ok(()) => return Ok(()),
                    Err(err) => {
                        // Surface the precise error from the branch whose single-value
                        // `enum` discriminator matches the input (e.g. `op`).
                        let discriminated = val.as_object().is_some_and(|obj| {
                            obj.iter().any(|(key, value)| {
                                option
                                    .get("properties")
                                    .and_then(|p| p.get(key))
                                    .and_then(|s| s.get("enum"))
                                    .and_then(Value::as_array)
                                    .is_some_and(|allowed| {
                                        allowed.len() == 1 && allowed[0] == *value
                                    })
                            })
                        });
                        if discriminated {
                            return Err(err);
                        }
                        fallback.get_or_insert(err);
                    }
                }
            }
            return Err(fallback.unwrap_or(ToolValidationError::InvalidType {
                field: field.to_string(),
                expected: format!("a valid {combiner} branch"),
            }));
        }
    }
    if let Some(expected_type) = schema.get("type").and_then(Value::as_str) {
        if !check_type_matches(expected_type, val) {
            return Err(ToolValidationError::InvalidType {
                field: field.to_string(),
                expected: expected_type.to_string(),
            });
        }
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        if !allowed.iter().any(|item| item == val) {
            return Err(ToolValidationError::InvalidEnum {
                field: field.to_string(),
                value: val.to_string(),
            });
        }
    }
    if let Some(num) = val.as_f64() {
        if !num.is_finite() {
            return Err(ToolValidationError::InvalidType {
                field: field.to_string(),
                expected: "finite number".to_string(),
            });
        }
        let min_opt = schema.get("minimum").and_then(Value::as_f64);
        let max_opt = schema.get("maximum").and_then(Value::as_f64);
        let exc_min = schema.get("exclusiveMinimum").and_then(Value::as_f64);
        let exc_max = schema.get("exclusiveMaximum").and_then(Value::as_f64);
        let below_min = min_opt.is_some_and(|m| num < m) || exc_min.is_some_and(|m| num <= m);
        let above_max = max_opt.is_some_and(|m| num > m) || exc_max.is_some_and(|m| num >= m);
        if below_min || above_max {
            return Err(ToolValidationError::OutOfRange {
                field: field.to_string(),
                min: min_opt.or(exc_min).unwrap_or(f64::NEG_INFINITY),
                max: max_opt.or(exc_max).unwrap_or(f64::INFINITY),
            });
        }
    }
    if let Some(s) = val.as_str() {
        let len = s.chars().count();
        let min_len = schema
            .get("minLength")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        let max_len = schema
            .get("maxLength")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        if min_len.is_some_and(|m| len < m) || max_len.is_some_and(|m| len > m) {
            return Err(ToolValidationError::LengthOutOfRange {
                field: field.to_string(),
                min: min_len.unwrap_or(0),
                max: max_len.unwrap_or(usize::MAX),
            });
        }
    }
    if let Some(arr) = val.as_array() {
        let min_items = schema
            .get("minItems")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        let max_items = schema
            .get("maxItems")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        if min_items.is_some_and(|m| arr.len() < m) || max_items.is_some_and(|m| arr.len() > m) {
            return Err(ToolValidationError::LengthOutOfRange {
                field: field.to_string(),
                min: min_items.unwrap_or(0),
                max: max_items.unwrap_or(usize::MAX),
            });
        }
        if let Some(item_schema) = schema.get("items") {
            for (idx, item) in arr.iter().enumerate() {
                validate_schema_value(&format!("{field}[{idx}]"), item_schema, item)?;
            }
        }
    }
    if let Some(obj) = val.as_object() {
        let props = schema.get("properties").and_then(Value::as_object);
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for req in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(req) {
                    return Err(ToolValidationError::MissingParam(format!("{field}.{req}")));
                }
            }
        }
        if let Some(props) = props {
            for (key, sub_schema) in props {
                if let Some(sub_val) = obj.get(key) {
                    validate_schema_value(&format!("{field}.{key}"), sub_schema, sub_val)?;
                }
            }
        }
        if schema.get("additionalProperties").and_then(Value::as_bool) == Some(false) {
            for key in obj.keys() {
                if !props.is_some_and(|p| p.contains_key(key)) {
                    return Err(ToolValidationError::UnknownField(format!("{field}.{key}")));
                }
            }
        }
    }
    Ok(())
}

fn validate_tool_args_and_preconditions(
    capability: &ToolCapability,
    args: &Value,
    context: &ProjectContextSnapshot,
) -> Result<(), ToolValidationError> {
    if capability
        .preconditions
        .contains(&Precondition::ActiveProjectOpen)
        && !context.project.open
    {
        return Err(ToolValidationError::PreconditionFailed(format!(
            "Tool '{}' requires an active open workspace project",
            capability.name
        )));
    }

    let args_obj = args
        .as_object()
        .ok_or_else(|| ToolValidationError::InvalidType {
            field: "$".to_string(),
            expected: "object".to_string(),
        })?;

    if let Some(required) = capability
        .input_schema
        .get("required")
        .and_then(Value::as_array)
    {
        for req_val in required {
            if let Some(req_key) = req_val.as_str() {
                let aliases = alias_keys_for(req_key);
                let present = if aliases.is_empty() {
                    args_obj.get(req_key).is_some_and(|v| !v.is_null())
                } else {
                    aliases
                        .iter()
                        .any(|k| args_obj.get(*k).is_some_and(|v| !v.is_null()))
                };
                if !present {
                    return Err(ToolValidationError::MissingParam(req_key.to_string()));
                }
            }
        }
    }

    if capability
        .input_schema
        .get("additionalProperties")
        .and_then(Value::as_bool)
        == Some(false)
    {
        let props = capability
            .input_schema
            .get("properties")
            .and_then(Value::as_object);
        let required_keys: Vec<&str> = capability
            .input_schema
            .get("required")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for key in args_obj.keys() {
            let declared = props.is_some_and(|p| p.contains_key(key));
            let aliased = required_keys
                .iter()
                .any(|req| alias_keys_for(req).contains(&key.as_str()));
            if !declared && !aliased {
                return Err(ToolValidationError::UnknownField(key.clone()));
            }
        }
    }

    if let Some(props) = capability
        .input_schema
        .get("properties")
        .and_then(Value::as_object)
    {
        for (prop_name, prop_schema) in props {
            if let Some(arg_val) = args_obj.get(prop_name) {
                validate_schema_value(prop_name, prop_schema, arg_val)?;
            }
        }
    }

    if let Some(max_toks) = args_obj.get("maxTokens").and_then(Value::as_i64) {
        if max_toks <= 0 || max_toks > 100_000 {
            return Err(ToolValidationError::OutOfRange {
                field: "maxTokens".to_string(),
                min: 1.0,
                max: 100_000.0,
            });
        }
    }

    if let Some(scene_id) = args_obj.get("sceneId").and_then(Value::as_str) {
        if !context.scenes.is_empty() && !context.scenes.iter().any(|s| s.id == scene_id) {
            return Err(ToolValidationError::UnknownEntity {
                kind: "scene".to_string(),
                id: scene_id.to_string(),
            });
        }
    }

    Ok(())
}

/// Validates a tool invocation against MCP scope permissions, required params, JSON primitive types,
/// and project context preconditions.
pub fn validate_tool_call(
    capability: &ToolCapability,
    args: &Value,
    context: &ProjectContextSnapshot,
    scope: McpScope,
) -> Result<(), ToolValidationError> {
    if !is_tool_allowed_in_role(
        scope.as_str(),
        &capability.name,
        scope == McpScope::StudioRender,
    ) {
        return Err(ToolValidationError::PermissionDenied(format!(
            "Tool '{}' is blocked under MCP scope '{}'",
            capability.name,
            scope.as_str()
        )));
    }
    for perm in &capability.required_permissions {
        if !permission_allowed_in_scope(*perm, scope) {
            return Err(ToolValidationError::PermissionDenied(format!(
                "Permission '{:?}' required by '{}' is denied in scope '{}'",
                perm,
                capability.name,
                scope.as_str()
            )));
        }
    }

    validate_tool_args_and_preconditions(capability, args, context)
}

/// Validates an internal agent-turn tool call against its `ToolProfile` role, required params,
/// primitive JSON types, and project context preconditions.
pub fn validate_tool_call_for_profile(
    capability: &ToolCapability,
    args: &Value,
    context: &ProjectContextSnapshot,
    profile: crate::tool::profiles::ToolProfile,
) -> Result<(), ToolValidationError> {
    if let Err(reason) =
        crate::tool::profiles::check_tool_allowed_runtime(profile, &capability.name)
    {
        return Err(ToolValidationError::PermissionDenied(reason));
    }
    validate_tool_args_and_preconditions(capability, args, context)
}

/// Normalizes any tool JSON return value into the strict `ToolResult` contract without lying about errors.
pub fn normalize_tool_result(
    tool: &str,
    operation_id: &str,
    raw: &Value,
    project_revision: u64,
) -> ToolResult {
    let err_msg = raw.get("error").and_then(Value::as_str).map(str::to_string);
    let explicit_ok = raw.get("ok").and_then(Value::as_bool);
    let ok = match (explicit_ok, &err_msg) {
        (Some(false), _) => false,
        (_, Some(e)) if !e.trim().is_empty() => false,
        _ => true,
    };

    let mut changed = Vec::new();
    for key in [
        "path",
        "filePath",
        "outputPath",
        "assetPath",
        "blueprintPath",
        "ledgerPath",
        "resolvedPath",
        "diffPath",
        "previewPath",
    ] {
        if let Some(path) = raw
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !changed.iter().any(|c: &ChangeRecord| c.path == path) {
                changed.push(ChangeRecord {
                    path: path.to_string(),
                    kind: "file".to_string(),
                });
            }
        }
    }
    for key in ["files", "savedFiles"] {
        if let Some(arr) = raw.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if !changed.iter().any(|c: &ChangeRecord| c.path == s) {
                        changed.push(ChangeRecord {
                            path: s.to_string(),
                            kind: "file".to_string(),
                        });
                    }
                }
            }
        }
    }

    let warnings = raw
        .get("warnings")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(|| {
            raw.get("warning")
                .and_then(Value::as_str)
                .map(|s| vec![s.to_string()])
                .unwrap_or_default()
        });

    let error_type = raw
        .get("code")
        .or_else(|| raw.get("type"))
        .and_then(Value::as_str)
        .unwrap_or(if ok { "" } else { "tool.error" });
    let retryable = error_type == "tool.timeout"
        || raw
            .get("retryable")
            .and_then(Value::as_bool)
            .unwrap_or(false);

    ToolResult {
        ok,
        operation_id: operation_id.to_string(),
        tool: tool.to_string(),
        changed,
        output: raw.clone(),
        warnings,
        error: err_msg.map(|message| ToolErrorInfo {
            code: if error_type.is_empty() {
                "ToolError".to_string()
            } else {
                error_type.to_string()
            },
            message,
        }),
        retryable,
        project_revision,
    }
}

pub fn builtin_skill_manifests() -> Vec<SkillManifest> {
    vec![
        SkillManifest {
            id: "character-animation/locomotion".to_string(),
            name: "Character Locomotion & Rig Control".to_string(),
            description: "Key poses, walk/run gait continuity, IK grounding, and overlay isolation.".to_string(),
            domain: SkillDomain::Character,
            requires_context: vec!["rigs".to_string(), "timeline".to_string()],
            tools: vec!["get_project_context".to_string(), "rig_studio".to_string(), "universal_motion".to_string()],
            constraints: vec!["Preserve character scale and active skin preset across frames.".to_string()],
            planning_guidelines: vec!["Query `get_project_context` for `rig` domain before editing keyframes.".to_string()],
            output_contract: "Valid UniversalMotionDoc or rig film spec".to_string(),
            validation_rules: vec!["Check hip height, foot contact, and non-clobbering overlays.".to_string()],
            failure_conditions: vec!["Rig without skeleton".to_string()],
            version: 1,
        },
        SkillManifest {
            id: "object-animation/interaction".to_string(),
            name: "Object Props & Attachments".to_string(),
            description: "Deterministic prop motion, anchor grabs, and release pose persistence.".to_string(),
            domain: SkillDomain::Object,
            requires_context: vec!["scenes".to_string(), "assets".to_string()],
            tools: vec!["universal_motion".to_string(), "rig_studio".to_string()],
            constraints: vec!["Respect attachment hierarchy without cycles.".to_string()],
            planning_guidelines: vec!["Verify target prop exists in context before attach/grab.".to_string()],
            output_contract: "Acyclic attachment & deterministic prop keyframes".to_string(),
            validation_rules: vec!["No prop snap-back after release.".to_string()],
            failure_conditions: vec!["Missing target object".to_string()],
            version: 1,
        },
        SkillManifest {
            id: "camera-cinematography/framing".to_string(),
            name: "Camera & Framing Direction".to_string(),
            description: "Union-fit framing, camera easing, pan/zoom/orbit shots, and safe zones.".to_string(),
            domain: SkillDomain::Camera,
            requires_context: vec!["camera".to_string(), "scenes".to_string()],
            tools: vec!["get_project_context".to_string(), "inspect_ref_frame".to_string()],
            constraints: vec!["Keep subjects inside aspect safe zones.".to_string()],
            planning_guidelines: vec!["Inspect preview captures after changing focal framing.".to_string()],
            output_contract: "Smooth camera curves aligned to composition aspect ratio".to_string(),
            validation_rules: vec!["Camera target matches resolved prop/actor world transform.".to_string()],
            failure_conditions: vec!["Subject clipped out of frame".to_string()],
            version: 1,
        },
        SkillManifest {
            id: "motion-graphics/composition".to_string(),
            name: "Scene Composition & Motion Direction".to_string(),
            description: "Deterministic motion scenes, typography hierarchy, and timing beats.".to_string(),
            domain: SkillDomain::MotionGraphics,
            requires_context: vec!["scenes".to_string(), "timeline".to_string()],
            tools: vec!["rig_studio".to_string(), "universal_motion".to_string(), "render_video".to_string()],
            constraints: vec!["Evaluate motion deterministically from timeline time `t` without non-deterministic randomness.".to_string()],
            planning_guidelines: vec!["Build and verify scene contracts through Construction IR and UnifiedScene.".to_string()],
            output_contract: "Deterministic 3D UnifiedScene motion timeline and rendered MP4".to_string(),
            validation_rules: vec!["Zero invalid motion contracts or NaN transforms.".to_string()],
            failure_conditions: vec!["Broken motion timeline contract".to_string()],
            version: 1,
        },
        SkillManifest {
            id: "vfx-compositing/effects".to_string(),
            name: "Composable VFX, Image-to-Motion & Stylization".to_string(),
            description: "Pivot-aware effects, stylized shading, palette rules, and NPR outlines.".to_string(),
            domain: SkillDomain::Vfx,
            requires_context: vec!["scenes".to_string(), "assets".to_string()],
            tools: vec!["universal_motion".to_string(), "rig_studio".to_string()],
            constraints: vec![
                "Avoid overlapping opaque post overlays hiding dialogue text.".to_string(),
                "For Image-to-Motion, keep the actual uploaded source image from /img/... instead of redrawing a generic silhouette; anchor feet at bottom and keep moving regions separated on a clean backdrop plate.".to_string(),
            ],
            planning_guidelines: vec![
                "Verify effect timing within active scene interval.".to_string(),
                "For uploaded/workspace images (`img/*`), inspect visually with `read` first, load via `AM.loadImage('/img/...')` + `AM.whenImagesReady()`, separate subject/backdrop via `AM.extractSubjectMatte(img)`, animate hair/cloth/props with `AM.drawWindPuppet(ctx, matte, t, rect, opts)` + `AM.drawWindParticles(...)` (or quantize via `AM.pixelateCanvas` for pixel-art conversion), and match project aspect ratio cleanly.".to_string(),
            ],
            output_contract: "Composable effect timeline or deterministic animated Image-to-Motion scene verified via `capture_film_preview`".to_string(),
            validation_rules: vec!["Zero NaN/negative durations and distinct animated frames across timestamps.".to_string()],
            failure_conditions: vec!["Invalid effect descriptor or static identical frames".to_string()],
            version: 1,
        },
        SkillManifest {
            id: "scene-composition/lighting-stage".to_string(),
            name: "Scene Composition & Reference Cohesion".to_string(),
            description: "Visual cohesion across backgrounds, palette rules, and visual references.".to_string(),
            domain: SkillDomain::Composition,
            requires_context: vec!["references".to_string(), "scenes".to_string()],
            tools: vec!["rig_studio".to_string(), "generate_image".to_string()],
            constraints: vec!["Honor saved style rules when generating or staging assets.".to_string()],
            planning_guidelines: vec!["Check style rules and references prior to image generation.".to_string()],
            output_contract: "Cohesive multi-layer stage aligned with reference rules".to_string(),
            validation_rules: vec!["Capture composite preview after stage edits.".to_string()],
            failure_conditions: vec!["Missing reference asset".to_string()],
            version: 1,
        },
    ]
}

fn domain_keywords(domain: SkillDomain) -> &'static [&'static str] {
    match domain {
        SkillDomain::Character => &[
            "character",
            "karakter",
            "rig",
            "walk",
            "run",
            "pose",
            "locomotion",
            "ik",
        ],
        SkillDomain::Object => &[
            "object", "objek", "prop", "grab", "attach", "carry", "release",
        ],
        SkillDomain::Camera => &[
            "camera", "kamera", "frame", "zoom", "pan", "shot", "orbit", "closeup",
        ],
        SkillDomain::MotionGraphics => &[
            "html",
            "scene",
            "motion",
            "title",
            "typography",
            "svg",
            "video",
            "intro",
            "timeline",
            "beat",
            "sync",
            "audio",
            "sfx",
            "voice",
            "voiceover",
        ],
        SkillDomain::Vfx => &[
            "vfx", "effect", "efek", "glow", "outline", "npr", "blur", "pivot", "shader", "gambar",
            "image", "foto", "wind", "angin", "tertiup", "pixel", "pixelate", "sprite", "cutout",
        ],
        SkillDomain::Composition => &[
            "reference",
            "referensi",
            "style",
            "layout",
            "komposisi",
            "lighting",
            "color",
        ],
    }
}

/// Dynamically chooses applicable domain skills based on intent + project capabilities + available tools.
pub fn select_skills(
    prompt: &str,
    context: &ProjectContextSlice,
    available_tools: &[ToolCapability],
) -> SkillSelection {
    let available_names: HashSet<&str> = available_tools.iter().map(|t| t.name.as_str()).collect();
    let lower = prompt.to_ascii_lowercase();
    let mut selected = Vec::new();
    let mut rejected = Vec::new();
    let mut seen_domains = HashMap::<SkillDomain, String>::new();

    for manifest in builtin_skill_manifests() {
        let missing_tools: Vec<&str> = manifest
            .tools
            .iter()
            .filter(|t| !available_names.contains(t.as_str()))
            .map(String::as_str)
            .collect();
        if !missing_tools.is_empty() {
            rejected.push((
                manifest.id.clone(),
                format!("Required tool(s) unavailable: {}", missing_tools.join(", ")),
            ));
            continue;
        }

        if manifest.domain == SkillDomain::Character {
            if let Some(rigs) = &context.rigs {
                if !rigs.is_empty() && rigs.iter().all(|r| !r.available) {
                    rejected.push((
                        manifest.id.clone(),
                        "Project rig has no skeleton/blueprint available".to_string(),
                    ));
                    continue;
                }
            }
        }

        let matched = domain_keywords(manifest.domain)
            .iter()
            .any(|kw| lower.contains(kw));
        if matched {
            if let Some(prev) = seen_domains.get(&manifest.domain) {
                rejected.push((
                    manifest.id.clone(),
                    format!("Conflicts with already selected domain skill '{}'", prev),
                ));
                continue;
            }
            seen_domains.insert(manifest.domain, manifest.id.clone());
            selected.push(manifest);
        }
    }

    SkillSelection { selected, rejected }
}

/// Renders compact prompt block for selected skills (keeps system prompt lean).
pub fn render_selected_skills_block(selection: &SkillSelection) -> String {
    if selection.selected.is_empty() {
        return String::new();
    }
    let mut out = String::from("<domain_skills>");
    for sk in &selection.selected {
        out.push_str(&format!(
            "\n- {} ({:?}): {} Guidelines: {} Constraints: {}",
            sk.id,
            sk.domain,
            sk.description,
            sk.planning_guidelines.join(" "),
            sk.constraints.join(" ")
        ));
    }
    out.push_str("\n</domain_skills>");
    out
}

/// Appends one `ToolAudit` JSONL record into `<workspace>/.aetheria/tool-audit.jsonl`.
pub fn append_tool_audit(workspace_dir: &str, record: &ToolAudit) {
    let trimmed = workspace_dir.trim();
    if trimmed.is_empty() {
        return;
    }
    let ws_root = Path::new(trimmed);
    if !ws_root.is_dir() {
        return;
    }
    let audit_path = ws_root.join(".aetheria").join("tool-audit.jsonl");
    if !contains_path(ws_root, &audit_path) {
        return;
    }
    if let Some(parent) = audit_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(line) = serde_json::to_string(record) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&audit_path)
        {
            let _ = writeln!(f, "{}", line);
        }
    }
}

pub fn read_recent_tool_audits(workspace_dir: &str, limit: usize) -> Vec<ToolAudit> {
    let trimmed = workspace_dir.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let ws_root = Path::new(trimmed);
    let audit_path = ws_root.join(".aetheria").join("tool-audit.jsonl");
    if !contains_path(ws_root, &audit_path) || !audit_path.is_file() {
        return Vec::new();
    }
    let Ok(raw) = std::fs::read_to_string(&audit_path) else {
        return Vec::new();
    };
    let mut records: Vec<ToolAudit> = raw
        .lines()
        .filter_map(|line| serde_json::from_str::<ToolAudit>(line).ok())
        .collect();
    if records.len() > limit {
        records = records.split_off(records.len() - limit);
    }
    records
}

/// Records an audit event around a completed tool call.
pub fn record_tool_execution_audit(
    workspace_dir: &str,
    turn_id: &str,
    tool: &str,
    scope: &str,
    started_ms: u64,
    rev_before: u64,
    output: &Value,
) {
    let normalized = normalize_tool_result(tool, turn_id, output, rev_before);
    let rev_after = compute_workspace_revision(workspace_dir);
    let duration_ms = now_ms().saturating_sub(started_ms);
    let audit = ToolAudit {
        timestamp_ms: now_ms(),
        turn_id: turn_id.to_string(),
        tool: tool.to_string(),
        scope: scope.to_string(),
        ok: normalized.ok,
        duration_ms,
        project_revision_before: rev_before,
        project_revision_after: rev_after,
        error: normalized.error.map(|e| e.message),
    };
    append_tool_audit(workspace_dir, &audit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::gen_id;
    use crate::session::agent_turn::project_context::{
        build_project_context, retrieve_context, ContextQuery,
    };

    #[test]
    fn capability_catalog_covers_priority_tools_without_schema_loss() {
        let caps = capability_catalog();
        for required in [
            "get_project_context",
            "film_audio",
            "rig_studio",
            "universal_motion",
            "render_video",
            "write",
        ] {
            assert!(
                caps.iter().any(|c| c.name == required),
                "Missing capability for {}",
                required
            );
        }
    }

    #[test]
    fn validate_tool_call_enforces_scope_params_types_and_preconditions() {
        let caps = capability_catalog();
        let ws = std::env::temp_dir().join(format!("cap_val_{}", gen_id("v")));
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("film.json"),
            r#"{"scenes":[{"id":"intro","script":"script/intro.js"}]}"#,
        )
        .unwrap();
        let open_ctx = build_project_context(&ws.to_string_lossy());
        let closed_ctx = build_project_context("Z:/no_such_dir_xyz");

        let write_cap = caps.iter().find(|c| c.name == "write").unwrap();
        let ctx_cap = caps
            .iter()
            .find(|c| c.name == "get_project_context")
            .unwrap();
        let render_cap = caps.iter().find(|c| c.name == "render_video").unwrap();

        // Role denial
        assert!(matches!(
            validate_tool_call_for_profile(
                write_cap,
                &json!({"filePath": "a.txt", "content": "x"}),
                &open_ctx,
                ToolProfile::Explore
            ),
            Err(ToolValidationError::PermissionDenied(_))
        ));
        assert!(matches!(
            validate_tool_call_for_profile(
                render_cap,
                &json!({}),
                &open_ctx,
                ToolProfile::Director {
                    include_render: false
                }
            ),
            Err(ToolValidationError::PermissionDenied(_))
        ));

        // Precondition failure
        assert!(matches!(
            validate_tool_call_for_profile(
                write_cap,
                &json!({"filePath": "a.txt", "content": "x"}),
                &closed_ctx,
                ToolProfile::Director {
                    include_render: false
                }
            ),
            Err(ToolValidationError::PreconditionFailed(_))
        ));

        // MissingParam
        assert!(matches!(
            validate_tool_call_for_profile(
                write_cap,
                &json!({"content": "x"}),
                &open_ctx,
                ToolProfile::Director {
                    include_render: false
                }
            ),
            Err(ToolValidationError::MissingParam(_))
        ));

        // InvalidType (strict integer check, no silent coercion)
        assert!(matches!(
            validate_tool_call_for_profile(
                ctx_cap,
                &json!({"maxTokens": "not_an_int"}),
                &open_ctx,
                ToolProfile::Director {
                    include_render: false
                }
            ),
            Err(ToolValidationError::InvalidType { field, .. }) if field == "maxTokens"
        ));

        // UnknownEntity
        assert!(matches!(
            validate_tool_call_for_profile(
                ctx_cap,
                &json!({"sceneId": "missing_scene"}),
                &open_ctx,
                ToolProfile::Director {
                    include_render: false
                }
            ),
            Err(ToolValidationError::UnknownEntity { kind, id }) if kind == "scene" && id == "missing_scene"
        ));

        // Enum validation
        let rig_cap = caps.iter().find(|c| c.name == "rig_studio").unwrap();
        assert!(matches!(
            validate_tool_call_for_profile(
                rig_cap,
                &json!({"action": "bogus_action"}),
                &open_ctx,
                ToolProfile::Director {
                    include_render: false
                }
            ),
            Err(ToolValidationError::InvalidEnum { field, .. }) if field == "action"
        ));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn select_skills_filters_by_relevance_and_rejects_unavailable_tools() {
        let caps = capability_catalog();
        let readonly_caps: Vec<_> = caps
            .iter()
            .filter(|c| is_tool_allowed_in_role("explore", &c.name, false))
            .cloned()
            .collect();
        let empty_ctx = build_project_context("Z:/no_such_dir_xyz");
        let slice = retrieve_context(&empty_ctx, &ContextQuery::default());

        let sel = select_skills(
            "Make the character walk forward with camera zoom",
            &slice,
            &readonly_caps,
        );
        // character-animation requires rig_studio & universal_motion which readonly lacks
        assert!(sel
            .rejected
            .iter()
            .any(|(id, _)| id == "character-animation/locomotion"));

        let full_sel = select_skills("Make the character walk forward", &slice, &caps);
        assert!(full_sel
            .selected
            .iter()
            .any(|s| s.id == "character-animation/locomotion"));
        assert!(!full_sel
            .selected
            .iter()
            .any(|s| s.id == "vfx-compositing/effects"));
    }

    #[test]
    fn normalize_result_never_lies_and_audit_log_persists() {
        let ws = std::env::temp_dir().join(format!("cap_audit_{}", gen_id("a")));
        std::fs::create_dir_all(&ws).unwrap();
        let partial_err =
            json!({ "ok": false, "code": "INVALID_INPUT", "error": "disk full", "path": "a.js" });
        let norm = normalize_tool_result("write", "op1", &partial_err, 5);
        assert!(!norm.ok);
        assert_eq!(norm.changed.len(), 1);
        assert_eq!(norm.error.as_ref().unwrap().code, "INVALID_INPUT");
        let mesh_ok =
            json!({ "ok": true, "outputPath": "out/mesh.glb", "warning": "geometry-only" });
        let norm_mesh = normalize_tool_result("mesh_process", "op2", &mesh_ok, 6);
        assert!(norm_mesh.ok);
        assert_eq!(norm_mesh.changed.len(), 1);
        assert_eq!(norm_mesh.changed[0].path, "out/mesh.glb");
        assert_eq!(norm_mesh.warnings, vec!["geometry-only".to_string()]);

        record_tool_execution_audit(
            &ws.to_string_lossy(),
            "turn_1",
            "write",
            "mcp-studio",
            now_ms(),
            5,
            &partial_err,
        );
        let audits = read_recent_tool_audits(&ws.to_string_lossy(), 10);
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].tool, "write");
        assert!(!audits[0].ok);
        let _ = std::fs::remove_dir_all(&ws);
    }
}
