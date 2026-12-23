pub fn workspace_asset_url(base_url: &str, relative_path: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let rel = relative_path.trim_start_matches('/');
    format!("{base}/api/workspace/asset?path={rel}")
}
