#!/usr/bin/env python3
"""
LLM-Guided Motion Capture Marker Tracker (Prompted Point Tracking)
==================================================================
Workflow:
  1. Export normalized-grid frame(s) (`--grid-sheet`) so an LLM Vision model can
     place 13 anatomical markers on Frame 0 (plus optional re-anchor frames).
  2. Track those markers across the full video clip (`--anchors` -> `--out`)
     using bidirectional pyramidal Lucas-Kanade optical flow with 5-point
     constellation median voting, forward-backward error checking, and
     confidence-weighted forward/backward fusion between anchors.
  3. Output `markers.json` (ready for `aetheria-rig` `marker_solver.rs`) and
     an optional red-dot skeleton overlay video/contact-sheet for visual QA.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import cv2
import numpy as np

MARKER_NAMES: List[str] = [
    "head",
    "chest",
    "pelvis",
    "shoulderL",
    "elbowL",
    "handL",
    "shoulderR",
    "elbowR",
    "handR",
    "kneeL",
    "footL",
    "kneeR",
    "footR",
]

SKELETON_EDGES: List[Tuple[str, str]] = [
    ("head", "chest"),
    ("chest", "pelvis"),
    ("chest", "shoulderL"),
    ("shoulderL", "elbowL"),
    ("elbowL", "handL"),
    ("chest", "shoulderR"),
    ("shoulderR", "elbowR"),
    ("elbowR", "handR"),
    ("pelvis", "kneeL"),
    ("kneeL", "footL"),
    ("pelvis", "kneeR"),
    ("kneeR", "footR"),
]

# 5-point micro-constellation offsets in pixels around each marker center
PATCH_OFFSETS = np.array(
    [
        [0.0, 0.0],
        [-4.0, 0.0],
        [4.0, 0.0],
        [0.0, -4.0],
        [0.0, 4.0],
    ],
    dtype=np.float32,
)

LK_PARAMS = dict(
    winSize=(25, 25),
    maxLevel=4,
    criteria=(cv2.TERM_CRITERIA_EPS | cv2.TERM_CRITERIA_COUNT, 30, 0.01),
)


def load_video_clip(
    video_path: str,
    start_sec: float,
    duration_sec: float,
    max_width: int = 540,
) -> Tuple[List[np.ndarray], List[np.ndarray], float, int, int]:
    """Loads RGB frames and grayscale frames for [start_sec, start_sec + duration_sec]."""
    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        raise RuntimeError(f"Failed to open video: {video_path}")

    fps = float(cap.get(cv2.CAP_PROP_FPS) or 30.0)
    if fps < 1.0 or fps > 120.0:
        fps = 30.0

    start_frame = max(0, int(round(start_sec * fps)))
    target_frames = max(2, int(round(duration_sec * fps))) if duration_sec > 0 else 10**9

    if start_frame > 0:
        cap.set(cv2.CAP_PROP_POS_FRAMES, start_frame)

    bgr_frames: List[np.ndarray] = []
    gray_frames: List[np.ndarray] = []
    out_w, out_h = 0, 0

    while len(bgr_frames) < target_frames:
        ok, frame = cap.read()
        if not ok:
            break
        h, w = frame.shape[:2]
        if w > max_width:
            scale = max_width / float(w)
            new_w = int(round(w * scale))
            new_h = int(round(h * scale))
            frame = cv2.resize(frame, (new_w, new_h), interpolation=cv2.INTER_AREA)
        out_h, out_w = frame.shape[:2]
        bgr_frames.append(frame)
        gray_frames.append(cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY))

    cap.release()
    if len(bgr_frames) < 2:
        raise RuntimeError(f"Video clip too short ({len(bgr_frames)} frames) at start={start_sec}s")
    return bgr_frames, gray_frames, fps, out_w, out_h


def draw_coordinate_grid(frame: np.ndarray, label: str) -> np.ndarray:
    """Draws a crisp 0.0..1.0 normalized coordinate grid for LLM marker placement."""
    img = frame.copy()
    h, w = img.shape[:2]

    for i in range(1, 10):
        frac = i / 10.0
        x = int(round(frac * w))
        y = int(round(frac * h))
        color = (0, 220, 255) if i == 5 else (180, 180, 180)
        thick = 2 if i == 5 else 1
        cv2.line(img, (x, 0), (x, h), color, thick, cv2.LINE_AA)
        cv2.line(img, (0, y), (w, y), color, thick, cv2.LINE_AA)
        cv2.putText(img, f"{frac:.1f}", (x + 2, 18), cv2.FONT_HERSHEY_SIMPLEX, 0.45, (0, 0, 0), 3, cv2.LINE_AA)
        cv2.putText(img, f"{frac:.1f}", (x + 2, 18), cv2.FONT_HERSHEY_SIMPLEX, 0.45, (255, 255, 0), 1, cv2.LINE_AA)
        cv2.putText(img, f"{frac:.1f}", (4, y - 3), cv2.FONT_HERSHEY_SIMPLEX, 0.45, (0, 0, 0), 3, cv2.LINE_AA)
        cv2.putText(img, f"{frac:.1f}", (4, y - 3), cv2.FONT_HERSHEY_SIMPLEX, 0.45, (255, 255, 0), 1, cv2.LINE_AA)

    cv2.rectangle(img, (0, h - 28), (w, h), (18, 22, 28), -1)
    cv2.putText(img, label, (10, h - 9), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (255, 255, 255), 1, cv2.LINE_AA)
    return img


def export_grid_sheet(
    bgr_frames: List[np.ndarray],
    fps: float,
    out_path: str,
    num_samples: int = 6,
) -> None:
    """Exports a 3x2 (or single) normalized-grid sheet for LLM marker placement."""
    n = len(bgr_frames)
    num_samples = max(1, min(num_samples, n))
    indices = [int(round(i * (n - 1) / max(1, num_samples - 1))) for i in range(num_samples)]
    tiles = [draw_coordinate_grid(bgr_frames[idx], f"t={idx / fps:.2f}s (f={idx})") for idx in indices]

    if num_samples == 1:
        sheet = tiles[0]
    else:
        cols = 3 if num_samples >= 3 else num_samples
        rows = math.ceil(num_samples / cols)
        h, w = tiles[0].shape[:2]
        blank = np.zeros((h, w, 3), dtype=np.uint8)
        row_imgs = []
        for r in range(rows):
            row_tiles = tiles[r * cols : (r + 1) * cols]
            while len(row_tiles) < cols:
                row_tiles.append(blank)
            row_imgs.append(np.hstack(row_tiles))
        sheet = np.vstack(row_imgs)

    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    cv2.imwrite(out_path, sheet)


def step_constellation(
    prev_gray: np.ndarray,
    next_gray: np.ndarray,
    centers: np.ndarray,
) -> Tuple[np.ndarray, np.ndarray]:
    """
    Tracks M markers from prev_gray -> next_gray using a 5-point constellation
    per marker + forward-backward consistency check.
    Returns (next_centers [M, 2], step_confidence [M]).
    """
    m = centers.shape[0]
    k = PATCH_OFFSETS.shape[0]
    h, w = next_gray.shape[:2]

    pts0 = (centers[:, None, :] + PATCH_OFFSETS[None, :, :]).reshape(-1, 1, 2).astype(np.float32)
    pts0[:, 0, 0] = np.clip(pts0[:, 0, 0], 1.0, w - 2.0)
    pts0[:, 0, 1] = np.clip(pts0[:, 0, 1], 1.0, h - 2.0)

    pts1, st_fwd, _ = cv2.calcOpticalFlowPyrLK(prev_gray, next_gray, pts0, None, **LK_PARAMS)
    pts0_back, st_bwd, _ = cv2.calcOpticalFlowPyrLK(next_gray, prev_gray, pts1, None, **LK_PARAMS)

    fb_err = np.linalg.norm(pts0[:, 0, :] - pts0_back[:, 0, :], axis=1).reshape(m, k)
    valid = ((st_fwd.reshape(m, k) == 1) & (st_bwd.reshape(m, k) == 1))
    deltas = (pts1[:, 0, :] - pts0[:, 0, :]).reshape(m, k, 2)

    next_centers = centers.copy()
    confs = np.zeros(m, dtype=np.float32)

    for i in range(m):
        good = valid[i] & (fb_err[i] < 4.5)
        if np.any(good):
            dx = float(np.median(deltas[i, good, 0]))
            dy = float(np.median(deltas[i, good, 1]))
            # Reject single-frame teleportation (> 12% of frame diagonal)
            max_step = 0.12 * math.hypot(w, h)
            step_len = math.hypot(dx, dy)
            if step_len > max_step:
                scale = max_step / step_len
                dx *= scale
                dy *= scale
            next_centers[i, 0] = float(np.clip(centers[i, 0] + dx, 1.0, w - 2.0))
            next_centers[i, 1] = float(np.clip(centers[i, 1] + dy, 1.0, h - 2.0))
            med_err = float(np.median(fb_err[i, good]))
            inlier_ratio = float(np.sum(good)) / float(k)
            confs[i] = float(np.clip(inlier_ratio * math.exp(-med_err * 0.35), 0.05, 1.0))
        else:
            confs[i] = 0.05

    return next_centers, confs


def track_direction(
    gray_frames: List[np.ndarray],
    start_idx: int,
    end_idx: int,
    init_centers: np.ndarray,
) -> Tuple[Dict[int, np.ndarray], Dict[int, np.ndarray]]:
    """Tracks markers linearly from start_idx to end_idx (inclusive)."""
    step = 1 if end_idx >= start_idx else -1
    m = init_centers.shape[0]
    pos_map: Dict[int, np.ndarray] = {start_idx: init_centers.copy()}
    conf_map: Dict[int, np.ndarray] = {start_idx: np.ones(m, dtype=np.float32)}

    curr_pos = init_centers.copy()
    cum_conf = np.ones(m, dtype=np.float32)

    idx = start_idx
    while idx != end_idx:
        nxt = idx + step
        curr_pos, step_conf = step_constellation(gray_frames[idx], gray_frames[nxt], curr_pos)
        # Gentle confidence decay with distance from anchor + drop on high FB error
        cum_conf = np.clip(cum_conf * (0.985 + 0.015 * step_conf) * (0.55 + 0.45 * step_conf), 0.05, 1.0)
        pos_map[nxt] = curr_pos.copy()
        conf_map[nxt] = cum_conf.copy()
        idx = nxt

    return pos_map, conf_map


def smooth_trajectories(pos_arr: np.ndarray, anchor_indices: List[int], sigma: float = 1.1) -> np.ndarray:
    """Applies gentle Gaussian temporal smoothing while pinning anchor frames."""
    n, m, _ = pos_arr.shape
    if n < 5 or sigma <= 0.05:
        return pos_arr

    radius = max(1, int(round(sigma * 2.5)))
    offsets = np.arange(-radius, radius + 1, dtype=np.float32)
    weights = np.exp(-0.5 * (offsets / sigma) ** 2)
    weights /= np.sum(weights)

    out = pos_arr.copy()
    anchor_set = set(anchor_indices)
    for t in range(n):
        if t in anchor_set:
            continue
        acc = np.zeros((m, 2), dtype=np.float32)
        for k, off in enumerate(offsets):
            idx = int(np.clip(t + int(off), 0, n - 1))
            acc += weights[k] * pos_arr[idx]
        out[t] = acc
    return out


def track_markers_from_anchors(
    gray_frames: List[np.ndarray],
    fps: float,
    w: int,
    h: int,
    anchors_raw: List[dict],
) -> Tuple[np.ndarray, np.ndarray, List[int]]:
    """
    Runs bidirectional optical flow between all LLM anchors and fuses them
    by distance-and-confidence weighting.
    Returns (positions_px [N, M, 2], confidences [N, M], anchor_frame_indices).
    """
    n = len(gray_frames)
    m = len(MARKER_NAMES)

    # Parse and sort anchors by frame index
    anchors: List[Tuple[int, np.ndarray]] = []
    for a in anchors_raw:
        if "frame" in a:
            fidx = int(np.clip(int(a["frame"]), 0, n - 1))
        else:
            fidx = int(np.clip(int(round(float(a.get("t", 0.0)) * fps)), 0, n - 1))
        pts = np.zeros((m, 2), dtype=np.float32)
        mk = a["markers"]
        for i, name in enumerate(MARKER_NAMES):
            if name not in mk:
                raise ValueError(f"Anchor at frame {fidx} missing marker '{name}'")
            nx, ny = float(mk[name][0]), float(mk[name][1])
            pts[i, 0] = nx * w
            pts[i, 1] = ny * h
        anchors.append((fidx, pts))

    anchors.sort(key=lambda x: x[0])
    # Deduplicate same frame index (keep last)
    dedup: List[Tuple[int, np.ndarray]] = []
    for fidx, pts in anchors:
        if dedup and dedup[-1][0] == fidx:
            dedup[-1] = (fidx, pts)
        else:
            dedup.append((fidx, pts))
    anchors = dedup

    pos_out = np.zeros((n, m, 2), dtype=np.float32)
    conf_out = np.zeros((n, m), dtype=np.float32)

    # 1. Before first anchor (track backward)
    first_idx, first_pts = anchors[0]
    if first_idx > 0:
        b_pos, b_conf = track_direction(gray_frames, first_idx, 0, first_pts)
        for t in range(0, first_idx + 1):
            pos_out[t] = b_pos[t]
            conf_out[t] = b_conf[t]
    else:
        pos_out[0] = first_pts
        conf_out[0] = 1.0

    # 2. Between consecutive anchors (bidirectional confidence-weighted fusion!)
    for k in range(len(anchors) - 1):
        idx0, pts0 = anchors[k]
        idx1, pts1 = anchors[k + 1]
        fwd_pos, fwd_conf = track_direction(gray_frames, idx0, idx1, pts0)
        bwd_pos, bwd_conf = track_direction(gray_frames, idx1, idx0, pts1)
        span = max(1, idx1 - idx0)
        for t in range(idx0, idx1 + 1):
            u = float(t - idx0) / float(span)
            # Smoothstep time prior so anchor endpoints are hit with exact 1.0 weight
            w_bwd_t = u * u * (3.0 - 2.0 * u)
            w_fwd_t = 1.0 - w_bwd_t
            wf = w_fwd_t * (fwd_conf[t] + 0.05)
            wb = w_bwd_t * (bwd_conf[t] + 0.05)
            denom = np.maximum(wf + wb, 1e-5)
            pos_out[t] = (fwd_pos[t] * wf[:, None] + bwd_pos[t] * wb[:, None]) / denom[:, None]
            conf_out[t] = np.maximum(fwd_conf[t] * w_fwd_t + bwd_conf[t] * w_bwd_t, 0.05)

    # 3. After last anchor (track forward)
    last_idx, last_pts = anchors[-1]
    if last_idx < n - 1:
        f_pos, f_conf = track_direction(gray_frames, last_idx, n - 1, last_pts)
        for t in range(last_idx, n):
            pos_out[t] = f_pos[t]
            conf_out[t] = f_conf[t]

    anchor_indices = [idx for idx, _ in anchors]
    pos_out = smooth_trajectories(pos_out, anchor_indices, sigma=1.1)
    return pos_out, conf_out, anchor_indices


def draw_marker_overlay(
    frame: np.ndarray,
    pts_px: np.ndarray,
    confs: np.ndarray,
    label: str,
) -> np.ndarray:
    """Draws the white stickman skeleton + red motion capture markers over a frame."""
    img = frame.copy()
    name_to_idx = {name: i for i, name in enumerate(MARKER_NAMES)}

    # Draw white skeleton bones first
    for a, b in SKELETON_EDGES:
        ia, ib = name_to_idx[a], name_to_idx[b]
        pa = (int(round(pts_px[ia, 0])), int(round(pts_px[ia, 1])))
        pb = (int(round(pts_px[ib, 0])), int(round(pts_px[ib, 1])))
        cv2.line(img, pa, pb, (255, 255, 255), 3, cv2.LINE_AA)

    # Draw red mocap dots (yellow ring if low confidence)
    for i, name in enumerate(MARKER_NAMES):
        p = (int(round(pts_px[i, 0])), int(round(pts_px[i, 1])))
        c = float(confs[i])
        ring_col = (255, 255, 255) if c >= 0.45 else (0, 220, 255)
        cv2.circle(img, p, 7, ring_col, -1, cv2.LINE_AA)
        cv2.circle(img, p, 5, (0, 0, 255), -1, cv2.LINE_AA)

    h, w = img.shape[:2]
    cv2.rectangle(img, (0, h - 26), (w, h), (18, 22, 28), -1)
    cv2.putText(img, label, (8, h - 8), cv2.FONT_HERSHEY_SIMPLEX, 0.50, (255, 255, 255), 1, cv2.LINE_AA)
    return img


def export_overlay_outputs(
    bgr_frames: List[np.ndarray],
    pos_px: np.ndarray,
    confs: np.ndarray,
    fps: float,
    preview_sheet: Optional[str],
    preview_video: Optional[str],
) -> None:
    n = len(bgr_frames)
    if preview_sheet:
        num = min(6, n)
        indices = [int(round(i * (n - 1) / max(1, num - 1))) for i in range(num)]
        tiles = [
            draw_marker_overlay(
                bgr_frames[idx],
                pos_px[idx],
                confs[idx],
                f"t={idx / fps:.2f}s conf={float(np.min(confs[idx])):.2f}",
            )
            for idx in indices
        ]
        cols = 3 if num >= 3 else num
        rows = math.ceil(num / cols)
        h, w = tiles[0].shape[:2]
        blank = np.zeros((h, w, 3), dtype=np.uint8)
        row_imgs = []
        for r in range(rows):
            row_tiles = tiles[r * cols : (r + 1) * cols]
            while len(row_tiles) < cols:
                row_tiles.append(blank)
            row_imgs.append(np.hstack(row_tiles))
        os.makedirs(os.path.dirname(os.path.abspath(preview_sheet)), exist_ok=True)
        cv2.imwrite(preview_sheet, np.vstack(row_imgs))

    if preview_video:
        os.makedirs(os.path.dirname(os.path.abspath(preview_video)), exist_ok=True)
        h, w = bgr_frames[0].shape[:2]
        fourcc = cv2.VideoWriter_fourcc(*"mp4v")
        writer = cv2.VideoWriter(preview_video, fourcc, fps, (w, h))
        for idx in range(n):
            ov = draw_marker_overlay(
                bgr_frames[idx],
                pos_px[idx],
                confs[idx],
                f"t={idx / fps:.2f}s",
            )
            writer.write(ov)
        writer.release()


def main() -> int:
    ap = argparse.ArgumentParser(description="LLM-Guided Motion Capture Marker Tracker")
    ap.add_argument("--video", required=True, help="Path to source video (.mp4)")
    ap.add_argument("--start", type=float, default=0.0, help="Start time in seconds")
    ap.add_argument("--duration", type=float, default=6.0, help="Clip duration in seconds")
    ap.add_argument("--max-width", type=int, default=540, help="Internal tracking width")
    ap.add_argument("--grid-sheet", help="Export normalized coordinate grid sheet PNG for LLM placement")
    ap.add_argument("--grid-samples", type=int, default=6, help="Number of grid frames in sheet (1..6)")
    ap.add_argument("--anchors", help="Path to LLM anchor markers JSON")
    ap.add_argument("--out", help="Output tracked markers JSON path")
    ap.add_argument("--preview-sheet", help="Output 6-frame red-dot overlay contact sheet PNG")
    ap.add_argument("--preview-video", help="Output red-dot overlay preview MP4")
    args = ap.parse_args()

    bgr_frames, gray_frames, fps, w, h = load_video_clip(
        args.video, args.start, args.duration, max_width=args.max_width
    )

    if args.grid_sheet:
        export_grid_sheet(bgr_frames, fps, args.grid_sheet, num_samples=args.grid_samples)
        print(f"GRID_SHEET_OK: {args.grid_sheet} ({len(bgr_frames)} frames @ {fps:.2f}fps, {w}x{h})")

    if args.anchors:
        with open(args.anchors, "r", encoding="utf-8") as f:
            anchor_doc = json.load(f)
        anchors_raw = anchor_doc.get("anchors", [])
        if not anchors_raw:
            raise ValueError("anchors JSON must contain a non-empty 'anchors' array")

        pos_px, confs, anchor_indices = track_markers_from_anchors(gray_frames, fps, w, h, anchors_raw)
        export_overlay_outputs(bgr_frames, pos_px, confs, fps, args.preview_sheet, args.preview_video)

        frames_out = []
        low_conf_times = []
        for idx in range(len(bgr_frames)):
            t_sec = round(idx / fps, 4)
            mk_out = {}
            min_c = 1.0
            for i, name in enumerate(MARKER_NAMES):
                nx = round(float(pos_px[idx, i, 0] / w), 5)
                ny = round(float(pos_px[idx, i, 1] / h), 5)
                c = round(float(confs[idx, i]), 3)
                mk_out[name] = [nx, ny, c]
                if c < min_c:
                    min_c = c
            frames_out.append({"t": t_sec, "markers": mk_out})
            if min_c < 0.40:
                low_conf_times.append(t_sec)

        out_doc = {
            "version": 1,
            "fps": round(fps, 3),
            "width": w,
            "height": h,
            "duration": round((len(bgr_frames) - 1) / fps, 4),
            "markerNames": MARKER_NAMES,
            "anchorFrames": anchor_indices,
            "lowConfidenceTimes": low_conf_times[:24],
            "frames": frames_out,
        }

        if args.out:
            os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
            with open(args.out, "w", encoding="utf-8") as f:
                json.dump(out_doc, f, indent=2)
            print(
                f"MARKERS_OK: {args.out} ({len(frames_out)} frames, "
                f"anchors={anchor_indices}, low_conf={len(low_conf_times)})"
            )

    return 0


if __name__ == "__main__":
    sys.exit(main())
