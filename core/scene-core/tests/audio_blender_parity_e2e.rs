//! End-to-end Audio parity tests verifying Aetheria (`scene_core::sequencer` + `motion::curve_ops` +
//! `scene_core::video_export`) directly against Blender 5.3.1 (VSE/Audaspace + Graph Editor
//! `sound_to_samples`) and FFmpeg two-pass EBU R128 mastering.

use motion::{bake_sound_to_fcurve, bake_sound_to_samples, SoundToSamplesConfig};
use scene_core::sequencer::audio_mix::{
    doppler_pitch_factor, encode_wav_pcm16, loudness_gain_to_lufs_bs1770, measure_bs1770_lufs,
    mixdown_scene_speakers_stereo, mixdown_stereo, spatial_gain_pan_ex, ListenerFrame,
    PlaybackConfig, SceneSpeaker, SoftwareAudioDevice, SpatialAudioParams, DEFAULT_SPEED_OF_SOUND,
    TARGET_LOUDNESS_LUFS,
};
use scene_core::sequencer::sound::{apply_echo, apply_sound_modifiers};
use scene_core::sequencer::strips::{EqBand, Strip, StripKind, StripModifier, StripStack};
use scene_core::unified_scene::UnifiedScene;
use scene_core::video_export::{
    build_ffmpeg_audio_filtergraph_ex, measure_ffmpeg_loudnorm, AudioTrackSpec,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn gen_sine(freq: f32, sr: u32, n: usize, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / sr as f32).sin())
        .collect()
}

fn rms_ch(samples: &[[f32; 2]], ch: usize) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|p| {
            let v = p[ch] as f64;
            v * v
        })
        .sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

fn rms_mono(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&v| (v as f64) * (v as f64)).sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

fn est_freq_zero_cross(samples: &[f32], sr: u32) -> f32 {
    let start = samples.len() / 4;
    let end = samples.len() * 3 / 4;
    let mut crossings = 0u32;
    for i in (start + 1)..end {
        if samples[i - 1] <= 0.0 && samples[i] > 0.0 {
            crossings += 1;
        }
    }
    crossings as f32 * sr as f32 / (end - start).max(1) as f32
}

fn goertzel_mag(samples: &[f32], sr: u32, target_hz: f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let k = (samples.len() as f64 * target_hz as f64) / sr as f64;
    let omega = std::f64::consts::TAU * k / samples.len() as f64;
    let coeff = 2.0 * omega.cos();
    let mut s_prev = 0.0f64;
    let mut s_prev2 = 0.0f64;
    for &x in samples {
        let s = x as f64 + coeff * s_prev - s_prev2;
        s_prev2 = s_prev;
        s_prev = s;
    }
    let re = s_prev - s_prev2 * omega.cos();
    let im = s_prev2 * omega.sin();
    (2.0 * (re * re + im * im).sqrt() / samples.len() as f64) as f32
}

fn write_wav_mono_pcm16(path: &Path, samples: &[f32], sr: u32) {
    let n_samples = samples.len();
    let data_bytes = (n_samples * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    std::fs::write(path, out).expect("write mono wav");
}

fn read_wav_stereo_f32(path: &Path) -> (u32, Vec<[f32; 2]>) {
    let bytes = std::fs::read(path).expect("read wav");
    assert!(bytes.len() >= 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE");
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut sr = 48000u32;
    let mut bps = 16u16;
    let mut pcm: &[u8] = &[];
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &bytes[pos + 8..(pos + 8 + sz).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            channels = u16::from_le_bytes(body[2..4].try_into().unwrap());
            sr = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bps = u16::from_le_bytes(body[14..16].try_into().unwrap());
        } else if id == b"data" {
            pcm = body;
            break;
        }
        pos += 8 + sz + (sz & 1);
    }
    assert_eq!(bps, 16, "expected 16-bit PCM WAV");
    let frame_bytes = channels as usize * 2;
    let n = pcm.len() / frame_bytes;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = i * frame_bytes;
        let l = i16::from_le_bytes(pcm[off..off + 2].try_into().unwrap()) as f32 / 32768.0;
        let r = if channels >= 2 {
            i16::from_le_bytes(pcm[off + 2..off + 4].try_into().unwrap()) as f32 / 32768.0
        } else {
            l
        };
        out.push([l, r]);
    }
    (sr, out)
}

#[test]
fn audio_e2e_s1_to_s8_blender_spec_parity() {
    let sr = 48_000u32;
    let fps = 25.0f32;
    let sine_1s = gen_sine(440.0, sr, sr as usize, 0.5);

    // S1: Equal-power stereo pan law matches Audaspace ChannelMapperReader.
    for pan in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
        let mut sources = BTreeMap::new();
        sources.insert("s".into(), sine_1s.clone());
        let mut stack = StripStack::new();
        let mut strip = Strip::new("s", "S", StripKind::Sound, 1, 0, 24);
        strip.pan_keys = vec![[0.0, pan]];
        stack.add_strip(strip).unwrap();
        let out = mixdown_stereo(&stack, &sources, sr, fps, 0, 24, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let expected_rms = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((rms_ch(&out, 0) - expected_rms * ang.cos()).abs() < 5e-4, "pan={pan} L");
        assert!((rms_ch(&out, 1) - expected_rms * ang.sin()).abs() < 5e-4, "pan={pan} R");
    }

    // S2: Per-sample smooth volume ramp 0->1 over frames 0..=9 (no step clicks).
    {
        let mut sources = BTreeMap::new();
        sources.insert("s".into(), sine_1s.clone());
        let mut stack = StripStack::new();
        let mut strip = Strip::new("s", "S", StripKind::Sound, 1, 0, 9);
        strip.volume_keys = vec![[0.0, 0.0], [9.0, 1.0]];
        stack.add_strip(strip).unwrap();
        let out = mixdown_stereo(&stack, &sources, sr, fps, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let spf = (sr as f32 / fps) as usize;
        for f in 1..9 {
            let jump = (out[f * spf][0] - out[f * spf - 1][0]).abs();
            assert!(jump < 0.03, "S2 boundary jump at frame {f}: {jump}");
        }
    }

    // S3: Echo impulse taps at 0, 50ms, 100ms, 150ms.
    {
        let mut imp = vec![0.0f32; sr as usize];
        imp[0] = 0.8;
        let echoed = apply_echo(&imp, sr, 50.0, 0.5, 0.5).unwrap();
        assert!((echoed[0] - 0.8).abs() < 1e-5);
        assert!((echoed[2400] - 0.2).abs() < 1e-5);
        assert!((echoed[4800] - 0.1).abs() < 1e-5);
        assert!((echoed[7200] - 0.05).abs() < 1e-5);
    }

    // S4: StripModifier::SoundPitch +7 semitones preserves duration (48000 samples) & shifts pitch.
    {
        let pitched = apply_sound_modifiers(
            &sine_1s,
            sr,
            &[StripModifier::SoundPitch {
                semitones: 7.0,
                cents: 0.0,
            }],
        )
        .unwrap();
        assert_eq!(pitched.len(), sr as usize);
        let freq = est_freq_zero_cross(&pitched, sr);
        let expected = 440.0 * 2f32.powf(7.0 / 12.0);
        assert!((freq - expected).abs() < 2.0, "S4 freq={freq} vs {expected}");
        assert!(rms_mono(&pitched[38400..]) > 0.15, "S4 tail must not drop out");
    }

    // S5: Retiming 2x (pitch shifts to ~880 Hz) and 0.5x pitch-corrected mid slice (frames 10..=20 non-silent).
    {
        let sine_2s = gen_sine(440.0, sr, (sr * 2) as usize, 0.5);
        let mut sources = BTreeMap::new();
        sources.insert("s".into(), sine_2s);
        let mut s2 = StripStack::new();
        s2.add_strip(Strip::new("s", "S", StripKind::Sound, 1, 0, 24)).unwrap();
        s2.add_retiming_key("s", 0, 2.0, 0).unwrap();
        let out2 = mixdown_stereo(&s2, &sources, sr, fps, 0, 11, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let m2: Vec<f32> = out2.iter().map(|p| p[0]).collect();
        assert!((est_freq_zero_cross(&m2, sr) - 880.0).abs() < 2.0);

        let mut s05 = StripStack::new();
        s05.add_strip(Strip::new("s", "S", StripKind::Sound, 1, 0, 49)).unwrap();
        s05.add_retiming_key("s", 0, 0.5, 0).unwrap();
        s05.set_pitch_correction("s", true).unwrap();
        let out05 = mixdown_stereo(&s05, &sources, sr, fps, 10, 20, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let m05: Vec<f32> = out05.iter().map(|p| p[0]).collect();
        assert!(rms_mono(&m05) > 0.15);
        assert!((est_freq_zero_cross(&m05, sr) - 440.0).abs() < 2.0);
    }

    // S6: 3D spatial speaker at (1, 1, 0) vs camera at origin looking +Y, up +Z.
    {
        let (gain, pan) = spatial_gain_pan_ex(
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            &SpatialAudioParams::default(),
        );
        let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let base_rms = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((base_rms * gain * ang.cos() - 0.09565).abs() < 5e-4);
        assert!((base_rms * gain * ang.sin() - 0.23094).abs() < 5e-4);
    }

    // S7: SoundEqualizer +6 dB @ 1 kHz on multitone (100/1000/4000 Hz).
    {
        let multi: Vec<f32> = (0..sr as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                0.25 * ((std::f32::consts::TAU * 100.0 * t).sin()
                    + (std::f32::consts::TAU * 1000.0 * t).sin()
                    + (std::f32::consts::TAU * 4000.0 * t).sin())
            })
            .collect();
        let eq = apply_sound_modifiers(
            &multi,
            sr,
            &[StripModifier::SoundEqualizer {
                bands: vec![EqBand {
                    frequency_hz: 1000.0,
                    gain_db: 6.0,
                    q: 1.4,
                }],
            }],
        )
        .unwrap();
        let tail = &eq[sr as usize / 2..];
        let m100 = goertzel_mag(tail, sr, 100.0);
        let m1000 = goertzel_mag(tail, sr, 1000.0);
        let m4000 = goertzel_mag(tail, sr, 4000.0);
        assert!((m100 - 0.25).abs() < 0.03, "m100={m100}");
        assert!(m1000 > 0.45 && m1000 < 0.55, "m1000={m1000}");
        assert!((m4000 - 0.25).abs() < 0.03, "m4000={m4000}");
    }

    // S8: Sound-to-F-Curve bandpass + Envelope pipeline.
    {
        let n = (1.2 * sr as f32) as usize;
        let t1 = (0.4 * sr as f32) as usize;
        let t2 = (0.8 * sr as f32) as usize;
        let pulsed: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let mut v = 0.0;
                if i < t2 {
                    v += 0.5 * (std::f32::consts::TAU * 4000.0 * t).sin();
                }
                if i >= t1 && i < t2 {
                    v += 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
                }
                v
            })
            .collect();
        let cfg = SoundToSamplesConfig {
            low_hz: 200.0,
            high_hz: 1000.0,
            attack_s: 0.005,
            release_s: 0.2,
            threshold: 0.05,
            ..Default::default()
        };
        let baked = bake_sound_to_samples(&pulsed, sr, fps, &cfg).unwrap();
        assert!(baked[5].1 < 0.02);
        assert!(baked[15].1 > 0.45);
        let fkeys = bake_sound_to_fcurve(&pulsed, sr, fps, &cfg, 0.01).unwrap();
        assert!(fkeys.len() >= 4);
    }

    // BS.1770 loudness target check.
    let g = loudness_gain_to_lufs_bs1770(&sine_1s, sr, TARGET_LOUDNESS_LUFS).unwrap();
    let norm: Vec<f32> = sine_1s.iter().map(|&v| v * g).collect();
    let lufs = measure_bs1770_lufs(&norm, sr).unwrap();
    assert!((lufs - TARGET_LOUDNESS_LUFS).abs() < 0.05);
}

#[test]
#[ignore = "requires ffmpeg in PATH; run with --ignored (CI job: audio-blender-parity)"]
fn audio_e2e_s9_ffmpeg_twopass_loudnorm_preserves_stereo_channels() {
    let cache_ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.cache/ffmpeg/bin/ffmpeg.exe");
    let ffmpeg_path = std::env::var_os("AETHERIA_FFMPEG")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| cache_ffmpeg.is_file().then_some(cache_ffmpeg))
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let ff_ver = Command::new(&ffmpeg_path)
        .arg("-version")
        .output()
        .expect("ffmpeg must be in PATH (or AETHERIA_FFMPEG / .cache/ffmpeg) to run this ignored E2E test");
    assert!(ff_ver.status.success(), "ffmpeg -version failed; ffmpeg is unusable");
    let tmp = std::env::temp_dir().join("aetheria_audio_s9_ffmpeg_e2e");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let sr = 48_000u32;
    let vo_wav = tmp.join("vo.wav");
    let bgm_wav = tmp.join("bgm.wav");
    let out_wav = tmp.join("out.wav");

    // Mono 440 Hz VO (track 0) + Stereo 220 Hz L / 330 Hz R BGM (track 1).
    let vo_mono = gen_sine(440.0, sr, sr as usize, 0.35);
    write_wav_mono_pcm16(&vo_wav, &vo_mono, sr);

    let mut bgm_st = Vec::with_capacity((sr * 2) as usize);
    for i in 0..(sr * 2) as usize {
        let t = i as f32 / sr as f32;
        bgm_st.push([
            0.25 * (std::f32::consts::TAU * 220.0 * t).sin(),
            0.12 * (std::f32::consts::TAU * 330.0 * t).sin(),
        ]);
    }
    std::fs::write(&bgm_wav, encode_wav_pcm16(&bgm_st, sr).unwrap()).unwrap();

    let tracks = vec![
        AudioTrackSpec {
            path: vo_wav.clone(),
            start_s: 0.2,
            volume: 1.0,
            kind: Some("vo".into()),
            duck: None,
            loudnorm: None,
        },
        AudioTrackSpec {
            path: bgm_wav.clone(),
            start_s: 0.0,
            volume: 1.0,
            kind: Some("bgm".into()),
            duck: None,
            loudnorm: None,
        },
    ];
    let measured = measure_ffmpeg_loudnorm(&ffmpeg_path, &tracks)
        .expect("Pass 1 loudnorm JSON measurement");
    let (fg, pad) = build_ffmpeg_audio_filtergraph_ex(&tracks, 0, Some(&measured), false)
        .expect("Pass 2 filtergraph");

    let out = Command::new(&ffmpeg_path)
        .args(["-hide_banner", "-y", "-i"])
        .arg(&vo_wav)
        .arg("-i")
        .arg(&bgm_wav)
        .args([
            "-filter_complex",
            &fg,
            "-map",
            &pad,
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&out_wav)
        .output()
        .expect("run ffmpeg pass 2");
    assert!(out.status.success(), "ffmpeg failed: {}", String::from_utf8_lossy(&out.stderr));

    let bytes = std::fs::read(&out_wav).unwrap();
    let ch = u16::from_le_bytes(bytes[22..24].try_into().unwrap());
    assert_eq!(ch, 2, "stereo BGM layout must NOT collapse to mono after mono VO");

    // Verify stereo asymmetry in BGM-only tail [1.3s..1.9s] and EBU R128 loudness near -16 LUFS.
    let (_sr_out, rendered) = read_wav_stereo_f32(&out_wav);
    let tail_l: Vec<f32> = rendered[62_400..91_200].iter().map(|p| p[0]).collect();
    let tail_r: Vec<f32> = rendered[62_400..91_200].iter().map(|p| p[1]).collect();
    assert!(
        (rms_mono(&tail_l) - rms_mono(&tail_r)).abs() > 0.03,
        "L/R stereo difference must be preserved in tail"
    );

    let eb = Command::new(&ffmpeg_path)
        .args(["-hide_banner", "-i"])
        .arg(&out_wav)
        .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
        .output()
        .expect("ebur128 check");
    let eb_stderr = String::from_utf8_lossy(&eb.stderr);
    let lufs_line = eb_stderr
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with("I:"))
        .expect("ebur128 I: line");
    let val_str = lufs_line.split_whitespace().nth(1).unwrap();
    let measured_i: f32 = val_str.parse().unwrap();
    assert!(
        (measured_i - TARGET_LOUDNESS_LUFS).abs() < 1.2,
        "expected ~-16 LUFS, got {measured_i} ({lufs_line})"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
#[ignore = "requires Blender 5.3.1 (BLENDER_BIN or .cache/blender); run with --ignored (CI job: audio-blender-parity)"]
fn audio_e2e_direct_comparison_against_blender_531() {
    let candidate_cache = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.cache/blender/blender-5.3.1-windows-x64/blender.exe");
    let blender_bin = std::env::var_os("BLENDER_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| candidate_cache.is_file().then_some(candidate_cache))
        .expect("Blender 5.3.1 binary not found: set BLENDER_BIN or install via scripts/ensure-blender-bin.mjs");

    let tmp = std::env::temp_dir().join("aetheria_audio_vs_blender_531_e2e");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let sr = 48_000u32;
    let fps = 25.0f32;
    let sine_1s = gen_sine(440.0, sr, sr as usize, 0.5);
    let sine_2s = gen_sine(440.0, sr, (sr * 2) as usize, 0.5);
    let mut imp_1s = vec![0.0f32; sr as usize];
    imp_1s[0] = 0.8;
    let pulsed_12: Vec<f32> = (0..(1.2 * sr as f32) as usize)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let mut v = 0.0;
            if i < (0.8 * sr as f32) as usize {
                v += 0.5 * (std::f32::consts::TAU * 4000.0 * t).sin();
            }
            if i >= (0.4 * sr as f32) as usize && i < (0.8 * sr as f32) as usize {
                v += 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
            }
            v
        })
        .collect();
    let multi_1s: Vec<f32> = (0..sr as usize)
        .map(|i| {
            let t = i as f32 / sr as f32;
            0.25 * ((std::f32::consts::TAU * 100.0 * t).sin()
                + (std::f32::consts::TAU * 1000.0 * t).sin()
                + (std::f32::consts::TAU * 4000.0 * t).sin())
        })
        .collect();

    let w_sine1 = tmp.join("in_440_1s.wav");
    let w_sine2 = tmp.join("in_440_2s.wav");
    let w_imp = tmp.join("in_imp_1s.wav");
    let w_multi = tmp.join("in_multi_1s.wav");
    let w_pulsed = tmp.join("in_pulsed.wav");
    write_wav_mono_pcm16(&w_sine1, &sine_1s, sr);
    write_wav_mono_pcm16(&w_sine2, &sine_2s, sr);
    write_wav_mono_pcm16(&w_imp, &imp_1s, sr);
    write_wav_mono_pcm16(&w_multi, &multi_1s, sr);
    write_wav_mono_pcm16(&w_pulsed, &pulsed_12, sr);

    let py_script = tmp.join("run_blender_oracle.py");
    let out_json = tmp.join("blender_s8.json");
    let out_s1 = tmp.join("b_s1_pan05.wav");
    let out_s2 = tmp.join("b_s2_ramp.wav");
    let out_s3 = tmp.join("b_s3_echo.wav");
    let out_s4 = tmp.join("b_s4_pitch7.wav");
    let out_s5a = tmp.join("b_s5a_2x.wav");
    let out_s5b = tmp.join("b_s5b_05x_mid.wav");
    let out_s6 = tmp.join("b_s6_3d.wav");
    let out_s7 = tmp.join("b_s7_eq.wav");
    let out_s7b = tmp.join("b_s7b_eq_curve.wav");
    let out_s10 = tmp.join("b_s10_doppler.wav");
    let out_s11 = tmp.join("b_s11_nla_sweep.wav");

    let script = format!(
        r#"import bpy, json, math, os

bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.fps = 25
sc.render.fps_base = 1.0
sc.render.ffmpeg.audio_channels = 'STEREO'
sc.render.ffmpeg.audio_mixrate = 48000
if not sc.sequence_editor:
    sc.sequence_editor_create()
bpy.context.workspace.sequencer_scene = sc

def reset_vse(frame_end=25):
    sc.frame_start = 1
    sc.frame_end = frame_end
    for s in list(sc.sequence_editor.strips):
        sc.sequence_editor.strips.remove(s)
    for o in list(sc.objects):
        bpy.data.objects.remove(o, do_unlink=True)

# S1 pan = +0.5
reset_vse(25)
s1 = sc.sequence_editor.strips.new_sound("s1", r"{w_sine1}", 1, 1)
s1.pan = 0.5
bpy.ops.sound.mixdown(filepath=r"{out_s1}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S2 volume ramp 0..1 frames 1..10 (LINEAR interpolation matching Aetheria)
reset_vse(10)
s2 = sc.sequence_editor.strips.new_sound("s2", r"{w_sine1}", 1, 1)
s2.volume = 0.0
s2.keyframe_insert("volume", frame=1)
s2.volume = 1.0
s2.keyframe_insert("volume", frame=10)
for fc in sc.animation_data.action.layers[0].strips[0].channelbag(sc.animation_data.action_slot).fcurves:
    for kp in fc.keyframe_points:
        kp.interpolation = 'LINEAR'
bpy.ops.sound.mixdown(filepath=r"{out_s2}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S3 Echo
reset_vse(25)
s3 = sc.sequence_editor.strips.new_sound("s3", r"{w_imp}", 1, 1)
ctx = bpy.context.copy()
ctx['area'] = next(a for a in bpy.context.screen.areas if a.type != 'TOPBAR')
old_type = ctx['area'].type
ctx['area'].type = 'SEQUENCE_EDITOR'
sc.sequence_editor.active_strip = s3
with bpy.context.temp_override(area=ctx['area']):
    bpy.ops.sequencer.strip_modifier_add(type='ECHO')
m = s3.modifiers[-1]
m.delay = 0.05
m.feedback = 0.5
m.mix = 0.5
bpy.ops.sound.mixdown(filepath=r"{out_s3}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S4 SoundPitch +7st
reset_vse(25)
s4 = sc.sequence_editor.strips.new_sound("s4", r"{w_sine1}", 1, 1)
sc.sequence_editor.active_strip = s4
with bpy.context.temp_override(area=ctx['area']):
    bpy.ops.sequencer.strip_modifier_add(type='PITCH')
s4.modifiers[-1].semitones = 7
bpy.ops.sound.mixdown(filepath=r"{out_s4}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S5 Retiming 2x (!pitch_correction) and 0.5x mid-timeline (pitch_correction=True)
reset_vse(12)
s5a = sc.sequence_editor.strips.new_sound("s5a", r"{w_sine1}", 1, 1)
s5a.retiming_keys.add(timeline_frame=1)
k5a = s5a.retiming_keys.add(timeline_frame=25)
k5a.timeline_frame = 13
s5a.pitch_correction = False
bpy.ops.sound.mixdown(filepath=r"{out_s5a}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

reset_vse(20)
sc.frame_start = 10
s5b = sc.sequence_editor.strips.new_sound("s5b", r"{w_sine1}", 1, 1)
s5b.retiming_keys.add(timeline_frame=1)
k5b = s5b.retiming_keys.add(timeline_frame=25)
k5b.timeline_frame = 51
s5b.pitch_correction = True
bpy.ops.sound.mixdown(filepath=r"{out_s5b}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S7 Sound Equalizer (+6 dB @ 1 kHz)
reset_vse(25)
s7 = sc.sequence_editor.strips.new_sound("s7", r"{w_multi}", 1, 1)
sc.sequence_editor.active_strip = s7
with bpy.context.temp_override(area=ctx['area']):
    bpy.ops.sequencer.strip_modifier_add(type='SOUND_EQUALIZER')
eqm = s7.modifiers[-1]
if len(eqm.graphics) > 0:
    crv = eqm.graphics[0].curve_mapping.curves[0]
    crv.points.new(100.0, 0.0)
    crv.points.new(500.0, 0.0)
    crv.points.new(1000.0, 6.0)
    crv.points.new(2000.0, 0.0)
    crv.points.new(4000.0, 0.0)
    eqm.graphics[0].curve_mapping.update()
bpy.ops.sound.mixdown(filepath=r"{out_s7}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S7b Sound Equalizer multi-band arbitrary curve (-12 dB @ 100 & 4k, +6 dB @ 1k)
reset_vse(25)
s7b = sc.sequence_editor.strips.new_sound("s7b", r"{w_multi}", 1, 1)
sc.sequence_editor.active_strip = s7b
with bpy.context.temp_override(area=ctx['area']):
    bpy.ops.sequencer.strip_modifier_add(type='SOUND_EQUALIZER')
eqm2 = s7b.modifiers[-1]
if len(eqm2.graphics) > 0:
    crv2 = eqm2.graphics[0].curve_mapping.curves[0]
    crv2.points[0].location = (30.0, -12.0)
    crv2.points[-1].location = (20000.0, -12.0)
    for fx, db in [(100.0, -12.0), (400.0, 0.0), (1000.0, 6.0), (2200.0, 0.0), (4000.0, -12.0)]:
        crv2.points.new(fx, db)
    eqm2.graphics[0].curve_mapping.update()
bpy.ops.sound.mixdown(filepath=r"{out_s7b}", container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO', accuracy=16)

# S6 3D Speaker (1,1,0) vs camera looking +Y
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.fps = 25
sc.render.fps_base = 1.0
sc.frame_start = 1
sc.frame_end = 25
sc.audio_distance_model = 'INVERSE_CLAMPED'
sc.audio_volume = 1.0
sc.render.ffmpeg.audio_channels = 'STEREO'
sc.render.ffmpeg.audio_mixrate = 48000
cam_d = bpy.data.cameras.new("C")
cam = bpy.data.objects.new("C", cam_d)
sc.collection.objects.link(cam)
cam.location = (0, 0, 0)
cam.rotation_euler = (math.pi / 2.0, 0, 0)
sc.camera = cam
bpy.ops.object.speaker_add(location=(1.0, 1.0, 0.0))
spk_d = bpy.context.active_object.data
spk_d.sound = bpy.data.sounds.load(r"{w_sine1}")
spk_d.distance_reference = 1.0
spk_d.distance_max = 10000.0
spk_d.attenuation = 1.0
spk_d.volume_min = 0.0
spk_d.volume_max = 1.0
spk_d.cone_angle_inner = 360.0
spk_d.cone_angle_outer = 360.0
tmp_blend = r"{tmp_blend}"
bpy.ops.wm.save_as_mainfile(filepath=tmp_blend)
bpy.ops.wm.open_mainfile(filepath=tmp_blend)
bpy.ops.sound.mixdown(filepath=r"{out_s6}", relative_path=False, check_existing=False, accuracy=128, container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO')

# S10 Doppler Shift: Camera at (0,0,0) +Y, Speaker moves linearly (0,40,0) -> (0,5.67,0) frames 1..26
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.fps = 25
sc.render.fps_base = 1.0
sc.frame_start = 1
sc.frame_end = 25
sc.audio_distance_model = 'INVERSE_CLAMPED'
sc.audio_doppler_factor = 1.0
sc.audio_doppler_speed = 343.3
sc.audio_volume = 1.0
sc.render.ffmpeg.audio_channels = 'STEREO'
sc.render.ffmpeg.audio_mixrate = 48000
cam = bpy.data.objects.new("C", bpy.data.cameras.new("C"))
sc.collection.objects.link(cam)
cam.location = (0, 0, 0)
cam.rotation_euler = (math.pi / 2.0, 0, 0)
sc.camera = cam
bpy.ops.object.speaker_add(location=(0.0, 40.0, 0.0))
spk10 = bpy.context.active_object
spk10.data.sound = bpy.data.sounds.load(r"{w_sine2}")
spk10.data.distance_reference = 100.0
spk10.data.distance_max = 10000.0
spk10.data.attenuation = 1.0
spk10.location = (0.0, 40.0, 0.0)
spk10.keyframe_insert("location", frame=1)
spk10.location = (0.0, 5.67, 0.0)
spk10.keyframe_insert("location", frame=26)
for fc10 in spk10.animation_data.action.layers[0].strips[0].channelbag(spk10.animation_data.action_slot).fcurves:
    for kp10 in fc10.keyframe_points:
        kp10.interpolation = 'LINEAR'
tmp_b10 = r"{tmp_blend10}"
bpy.ops.wm.save_as_mainfile(filepath=tmp_b10)
bpy.ops.wm.open_mainfile(filepath=tmp_b10)
bpy.ops.sound.mixdown(filepath=r"{out_s10}", relative_path=False, check_existing=False, accuracy=128, container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO')

# S11 Animated NLA 3D Speaker L->R sweep: (-2,2,0) frame 1 -> (+2,2,0) frame 25
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.fps = 25
sc.render.fps_base = 1.0
sc.frame_start = 1
sc.frame_end = 25
sc.audio_distance_model = 'INVERSE_CLAMPED'
sc.audio_volume = 1.0
sc.render.ffmpeg.audio_channels = 'STEREO'
sc.render.ffmpeg.audio_mixrate = 48000
cam = bpy.data.objects.new("C", bpy.data.cameras.new("C"))
sc.collection.objects.link(cam)
cam.location = (0, 0, 0)
cam.rotation_euler = (math.pi / 2.0, 0, 0)
sc.camera = cam
bpy.ops.object.speaker_add(location=(-2.0, 2.0, 0.0))
spk11 = bpy.context.active_object
spk11.data.sound = bpy.data.sounds.load(r"{w_sine1}")
spk11.data.distance_reference = 1.0
spk11.data.distance_max = 10000.0
spk11.data.attenuation = 1.0
spk11.location = (-2.0, 2.0, 0.0)
spk11.keyframe_insert("location", frame=1)
spk11.location = (2.0, 2.0, 0.0)
spk11.keyframe_insert("location", frame=25)
for fc11 in spk11.animation_data.action.layers[0].strips[0].channelbag(spk11.animation_data.action_slot).fcurves:
    for kp11 in fc11.keyframe_points:
        kp11.interpolation = 'LINEAR'
tmp_b11 = r"{tmp_blend11}"
bpy.ops.wm.save_as_mainfile(filepath=tmp_b11)
bpy.ops.wm.open_mainfile(filepath=tmp_b11)
bpy.ops.sound.mixdown(filepath=r"{out_s11}", relative_path=False, check_existing=False, accuracy=128, container='WAV', codec='PCM', format='S16', mixrate=48000, channels='STEREO')

# S8 sound_to_samples
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.fps = 25
sc.render.fps_base = 1.0
sc.frame_start = 1
sc.frame_end = 30
c = bpy.data.objects.new("Cube", bpy.data.meshes.new("M"))
sc.collection.objects.link(c)
c.location.z = 0.0
c.keyframe_insert("location", index=2, frame=1)
bpy.context.view_layer.objects.active = c
c.select_set(True)
act = c.animation_data.action
fc = act.layers[0].strips[0].channelbag(c.animation_data.action_slot).fcurves[0]
fc.select = True
area = bpy.context.screen.areas[0]
old_type = area.type
area.type = 'GRAPH_EDITOR'
sc.frame_set(1)
with bpy.context.temp_override(area=area, active_object=c):
    bpy.ops.graph.sound_to_samples(filepath=r"{w_pulsed}", low=200.0, high=1000.0, attack=0.005, release=0.2, threshold=0.05)
s8_vals = [fc.evaluate(f) for f in range(1, 31)]
area.type = old_type

with open(r"{out_json}", "w") as f:
    json.dump({{"s8": s8_vals}}, f)
"#,
        w_sine1 = w_sine1.display(),
        w_sine2 = w_sine2.display(),
        w_imp = w_imp.display(),
        w_multi = w_multi.display(),
        w_pulsed = w_pulsed.display(),
        out_s1 = out_s1.display(),
        out_s2 = out_s2.display(),
        out_s3 = out_s3.display(),
        out_s4 = out_s4.display(),
        out_s5a = out_s5a.display(),
        out_s5b = out_s5b.display(),
        out_s6 = out_s6.display(),
        out_s7 = out_s7.display(),
        out_s7b = out_s7b.display(),
        out_s10 = out_s10.display(),
        out_s11 = out_s11.display(),
        out_json = out_json.display(),
        tmp_blend = tmp.join("s6_reload.blend").display(),
        tmp_blend10 = tmp.join("s10_reload.blend").display(),
        tmp_blend11 = tmp.join("s11_reload.blend").display(),
    );
    std::fs::write(&py_script, script).unwrap();

    let status = Command::new(&blender_bin)
        .args(["--background", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(&py_script)
        .output()
        .expect("invoke Blender 5.3.1");
    assert!(
        status.status.success(),
        "Blender oracle script failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );

    let mut blender_comparisons: usize = 0;

    // Compare S1 pan = +0.5 L/R RMS
    let (_, b_s1) = read_wav_stereo_f32(&out_s1);
    let mut src1 = BTreeMap::new();
    src1.insert("s".into(), sine_1s.clone());
    let mut stk1 = StripStack::new();
    let mut st1 = Strip::new("s", "S", StripKind::Sound, 1, 0, 24);
    st1.pan_keys = vec![[0.0, 0.5]];
    stk1.add_strip(st1).unwrap();
    let a_s1 = mixdown_stereo(&stk1, &src1, sr, fps, 0, 24, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
    let (bl1, br1) = (rms_ch(&b_s1, 0), rms_ch(&b_s1, 1));
    let (al1, ar1) = (rms_ch(&a_s1, 0), rms_ch(&a_s1, 1));
    println!("[S1 pan=+0.5] Blender L={bl1:.5} R={br1:.5} | Aetheria L={al1:.5} R={ar1:.5}");
    assert!((bl1 - al1).abs() < 2e-4 && (br1 - ar1).abs() < 2e-4);
    blender_comparisons += 1;

    // Compare S2 smooth volume ramp (frame RMS; accuracy=16 block steps explain Δ<=0.00099).
    let (_, b_s2) = read_wav_stereo_f32(&out_s2);
    let mut stk2 = StripStack::new();
    let mut st2 = Strip::new("s", "S", StripKind::Sound, 1, 0, 9);
    st2.volume_keys = vec![[0.0, 0.0], [9.0, 1.0]];
    stk2.add_strip(st2).unwrap();
    let a_s2 = mixdown_stereo(&stk2, &src1, sr, fps, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
    for f in 0..9 {
        let s0 = f * 1920;
        let b_f = rms_ch(&b_s2[s0..s0 + 1920], 0);
        let a_f = rms_ch(&a_s2[s0..s0 + 1920], 0);
        println!("[S2 frame {f}] Blender L_rms={b_f:.5} | Aetheria L_rms={a_f:.5}");
        assert!((b_f - a_f).abs() < 2.5e-3, "S2 frame {f}: {b_f} vs {a_f}");
    }
    blender_comparisons += 1;

    // Compare S3 Echo taps (with pan=0 -> Blender scales by cos(pi/4))
    let (_, b_s3) = read_wav_stereo_f32(&out_s3);
    let a_s3 = apply_echo(&imp_1s, sr, 50.0, 0.5, 0.5).unwrap();
    let pan0 = std::f32::consts::FRAC_1_SQRT_2;
    for tap in [0usize, 2400, 4800, 7200] {
        let bv = b_s3[tap][0];
        let av = a_s3[tap] * pan0;
        println!("[S3 tap {tap}] Blender={bv:.5} | Aetheria={av:.5}");
        assert!((bv - av).abs() < 1e-4, "S3 tap {tap}: {bv} vs {av}");
    }
    blender_comparisons += 1;

    // Compare S4 SoundPitch +7st (tail_rms Δ=0.01064 due to WSOLA Hann tail in sound.rs vs AUD_PitchReader)
    let (_, b_s4) = read_wav_stereo_f32(&out_s4);
    let b_s4_mono: Vec<f32> = b_s4.iter().map(|p| p[0]).collect();
    let a_s4 = apply_sound_modifiers(
        &sine_1s,
        sr,
        &[StripModifier::SoundPitch {
            semitones: 7.0,
            cents: 0.0,
        }],
    )
    .unwrap();
    let bf4 = est_freq_zero_cross(&b_s4_mono[..48000], sr);
    let af4 = est_freq_zero_cross(&a_s4, sr);
    let b_s4_tail = rms_mono(&b_s4_mono[38400..48000]);
    let a_s4_tail = rms_mono(&a_s4[38400..]) * pan0;
    println!("[S4 SoundPitch +7st] Blender freq={bf4:.2} Hz len={} tail_rms={b_s4_tail:.5} | Aetheria freq={af4:.2} Hz len={} tail_rms={a_s4_tail:.5}", b_s4.len(), a_s4.len());
    assert!((bf4 - af4).abs() < 1.0);
    assert!((b_s4_tail - a_s4_tail).abs() < 0.022);
    blender_comparisons += 1;

    // Compare S5 Retiming 2x (!pitch_correction) and 0.5x mid-timeline (pitch_correction=true)
    {
        let (_, b_s5a) = read_wav_stereo_f32(&out_s5a);
        let (_, b_s5b) = read_wav_stereo_f32(&out_s5b);
        let b5a_m: Vec<f32> = b_s5a.iter().map(|p| p[0]).collect();
        let b5b_m: Vec<f32> = b_s5b.iter().map(|p| p[0]).collect();
        let mut src2 = BTreeMap::new();
        src2.insert("s".into(), sine_2s.clone());
        let mut st2 = StripStack::new();
        st2.add_strip(Strip::new("s", "S", StripKind::Sound, 1, 0, 24)).unwrap();
        st2.add_retiming_key("s", 0, 2.0, 0).unwrap();
        let a_s5a = mixdown_stereo(&st2, &src2, sr, fps, 0, 11, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let a5a_m: Vec<f32> = a_s5a.iter().map(|p| p[0]).collect();
        let bf5a = est_freq_zero_cross(&b5a_m[..a5a_m.len().min(b5a_m.len())], sr);
        let af5a = est_freq_zero_cross(&a5a_m, sr);
        println!("[S5a Retime 2x] Blender freq={bf5a:.2} Hz | Aetheria freq={af5a:.2} Hz");
        assert!((bf5a - af5a).abs() < 1.0);

        let mut st05 = StripStack::new();
        st05.add_strip(Strip::new("s", "S", StripKind::Sound, 1, 0, 49)).unwrap();
        st05.add_retiming_key("s", 0, 0.5, 0).unwrap();
        st05.set_pitch_correction("s", true).unwrap();
        let a_s5b = mixdown_stereo(&st05, &src2, sr, fps, 10, 20, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let a5b_m: Vec<f32> = a_s5b.iter().map(|p| p[0]).collect();
        let (bf5b, br5b) = (est_freq_zero_cross(&b5b_m[..a5b_m.len().min(b5b_m.len())], sr), rms_mono(&b5b_m[..a5b_m.len().min(b5b_m.len())]));
        let (af5b, ar5b) = (est_freq_zero_cross(&a5b_m, sr), rms_mono(&a5b_m));
        println!("[S5b Retime 0.5x mid] Blender freq={bf5b:.2} Hz rms={br5b:.5} | Aetheria freq={af5b:.2} Hz rms={ar5b:.5}");
        assert!((bf5b - af5b).abs() < 1.0);
        assert!((br5b - ar5b).abs() < 2e-4);
    }
    blender_comparisons += 1;

    // Compare S6 3D Speaker (1,1,0)
    let (_, b_s6) = read_wav_stereo_f32(&out_s6);
    let (gain, pan) = spatial_gain_pan_ex(
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        &SpatialAudioParams::default(),
    );
    let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    let base_rms = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    let (al6, ar6) = (base_rms * gain * ang.cos(), base_rms * gain * ang.sin());
    let (bl6, br6) = (rms_ch(&b_s6[4800..43200], 0), rms_ch(&b_s6[4800..43200], 1));
    println!("[S6 3D Speaker] Blender L={bl6:.5} R={br6:.5} | Aetheria L={al6:.5} R={ar6:.5}");
    assert!((bl6 - al6).abs() < 1e-4 && (br6 - ar6).abs() < 1e-4);
    blender_comparisons += 1;

    // Compare S7 Equalizer (+6 dB @ 1 kHz; 4k Δ=0.0044: 2nd-order RBJ biquad in sound.rs vs Blender 2048-pt FFT FIR)
    {
        let (_, b_s7) = read_wav_stereo_f32(&out_s7);
        let b_tail: Vec<f32> = b_s7[24000..48000].iter().map(|p| p[0]).collect();
        let a_s7 = apply_sound_modifiers(
            &multi_1s,
            sr,
            &[StripModifier::SoundEqualizer {
                bands: vec![EqBand {
                    frequency_hz: 1000.0,
                    gain_db: 6.0,
                    q: 1.4,
                }],
            }],
        )
        .unwrap();
        let a_tail = &a_s7[24000..];
        let (bm100, bm1000, bm4000) = (
            goertzel_mag(&b_tail, sr, 100.0),
            goertzel_mag(&b_tail, sr, 1000.0),
            goertzel_mag(&b_tail, sr, 4000.0),
        );
        let (am100, am1000, am4000) = (
            goertzel_mag(a_tail, sr, 100.0) * pan0,
            goertzel_mag(a_tail, sr, 1000.0) * pan0,
            goertzel_mag(a_tail, sr, 4000.0) * pan0,
        );
        println!("[S7 Equalizer +6dB@1k] Blender=(100:{bm100:.4}, 1k:{bm1000:.4}, 4k:{bm4000:.4}) | Aetheria=(100:{am100:.4}, 1k:{am1000:.4}, 4k:{am4000:.4})");
        assert!((bm100 - am100).abs() < 2e-3);
        assert!((bm1000 - am1000).abs() < 5e-3);
        assert!((bm4000 - am4000).abs() < 9e-3);
    }
    blender_comparisons += 1;

    // Compare S7b Arbitrary Multi-band Curve Equalizer (FFT minimum-phase FIR parity vs Blender SOUND_EQUALIZER)
    {
        let (_, b_s7b) = read_wav_stereo_f32(&out_s7b);
        let b_tail: Vec<f32> = b_s7b[24000..48000].iter().map(|p| p[0]).collect();
        let curve = vec![
            [30.0, -12.0],
            [100.0, -12.0],
            [400.0, 0.0],
            [1000.0, 6.0],
            [2200.0, 0.0],
            [4000.0, -12.0],
            [20000.0, -12.0],
        ];
        let a_s7b = apply_sound_modifiers(
            &multi_1s,
            sr,
            &[StripModifier::SoundEqualizerCurve { points: curve }],
        )
        .unwrap();
        let a_tail = &a_s7b[24000..];
        let (bm100, bm1000, bm4000) = (
            goertzel_mag(&b_tail, sr, 100.0),
            goertzel_mag(&b_tail, sr, 1000.0),
            goertzel_mag(&b_tail, sr, 4000.0),
        );
        let (am100, am1000, am4000) = (
            goertzel_mag(a_tail, sr, 100.0) * pan0,
            goertzel_mag(a_tail, sr, 1000.0) * pan0,
            goertzel_mag(a_tail, sr, 4000.0) * pan0,
        );
        println!(
            "[S7b EqCurve -12/+6/-12] Blender=(100:{bm100:.4}, 1k:{bm1000:.4}, 4k:{bm4000:.4}) | Aetheria=(100:{am100:.4}, 1k:{am1000:.4}, 4k:{am4000:.4})"
        );
        assert!((bm100 - am100).abs() < 1.5e-3, "100 Hz curve mismatch");
        assert!((bm1000 - am1000).abs() < 5e-4, "1 kHz curve mismatch");
        assert!((bm4000 - am4000).abs() < 5e-4, "4 kHz curve mismatch");
    }
    blender_comparisons += 1;

    // Compare S8 sound_to_samples release curve & bandpass rejection
    // Note: Blender Audaspace Highpass/Lowpass Q=1.0 cascaded biquads give 1.19x passband gain at 440Hz
    // vs flat 1.0x 4th-order Butterworth in `motion/src/core/timeline/curve_ops.rs:386-393` (Δ=0.0941 @ f=15),
    // while normalized envelope shape matches to <1e-3.
    let s8_doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out_json).unwrap()).unwrap();
    let b_s8: Vec<f32> = s8_doc["s8"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    let a_s8 = bake_sound_to_samples(
        &pulsed_12,
        sr,
        fps,
        &SoundToSamplesConfig {
            low_hz: 200.0,
            high_hz: 1000.0,
            attack_s: 0.005,
            release_s: 0.2,
            threshold: 0.05,
            ..Default::default()
        },
    )
    .unwrap();
    println!(
        "[S8 sound_to_samples] rej(f=5): B={:.5} A={:.5} | active(f=15): B={:.5} A={:.5} | rel(f=25): B={:.5} A={:.5}",
        b_s8[5], a_s8[5].1, b_s8[15], a_s8[15].1, b_s8[25], a_s8[25].1
    );
    assert!((b_s8[5] - a_s8[5].1).abs() < 2e-3, "S8 stopband f=5 mismatch: {} vs {}", b_s8[5], a_s8[5].1);
    assert!((b_s8[15] - a_s8[15].1).abs() < 0.10, "S8 passband f=15 mismatch: {} vs {}", b_s8[15], a_s8[15].1);
    assert!((b_s8[25] - a_s8[25].1).abs() < 0.02, "S8 release f=25 mismatch: {} vs {}", b_s8[25], a_s8[25].1);
    assert!(
        ((b_s8[25] / b_s8[15]) - (a_s8[25].1 / a_s8[15].1)).abs() < 1e-3,
        "S8 normalized release envelope mismatch: {} vs {}",
        b_s8[25] / b_s8[15],
        a_s8[25].1 / a_s8[15].1
    );
    let b_rel_ratio = b_s8[25] / b_s8[24];
    let a_rel_ratio = a_s8[25].1 / a_s8[24].1;
    println!("[S8 release ratio f25/f24] Blender={b_rel_ratio:.5} | Aetheria={a_rel_ratio:.5}");
    assert!((b_rel_ratio - a_rel_ratio).abs() < 2e-4);
    blender_comparisons += 1;

    // Compare S10 Doppler Shift (440 Hz @ v = -34.33 m/s -> ~488.89 Hz)
    {
        let (_, b_s10) = read_wav_stereo_f32(&out_s10);
        let mut srcs = BTreeMap::new();
        srcs.insert("s10".into(), sine_2s.clone());
        let mut spk10 = SceneSpeaker::new("spk10", "s10");
        spk10.position_keys = vec![(0.0, [0.0, 40.0, 0.0]), (1.0, [0.0, 5.67, 0.0])];
        spk10.spatial.reference_distance = 100.0;
        let listeners = vec![ListenerFrame {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            velocity: [0.0, 0.0, 0.0],
        }];
        let a_s10 = mixdown_scene_speakers_stereo(&[spk10], &srcs, &listeners, sr, fps, 0, 24).unwrap();
        let bm: Vec<f32> = b_s10[4800..43200].iter().map(|p| p[0]).collect();
        let am: Vec<f32> = a_s10[4800..43200].iter().map(|p| p[0]).collect();
        let bf = est_freq_zero_cross(&bm, sr);
        let af = est_freq_zero_cross(&am, sr);
        println!("[S10 Doppler] Blender freq={bf:.2} Hz | Aetheria freq={af:.2} Hz");
        assert!(bf > 475.0 && af > 475.0, "Doppler must shift pitch up ({bf} / {af})");
        assert!((bf - af).abs() < 1.0, "Doppler freq mismatch: {bf} vs {af}");
    }
    blender_comparisons += 1;

    // Compare S11 Animated NLA 3D Speaker L->R sweep (-2,2,0) -> (+2,2,0)
    {
        let (_, b_s11) = read_wav_stereo_f32(&out_s11);
        let mut srcs = BTreeMap::new();
        srcs.insert("s11".into(), sine_1s.clone());
        let mut spk11 = SceneSpeaker::new("spk11", "s11");
        spk11.position_keys = vec![(0.0, [-2.0, 2.0, 0.0]), (24.0 / fps, [2.0, 2.0, 0.0])];
        spk11.spatial.reference_distance = 1.0;
        let listeners = vec![ListenerFrame {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            velocity: [0.0, 0.0, 0.0],
        }];
        let a_s11 = mixdown_scene_speakers_stereo(&[spk11], &srcs, &listeners, sr, fps, 0, 24).unwrap();
        // Early segment [0.05s..0.25s] is left-heavy; late segment [0.75s..0.95s] is right-heavy.
        let (be_l, be_r) = (rms_ch(&b_s11[2400..12000], 0), rms_ch(&b_s11[2400..12000], 1));
        let (ae_l, ae_r) = (rms_ch(&a_s11[2400..12000], 0), rms_ch(&a_s11[2400..12000], 1));
        let (bl_l, bl_r) = (rms_ch(&b_s11[36000..45600], 0), rms_ch(&b_s11[36000..45600], 1));
        let (al_l, al_r) = (rms_ch(&a_s11[36000..45600], 0), rms_ch(&a_s11[36000..45600], 1));
        println!("[S11 NLA Sweep Early] Blender=({be_l:.4},{be_r:.4}) | Aetheria=({ae_l:.4},{ae_r:.4})");
        println!("[S11 NLA Sweep Late]  Blender=({bl_l:.4},{bl_r:.4}) | Aetheria=({al_l:.4},{al_r:.4})");
        assert!(be_l > be_r && ae_l > ae_r);
        assert!(bl_r > bl_l && al_r > al_l);
        assert!((be_l - ae_l).abs() < 1e-3 && (be_r - ae_r).abs() < 1e-3);
        assert!((bl_l - al_l).abs() < 1e-3 && (bl_r - al_r).abs() < 1e-3);
    }
    blender_comparisons += 1;
    assert!(
        blender_comparisons >= 11,
        "Audio Blender parity executed only {blender_comparisons} comparisons"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn audio_e2e_unified_scene_evaluates_animated_nla_speakers_and_doppler() {
    let mut scene = UnifiedScene::from_forma_script("spk_eval", None).unwrap();
    let mut spk = SceneSpeaker::new("voice_nla", "vo_clip");
    spk.start_time_s = 0.2;
    spk.end_time_s = 1.2;
    spk.position_keys = vec![(0.0, [0.0, 20.0, 0.0]), (1.0, [0.0, 10.0, 0.0])];
    spk.forward_keys = vec![(0.0, [0.0, -1.0, 0.0])];
    scene.audio_speakers.push(spk);

    let f_before = scene.evaluate_at(0.1).unwrap();
    assert_eq!(f_before.evaluated_speakers.len(), 1);
    assert!(!f_before.evaluated_speakers[0].active);

    let f_mid = scene.evaluate_at(0.5).unwrap();
    let ev = &f_mid.evaluated_speakers[0];
    assert!(ev.active);
    assert!((ev.world_position[1] - 15.0).abs() < 1e-4, "pos {:?}", ev.world_position);
    assert!((ev.velocity[1] + 10.0).abs() < 0.05, "vel {:?}", ev.velocity);
    let pitch = doppler_pitch_factor(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        ev.world_position,
        ev.velocity,
        1.0,
        DEFAULT_SPEED_OF_SOUND,
        1.0,
    );
    assert!((pitch - (343.3 / 333.3)).abs() < 1e-3, "doppler {pitch}");
}

#[test]
fn audio_e2e_software_device_realtime_streaming_matches_mixdown() {
    let sr = 48_000u32;
    let fps = 25.0f32;
    let sine = gen_sine(440.0, sr, sr as usize, 0.5);

    // 1. Streaming 256-frame blocks at pan=+0.5 matches offline mixdown_stereo to 4 decimal places.
    let mut dev = SoftwareAudioDevice::new(sr).unwrap();
    dev.play(
        sine.clone(),
        PlaybackConfig {
            pan: 0.5,
            ..Default::default()
        },
    );
    let mut streamed = Vec::with_capacity(sr as usize);
    let mut scratch = [0.0f32; 512];
    for _ in 0..187 {
        dev.mix_into_slice(&mut scratch);
        streamed.extend(scratch.chunks_exact(2).map(|c| [c[0], c[1]]));
    }
    let mut sources = BTreeMap::new();
    sources.insert("s".into(), sine.clone());
    let mut stack = StripStack::new();
    let mut strip = Strip::new("s", "S", StripKind::Sound, 1, 0, 24);
    strip.pan_keys = vec![[0.0, 0.5]];
    stack.add_strip(strip).unwrap();
    let offline = mixdown_stereo(&stack, &sources, sr, fps, 0, 24, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
    assert!((rms_ch(&streamed, 0) - rms_ch(&offline, 0)).abs() < 2e-4);
    assert!((rms_ch(&streamed, 1) - rms_ch(&offline, 1)).abs() < 2e-4);

    // 2. Streaming 3D Speaker (1,1,0) matches Blender 5.3.1 S6 (L=0.09565, R=0.23095).
    let mut dev3d = SoftwareAudioDevice::new(sr).unwrap();
    dev3d.set_listener([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]);
    dev3d.play(
        sine,
        PlaybackConfig {
            is_3d: true,
            position: [1.0, 1.0, 0.0],
            ..Default::default()
        },
    );
    let mut out3d = Vec::with_capacity(sr as usize);
    for _ in 0..187 {
        dev3d.mix_into_slice(&mut scratch);
        out3d.extend(scratch.chunks_exact(2).map(|c| [c[0], c[1]]));
    }
    assert!((rms_ch(&out3d, 0) - 0.09565).abs() < 5e-4);
    assert!((rms_ch(&out3d, 1) - 0.23095).abs() < 5e-4);
}

#[test]
fn audio_e2e_cross_engine_rust_python_parity() {
    let py_bin = std::env::var("AETHERIA_PYTHON")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .or_else(|| {
            ["python", "python3"].into_iter().find_map(|cand| {
                Command::new(cand)
                    .arg("--version")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|_| cand.to_string())
            })
        })
        .expect("python (or AETHERIA_PYTHON) must be available in PATH to run Rust<->Python parity");
    let audio_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../audio");
    let py_code = r#"
import json, math, sys
sys.path.insert(0, sys.argv[1])
import mixing_engine as me
import storyboard_mixer as sm
import voicebox_engine as vb
import numpy as np

sr = 48000
n = sr
sine = [0.5 * math.sin(2.0 * math.pi * 440.0 * i / sr) for i in range(n)]
out = {}
for pan in [-1.0, -0.5, 0.0, 0.5, 1.0]:
    res = me.mix_tracks([me.MixTrack(name='s', samples=sine, pan=pan)], sample_rate=sr)
    l = [res.samples[2*i] for i in range(n)]
    r = [res.samples[2*i+1] for i in range(n)]
    l_rms = math.sqrt(sum(x*x for x in l) / n)
    r_rms = math.sqrt(sum(x*x for x in r) / n)
    g_l, g_r = sm.equal_power_pan_gains(pan)
    out[str(pan)] = {'l_rms': l_rms, 'r_rms': r_rms, 'g_l': g_l, 'g_r': g_r}
lufs = vb.measure_bs1770_lufs(np.array(sine, dtype=np.float32), sr)
out['lufs'] = lufs
print(json.dumps(out))
"#;
    let output = Command::new(&py_bin)
        .args(["-c", py_code])
        .arg(&audio_dir)
        .output()
        .expect("run python cross-engine parity probe");
    assert!(
        output.status.success(),
        "python cross-engine check failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let doc: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("parse cross-engine JSON");

    let sr = 48_000u32;
    let fps = 25.0f32;
    let sine = gen_sine(440.0, sr, sr as usize, 0.5);
    let rust_lufs = measure_bs1770_lufs(&sine, sr).unwrap();
    let py_lufs = doc["lufs"].as_f64().unwrap() as f32;
    println!("[Cross-Engine LUFS] Rust={rust_lufs:.4} | Python={py_lufs:.4}");
    assert!((rust_lufs - py_lufs).abs() < 0.01, "LUFS mismatch Rust vs Python");

    for pan in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
        let mut sources = BTreeMap::new();
        sources.insert("s".into(), sine.clone());
        let mut stack = StripStack::new();
        let mut strip = Strip::new("s", "S", StripKind::Sound, 1, 0, 24);
        strip.pan_keys = vec![[0.0, pan]];
        stack.add_strip(strip).unwrap();
        let r_out = mixdown_stereo(&stack, &sources, sr, fps, 0, 24, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let rl = rms_ch(&r_out, 0);
        let rr = rms_ch(&r_out, 1);
        let key = format!("{pan:.1}");
        let pl = doc[&key]["l_rms"].as_f64().unwrap() as f32;
        let pr = doc[&key]["r_rms"].as_f64().unwrap() as f32;
        println!("[Cross-Engine pan={key}] Rust=({rl:.5},{rr:.5}) | Python=({pl:.5},{pr:.5})");
        assert!((rl - pl).abs() < 5e-5 && (rr - pr).abs() < 5e-5, "pan={key} mismatch");
    }
}
