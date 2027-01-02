use aetheria_ui::engine_bridge::EngineClient;
use aetheria_ui::engine_routes;
use aetheria_ui::engine_stub::EngineStub;
use aetheria_ui::panels::studio::{
    AssetEntry, ClipItem, RenderJob, RenderJobStatus, StudioPanelKind, VseChannelHeader, VseStrip,
    visible_strips_at_frame, waveform_buckets,
};
use aetheria_ui::shell::WorkstationShell;
use aetheria_ui::shell::workstation::ToggleTimeline;
use aetheria_ui::theme::{ThemeMode, apply_aetheria_theme};
use aetheria_ui::ui_state::AsyncStatus;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};
use std::sync::Arc;

#[gpui_kit::test]
fn headless_core_flow_asset_animation_sfx_render_with_engine_stub(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        apply_aetheria_theme(ThemeMode::Dark, cx);
    });

    let stub: Arc<dyn EngineClient> = Arc::new(EngineStub::new());
    let engine_ref = Arc::clone(&stub);
    let (shell, cx) =
        cx.add_window_view(move |window, cx| WorkstationShell::with_engine(engine_ref, window, cx));

    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    shell.update(cx, |s, cx| {
        s.ui.active_folder = Some("projects/k4_stub".to_string());
        s.ui.status = AsyncStatus::Loading;
        assert!(s.ui.online);
        cx.notify();
    });

    let build_res = stub
        .dispatch_json(
            "POST",
            engine_routes::STUDIO_CONSTRUCTION_BUILD,
            json!({ "ir": { "objectId": "k4_beacon" } }),
        )
        .expect("stub construction build");
    assert_eq!(build_res["ok"], true);
    assert_eq!(build_res["path"], engine_routes::STUDIO_CONSTRUCTION_BUILD);

    shell.update(cx, |s, cx| {
        s.explorer.update(cx, |exp, cx| {
            exp.create_entry("k4_beacon.forma", false);
            cx.notify();
        });
        s.studio.update(cx, |st, cx| {
            st.asset_browser.assets.push(AssetEntry {
                id: "asset-k4-beacon".to_string(),
                name: "k4_beacon".to_string(),
                category: "Model".to_string(),
                path: "projects/k4_stub/k4_beacon.forma".to_string(),
            });
            st.set_active_panel(StudioPanelKind::AssetBrowser);
            cx.notify();
        });
    });

    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("nav-Studio", cx);
        window.dispatch_action(Box::new(ToggleTimeline), cx);
    });

    let anim_res = stub
        .dispatch_json(
            "POST",
            engine_routes::STUDIO_MOTION_SAMPLE,
            json!({ "t": 1.0, "samples": 4 }),
        )
        .expect("stub motion sample");
    assert_eq!(anim_res["ok"], true);
    assert_eq!(anim_res["path"], engine_routes::STUDIO_MOTION_SAMPLE);

    shell.update(cx, |s, cx| {
        s.studio.update(cx, |st, cx| {
            st.clip_editor.clips.push(ClipItem {
                id: "clip-spin".to_string(),
                name: "Beacon Spin".to_string(),
                start_frame: 0,
                end_frame: 48,
            });
            st.clip_editor.active_clip_id = Some("clip-spin".to_string());
            st.step_timeline(24);
            st.set_active_panel(StudioPanelKind::ClipEditor);
            cx.notify();
        });
    });

    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    let sfx_res = stub
        .dispatch_json("GET", engine_routes::STUDIO_VOICE_PRESETS, Value::Null)
        .expect("stub sfx route");
    assert_eq!(sfx_res["ok"], true);
    assert_eq!(sfx_res["path"], engine_routes::STUDIO_VOICE_PRESETS);

    shell.update(cx, |s, cx| {
        s.studio.update(cx, |st, cx| {
            st.vse.channel_headers.push(VseChannelHeader {
                index: 1,
                name: "SFX".to_string(),
            });
            st.vse.strips.push(VseStrip {
                id: "sfx-whoosh".to_string(),
                name: "Whoosh Hit".to_string(),
                kind: "audio".to_string(),
                channel: 1,
                start_frame: 12,
                end_frame: 36,
                mute: false,
                locked: false,
            });
            st.vse.audio_peaks = waveform_buckets(&[-0.4, 0.7, -0.2, 0.9], 2);
            st.vse.selected_strip_id = Some("sfx-whoosh".to_string());
            st.vse.seek(24);
            st.set_active_panel(StudioPanelKind::Vse);
            cx.notify();
        });
    });

    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    let render_res = stub
        .dispatch_json(
            "POST",
            engine_routes::STUDIO_UNIFIED_RENDER,
            json!({ "sceneId": "stub-scene", "timeS": 1.0, "width": 64, "height": 64 }),
        )
        .expect("stub render route");
    assert_eq!(render_res["ok"], true);
    assert_eq!(render_res["path"], engine_routes::STUDIO_UNIFIED_RENDER);

    shell.update(cx, |s, cx| {
        s.studio.update(cx, |st, cx| {
            st.render_queue.jobs.push(RenderJob {
                id: "job-1".to_string(),
                label: "k4_beacon_shot".to_string(),
                status: RenderJobStatus::Done,
                progress: 1.0,
            });
            st.set_active_panel(StudioPanelKind::RenderQueue);
            cx.notify();
        });
        s.ui.status = AsyncStatus::Loaded;
        cx.notify();
    });

    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    shell.read_with(cx, |s, cx| {
        assert_eq!(s.ui.status, AsyncStatus::Loaded);
        assert_eq!(s.ui.active_folder.as_deref(), Some("projects/k4_stub"));
        assert!(s.shell.layout.bottom_open);
        assert!(
            s.explorer
                .read(cx)
                .state
                .tree
                .iter()
                .any(|n| n.name == "k4_beacon.forma")
        );
        let st = s.studio.read(cx);
        assert_eq!(st.asset_browser.assets.len(), 1);
        assert_eq!(st.timeline.current_frame, 24);
        assert_eq!(st.clip_editor.playhead_frame, 24);
        assert_eq!(st.vse.playhead_frame, 24);
        assert_eq!(st.vse.audio_peaks.len(), 2);
        let active_sfx = visible_strips_at_frame(&st.vse.strips, 24);
        assert_eq!(active_sfx.len(), 1);
        assert_eq!(active_sfx[0].id, "sfx-whoosh");
        assert_eq!(st.render_queue.jobs.len(), 1);
        assert_eq!(st.render_queue.jobs[0].status, RenderJobStatus::Done);
    });
}

#[cfg(feature = "engine")]
#[gpui_kit::test]
fn headless_core_flow_hits_real_studio_host_local_request(cx: &mut TestAppContext) {
    use aetheria_ui::engine_bridge::EngineBridge;

    cx.update(|cx| {
        gpui_kit::init(cx);
        apply_aetheria_theme(ThemeMode::Dark, cx);
    });

    let bridge: Arc<dyn EngineClient> = Arc::new(
        EngineBridge::in_process().expect("in-process studio_host::handle_local_request bridge"),
    );
    let engine_ref = Arc::clone(&bridge);
    let (shell, cx) =
        cx.add_window_view(move |window, cx| WorkstationShell::with_engine(engine_ref, window, cx));

    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    let health = bridge.health();
    assert!(health.connected);
    assert_eq!(health.mode, "in-process");

    let build_payload = json!({
        "objectId": "k4_real_beacon",
        "bakeMaterials": false,
        "constructionIr": {
            "objectId": "k4_real_beacon",
            "description": "Two-part geometric beacon for headless UI E2E",
            "unit": "m",
            "materials": {
                "alloy": { "color": [0.72, 0.75, 0.80], "metallic": 0.6, "roughness": 0.35 }
            },
            "components": [
                {
                    "id": "base",
                    "role": "base",
                    "geometry": { "kind": "primitive", "primitive": "cylinder", "dims": [0.30, 0.30, 0.20], "segments": 12 },
                    "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.10] },
                    "material": "alloy",
                    "rigGroup": "root"
                },
                {
                    "id": "spire",
                    "role": "spire",
                    "parent": "base",
                    "geometry": { "kind": "primitive", "primitive": { "cone": { "top_ratio": 0.2 } }, "dims": [0.16, 0.16, 0.60], "segments": 12 },
                    "placement": { "mode": "onTopOf", "target": "base", "gap": 0.0 },
                    "material": "alloy",
                    "rigGroup": "spire"
                }
            ]
        }
    });
    let build_resp = bridge
        .dispatch_json("POST", engine_routes::STUDIO_UNIFIED_BUILD, build_payload)
        .expect("real studio_host unified build");
    assert_eq!(build_resp["success"], true);
    let scene_id = build_resp["data"]["sceneId"]
        .as_str()
        .expect("sceneId string")
        .to_string();
    assert_eq!(
        build_resp["data"]["entities"]
            .as_array()
            .expect("entities array")
            .len(),
        2
    );

    let motion_resp = bridge
        .dispatch_json(
            "POST",
            engine_routes::STUDIO_MOTION_SAMPLE,
            json!({
                "t": 0.5,
                "samples": 3,
                "range": [0.0, 1.0],
                "channels": [{
                    "targetId": "k4_real_beacon",
                    "channel": "intensity",
                    "keys": [
                        { "t": 0.0, "value": 0.0, "interpolation": "linear" },
                        { "t": 1.0, "value": 10.0, "interpolation": "linear" }
                    ]
                }]
            }),
        )
        .expect("real studio_host motion sample");
    let sampled = motion_resp["values"]["k4_real_beacon/intensity"]
        .as_f64()
        .expect("sampled motion f64");
    assert!((sampled - 5.0).abs() < 1e-4, "expected 5.0, got {sampled}");

    let eval_resp = bridge
        .dispatch_json(
            "POST",
            engine_routes::STUDIO_UNIFIED_EVALUATE,
            json!({ "sceneId": scene_id, "timeS": 0.5 }),
        )
        .expect("real studio_host unified evaluate");
    assert_eq!(eval_resp["success"], true);
    assert_eq!(eval_resp["data"]["partCount"], 2);

    let sfx_resp = bridge
        .dispatch_json("GET", engine_routes::STUDIO_VOICE_PRESETS, Value::Null)
        .expect("real studio_host voice/audio presets");
    assert_eq!(sfx_resp["success"], true);
    assert!(sfx_resp["presets"].is_object());

    let render_resp = bridge
        .dispatch_json(
            "POST",
            engine_routes::STUDIO_UNIFIED_RENDER,
            json!({
                "sceneId": scene_id,
                "timeS": 0.5,
                "width": 64,
                "height": 64,
                "backend": "jolteon_cpu"
            }),
        )
        .expect("real studio_host unified render");
    assert_eq!(render_resp["success"], true);
    assert_eq!(render_resp["data"]["width"], 64);
    assert_eq!(render_resp["data"]["height"], 64);
    let png_b64 = render_resp["data"]["pngBase64"]
        .as_str()
        .expect("pngBase64 string");
    assert!(png_b64.len() > 64, "rendered PNG base64 must be non-empty");

    shell.update(cx, |s, cx| {
        s.ui.status = AsyncStatus::Loaded;
        s.studio.update(cx, |st, cx| {
            st.asset_browser.assets.push(AssetEntry {
                id: scene_id.clone(),
                name: "k4_real_beacon".to_string(),
                category: "Model".to_string(),
                path: format!("scene://{scene_id}"),
            });
            st.step_timeline(12);
            st.vse.strips.push(VseStrip {
                id: "sfx-real".to_string(),
                name: "Beacon Hum".to_string(),
                kind: "audio".to_string(),
                channel: 1,
                start_frame: 0,
                end_frame: 24,
                mute: false,
                locked: false,
            });
            st.vse.seek(12);
            st.render_queue.jobs.push(RenderJob {
                id: "real-render-1".to_string(),
                label: format!("Render {scene_id}"),
                status: RenderJobStatus::Done,
                progress: 1.0,
            });
            st.set_active_panel(StudioPanelKind::RenderQueue);
            cx.notify();
        });
        cx.notify();
    });

    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    shell.read_with(cx, |s, cx| {
        assert_eq!(s.ui.status, AsyncStatus::Loaded);
        let st = s.studio.read(cx);
        assert_eq!(st.asset_browser.assets.len(), 1);
        assert_eq!(st.timeline.current_frame, 12);
        assert_eq!(visible_strips_at_frame(&st.vse.strips, 12).len(), 1);
        assert_eq!(st.render_queue.jobs[0].status, RenderJobStatus::Done);
    });
}
