"""Preview playback rendering (`core/audio`, roadmap M43) — headless preview of a
mix: renders the M42 mix timeline into sample chunks with per-chunk peak/RMS levels
(for UI meters) and a min/max waveform overview. No audio device is involved; a
frontend player consumes `PreviewChunk.samples` (stereo interleaved floats) in order.
"""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import List, Sequence, Tuple

from mixing_engine import MixTrack, mix_tracks


@dataclass
class PreviewChunk:
    start_frame: int
    # Stereo interleaved slice of the master mix for this chunk.
    samples: List[float]
    peak: float
    rms: float


@dataclass
class PreviewRender:
    sample_rate: int
    total_frames: int
    chunks: List[PreviewChunk]
    # (min, max) per waveform bucket over the mono downmix, for overview display.
    waveform_peaks: List[Tuple[float, float]]


def _chunk_stats(samples: List[float]) -> Tuple[float, float]:
    if not samples:
        return 0.0, 0.0
    peak = max(abs(v) for v in samples)
    rms = math.sqrt(sum(v * v for v in samples) / len(samples))
    return peak, rms


def waveform_peaks(samples: List[float], buckets: int) -> List[Tuple[float, float]]:
    """Min/max envelope of the stereo mix downmixed to mono, `buckets` equal slices."""
    if buckets <= 0:
        raise ValueError("waveform buckets must be positive")
    frames = len(samples) // 2
    if frames == 0:
        return []
    peaks: List[Tuple[float, float]] = []
    for b in range(buckets):
        start = (b * frames) // buckets
        end = ((b + 1) * frames) // buckets
        if end <= start:
            peaks.append((0.0, 0.0))
            continue
        lo = math.inf
        hi = -math.inf
        for f in range(start, end):
            mono = (samples[f * 2] + samples[f * 2 + 1]) * 0.5
            lo = min(lo, mono)
            hi = max(hi, mono)
        peaks.append((lo, hi))
    return peaks


def render_preview(
    tracks: Sequence[MixTrack],
    sample_rate: int,
    chunk_frames: int = 4096,
    master_gain_db: float = 0.0,
    limiter_threshold: float = 0.99,
    waveform_buckets: int = 128,
) -> PreviewRender:
    """Renders the full mix (M42 engine) and slices it into metered preview chunks."""
    if chunk_frames <= 0:
        raise ValueError("chunk_frames must be positive")
    mix = mix_tracks(
        tracks,
        sample_rate=sample_rate,
        master_gain_db=master_gain_db,
        limiter_threshold=limiter_threshold,
    )
    total_frames = len(mix.samples) // 2
    chunks: List[PreviewChunk] = []
    for start in range(0, total_frames, chunk_frames):
        segment = mix.samples[start * 2 : (start + chunk_frames) * 2]
        peak, rms = _chunk_stats(segment)
        chunks.append(
            PreviewChunk(start_frame=start, samples=segment, peak=peak, rms=rms)
        )
    return PreviewRender(
        sample_rate=sample_rate,
        total_frames=total_frames,
        chunks=chunks,
        waveform_peaks=waveform_peaks(mix.samples, waveform_buckets),
    )
