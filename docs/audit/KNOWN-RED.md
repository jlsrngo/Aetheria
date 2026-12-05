# Known Pre-Existing Test Failures (`KNOWN-RED`)

Measured on M0 baseline (`a3ebe11`, `cargo test --workspace --no-fail-fast`):

- Total passed: `964`, total failed: `2`.
- Fact #11 tests (`m3_rig_api_md_is_under_16kib_and_all_json_examples_pass_validators`, `m6_visual_regression_permanent_suite_passes_and_matches_baselines`, `all_12_ai_e2e_benchmark_scenarios_pass_end_to_end`, `chickxel_pilar9_16_integration`) all **passed** on `a3ebe11`.
- Remaining 2 pre-existing failures outside Forma scope (`aetheria-engine --lib`):
  1. `session::agent_turn::subagent_e2e_tests::e2e_parallel_subagents_default_background_standby_wakeup_and_ui_notice` (`subagent_e2e_tests.rs:246`)
  2. `studio::rig_bridge::tests::fase2_renders_12s_720p_demo_mp4_via_wgpu_ffmpeg_pipe` (`rig_bridge/mod.rs:518`)
