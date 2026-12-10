#!/usr/bin/env python3
"""M42/M43 verification: track mixing (gain/pan/mute/solo/fades/limiter) and
preview chunk rendering + waveform peaks. Pure stdlib, no audio hardware needed."""

import math
import pathlib
import sys
import unittest

THIS_DIR = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(THIS_DIR))

from mixing_engine import MixTrack, db_to_linear, mix_tracks, peak_normalize  # noqa: E402
from preview_engine import render_preview, waveform_peaks  # noqa: E402


class TestMixingEngine(unittest.TestCase):
    def test_hard_left_pan_silences_right(self):
        track = MixTrack(name="lead", samples=[0.5] * 4, pan=-1.0)
        result = mix_tracks([track], sample_rate=48000)
        self.assertEqual(len(result.samples), 8)
        for i in range(4):
            self.assertAlmostEqual(result.samples[i * 2], 0.5, places=6)
            self.assertAlmostEqual(result.samples[i * 2 + 1], 0.0, places=6)

    def test_center_pan_equal_power(self):
        track = MixTrack(name="c", samples=[1.0], pan=0.0)
        result = mix_tracks([track], sample_rate=48000)
        expected = math.cos(math.pi / 4.0)
        self.assertAlmostEqual(result.samples[0], expected, places=9)
        self.assertAlmostEqual(result.samples[1], expected, places=9)

    def test_mute_and_solo_selection(self):
        a = MixTrack(name="a", samples=[1.0] * 2)
        b = MixTrack(name="b", samples=[0.25] * 2, solo=True)
        result = mix_tracks([a, b], sample_rate=48000)
        # Solo isolates track b (center-panned by equal-power law).
        self.assertAlmostEqual(result.samples[0], 0.25 * math.cos(math.pi / 4.0), places=9)

        muted = MixTrack(name="m", samples=[1.0] * 2, mute=True)
        silent = mix_tracks([muted], sample_rate=48000)
        self.assertEqual(silent.samples, [])
        self.assertEqual(silent.peak, 0.0)

    def test_fades_and_offset_and_db_gain(self):
        track = MixTrack(
            name="fade", samples=[1.0] * 5, offset_samples=2,
            gain_db=0.0, fade_in_samples=2, fade_out_samples=2,
        )
        result = mix_tracks([track], sample_rate=48000)
        self.assertEqual(len(result.samples), (2 + 5) * 2)
        # First frame of the track has envelope 0 (fade-in start).
        self.assertAlmostEqual(result.samples[2 * 2], 0.0, places=9)
        # Middle frame full level (center pan).
        self.assertGreater(result.samples[4 * 2], 0.6)

        loud = MixTrack(name="loud", samples=[0.25], gain_db=20.0 * math.log10(2.0))
        gained = mix_tracks([loud], sample_rate=48000)
        self.assertAlmostEqual(gained.samples[0], 0.5 * math.cos(math.pi / 4.0), places=9)

    def test_limiter_bounds_peak_and_peak_normalize(self):
        hot = MixTrack(name="hot", samples=[5.0] * 3)
        result = mix_tracks([hot], sample_rate=48000, limiter_threshold=0.99)
        self.assertTrue(result.limited)
        self.assertLessEqual(result.peak, 0.99 + 1e-9)

        normalized = peak_normalize([0.1, -0.2], target_peak=1.0)
        self.assertAlmostEqual(max(abs(v) for v in normalized), 1.0)
        self.assertEqual(peak_normalize([]), [])
        self.assertRaises(ValueError, mix_tracks, [], 0)


class TestPreviewEngine(unittest.TestCase):
    def test_chunks_levels_and_waveform(self):
        track = MixTrack(name="tone", samples=[0.5] * 10000, pan=-1.0)
        preview = render_preview([track], sample_rate=48000, chunk_frames=4096, waveform_buckets=10)
        self.assertEqual(preview.total_frames, 10000)
        self.assertEqual(len(preview.chunks), 3)  # 4096 + 4096 + 1808
        self.assertEqual(preview.chunks[0].start_frame, 0)
        self.assertEqual(preview.chunks[2].start_frame, 8192)
        self.assertEqual(len(preview.chunks[2].samples), 1808 * 2)
        # Hard-left pan: left channel constant 0.5, right silent -> rms over interleaved.
        self.assertAlmostEqual(preview.chunks[0].peak, 0.5)
        self.assertAlmostEqual(preview.chunks[0].rms, 0.5 / math.sqrt(2.0), places=9)
        self.assertEqual(len(preview.waveform_peaks), 10)
        lo, hi = preview.waveform_peaks[0]
        self.assertAlmostEqual(lo, 0.25)
        self.assertAlmostEqual(hi, 0.25)

    def test_empty_preview_and_waveform_edges(self):
        preview = render_preview([], sample_rate=44100)
        self.assertEqual(preview.total_frames, 0)
        self.assertEqual(preview.chunks, [])
        self.assertEqual(preview.waveform_peaks, [])
        self.assertEqual(waveform_peaks([], 8), [])
        self.assertRaises(ValueError, waveform_peaks, [0.0, 0.0], 0)
        self.assertRaises(ValueError, render_preview, [], 44100, 0)


if __name__ == "__main__":
    unittest.main()
