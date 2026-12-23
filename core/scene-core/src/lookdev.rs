
use crate::viewlayer::{LightLinkEntry, LightLinkingSet};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightRole {
    Key,
    Fill,
    Rim,
    Background,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookdevLight {
    pub id: String,
    pub role: LightRole,
    pub energy: f32,
    pub color: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookdevRig {
    pub lights: Vec<LookdevLight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdri_override: Option<String>,
}

impl LookdevRig {
    pub fn standard_three_point() -> Self {
        Self {
            lights: vec![
                LookdevLight {
                    id: "lookdev_key".into(),
                    role: LightRole::Key,
                    energy: 1.0,
                    color: [1.0, 0.95, 0.9],
                    collection_id: None,
                },
                LookdevLight {
                    id: "lookdev_fill".into(),
                    role: LightRole::Fill,
                    energy: 0.4,
                    color: [0.9, 0.95, 1.0],
                    collection_id: None,
                },
                LookdevLight {
                    id: "lookdev_rim".into(),
                    role: LightRole::Rim,
                    energy: 0.8,
                    color: [0.85, 0.9, 1.0],
                    collection_id: None,
                },
            ],
            world_override: None,
            hdri_override: None,
        }
    }

    pub fn per_shot_linking(&self, shot_collection: &str) -> LightLinkingSet {
        let mut set = LightLinkingSet::default();
        for light in &self.lights {
            match light.role {
                LightRole::Key | LightRole::Rim => {
                    set.receivers.push(LightLinkEntry::include(shot_collection.to_string()))
                }
                LightRole::Fill | LightRole::Background => {}
            }
        }
        set
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookdevSphereSpec {
    pub name: String,
    pub metallic: f32,
    pub roughness: f32,
}

pub fn chrome_sphere_spec() -> LookdevSphereSpec {
    LookdevSphereSpec {
        name: "Lookdev Chrome".into(),
        metallic: 1.0,
        roughness: 0.05,
    }
}

pub fn diffuse_sphere_spec() -> LookdevSphereSpec {
    LookdevSphereSpec {
        name: "Lookdev Diffuse".into(),
        metallic: 0.0,
        roughness: 0.9,
    }
}

pub fn required_aovs_for_kinds(kind_tags: &[String]) -> Vec<String> {
    const TABLE: [(&str, &str); 7] = [
        ("defocus", "depth"),
        ("vector", "vector"),
        ("bokeh", "bokeh"),
        ("cryptomatte", "cryptomatte"),
        ("lensdistortion", "distortion"),
        ("lens_distortion", "distortion"),
        ("moviedistortion", "distortion"),
    ];
    let mut out: Vec<String> = vec!["beauty".to_string()];
    for tag in kind_tags {
        let lower = tag.to_ascii_lowercase();
        for (needle, pass) in TABLE {
            if lower.contains(needle) && !out.iter().any(|p| p == pass) {
                out.push(pass.to_string());
            }
        }
        if lower.contains("displace") && !out.iter().any(|p| p == "displacement") {
            out.push("displacement".to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn required_aovs_from_dag(dag: &crate::compositor::CompositorDag) -> Vec<String> {
    let tags: Vec<String> = dag
        .nodes
        .iter()
        .map(|n| {
            let dbg = format!("{:?}", n.kind);
            dbg.split(|c: char| c == ' ' || c == '{' || c == '(')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    required_aovs_for_kinds(&tags)
}

#[derive(Debug, Clone, PartialEq)]
pub struct AovChecklist {
    pub required: Vec<String>,
    pub available: Vec<String>,
    pub missing: Vec<String>,
}

impl AovChecklist {
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }
}

pub fn check_aovs(required: &[String], available: &[String]) -> AovChecklist {
    let missing: Vec<String> = required
        .iter()
        .filter(|r| !available.iter().any(|a| a == *r))
        .cloned()
        .collect();
    AovChecklist {
        required: required.to_vec(),
        available: available.to_vec(),
        missing,
    }
}

pub fn validate_aov_gate(
    dag: &crate::compositor::CompositorDag,
    available_passes: &[String],
) -> Result<AovChecklist, String> {
    let required = required_aovs_from_dag(dag);
    let checklist = check_aovs(&required, available_passes);
    if !checklist.is_complete() {
        return Err(format!(
            "[CHECK] missing AOV pass(es) for compositor: {}",
            checklist.missing.join(", ")
        ));
    }
    Ok(checklist)
}

pub fn world_override_for_layer(
    _layer: &crate::viewlayer::ViewLayer,
    rig: &LookdevRig,
) -> String {
    rig.world_override.clone().unwrap_or_else(|| "scene-world".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_point_rig_and_spheres_exact() {
        let rig = LookdevRig::standard_three_point();
        assert_eq!(rig.lights.len(), 3);
        assert_eq!(rig.lights[0].role, LightRole::Key);
        assert!((rig.lights[0].energy - 1.0).abs() < 1e-6);
        assert!((rig.lights[1].energy - 0.4).abs() < 1e-6);
        assert!((rig.lights[2].energy - 0.8).abs() < 1e-6);
        let chrome = chrome_sphere_spec();
        assert_eq!(chrome.metallic, 1.0);
        assert!((chrome.roughness - 0.05).abs() < 1e-6);
        let diffuse = diffuse_sphere_spec();
        assert_eq!(diffuse.metallic, 0.0);
        assert!((diffuse.roughness - 0.9).abs() < 1e-6);
    }

    #[test]
    fn per_shot_linking_restricts_key_and_rim() {
        let rig = LookdevRig::standard_three_point();
        let set = rig.per_shot_linking("shot_chars");
        assert_eq!(set.receivers.len(), 2);
        assert!(set.receivers.iter().all(|r| r.target_id == "shot_chars"));
        assert!(set.blockers.is_empty());
        let layer = crate::viewlayer::ViewLayer::new("Beauty");
        assert_eq!(world_override_for_layer(&layer, &rig), "scene-world");
        let rig2 = LookdevRig {
            world_override: Some("hdri_night".into()),
            ..rig
        };
        assert_eq!(world_override_for_layer(&layer, &rig2), "hdri_night");
    }

    #[test]
    fn aov_matrix_mapping_and_gate() {
        let kinds = vec![
            "Defocus".to_string(),
            "VectorBlur".to_string(),
            "Cryptomatte".to_string(),
            "Blur".to_string(),
        ];
        let required = required_aovs_for_kinds(&kinds);
        assert!(required.contains(&"beauty".to_string()));
        assert!(required.contains(&"depth".to_string()));
        assert!(required.contains(&"vector".to_string()));
        assert!(required.contains(&"cryptomatte".to_string()));
        assert!(!required.contains(&"bokeh".to_string()));

        let checklist = check_aovs(&required, &["beauty".to_string(), "depth".to_string()]);
        assert!(!checklist.is_complete());
        assert!(checklist.missing.contains(&"vector".to_string()));

        let dag = crate::compositor::CompositorDag::default();
        let ok = validate_aov_gate(&dag, &["beauty".to_string()]).unwrap();
        assert!(ok.is_complete());
        let err = validate_aov_gate(&dag, &[]).unwrap_err();
        assert!(err.contains("beauty"), "{err}");
    }
}
