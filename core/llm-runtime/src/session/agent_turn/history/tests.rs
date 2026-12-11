use super::*;
use serde_json::{json, Value};

#[test]
fn marks_failed_and_unresolved_turns_in_chat_history() {
    let hist = vec![json!({
        "type": "assistant",
        "finish": null,
        "error": { "type": "provider.auth", "message": "401 invalid key" },
        "content": [
            { "type": "text", "text": "Siap. Ganti total ke konsep baru." },
            {
                "type": "tool",
                "id": "call_1",
                "name": "edit",
                "state": {
                    "status": "error",
                    "input": { "filePath": "script/scene1.js", "oldString": "x" },
                    "structured": { "error": "Could not find oldString" }
                }
            }
        ]
    })];

    let msgs = build_chat_messages(&hist, "sys");
    let last = msgs
        .last()
        .unwrap()
        .get("content")
        .and_then(Value::as_str)
        .unwrap();
    assert!(last.contains("FAILED TURN (provider.auth: 401 invalid key)"));
    assert!(last.contains("UNRESOLVED TOOL ERRORS IN TURN"));
}

#[test]
fn replays_multi_step_boundaries_extra_content_and_bounds_images_with_hysteresis() {
    let hist = vec![
        json!({
            "type": "user",
            "text": "check img",
            "files": [{ "name": "a.png", "uri": "data:image/png;base64,AAAA", "mime": "image/png" }]
        }),
        json!({
            "type": "assistant",
            "content": [
                { "type": "text", "text": "Step 1 reading." },
                {
                    "type": "tool",
                    "id": "c1",
                    "name": "read",
                    "extra_content": { "google": { "thought_signature": "sig_1" } },
                    "state": { "status": "completed", "input": { "filePath": "a.js" }, "structured": { "content": "1: ok" } }
                },
                { "type": "text", "text": "Step 2 editing." },
                {
                    "type": "tool",
                    "id": "c2",
                    "name": "edit",
                    "state": { "status": "completed", "input": { "filePath": "a.js" }, "structured": { "ok": true, "output": "edited" } }
                },
                { "type": "text", "text": "All done." }
            ]
        }),
    ];

    // Non-vision model strips historical image_url
    let msgs_txt = build_chat_messages_with_options(&hist, "sys", false);
    assert!(msgs_txt[1]["content"].is_string());
    assert!(msgs_txt[1]["content"]
        .as_str()
        .unwrap()
        .contains("omitted for text-only"));

    // Multi-step boundaries preserved (2 separate tool_calls assistant msgs, NOT collapsed into 1)
    let tool_call_msgs: Vec<&Value> = msgs_txt
        .iter()
        .filter(|m| m.get("tool_calls").is_some())
        .collect();
    assert_eq!(tool_call_msgs.len(), 2);
    assert_eq!(
        tool_call_msgs[0].pointer("/tool_calls/0/extra_content/google/thought_signature"),
        Some(&json!("sig_1"))
    );

    // Hysteresis image bounding replaces oldest image first
    let mut img_msgs = vec![
        json!({ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{}", "A".repeat(400)) } }] }),
        json!({ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{}", "B".repeat(400)) } }] }),
    ];
    let removed = bound_inline_images_with_limits(&mut img_msgs, 500, 450);
    assert_eq!(removed, 1);
    assert!(img_msgs[0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("image was removed"));
    assert!(img_msgs[1]["content"][0].get("image_url").is_some());
}

#[test]
fn clears_edit_failure_once_later_write_on_same_file_succeeds() {
    let parts = vec![
        json!({
            "type": "tool",
            "name": "edit",
            "state": {
                "status": "error",
                "input": { "filePath": "script/scene1.js" },
                "structured": { "error": "Could not find oldString" }
            }
        }),
        json!({
            "type": "tool",
            "name": "write",
            "state": {
                "status": "completed",
                "input": { "filePath": "script/scene1.js" }
            }
        }),
    ];
    assert!(collect_unresolved_mutating_or_verify_failures(&parts).is_empty());
}

#[test]
fn skips_syntax_error_pollution_and_clears_apply_patch_and_cross_turn_recovery() {
    let hist = vec![
        json!({
            "type": "assistant",
            "finish": "stop",
            "content": [
                {
                    "type": "tool",
                    "id": "call_syn",
                    "name": "edit",
                    "state": {
                        "status": "error",
                        "input": {},
                        "structured": { "ok": false, "syntaxError": true, "error": "Invalid JSON" }
                    }
                },
                {
                    "type": "tool",
                    "id": "call_patch_err",
                    "name": "apply_patch",
                    "state": {
                        "status": "error",
                        "input": { "patchText": "*** Update File: script/scene1.js\n@@\n-x\n+y" },
                        "structured": { "ok": false, "error": "patch hunk failed" }
                    }
                },
                {
                    "type": "tool",
                    "id": "call_task_err",
                    "name": "task",
                    "state": {
                        "status": "completed",
                        "input": { "subagent_type": "motion-designer", "description": "fix scene1" },
                        "structured": { "ok": false, "state": "incomplete", "error": "missing preview" }
                    }
                }
            ]
        }),
        json!({
            "type": "assistant",
            "finish": "stop",
            "content": [
                {
                    "type": "tool",
                    "id": "call_write_fix",
                    "name": "write",
                    "state": {
                        "status": "completed",
                        "input": { "filePath": "script/scene1.js", "content": "ok" },
                        "structured": { "ok": true }
                    }
                }
            ]
        }),
    ];

    // Syntax error part is never reported as an unresolved edit failure.
    let turn0_parts = hist[0]["content"].as_array().unwrap();
    let unresolved0 = collect_unresolved_mutating_or_verify_failures(turn0_parts);
    assert_eq!(unresolved0.len(), 2);
    assert!(unresolved0.iter().any(|s| s.contains("script/scene1.js")));
    assert!(unresolved0
        .iter()
        .any(|s| s.contains("task(subagent:motion-designer:fix scene1)")));

    // Cross-turn resolution suppresses resolved script/scene1.js on turn 0, while leaving unresolved task warning.
    let msgs = build_chat_messages(&hist, "sys");
    let assistant_texts: Vec<&str> = msgs
        .iter()
        .filter(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))
        .filter_map(|m| m.get("content").and_then(Value::as_str))
        .collect();
    let turn0_warn = assistant_texts[0];
    assert!(!turn0_warn.contains("script/scene1.js"));
    assert!(turn0_warn.contains("task(subagent:motion-designer:fix scene1)"));
}

#[test]
fn tracks_bash_and_lsp_failures_in_verification_buckets() {
    let parts_fail = vec![
        json!({
            "type": "tool",
            "name": "bash",
            "state": {
                "status": "completed",
                "input": { "command": "npm test" },
                "structured": { "ok": false, "error": "1 test failed" }
            }
        }),
        json!({
            "type": "tool",
            "name": "lsp",
            "state": {
                "status": "completed",
                "input": { "filePath": "src/App.tsx" },
                "structured": { "ok": false, "error": "No checker for .tsx" }
            }
        }),
    ];
    let blockers = collect_unresolved_mutating_or_verify_failures(&parts_fail);
    assert_eq!(blockers.len(), 2);
    assert!(blockers.iter().any(|b| b.contains("bash(npm test)")));
    assert!(blockers.iter().any(|b| b.contains("lsp(src/app.tsx)")));

    let mut parts_pass = parts_fail.clone();
    parts_pass.push(json!({
        "type": "tool",
        "name": "bash",
        "state": {
            "status": "completed",
            "input": { "command": "npm test" },
            "structured": { "ok": true }
        }
    }));
    let blockers_after = collect_unresolved_mutating_or_verify_failures(&parts_pass);
    assert_eq!(blockers_after.len(), 1);
    assert!(blockers_after[0].contains("lsp(src/app.tsx)"));
}

#[test]
fn resumed_subagent_session_id_clears_earlier_incomplete_failure() {
    let same_turn_parts = vec![
        json!({
            "type": "tool",
            "id": "call_sub_1",
            "name": "task",
            "state": {
                "status": "completed",
                "input": { "subagent_type": "motion-designer", "description": "Build scenes" },
                "structured": {
                    "ok": false,
                    "state": "incomplete",
                    "sessionID": "sub_123",
                    "error": "Reached max steps (30)"
                }
            }
        }),
        json!({
            "type": "tool",
            "id": "call_sub_2",
            "name": "task",
            "state": {
                "status": "completed",
                "input": { "sessionID": "sub_123", "description": "Resume finishing render" },
                "structured": { "ok": true, "state": "completed", "sessionID": "sub_123" }
            }
        }),
    ];
    assert!(collect_unresolved_mutating_or_verify_failures(&same_turn_parts).is_empty());

    let cross_turn_hist = vec![
        json!({
            "type": "assistant",
            "finish": "stop",
            "content": [same_turn_parts[0].clone()]
        }),
        json!({
            "type": "assistant",
            "finish": "stop",
            "content": [same_turn_parts[1].clone()]
        }),
    ];
    let msgs = build_chat_messages(&cross_turn_hist, "sys");
    let joined = msgs
        .iter()
        .filter_map(|m| m.get("content").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!joined.contains("[UNRESOLVED TOOL ERRORS IN TURN:"));
}

#[test]
fn fifo_replay_image_hysteresis_keeps_cut_boundary_stable_on_append() {
    let img = |ch: &str, count: usize| {
        json!({
            "role": "user",
            "content": [{
                "type": "image_url",
                "image_url": { "url": format!("data:image/png;base64,{}", ch.repeat(count)) }
            }]
        })
    };
    let mut step3 = vec![img("A", 400), img("B", 400)];
    let rem3 = bound_inline_images_with_limits(&mut step3, 500, 450);
    assert_eq!(rem3, 1);

    // Appending a small image stays below trigger (500), so the cut boundary stays identical.
    let mut step4 = vec![img("A", 400), img("B", 400), img("C", 10)];
    let rem4 = bound_inline_images_with_limits(&mut step4, 500, 450);
    assert_eq!(rem4, 1);
    assert_eq!(step3[0], step4[0]);
    assert_eq!(step3[1], step4[1]);
}

#[test]
fn prunes_superseded_preview_batches_and_enforces_max_image_count_cap() {
    let ref_msg = json!({
        "role": "user",
        "content": [
            { "type": "text", "text": "[Tool visual output attached below in exact order:\n1. ref/extracted/frames/ref_scene_01.jpg\n]" },
            { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,REF1" } }
        ]
    });
    let prev_round1 = json!({
        "role": "user",
        "content": [
            { "type": "text", "text": "[Tool visual output attached below in exact order:\n1. preview_0.jpg @ t=0.5s\n2. preview_1.jpg @ t=2.0s\n]" },
            { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,P1A" } },
            { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,P1B" } }
        ]
    });
    let prev_round2 = json!({
        "role": "user",
        "content": [
            { "type": "text", "text": "[Tool visual output attached below in exact order:\n1. preview_0.jpg @ t=0.5s\n]" },
            { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,P2A" } }
        ]
    });
    let mut msgs = vec![ref_msg.clone(), prev_round1, prev_round2];
    let removed = bound_inline_images(&mut msgs);
    assert_eq!(removed, 2, "old preview round images must be pruned");
    assert_eq!(
        count_active_inline_images(&msgs),
        2,
        "ref keyframe + latest preview kept"
    );
    assert!(msgs[0].pointer("/content/1/image_url/url").is_some());
    assert!(msgs[2].pointer("/content/1/image_url/url").is_some());
    assert!(msgs[1]
        .pointer("/content/1/text")
        .and_then(Value::as_str)
        .is_some_and(|s| s.contains("Superseded preview image removed")));

    // Count-based FIFO hysteresis: 18 tiny images (well below 25 MiB):
    // At image #17 (> 16), prunes oldest 3 down to target (14); image #18 brings count to 15
    // (<= 16) without shifting the cut boundary (prompt-cache stable).
    let mut many: Vec<Value> = (0..18)
        .map(|i| {
            json!({
                "role": "user",
                "content": [{
                    "type": "image_url",
                    "image_url": { "url": format!("data:image/jpeg;base64,IMG{:02}", i) }
                }]
            })
        })
        .collect();
    let count_removed = bound_inline_images(&mut many);
    assert_eq!(count_removed, 3);
    assert_eq!(
        count_active_inline_images(&many),
        IMAGE_BUDGET_TARGET_COUNT + 1
    );

    // Appending 2 more images crosses 16 again (17 > 16) and prunes cleanly down to 14.
    for i in 18..20 {
        many.push(json!({
            "role": "user",
            "content": [{
                "type": "image_url",
                "image_url": { "url": format!("data:image/jpeg;base64,IMG{:02}", i) }
            }]
        }));
    }
    let count_removed2 = bound_inline_images(&mut many);
    assert_eq!(count_removed2, 3);
    assert_eq!(count_active_inline_images(&many), IMAGE_BUDGET_TARGET_COUNT);

    // Sliding-window pruning: old `[FILMSTRIP_BATCH ...]` messages are replaced when a newer
    // filmstrip batch arrives, while keeping initial overview keyframes intact.
    let mut fs_msgs = vec![
        ref_msg,
        json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "[Tool visual output attached below in exact order:\n1. [FILMSTRIP_BATCH scene=1 sheets=1..5] filmstrips/sheet_001.jpg\n]" },
                { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,FS1" } }
            ]
        }),
        json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "[Tool visual output attached below in exact order:\n1. [FILMSTRIP_BATCH scene=2 sheets=6..9] filmstrips/sheet_006.jpg\n]" },
                { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,FS2" } }
            ]
        }),
    ];
    let fs_removed = bound_inline_images_with_count_and_bytes(
        &mut fs_msgs,
        IMAGE_BUDGET_TRIGGER_BYTES,
        IMAGE_BUDGET_TARGET_BYTES,
        2,
        2,
    );
    assert_eq!(fs_removed, 1);
    assert_eq!(count_active_inline_images(&fs_msgs), 2);
    assert!(fs_msgs[0].pointer("/content/1/image_url/url").is_some());
    assert!(fs_msgs[2].pointer("/content/1/image_url/url").is_some());
    assert!(fs_msgs[1]
        .pointer("/content/1/text")
        .and_then(Value::as_str)
        .is_some_and(|s| s.contains("Superseded filmstrip batch removed")));
}

#[test]
fn slices_at_compacted_summary_and_keeps_historical_tool_payloads_cache_stable() {
    let big_out = "O".repeat(6_000);
    let big_code = "C".repeat(3_500);
    let hist = vec![
        json!({ "type": "user", "text": "very old pre-compaction message" }),
        json!({
            "type": "assistant",
            "compactedSummary": true,
            "content": [{ "type": "text", "text": "## Objective\n- Anchored summary" }]
        }),
        json!({
            "type": "assistant",
            "content": [
                { "type": "reasoning", "text": "thinking step", "reasoningField": "reasoning" },
                {
                    "type": "tool",
                    "id": "call_big",
                    "name": "write",
                    "state": {
                        "status": "completed",
                        "input": { "filePath": "index.html", "content": big_code },
                        "structured": { "ok": true, "output": big_code }
                    }
                },
                {
                    "type": "tool",
                    "id": "call_read",
                    "name": "read",
                    "state": {
                        "status": "completed",
                        "input": { "filePath": "ref.txt" },
                        "content": [{ "type": "text", "text": big_out }]
                    }
                }
            ]
        }),
        json!({ "type": "user", "text": "t2" }),
        json!({ "type": "user", "text": "t3" }),
        json!({ "type": "user", "text": "t4" }),
        json!({ "type": "user", "text": "t5" }),
    ];

    let msgs = build_chat_messages(&hist, "sys");
    let serialized = serde_json::to_string(&msgs).unwrap();
    assert!(!serialized.contains("very old pre-compaction message"));
    assert!(serialized.contains("Anchored summary"));
    assert!(serialized.contains(&big_code));
    assert!(serialized.contains(&big_out));
    let step_msg = msgs.iter().find(|m| m.get("tool_calls").is_some()).unwrap();
    assert_eq!(step_msg["reasoning"], json!("thinking step"));
}
