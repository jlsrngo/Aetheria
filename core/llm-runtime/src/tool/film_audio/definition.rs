//! `film_audio` tool schema definition.
use serde_json::{json, Value};

pub fn film_audio_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "film_audio",
            "description": "Synthesizes per-scene voiceover audio (`audio/<id>.wav` + `audio/<id>.words.json`) and optional scene SFX cues, automatically computes `duration = max(minScene, wavDuration + buffer)` from the final WAV duration (default buffer 0.6s), validates zero scene audio overlap, and updates native `scene.json` metadata ready for `render_video` AAC muxing.",
            "parameters": {
                "type": "object",
                "properties": {
                    "scenes": {
                        "type": "array",
                        "description": "Ordered scene narration specs.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string", "description": "Scene ID matching `scene.json`." },
                                "narration": { "type": "string", "description": "Narration text (optional/empty when mode='showreel'). Supports inline expression tags `[excited]`, `[sad]`, `[angry]`, `[sarcastic]`, `[nervous]`, `[confident]`, `[whispers]`, `[shouting]`, `[laughs]`, `[chuckles]`, `[sighs]`, `[gasps]`, `[clears throat]`, and `[pause]` (steers TTS emotion and is stripped from subtitles automatically)." },
                                "spokenText": { "type": "string", "description": "Optional phonetic override for foreign names or unmapped acronyms." },
                                "voPath": { "type": "string", "description": "Optional user-supplied WAV path (relative inside workspace/project) to skip TTS and derive exact duration, words.json, and RMS lipsync levels.json." },
                                "duration": { "type": "number", "description": "Target duration seconds for non-narrated showreel scenes (optional alias for minScene)." },
                                "voice": { "type": "string", "description": "Optional voice override (e.g. 'aetheria', 'id-ID-ArdiNeural', 'af_heart')." },
                                "style": { "type": "string", "description": "Optional voice variant ('default1' for expressive default, 'default2' for clean -1.5 dBFS headroom)." },
                                "lang": { "type": "string", "enum": ["id", "en"] },
                                "engine": { "type": "string", "enum": ["auto", "voxcpm", "edge", "kokoro"] },
                                "accent": { "type": "string", "description": "Optional hex accent color when initializing new scenes." },
                                "title": { "type": "string" },
                                "minScene": { "type": "number", "description": "Optional minimum duration floor (seconds) for this scene." },
                                "sfxCues": {
                                    "type": "array",
                                    "description": "SFX cues from the shared engine catalog (`{ type: 'pop'|'tick'|'ding'|'question'|'sparkle'|'zzz'|'boing'|'footstep'|'whoosh'|'soft-whoosh'|'thud'|'burst'|'alarm'|'flash'|'iris'|'riser'|'fold'|'door'|'notif', time?: sec, frame?: n, volume?: 0..1 }` or shorthand cue name). When omitted, deterministic transition & beat SFX cues are generated into `audio/sfx_<id>.wav` for `render_video` audio muxing.",
                                    "items": {}
                                },
                                "disableSfx": {
                                    "type": "boolean",
                                    "description": "Set true only if this scene must have no SFX track."
                                },
                                "musicMood": {
                                    "type": "string",
                                    "enum": ["cheerful", "chill", "tense", "comic", "sad", "epic", "study", "mystery", "warm"],
                                    "description": "Optional per-scene BGM mood override (falls back to top-level musicMood when omitted)."
                                }
                            },
                            "required": ["id"]
                        }
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["narrated", "showreel"],
                        "description": "Use 'showreel' for beat-synced music + SFX tracks without Voicebox narration/subtitle cards (ideal for visual motion showreels without spoken dialogue)."
                    },
                    "bpm": {
                        "type": "number",
                        "description": "BPM tempo for beat-synced 'showreel' or 'musicMood' BGM grooves (defaults to mood preset or 120)."
                    },
                    "musicMood": {
                        "type": "string",
                        "enum": ["cheerful", "chill", "tense", "comic", "sad", "epic", "study", "mystery", "warm"],
                        "description": "Optional procedural BGM mood preset synthesized alongside scenes (paired with FFmpeg ducking and loudnorm)."
                    },
                    "musicVolume": {
                        "type": "number",
                        "description": "Optional background music gain 0.0..1.0 (default 0.18)."
                    },
                    "duck": {
                        "type": "boolean",
                        "description": "Sidechain-duck BGM underneath voiceover via FFmpeg sidechaincompress (default true when musicMood is set)."
                    },
                    "loudnorm": {
                        "type": "boolean",
                        "description": "Apply EBU R128 loudness normalization (I=-16) in FFmpeg mix (default true when musicMood is set)."
                    },
                    "buffer": {
                        "type": "number",
                        "description": "Breathing buffer seconds added after final WAV duration (default 0.6)."
                    },
                    "minScene": {
                        "type": "number",
                        "description": "Optional minimum scene duration floor in seconds (default 0.0)."
                    },
                    "fps": {
                        "type": "integer",
                        "description": "FPS for frame-based SFX cues (default 30)."
                    },
                    "voice": { "type": "string", "description": "Default narrator voice for all scenes." },
                    "style": { "type": "string", "description": "Default delivery style for preset voices." },
                    "lang": { "type": "string", "enum": ["id", "en"] },
                    "engine": { "type": "string", "enum": ["auto", "voxcpm", "edge", "kokoro"] },
                    "lexicon": { "type": "string", "description": "Optional relative path to custom pronunciation lexicon JSON inside project." },
                    "resetVoiceLock": { "type": "boolean" },
                    "disableSfx": {
                        "type": "boolean",
                        "description": "Set true only if the user explicitly requested voiceover without sound effects."
                    },
                    "disableMicrostock": {
                        "type": "boolean",
                        "description": "Set true to disable Adobe Stock Microstock Mode ('M') before synthesizing narrated audio."
                    },
                    "durationTolerance": {
                        "type": "number",
                        "description": "Excess dead-air warning threshold in seconds above WAV duration (default 2.0)."
                    }
                },
                "required": ["scenes"]
            }
        }
    })
}
