    use super::*;
    use super::budget::resolve_agent_step_budget;
    use super::compaction::maybe_compact_in_turn;
    use super::no_tool_calls::{handle_no_tool_calls, is_premature_tool_announcement};
    use super::prompt::resolve_session_system_prompt;
    use super::state::{
        CompactionPolicy, NoToolCallAction, TurnEndpoint, TurnTarget, TurnTxGuard,
    };
    use super::user_message::build_user_message_with_attachments;
    use crate::paths::gen_id;
    use crate::session::finish_reason::FinishReason;
    use crate::session::usage::TurnUsageAccumulator;
    use serde_json::json;

    #[test]
    fn recognizes_vision_and_text_only_models_accurately() {
        assert!(!model_supports_vision_from_config(
            None,
            "kenari-cloud",
            "glm-4-7-flash:free"
        ));
        assert!(!model_supports_vision_from_config(
            None,
            "kenari-cloud",
            "llama-3-3-70b-instruct:free"
        ));
        assert!(model_supports_vision_from_config(
            None,
            "google",
            "gemini-2.5-flash"
        ));
        assert!(model_supports_vision_from_config(None, "zai", "GLM-4.6V"));
        assert!(model_supports_vision_from_config(None, "openai", "gpt-5"));
        assert!(model_supports_vision_from_config(
            None,
            "moonshot",
            "kimi-k2.5"
        ));
    }

    #[test]
    fn config_modalities_and_vision_flag_override_heuristics() {
        let cfg = json!({
            "provider": {
                "custom": {
                    "models": {
                        "custom-multimodal": {
                            "modalities": { "input": ["text", "image"] }
                        },
                        "gemini-text-override": {
                            "vision": false
                        }
                    }
                }
            }
        });
        assert!(model_supports_vision_from_config(
            Some(&cfg),
            "custom",
            "custom-multimodal"
        ));
        assert!(!model_supports_vision_from_config(
            Some(&cfg),
            "custom",
            "gemini-text-override"
        ));
    }

    #[test]
    fn text_only_model_attachment_includes_codemode_palette_fallback_notice() {
        let dir = std::env::temp_dir().join(format!("aetheria_runner_g7_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let msg = build_user_message_with_attachments(
            &dir.to_string_lossy(),
            "deepseek",
            "deepseek-chat",
            &json!({}),
            "Samakan warnanya",
            None,
            None,
            vec![],
            vec!["data:image/png;base64,AAAA".to_string()],
        );
        let text = msg
            .get("content")
            .and_then(|v| v.as_str())
            .expect("string content");
        assert!(text.contains("codemode"));
        assert!(text.contains("5 dominant hex colors"));
        assert!(text.contains("brightness"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn main_coordinator_tools_delegate_audio_synthesis_to_subagent() {
        let names: Vec<String> = build_main_coordinator_tools()
            .into_iter()
            .filter_map(|t| {
                t.pointer("/function/name")
                    .and_then(|v| v.as_str())
                    .map(String::from)
            })
            .collect();
        assert!(!names.iter().any(|n| n == "voicebox_speak"));
        assert!(!names.iter().any(|n| n == "generate_smart_sfx"));
        assert!(names.iter().any(|n| n == "task"));
    }

    #[test]
    fn detects_premature_parallel_announcement_without_tools() {
        assert!(is_premature_tool_announcement(
            "Sekarang saya akan membuat scene1.js dengan desain 3D Soft-Clay, lalu index.html dan manifest secara paralel:"
        ));
        assert!(!is_premature_tool_announcement(
            "Desain motion graphics telah selesai dibuat dan diverifikasi."
        ));
    }

    #[test]
    fn kiro_auto_is_vision_capable_while_text_only_models_are_not() {
        let cfg = json!({});
        assert!(model_supports_vision_from_config(
            Some(&cfg),
            "local-cli",
            "kiro/auto"
        ));
        assert!(model_supports_vision_from_config(
            Some(&cfg),
            "kiro",
            "auto"
        ));
        assert!(model_supports_vision_from_config(
            Some(&cfg),
            "local-cli",
            "kiro/claude-sonnet-4.5"
        ));
        assert!(!model_supports_vision_from_config(
            Some(&cfg),
            "local-cli",
            "kiro/deepseek-3.2"
        ));
        assert!(!model_supports_vision_from_config(
            Some(&cfg),
            "local-cli",
            "kiro/glm-5"
        ));
    }

    #[test]
    fn pending_background_subagent_skips_unresolved_error_blocker_for_clean_standby() {
        let dir =
            std::env::temp_dir().join(format!("aetheria_runner_standby_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ws = dir.to_string_lossy().to_string();

        let target = TurnTarget {
            session_id: "ses_standby_test",
            workspace_dir: &ws,
            assistant_msg_id: "msg_1",
            started_ms: 1000,
        };
        let cfg = json!({});
        let usage_acc = TurnUsageAccumulator::default();
        let mut len_c = 0usize;
        let mut prem_r = 0usize;
        let mut ver_r = 0usize;
        let mut parts = vec![json!({
            "type": "tool",
            "name": "write",
            "state": {
                "status": "completed",
                "input": { "filePath": "scene.json" },
                "structured": { "ok": false, "error": "disk error" }
            }
        })];
        let mut msgs = Vec::new();

        {
            let _guard = crate::session::agent_turn::kiro_standby::register_subagent_pending(
                "ses_standby_test",
            );
            let act = handle_no_tool_calls(
                &target,
                "local-cli",
                "gemini-3.8-flash-high",
                &cfg,
                FinishReason::Stop,
                None,
                "Launched subagent in background.".to_string(),
                false,
                &json!({"role":"assistant","content":"Launched subagent in background."}),
                &mut len_c,
                &mut prem_r,
                &mut ver_r,
                &mut parts,
                &mut msgs,
                &usage_acc,
            );
            assert!(
                matches!(act, NoToolCallAction::Break { .. }),
                "parent must enter standby cleanly while worker runs"
            );
            assert_eq!(ver_r, 0);
        }

        let after_finish = handle_no_tool_calls(
            &target,
            "local-cli",
            "gemini-3.8-flash-high",
            &cfg,
            FinishReason::Stop,
            None,
            "Finished.".to_string(),
            false,
            &json!({"role":"assistant","content":"Finished."}),
            &mut len_c,
            &mut prem_r,
            &mut ver_r,
            &mut parts,
            &mut msgs,
            &usage_acc,
        );
        assert!(
            matches!(after_finish, NoToolCallAction::Continue),
            "when no subagent is pending, unresolved tool failure still triggers verification gate"
        );
        assert_eq!(ver_r, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opencode_parity_unlimited_steps_and_session_variant_reasoning() {
        let cfg = json!({});
        assert_eq!(
            resolve_agent_step_budget(&cfg, Some("default")),
            (None, usize::MAX)
        );

        let capped_cfg = json!({ "agent": { "default": { "steps": 12 } } });
        assert_eq!(
            resolve_agent_step_budget(&capped_cfg, Some("default")),
            (Some(12), 12)
        );

        let sid = format!("ses_variant_test_{}", crate::paths::now_ms());
        crate::session::session::with_store(|store| {
            store.sessions.insert(
                sid.clone(),
                json!({
                    "id": sid,
                    "model": { "providerID": "9router", "id": "ComboMaut", "variant": "high" }
                }),
            );
        });
        assert_eq!(
            resolve_session_reasoning_effort(&sid, &cfg, "9router", "ComboMaut").as_deref(),
            Some("high")
        );
        crate::session::session::with_store(|store| {
            store.sessions.remove(&sid);
        });
    }

    #[tokio::test]
    async fn maybe_compact_in_turn_does_not_fire_emergency_compaction_on_long_message_count() {
        let client = reqwest::Client::new();
        let target = TurnTarget {
            session_id: "ses_no_premature_compact",
            workspace_dir: "",
            assistant_msg_id: "msg_1",
            started_ms: 1000,
        };
        let ep = TurnEndpoint {
            client: &client,
            base_url: "http://127.0.0.1:1/v1",
            api_key: "k",
            provider_id: "9router",
            model_id: "ComboMaut",
        };
        let policy = CompactionPolicy {
            auto_enabled: true,
            background_enabled: false,
            ceiling: crate::session::compaction_budget::calculate_ceiling(200_000),
            context_limit: 200_000,
        };
        let mut chat_messages = vec![json!({ "role": "system", "content": "OpenCode system" })];
        for i in 0..75 {
            chat_messages.push(json!({ "role": "user", "content": format!("msg {}", i) }));
        }
        let orig_len = chat_messages.len();
        let mut content_parts = Vec::new();
        let usage_acc = TurnUsageAccumulator::default();
        let mut last_usage = None;
        let mut cycle_start = 0usize;

        let ok = maybe_compact_in_turn(
            35,
            policy,
            &target,
            &ep,
            &mut content_parts,
            &usage_acc,
            &mut chat_messages,
            &mut last_usage,
            &mut cycle_start,
        )
        .await;
        assert!(ok);
        assert_eq!(chat_messages.len(), orig_len);
    }

    #[tokio::test]
    async fn maybe_compact_in_turn_skips_compaction_when_context_window_unknown() {
        let client = reqwest::Client::new();
        let target = TurnTarget {
            session_id: "ses_unknown_ctx_window",
            workspace_dir: "",
            assistant_msg_id: "msg_1",
            started_ms: 1000,
        };
        let ep = TurnEndpoint {
            client: &client,
            base_url: "http://127.0.0.1:1/v1",
            api_key: "k",
            provider_id: "9router",
            model_id: "ComboMaut",
        };
        let policy = CompactionPolicy {
            auto_enabled: true,
            background_enabled: false,
            ceiling: usize::MAX,
            context_limit: 0,
        };
        let mut chat_messages = vec![json!({ "role": "system", "content": "OpenCode system" })];
        for _ in 0..30 {
            chat_messages.push(json!({ "role": "user", "content": "X".repeat(40_000) }));
        }
        let orig_len = chat_messages.len();
        let mut content_parts = Vec::new();
        let usage_acc = TurnUsageAccumulator::default();
        let mut last_usage = None;
        let mut cycle_start = 0usize;

        let ok = maybe_compact_in_turn(
            40,
            policy,
            &target,
            &ep,
            &mut content_parts,
            &usage_acc,
            &mut chat_messages,
            &mut last_usage,
            &mut cycle_start,
        )
        .await;
        assert!(ok);
        assert_eq!(chat_messages.len(), orig_len);
    }

    #[test]
    fn resolve_session_system_prompt_refreshes_context_revision_and_skills_across_turns() {
        let dir = std::env::temp_dir().join(format!("aetheria_runner_fresh_{}", gen_id("p9")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("script")).unwrap();
        std::fs::write(
            dir.join("film.json"),
            r#"{"title":"Demo","scenes":[{"id":"intro","script":"script/intro.js"}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("script/intro.js"), "/* v1 */").unwrap();
        let ws = dir.to_string_lossy().to_string();
        let sid = format!("ses_fresh_prompt_{}", gen_id("s"));
        crate::session::session::with_store(|store| {
            store.sessions.insert(sid.clone(), json!({ "id": sid }));
        });

        let p1 = resolve_session_system_prompt(
            &sid,
            &ws,
            "animate hero motion scene",
            "gemini-2.5-flash",
            false,
        );
        assert!(p1.contains("<project_context"));
        assert!(p1.contains("<domain_skills"));

        // Mutate workspace + change prompt domain on turn 2 inside same session
        std::fs::write(
            dir.join("script/intro.js"),
            "/* v2 updated motion script */",
        )
        .unwrap();
        let p2 = resolve_session_system_prompt(
            &sid,
            &ws,
            "adjust camera framing closeup",
            "gemini-2.5-flash",
            false,
        );
        assert!(p2.contains("<project_context"));
        assert_ne!(p1, p2);

        crate::session::session::with_store(|store| {
            store.sessions.remove(&sid);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn turn_tx_guard_cancels_unmarked_drop_and_commits_on_success() {
        let dir = std::env::temp_dir().join(format!("aetheria_tx_guard_{}", gen_id("tg")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let target = dir.join("src/Scene.html");
        std::fs::write(&target, "baseline").unwrap();
        let ws = dir.to_string_lossy().to_string();

        // Aborted/failed turn drops guard without `mark_succeeded()` -> rolls back unsafe checkpoint
        {
            let mut tx =
                super::super::transaction::AiTurnTransaction::begin(&ws, "t_fail", "Fail").unwrap();
            tx.checkpoint("pre", &["src/Scene.html"], Vec::new(), false)
                .unwrap();
            std::fs::write(&target, "broken edit").unwrap();
            let _guard = TurnTxGuard::new(Some(tx));
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "baseline");

        // Completed turn calls `mark_succeeded()` -> commits & supports tx_undo
        {
            let mut tx =
                super::super::transaction::AiTurnTransaction::begin(&ws, "t_ok", "OK").unwrap();
            tx.checkpoint("pre", &["src/Scene.html"], Vec::new(), false)
                .unwrap();
            std::fs::write(&target, "good edit").unwrap();
            let mut guard = TurnTxGuard::new(Some(tx));
            guard.mark_succeeded();
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "good edit");
        assert!(super::super::transaction::undo_last_turn(&ws).is_ok());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "baseline");

        let _ = std::fs::remove_dir_all(&dir);
    }
