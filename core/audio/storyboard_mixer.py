import argparse
import json
import math
import os
import struct
import sys
import wave

SAMPLE_RATE = 48000
TARGET_LUFS = -16.0
PEAK_CEILING_LINEAR = math.pow(10.0, -1.0 / 20.0)  # -1.0 dBTP


def db_to_linear(gain_db):
    return math.pow(10.0, float(gain_db) / 20.0)


def equal_power_pan_gains(pan):
    """Equal-power stereo panning matching Blender/Audaspace ChannelMapperReader."""
    p = max(-1.0, min(1.0, float(pan)))
    ang = (p + 1.0) * math.pi / 4.0
    return math.cos(ang), math.sin(ang)


def read_wav_mono_or_stereo(wav_path):
    if not os.path.exists(wav_path):
        return [], SAMPLE_RATE
    with wave.open(wav_path, "rb") as wf:
        n_ch = wf.getnchannels()
        sr = wf.getframerate()
        n_f = wf.getnframes()
        sw = wf.getsampwidth()
        data = wf.readframes(n_f)
        if sw != 2:
            return [], sr
        raw = struct.unpack(f"<{n_f * n_ch}h", data)
        if n_ch == 1:
            samples = [(s / 32768.0, s / 32768.0) for s in raw]
        else:
            samples = [
                (raw[i * 2] / 32768.0, raw[i * 2 + 1] / 32768.0)
                for i in range(n_f)
            ]
        return samples, sr


def resolve_asset_path(public_dir, asset_path):
    if not asset_path:
        return ""
    if os.path.isabs(asset_path):
        return asset_path
    direct = os.path.join(public_dir, asset_path)
    if os.path.exists(direct):
        return direct
    return os.path.join(public_dir, os.path.basename(asset_path))


def mix_storyboard_to_wav(sb, public_dir, out_wav_path):
    clips = sb.get("clips")
    if clips is None and isinstance(sb.get("audioArrangement"), dict):
        clips = sb["audioArrangement"].get("clips")

    max_end = float(sb.get("totalDurationSec", 0.0))
    if isinstance(clips, list) and clips:
        for c in clips:
            max_end = max(max_end, float(c.get("endSec", 0.0)))
    if max_end <= 0.0:
        max_end = 30.0
    total_sec = max_end + 0.1
    num_samples = max(1, int(SAMPLE_RATE * total_sec))

    bus_dialogue_l = [0.0] * num_samples
    bus_dialogue_r = [0.0] * num_samples
    bus_music_l = [0.0] * num_samples
    bus_music_r = [0.0] * num_samples
    bus_ambient_l = [0.0] * num_samples
    bus_ambient_r = [0.0] * num_samples
    bus_sfx_l = [0.0] * num_samples
    bus_sfx_r = [0.0] * num_samples

    def select_bus(track_name):
        t = (track_name or "sfx").strip().lower()
        if t in ("dialogue", "vo", "voice"):
            return bus_dialogue_l, bus_dialogue_r, "dialogue"
        if t in ("music", "bgm"):
            return bus_music_l, bus_music_r, "music"
        if t in ("ambient", "ambience", "atmo"):
            return bus_ambient_l, bus_ambient_r, "ambient"
        return bus_sfx_l, bus_sfx_r, "sfx"

    def add_sfx(idx, l_val, r_val):
        if 0 <= idx < num_samples:
            bus_sfx_l[idx] += l_val
            bus_sfx_r[idx] += r_val

    def synth_bass_thud(start_sec, freq=105.0, duration=0.35, gain=0.55):
        start_idx = int(start_sec * SAMPLE_RATE)
        n_s = int(duration * SAMPLE_RATE)
        phase = 0.0
        for i in range(n_s):
            t = i / SAMPLE_RATE
            frac = t / duration
            f = freq * math.pow(28.0 / freq, frac)
            phase += 2.0 * math.pi * f / SAMPLE_RATE
            val = math.sin(phase) * gain * math.pow(0.001 / gain, frac)
            add_sfx(start_idx + i, val, val)

    missing_warnings = []
    missing_vo_errors = []

    def overlay_wav(
        target_l,
        target_r,
        wav_path,
        start_sec,
        end_sec=None,
        in_offset_sec=0.0,
        gain=1.0,
        pan=0.0,
        fade_in_sec=0.0,
        fade_out_sec=0.0,
        required_label=None,
    ):
        samples, sr = read_wav_mono_or_stereo(wav_path)
        if not samples:
            msg = f"Missing or empty WAV asset: {wav_path}"
            if required_label == "vo":
                missing_vo_errors.append(msg)
            elif wav_path not in missing_warnings:
                missing_warnings.append(msg)
            return
        start_idx = max(0, int(start_sec * SAMPLE_RATE))
        in_offset_src = max(0, int(float(in_offset_sec) * sr))
        if in_offset_src >= len(samples):
            return
        avail_src = len(samples) - in_offset_src
        ratio = SAMPLE_RATE / float(sr)
        out_len = int(avail_src * ratio)
        if end_sec is not None:
            clip_len = max(0, int((float(end_sec) - float(start_sec)) * SAMPLE_RATE))
            out_len = min(out_len, clip_len)
        if out_len <= 0:
            return

        fi_samples = max(0, int(float(fade_in_sec) * SAMPLE_RATE))
        fo_samples = max(0, int(float(fade_out_sec) * SAMPLE_RATE))
        l_pan, r_pan = equal_power_pan_gains(pan)

        max_src = len(samples) - 1
        for i in range(out_len):
            dest = start_idx + i
            if dest >= num_samples:
                break
            env = 1.0
            if fi_samples > 0 and i < fi_samples:
                env *= i / float(fi_samples)
            if fo_samples > 0 and i >= out_len - fo_samples:
                env *= max(0.0, (out_len - 1 - i) / float(fo_samples))
            pos = in_offset_src + (i / ratio)
            idx0 = min(max_src, int(pos))
            idx1 = min(max_src, idx0 + 1)
            frac = pos - int(pos)
            sl0, sr0 = samples[idx0]
            sl1, sr1 = samples[idx1]
            sl = sl0 + (sl1 - sl0) * frac
            sr_v = sr0 + (sr1 - sr0) * frac
            target_l[dest] += sl * gain * env * l_pan
            target_r[dest] += sr_v * gain * env * r_pan

    sfx_files = {
        "whoosh": os.path.join(public_dir, "sfx_whoosh.wav"),
        "pop": os.path.join(public_dir, "sfx_pop.wav"),
        "impact": os.path.join(public_dir, "sfx_impact.wav"),
        "chime": os.path.join(public_dir, "sfx_chime.wav"),
        "typewriter": os.path.join(public_dir, "sfx_typewriter.wav"),
    }

    if isinstance(clips, list) and clips:
        dl_ranges = []
        for clip in clips:
            track = clip.get("track", "sfx")
            tgt_l, tgt_r, norm_track = select_bus(track)
            s_sec = float(clip.get("startSec", 0.0))
            e_sec = float(clip.get("endSec", s_sec + 1.0))
            in_off = float(clip.get("inOffsetSec", 0.0))
            gain = db_to_linear(clip.get("gainDb", 0.0))
            fi = float(clip.get("fadeInSec", 0.01))
            fo = float(clip.get("fadeOutSec", 0.02))
            pan = float(clip.get("pan", 0.0))
            wav_path = resolve_asset_path(public_dir, clip.get("assetPath", ""))
            if norm_track == "dialogue" and not clip.get("allowDialogueOverlap", False):
                for prev_id, ps, pe in dl_ranges:
                    if s_sec < pe - 1e-4 and e_sec > ps + 1e-4:
                        missing_warnings.append(
                            f"Dialogue overlap between '{prev_id}' and '{clip.get('id', 'clip')}'"
                        )
                dl_ranges.append((clip.get("id", "clip"), s_sec, e_sec))
            overlay_wav(
                tgt_l,
                tgt_r,
                wav_path,
                s_sec,
                end_sec=e_sec,
                in_offset_sec=in_off,
                gain=gain,
                pan=pan,
                fade_in_sec=fi,
                fade_out_sec=fo,
                required_label="vo" if norm_track == "dialogue" and clip.get("required") else None,
            )

    for scene in sb.get("scenes", []):
        s_start = float(scene.get("startSec", 0.0))
        vo_file = scene.get("voFile", "")
        if vo_file:
            vo_path = resolve_asset_path(public_dir, vo_file)
            overlay_wav(
                bus_dialogue_l,
                bus_dialogue_r,
                vo_path,
                s_start + 0.12,
                gain=1.05,
                pan=0.0,
                required_label="vo",
            )

        overlay_wav(bus_sfx_l, bus_sfx_r, sfx_files["whoosh"], s_start, gain=0.78)
        synth_bass_thud(s_start + 0.02, freq=102.0, gain=0.58)

        for b_idx, beat in enumerate(scene.get("beats", [])):
            b_time = s_start + float(beat.get("startSec", 0.25))
            b_type = beat.get("type", "headline")
            pan = -0.25 if b_idx % 2 == 0 else 0.25
            if b_type in ("badge", "card"):
                overlay_wav(bus_sfx_l, bus_sfx_r, sfx_files["pop"], b_time, gain=1.05, pan=pan)
            elif b_type == "punch":
                overlay_wav(bus_sfx_l, bus_sfx_r, sfx_files["impact"], b_time, gain=1.0, pan=0.0)
            elif b_type in ("stat", "cta"):
                overlay_wav(bus_sfx_l, bus_sfx_r, sfx_files["chime"], b_time, gain=0.95, pan=0.0)
            elif b_type == "code":
                overlay_wav(
                    bus_sfx_l, bus_sfx_r, sfx_files["typewriter"], b_time, gain=0.88, pan=pan
                )
            else:
                overlay_wav(bus_sfx_l, bus_sfx_r, sfx_files["pop"], b_time, gain=0.82, pan=pan)

    duck_rules = sb.get("duckingRules") or (
        sb.get("audioArrangement", {}).get("duckingRules")
        if isinstance(sb.get("audioArrangement"), dict)
        else None
    )
    music_duck_db = -9.0
    ambient_duck_db = -5.5
    if isinstance(duck_rules, list):
        for r in duck_rules:
            tgt = str(r.get("targetTrack", "")).lower()
            if tgt in ("music", "bgm"):
                music_duck_db = float(r.get("duckDb", music_duck_db))
            elif tgt in ("ambient", "ambience"):
                ambient_duck_db = float(r.get("duckDb", ambient_duck_db))
    music_duck_min = max(0.05, min(1.0, db_to_linear(music_duck_db)))
    ambient_duck_min = max(0.1, min(1.0, db_to_linear(ambient_duck_db)))

    master_l = [0.0] * num_samples
    master_r = [0.0] * num_samples
    peak = 0.0001
    env_vo = 0.0
    attack_coeff = 1.0 - math.exp(-1.0 / (0.04 * SAMPLE_RATE))
    release_coeff = 1.0 - math.exp(-1.0 / (0.28 * SAMPLE_RATE))

    for i in range(num_samples):
        vo_inst = max(abs(bus_dialogue_l[i]), abs(bus_dialogue_r[i]))
        coeff = attack_coeff if vo_inst > env_vo else release_coeff
        env_vo += coeff * (vo_inst - env_vo)
        duck_factor = min(1.0, max(0.0, env_vo * 4.5))
        music_gain = 1.0 - (1.0 - music_duck_min) * duck_factor
        ambient_gain = 1.0 - (1.0 - ambient_duck_min) * duck_factor
        sfx_gain = 1.0 - 0.20 * duck_factor

        ml = (
            bus_dialogue_l[i]
            + bus_music_l[i] * music_gain
            + bus_ambient_l[i] * ambient_gain
            + bus_sfx_l[i] * sfx_gain
        )
        mr = (
            bus_dialogue_r[i]
            + bus_music_r[i] * music_gain
            + bus_ambient_r[i] * ambient_gain
            + bus_sfx_r[i] * sfx_gain
        )
        master_l[i] = ml
        master_r[i] = mr
        if abs(ml) > peak:
            peak = abs(ml)
        if abs(mr) > peak:
            peak = abs(mr)

    # BS.1770 K-weighted integrated loudness trim to -16 LUFS, capped by -1.0 dBTP true-peak ceiling.
    from voicebox_engine import measure_bs1770_lufs, measure_true_peak_4x
    import numpy as np
    stereo_np = np.column_stack([master_l, master_r]).astype(np.float32)
    measured_lufs = measure_bs1770_lufs(stereo_np, SAMPLE_RATE)
    if measured_lufs is not None and math.isfinite(measured_lufs):
        lufs_gain = min(4.0, math.pow(10.0, (TARGET_LUFS - measured_lufs) / 20.0))
    else:
        lufs_gain = 1.0
    norm = lufs_gain
    tp_scaled = measure_true_peak_4x(stereo_np * norm)
    if tp_scaled > PEAK_CEILING_LINEAR:
        norm *= PEAK_CEILING_LINEAR / tp_scaled
    out_shorts = []
    for i in range(num_samples):
        ls = int(max(-32768, min(32767, master_l[i] * norm * 32767.0)))
        rs = int(max(-32768, min(32767, master_r[i] * norm * 32767.0)))
        out_shorts.append(ls)
        out_shorts.append(rs)

    os.makedirs(os.path.dirname(os.path.abspath(out_wav_path)), exist_ok=True)
    with wave.open(out_wav_path, "wb") as wf:
        wf.setnchannels(2)
        wf.setsampwidth(2)
        wf.setframerate(SAMPLE_RATE)
        wf.writeframes(struct.pack(f"<{num_samples * 2}h", *out_shorts))

    final_lufs = measure_bs1770_lufs(stereo_np * norm, SAMPLE_RATE)
    final_tp = measure_true_peak_4x(stereo_np * norm)
    return {
        "success": len(missing_vo_errors) == 0,
        "outputPath": out_wav_path,
        "durationSec": total_sec,
        "peakLinear": min(final_tp, 1.0),
        "measuredLufs": round(final_lufs, 2) if final_lufs is not None else None,
        "truePeakDb": round(20.0 * math.log10(max(1e-9, final_tp)), 2),
        "errors": missing_vo_errors,
        "warnings": missing_warnings,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--resolved-json", required=True)
    parser.add_argument("--public-dir", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()

    with open(args.resolved_json, "r", encoding="utf-8") as f:
        sb = json.load(f)

    result = mix_storyboard_to_wav(sb, args.public_dir, args.out)
    if not result["success"]:
        for err in result["errors"]:
            print(err, file=sys.stderr)
        print(json.dumps(result))
        sys.exit(1)

    for w in result["warnings"]:
        print(f"[storyboard_mixer warning] {w}", file=sys.stderr)

    print(json.dumps(result))


if __name__ == "__main__":
    main()
