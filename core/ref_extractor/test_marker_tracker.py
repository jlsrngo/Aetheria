import json
import math
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import marker_tracker as mt  # noqa: E402


def _make_synthetic_clip(num_frames: int = 16, w: int = 160, h: int = 160):
    """Synthesizes a textured textured-background + moving high-contrast torso/hand subject."""
    rng = np.random.default_rng(42)
    bg = rng.integers(30, 80, size=(h, w, 3), dtype=np.uint8)
    bg = cv2.GaussianBlur(bg, (3, 3), 0)

    # Fixed initial joint coords in normalized [0..1]
    base_rel = {
        "head": (0.50, 0.22),
        "chest": (0.50, 0.38),
        "pelvis": (0.50, 0.56),
        "shoulderL": (0.40, 0.38),
        "elbowL": (0.34, 0.50),
        "handL": (0.30, 0.62),
        "shoulderR": (0.60, 0.38),
        "elbowR": (0.68, 0.44),
        "handR": (0.74, 0.32),
        "kneeL": (0.44, 0.72),
        "footL": (0.44, 0.88),
        "kneeR": (0.56, 0.72),
        "footR": (0.56, 0.88),
    }

    bgr_frames = []
    gray_frames = []
    gt_hand_r = []
    for f in range(num_frames):
        frame = bg.copy()
        dx_norm = 0.06 * math.sin(2.0 * math.pi * f / max(1, num_frames - 1))
        pts = {}
        for name, (nx, ny) in base_rel.items():
            off = dx_norm * 1.4 if name in ("handR", "elbowR") else dx_norm * 0.4
            px = int(round((nx + off) * w))
            py = int(round(ny * h))
            pts[name] = (px, py)
        gt_hand_r.append(pts["handR"])
        for a, b in mt.SKELETON_EDGES:
            cv2.line(frame, pts[a], pts[b], (235, 225, 210), 6, cv2.LINE_AA)
        for name, p in pts.items():
            cv2.circle(frame, p, 5, (240, 180, 90), -1, cv2.LINE_AA)
            cv2.circle(frame, p, 2, (40, 40, 220), -1, cv2.LINE_AA)
        bgr_frames.append(frame)
        gray_frames.append(cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY))

    anchor_f0 = {k: [v[0], v[1]] for k, v in base_rel.items()}
    return bgr_frames, gray_frames, w, h, anchor_f0, gt_hand_r


class MarkerTrackerHybridTests(unittest.TestCase):
    def test_hybrid_lk_dis_tracks_moving_hand_and_flags_low_confidence_segments(self):
        bgr, gray, w, h, anchor0, gt_hand_r = _make_synthetic_clip()
        pos_px, confs, anchor_idx = mt.track_markers_from_anchors(
            gray,
            fps=24.0,
            w=w,
            h=h,
            anchors_raw=[{"frame": 0, "markers": anchor0}],
        )
        self.assertEqual(anchor_idx, [0])
        self.assertEqual(pos_px.shape, (len(bgr), len(mt.MARKER_NAMES), 2))
        hand_r_i = mt.MARKER_NAMES.index("handR")
        errs = [
            math.hypot(float(pos_px[f, hand_r_i, 0]) - gt_hand_r[f][0], float(pos_px[f, hand_r_i, 1]) - gt_hand_r[f][1])
            for f in range(len(bgr))
        ]
        self.assertLess(max(errs), 8.0, f"Hybrid tracker drifted too far: max_err={max(errs):.2f}px")

        # Occlusion / zeroed frames must trigger structured reanchorSuggestions
        fake_confs = confs.copy()
        fake_confs[5:9, hand_r_i] = 0.18
        segs = mt.extract_reanchor_segments(fake_confs, fps=24.0, threshold=0.42)
        self.assertTrue(len(segs) >= 1)
        self.assertEqual(segs[0]["startFrame"], 5)
        self.assertEqual(segs[0]["endFrame"], 8)
        self.assertIn("handR", segs[0]["worstMarkers"])

    def test_cli_roundtrip_emits_hybrid_metadata(self):
        bgr, _, w, h, anchor0, _ = _make_synthetic_clip(num_frames=10)
        with tempfile.TemporaryDirectory() as tmp:
            tdir = Path(tmp)
            vid_p = tdir / "clip.mp4"
            anc_p = tdir / "anchors.json"
            out_p = tdir / "markers.json"

            writer = cv2.VideoWriter(str(vid_p), cv2.VideoWriter_fourcc(*"mp4v"), 24.0, (w, h))
            for fr in bgr:
                writer.write(fr)
            writer.release()

            anc_p.write_text(json.dumps({"anchors": [{"frame": 0, "markers": anchor0}]}), encoding="utf-8")
            proc = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).resolve().parent / "marker_tracker.py"),
                    "--video",
                    str(vid_p),
                    "--anchors",
                    str(anc_p),
                    "--out",
                    str(out_p),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr + proc.stdout)
            doc = json.loads(out_p.read_text(encoding="utf-8"))
            self.assertEqual(doc["trackerMode"], "hybrid_lk_dis_v2")
            self.assertIn("reanchorSuggestions", doc)
            self.assertEqual(len(doc["frames"]), 10)


if __name__ == "__main__":
    unittest.main()
