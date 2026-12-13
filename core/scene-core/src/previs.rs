//! Previs → hero asset swap (`scene_core::previs`, K-WF7).
//!
//! Blocking is done fast with a stand-in (proxy) collection whose
//! `proxy_for_asset_id` names the final hero asset. The swap moves
//! the proxy's root placement (`instance_offset`), its objects and
//! its timeline markers onto the hero collection, so camera
//! blocking and rough timing survive without redoing layout.

use crate::collection::CollectionTree;
use motion::TimelineMarker;

/// Planned swap (K-WF7 inspection before execution).
#[derive(Debug, Clone, PartialEq)]
pub struct HeroSwapPlan {
    pub proxy_collection_id: String,
    pub hero_collection_id: String,
    pub hero_asset_id: String,
    pub object_count: usize,
}

/// Outcome of an executed swap (K-WF7).
#[derive(Debug, Clone, PartialEq)]
pub struct PrevisSwapReport {
    pub proxy_collection_id: String,
    pub hero_collection_id: String,
    pub hero_asset_id: String,
    pub moved_objects: Vec<String>,
    pub transferred_markers: usize,
}

/// Marks a collection as a previs stand-in for `hero_asset_id`.
pub fn mark_proxy_collection(
    tree: &mut CollectionTree,
    collection_id: &str,
    hero_asset_id: &str,
) -> Result<(), String> {
    if hero_asset_id.trim().is_empty() {
        return Err("[CHECK] hero asset id must not be empty".into());
    }
    let col = tree
        .get_mut(collection_id)
        .ok_or_else(|| format!("[CHECK] collection '{collection_id}' not found"))?;
    col.proxy_for_asset_id = Some(hero_asset_id.to_string());
    Ok(())
}

/// All previs proxy bindings in the tree, sorted by collection id.
pub fn find_previs_proxies(tree: &CollectionTree) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = tree
        .collections
        .values()
        .filter_map(|c| c.proxy_for_asset_id.as_ref().map(|h| (c.id.clone(), h.clone())))
        .collect();
    out.sort();
    out
}

/// Inspects a swap without mutating (K-WF7 plan).
pub fn plan_swap(tree: &CollectionTree, proxy_collection_id: &str) -> Result<HeroSwapPlan, String> {
    let proxy = tree
        .get(proxy_collection_id)
        .ok_or_else(|| format!("[CHECK] proxy collection '{proxy_collection_id}' not found"))?;
    let hero_asset_id = proxy.proxy_for_asset_id.clone().ok_or_else(|| {
        format!("[CHECK] collection '{proxy_collection_id}' is not marked as a previs proxy")
    })?;
    Ok(HeroSwapPlan {
        proxy_collection_id: proxy_collection_id.to_string(),
        hero_collection_id: hero_asset_id.clone(),
        hero_asset_id,
        object_count: proxy.objects.len(),
    })
}

/// Executes proxy → hero swap (K-WF7):
/// - hero collection inherits the proxy's `instance_offset`
///   (root blocking transform carries over),
/// - proxy objects move into the hero collection,
/// - markers naming/bound to the proxy collection are repointed
///   at the hero collection,
/// - the proxy marker is cleared (swap complete).
pub fn execute_swap(
    tree: &mut CollectionTree,
    markers: &mut Vec<TimelineMarker>,
    proxy_collection_id: &str,
    hero_collection_id: &str,
) -> Result<PrevisSwapReport, String> {
    tree.validate()?;
    let (hero_asset_id, root_offset, objects) = {
        let proxy = tree
            .get(proxy_collection_id)
            .ok_or_else(|| format!("[CHECK] proxy collection '{proxy_collection_id}' not found"))?;
        let hero_asset_id = proxy.proxy_for_asset_id.clone().ok_or_else(|| {
            format!("[CHECK] collection '{proxy_collection_id}' is not marked as a previs proxy")
        })?;
        (hero_asset_id, proxy.instance_offset, proxy.objects.clone())
    };
    if !tree.collections.contains_key(hero_collection_id) {
        return Err(format!("[CHECK] hero collection '{hero_collection_id}' not found"));
    }
    // Root transform carries to the hero collection.
    tree.get_mut(hero_collection_id)
        .expect("hero checked")
        .instance_offset = root_offset;
    // Objects move proxy -> hero (dedup within hero).
    let mut moved = Vec::new();
    for obj in &objects {
        let hero = tree.get_mut(hero_collection_id).expect("hero checked");
        if !hero.objects.iter().any(|o| o == obj) {
            hero.objects.push(obj.clone());
            moved.push(obj.clone());
        }
    }
    tree.get_mut(proxy_collection_id)
        .expect("proxy checked")
        .objects
        .clear();
    // Markers repoint: name mentions the proxy id or camera_id binds it.
    let mut transferred = 0usize;
    for m in markers.iter_mut() {
        let mut hit = false;
        if m.name.contains(proxy_collection_id) {
            m.name = m.name.replace(proxy_collection_id, hero_collection_id);
            hit = true;
        }
        if m.camera_id.as_deref() == Some(proxy_collection_id) {
            m.camera_id = Some(hero_collection_id.to_string());
            hit = true;
        }
        if hit {
            transferred += 1;
        }
    }
    // Swap complete: proxy no longer stands in for the hero.
    tree.get_mut(proxy_collection_id)
        .expect("proxy checked")
        .proxy_for_asset_id = None;
    Ok(PrevisSwapReport {
        proxy_collection_id: proxy_collection_id.to_string(),
        hero_collection_id: hero_collection_id.to_string(),
        hero_asset_id,
        moved_objects: moved,
        transferred_markers: transferred,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use motion::MarkerKind;

    fn setup() -> (CollectionTree, String, String) {
        let mut tree = CollectionTree::new_root("Scene");
        let proxy = tree.add_collection("root", "Previs Hero").unwrap();
        tree.link_object(&proxy, "standin_body").unwrap();
        tree.link_object(&proxy, "standin_prop").unwrap();
        tree.get_mut(&proxy).unwrap().instance_offset = [1.0, 2.0, 3.0];
        mark_proxy_collection(&mut tree, &proxy, "hero_rig_v2").unwrap();
        let hero = tree.add_collection("root", "Hero Rig v2").unwrap();
        (tree, proxy, hero)
    }

    #[test]
    fn previs_swap_transfers_placement_objects_markers() {
        let (mut tree, proxy, hero) = setup();
        assert_eq!(find_previs_proxies(&tree), vec![(proxy.clone(), "hero_rig_v2".to_string())]);
        let plan = plan_swap(&tree, &proxy).unwrap();
        assert_eq!(plan.object_count, 2);
        assert_eq!(plan.hero_asset_id, "hero_rig_v2");

        let mut markers = vec![
            motion::TimelineMarker::camera_cut(1.0, &proxy),
            {
                let mut m = motion::TimelineMarker::new(2.0, format!("{proxy}:hit"));
                m.kind = MarkerKind::Event;
                m
            },
            motion::TimelineMarker::new(3.0, "unrelated"),
        ];
        let report = execute_swap(&mut tree, &mut markers, &proxy, &hero).unwrap();
        assert_eq!(report.hero_asset_id, "hero_rig_v2");
        assert_eq!(report.moved_objects, vec!["standin_body", "standin_prop"]);
        assert_eq!(report.transferred_markers, 2);
        // Placement + objects landed on the hero; proxy emptied/unmarked.
        assert_eq!(tree.get(&hero).unwrap().instance_offset, [1.0, 2.0, 3.0]);
        assert_eq!(tree.get(&hero).unwrap().objects.len(), 2);
        assert!(tree.get(&proxy).unwrap().objects.is_empty());
        assert!(tree.get(&proxy).unwrap().proxy_for_asset_id.is_none());
        // Markers repointed.
        assert_eq!(markers[0].camera_id.as_deref(), Some(hero.as_str()));
        assert!(markers[1].name.contains(&hero));
        assert_eq!(markers[2].name, "unrelated");
        // Second swap now fails: no longer a proxy.
        assert!(execute_swap(&mut tree, &mut markers, &proxy, &hero).is_err());
    }

    #[test]
    fn previs_errors() {
        let (mut tree, proxy, _hero) = setup();
        let mut markers = Vec::new();
        assert!(mark_proxy_collection(&mut tree, "ghost", "hero").is_err());
        assert!(mark_proxy_collection(&mut tree, &proxy, " ").is_err());
        assert!(plan_swap(&tree, "root").is_err(), "root is not a proxy");
        assert!(execute_swap(&mut tree, &mut markers, &proxy, "ghost-hero").is_err());
        assert!(execute_swap(&mut tree, &mut markers, "root", &proxy).is_err());
    }
}
