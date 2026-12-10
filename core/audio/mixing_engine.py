"""Track-based mixing engine (`core/audio`, roadmap M42).

Generalizes the storyboard wav mixing into a reusable engine: scheduled mono/stereo
tracks with dB gain, equal-power pan law, mute/solo, per-track fade envelopes, and a
master soft limiter. Pure stdlib (math only) so it runs headless anywhere; output is
stereo interleaved float samples in [-1, 1] plus peak statistics for metering.
"""

from __future__ import annotations

import math
from dataclasses import dataclass, field
from typing import List, Sequence


def db_to_linear(gain_db: float) -> float:
    return 10.0 ** (gain_db / 20.0)


@dataclass
class MixTrack:
    name: str
    # Mono samples, or stereo interleaved pairs when `stereo` is True.
    samples: List[float]
    stereo: bool = False
    offset_samples: int = 0
    gain_db: float = 0.0
    pan: float = 0.0  # -1 (hard left) .. +1 (hard right), equal-power law
    mute: bool = False
    solo: bool = False
    fade_in_samples: int = 0
    fade_out_samples: int = 0


@dataclass
class MixResult:
    samples: List[float]  # stereo interleaved
    sample_rate: int
    peak: float
    limited: bool


def _track_frame_count(track: MixTrack) -> int:
    step = 2 if track.stereo else 1
    return len(track.samples) // step


def _envelope(track: MixTrack, frame: int, total_frames: int) -> float:
    env = 1.0
    if track.fade_in_samples > 0 and frame < track.fade_in_samples:
        env *= frame / max(1, track.fade_in_samples)
    if track.fade_out_samples > 0:
        remaining = total_frames - frame
        if remaining < track.fade_out_samples and remaining >= 0:
            env *= remaining / max(1, track.fade_out_samples)
    return max(0.0, min(1.0, env))


def mix_tracks(
    tracks: Sequence[MixTrack],
    sample_rate: int,
    master_gain_db: float = 0.0,
    limiter_threshold: float = 0.99,
) -> MixResult:
    """Mixes scheduled tracks into a stereo master with gains, pan, fades, and limiting."""
    if sample_rate <= 0:
        raise ValueError("sample_rate must be positive")
    if not (0.0 < limiter_threshold <= 1.0):
        raise ValueError("limiter_threshold must be in (0, 1]")
    any_solo = any(t.solo and not t.mute for t in tracks)
    audible = [
        t for t in tracks if not t.mute and (t.solo or not any_solo)
    ]
    total = 0
    for t in audible:
        total = max(total, t.offset_samples + _track_frame_count(t))
    if total <= 0:
        return MixResult(samples=[], sample_rate=sample_rate, peak=0.0, limited=False)

    master = db_to_linear(master_gain_db)
    left = [0.0] * total
    right = [0.0] * total
    for track in audible:
        frames = _track_frame_count(track)
        gain = db_to_linear(track.gain_db)
        pan = max(-1.0, min(1.0, track.pan))
        # Equal-power pan law.
        angle = (pan + 1.0) * math.pi / 4.0
        lgain = math.cos(angle)
        rgain = math.sin(angle)
        step = 2 if track.stereo else 1
        for i in range(frames):
            env = _envelope(track, i, frames)
            if env <= 0.0:
                continue
            out = track.offset_samples + i
            if track.stereo:
                ls = track.samples[i * 2] * gain * env
                rs = track.samples[i * 2 + 1] * gain * env
                left[out] += ls * master
                right[out] += rs * master
            else:
                s = track.samples[i] * gain * env * master
                left[out] += s * lgain
                right[out] += s * rgain

    samples: List[float] = []
    peak = 0.0
    limited = False
    for l, r in zip(left, right):
        for v in (l, r):
            if abs(v) > limiter_threshold:
                limited = True
                v = math.tanh(v) * limiter_threshold if abs(v) > 1.0 else math.copysign(limiter_threshold, v)
            peak = max(peak, abs(v))
            samples.append(v)
    return MixResult(samples=samples, sample_rate=sample_rate, peak=peak, limited=limited)


def peak_normalize(samples: List[float], target_peak: float = 0.99) -> List[float]:
    """Scales a buffer so its absolute peak lands on `target_peak` (no-op when silent)."""
    if not samples:
        return []
    peak = max(abs(v) for v in samples)
    if peak <= 1e-12:
        return list(samples)
    scale = target_peak / peak
    return [v * scale for v in samples]
