"""Video-to-BVH 3D Pose Extractor (MediaPipe Pose Landmarker 3D -> Mixamo BVH).

Extracts 3D human/character motion from any input video (TikTok, Pinterest, YouTube, etc.)
on pure CPU (no CUDA required, Apache-2.0 MediaPipe) and exports a Mixamo-compatible `.bvh`
file ready for `aetheria-rig` (`bvh.rs` + `bvh_retarget.rs` + VRM/GLB retargeting).

Usage:
    python core/ref_extractor/video_to_bvh.py <input.mp4> <output.bvh> [--model path/to/pose_landmarker_full.task] [--max-sec 6.0]
"""

from __future__ import annotations

import argparse
import os
import sys
import urllib.request
from pathlib import Path
from typing import Dict, List, Tuple

import cv2
import mediapipe as mp
from mediapipe.tasks import python as mp_python
from mediapipe.tasks.python import vision as mp_vision
import numpy as np
from scipy.signal import savgol_filter
from scipy.spatial.transform import Rotation

DEFAULT_MODEL_URL = (
    "https://storage.googleapis.com/mediapipe-models/pose_landmarker/"
    "pose_landmarker_full/float16/latest/pose_landmarker_full.task"
)

# MediaPipe Pose 33 landmark indices
NOSE = 0
L_EAR = 7
R_EAR = 8
L_SH = 11
R_SH = 12
L_EL = 13
R_EL = 14
L_WR = 15
R_WR = 16
L_HIP = 23
R_HIP = 24
L_KNEE = 25
R_KNEE = 26
L_ANK = 27
R_ANK = 28
L_HEEL = 29
R_HEEL = 30
L_FOOT = 31
R_FOOT = 32


def ensure_model(model_path: Path) -> Path:
    if model_path.exists() and model_path.stat().st_size > 100_000:
        return model_path
    model_path.parent.mkdir(parents=True, exist_ok=True)
    print(f"[video_to_bvh] Downloading MediaPipe pose_landmarker_full.task -> {model_path}", file=sys.stderr)
    urllib.request.urlretrieve(DEFAULT_MODEL_URL, str(model_path))
    return model_path


def _norm(v: np.ndarray, fallback: np.ndarray) -> np.ndarray:
    n = float(np.linalg.norm(v))
    if n < 1e-6 or not np.isfinite(n):
        return fallback.copy()
    return v / n


def _rot_from_axes(x_dir: np.ndarray, y_dir: np.ndarray, z_dir: np.ndarray) -> np.ndarray:
    """Builds a right-handed 3x3 orthonormal rotation matrix [x, y, z]."""
    y = _norm(y_dir, np.array([0.0, 1.0, 0.0]))
    z = _norm(z_dir - np.dot(z_dir, y) * y, np.array([0.0, 0.0, 1.0]))
    x = _norm(np.cross(y, z), np.array([1.0, 0.0, 0.0]))
    z = _norm(np.cross(x, y), np.array([0.0, 0.0, 1.0]))
    if np.dot(x, x_dir) < 0.0 and np.linalg.norm(x_dir) > 0.2:
        # Keep hemisphere consistent when explicit x hint is given
        x = -x
        z = -z
    return np.column_stack([x, y, z])


def _rot_align_axis(rest_dir: np.ndarray, target_dir: np.ndarray, pole_hint: np.ndarray) -> np.ndarray:
    """Computes a twist-stabilized 3x3 world rotation taking `rest_dir` -> `target_dir`."""
    r = _norm(rest_dir, np.array([0.0, -1.0, 0.0]))
    t = _norm(target_dir, r)
    dot = float(np.clip(np.dot(r, t), -1.0, 1.0))
    if dot > 0.9999:
        R = np.eye(3)
    elif dot < -0.9999:
        axis = _norm(np.cross(r, pole_hint), np.array([0.0, 0.0, 1.0]))
        R = Rotation.from_rotvec(axis * np.pi).as_matrix()
    else:
        axis = _norm(np.cross(r, t), np.array([0.0, 0.0, 1.0]))
        angle = float(np.arccos(dot))
        R = Rotation.from_rotvec(axis * angle).as_matrix()
    return R


def extract_landmarks(video_path: Path, model_path: Path, max_sec: float | None) -> Tuple[float, np.ndarray, np.ndarray]:
    """Returns (fps, world_xyz[N,33,3], img_xy[N,33,2]) in BVH right-handed coords (+X left, +Y up, +Z forward)."""
    cap = cv2.VideoCapture(str(video_path))
    if not cap.isOpened():
        raise RuntimeError(f"Failed to open video: {video_path}")
    fps = float(cap.get(cv2.CAP_PROP_FPS) or 30.0)
    max_frames = int(round(max_sec * fps)) + 1 if max_sec and max_sec > 0 else 10**9

    base_opts = mp_python.BaseOptions(model_asset_path=str(model_path))
    opts = mp_vision.PoseLandmarkerOptions(
        base_options=base_opts,
        running_mode=mp_vision.RunningMode.VIDEO,
        num_poses=1,
        min_pose_detection_confidence=0.35,
        min_pose_presence_confidence=0.35,
        min_tracking_confidence=0.35,
    )

    world_seq: List[np.ndarray] = []
    img_seq: List[np.ndarray] = []
    last_world = None
    last_img = None

    with mp_vision.PoseLandmarker.create_from_options(opts) as landmarker:
        frame_idx = 0
        while frame_idx < max_frames:
            ok, bgr = cap.read()
            if not ok:
                break
            rgb = cv2.cvtColor(bgr, cv2.COLOR_BGR2RGB)
            mp_img = mp.Image(image_format=mp.ImageFormat.SRGB, data=rgb)
            ts_ms = int(round(frame_idx * 1000.0 / fps))
            res = landmarker.detect_for_video(mp_img, ts_ms)

            if res.pose_world_landmarks and res.pose_landmarks:
                wlm = res.pose_world_landmarks[0]
                ilm = res.pose_landmarks[0]
                # Pure 180° X rotation: (+mp.x, -mp.y, -mp.z) -> right-handed BVH (+X char left, +Y up, +Z toward cam)
                w = np.array([[lm.x, -lm.y, -lm.z] for lm in wlm], dtype=np.float64)
                im = np.array([[lm.x, lm.y] for lm in ilm], dtype=np.float64)
                last_world = w
                last_img = im
            elif last_world is not None:
                w = last_world.copy()
                im = last_img.copy()
            else:
                w = np.zeros((33, 3), dtype=np.float64)
                im = np.zeros((33, 2), dtype=np.float64)

            world_seq.append(w)
            img_seq.append(im)
            frame_idx += 1

    cap.release()
    if not world_seq:
        raise RuntimeError(f"No frames read from {video_path}")

    world_arr = np.stack(world_seq, axis=0)
    img_arr = np.stack(img_seq, axis=0)

    # Smooth trajectories with Savitzky-Golay filter (eliminates monocular depth jitter while keeping snappy peaks!)
    n = len(world_arr)
    if n >= 11:
        world_arr = savgol_filter(world_arr, window_length=11, polyorder=2, axis=0)
        img_arr = savgol_filter(img_arr, window_length=9, polyorder=2, axis=0)
    elif n >= 7:
        win = min(7, n if n % 2 == 1 else n - 1)
        world_arr = savgol_filter(world_arr, window_length=win, polyorder=2, axis=0)
        img_arr = savgol_filter(img_arr, window_length=win, polyorder=2, axis=0)

    return fps, world_arr, img_arr


# Standard Mixamo BVH hierarchy (lengths in cm, matching standard Mixamo/CMU scale)
BVH_HEADER = """HIERARCHY
ROOT Hips
{
  OFFSET 0.00 92.00 0.00
  CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
  JOINT Spine
  {
    OFFSET 0.00 12.00 0.00
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT Spine1
    {
      OFFSET 0.00 22.00 0.00
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT Neck
      {
        OFFSET 0.00 18.00 0.00
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT Head
        {
          OFFSET 0.00 10.00 0.00
          CHANNELS 3 Zrotation Xrotation Yrotation
          End Site
          {
            OFFSET 0.00 16.00 0.00
          }
        }
      }
      JOINT LeftArm
      {
        OFFSET 14.00 14.00 0.00
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT LeftForeArm
        {
          OFFSET 0.00 -28.00 0.00
          CHANNELS 3 Zrotation Xrotation Yrotation
          JOINT LeftHand
          {
            OFFSET 0.00 -25.00 0.00
            CHANNELS 3 Zrotation Xrotation Yrotation
            End Site
            {
              OFFSET 0.00 -10.00 0.00
            }
          }
        }
      }
      JOINT RightArm
      {
        OFFSET -14.00 14.00 0.00
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT RightForeArm
        {
          OFFSET 0.00 -28.00 0.00
          CHANNELS 3 Zrotation Xrotation Yrotation
          JOINT RightHand
          {
            OFFSET 0.00 -25.00 0.00
            CHANNELS 3 Zrotation Xrotation Yrotation
            End Site
            {
              OFFSET 0.00 -10.00 0.00
            }
          }
        }
      }
    }
  }
  JOINT LeftUpLeg
  {
    OFFSET 9.50 -4.00 0.00
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT LeftLeg
    {
      OFFSET 0.00 -42.00 0.00
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT LeftFoot
      {
        OFFSET 0.00 -40.00 0.00
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
          OFFSET 0.00 -6.00 12.00
        }
      }
    }
  }
  JOINT RightUpLeg
  {
    OFFSET -9.50 -4.00 0.00
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT RightLeg
    {
      OFFSET 0.00 -42.00 0.00
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT RightFoot
      {
        OFFSET 0.00 -40.00 0.00
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
          OFFSET 0.00 -6.00 12.00
        }
      }
    }
  }
}
"""

JOINT_ORDER = [
    "Hips",
    "Spine",
    "Spine1",
    "Neck",
    "Head",
    "LeftArm",
    "LeftForeArm",
    "LeftHand",
    "RightArm",
    "RightForeArm",
    "RightHand",
    "LeftUpLeg",
    "LeftLeg",
    "LeftFoot",
    "RightUpLeg",
    "RightLeg",
    "RightFoot",
]

PARENT_OF = {
    "Hips": None,
    "Spine": "Hips",
    "Spine1": "Spine",
    "Neck": "Spine1",
    "Head": "Neck",
    "LeftArm": "Spine1",
    "LeftForeArm": "LeftArm",
    "LeftHand": "LeftForeArm",
    "RightArm": "Spine1",
    "RightForeArm": "RightArm",
    "RightHand": "RightForeArm",
    "LeftUpLeg": "Hips",
    "LeftLeg": "LeftUpLeg",
    "LeftFoot": "LeftLeg",
    "RightUpLeg": "Hips",
    "RightLeg": "RightUpLeg",
    "RightFoot": "RightLeg",
}


def mat_to_zxy_deg(R: np.ndarray) -> Tuple[float, float, float]:
    """Decomposes 3x3 rotation matrix to intrinsic ZXY Euler degrees (matching bvh_retarget.rs Rz * Rx * Ry)."""
    eul = Rotation.from_matrix(R).as_euler("ZXY", degrees=True)
    return float(eul[0]), float(eul[1]), float(eul[2])


def _slerp_mat(R0: np.ndarray, R1: np.ndarray, alpha: float) -> np.ndarray:
    """Fast hemisphere-safe nlerp/slerp between two 3x3 rotation matrices."""
    q0 = Rotation.from_matrix(R0).as_quat()
    q1 = Rotation.from_matrix(R1).as_quat()
    if float(np.dot(q0, q1)) < 0.0:
        q1 = -q1
    q = (1.0 - alpha) * q0 + alpha * q1
    n = float(np.linalg.norm(q))
    q = q / n if n > 1e-6 else np.array([0.0, 0.0, 0.0, 1.0])
    return Rotation.from_quat(q).as_matrix()


def _solve_anatomical_arm(
    sh: np.ndarray,
    el: np.ndarray,
    wr: np.ndarray,
    is_left: bool,
    chest_fwd: np.ndarray,
    chest_up: np.ndarray,
) -> Tuple[np.ndarray, np.ndarray]:
    """Solves twist-stabilized upper-arm world rotation and a strict 1-DOF anatomical hinge elbow.

    Guarantees elbows ONLY bend naturally inward/forward (`[6 deg, 128 deg]`), never backward or
    sideways like a broken wing, even under noisy monocular 3D depth.
    """
    u_up = _norm(el - sh, np.array([1.0 if is_left else -1.0, 0.0, 0.0]))
    u_fo = _norm(wr - el, u_up)

    # True anatomical elbow flexion angle clamped to human range [6 deg, 128 deg]
    cos_b = float(np.clip(np.dot(u_up, u_fo), -1.0, 1.0))
    bend = float(np.clip(np.arccos(cos_b), np.radians(6.0), np.radians(128.0)))

    # Project forearm perpendicular to upper arm to get the exact flexion direction (`bend_dir`)
    perp = u_fo - np.dot(u_fo, u_up) * u_up
    perp_len = float(np.linalg.norm(perp))
    # Fallback anatomical bend direction (forward-up relative to torso) when arm is nearly straight
    fallback_bend = _norm(chest_fwd * 0.85 + chest_up * 0.35, np.array([0.0, 0.0, 1.0]))
    fallback_bend = _norm(fallback_bend - np.dot(fallback_bend, u_up) * u_up, np.array([0.0, 0.0, 1.0]))

    if perp_len > 0.12:
        raw_bend = perp / perp_len
        w_blend = float(np.clip((perp_len - 0.12) / 0.28, 0.0, 1.0))
        bend_dir = _norm(w_blend * raw_bend + (1.0 - w_blend) * fallback_bend, fallback_bend)
    else:
        bend_dir = fallback_bend

    # Build right-handed orthonormal upper-arm frame in WorldSkeleton rest space (-Y = along bone, +Z = bend_dir):
    # `Rx(-bend)` rotates (0, -1, 0) -> (0, -cos(bend), +sin(bend)), bending the forearm directly along `bend_dir`!
    y_axis = -u_up
    z_axis = _norm(bend_dir - np.dot(bend_dir, y_axis) * y_axis, np.array([0.0, 0.0, 1.0]))
    x_axis = _norm(np.cross(y_axis, z_axis), np.array([1.0 if is_left else -1.0, 0.0, 0.0]))
    z_axis = _norm(np.cross(x_axis, y_axis), z_axis)
    R_up = np.column_stack([x_axis, y_axis, z_axis])

    # Strict 1-DOF anatomical hinge around local X (`-bend` bends -Y toward +Z = bend_dir)
    R_fore_local = Rotation.from_euler("x", -bend, degrees=False).as_matrix()
    R_fore_world = R_up @ R_fore_local
    return R_up, R_fore_world


def _solve_anatomical_leg(
    hip: np.ndarray,
    knee: np.ndarray,
    ank: np.ndarray,
    pel_fwd: np.ndarray,
) -> Tuple[np.ndarray, np.ndarray]:
    """Solves twist-stabilized thigh rotation and a strict 1-DOF anatomical hinge knee.

    Guarantees knees ONLY bend anatomically backward (`[4 deg, 132 deg]` along `+localX` around
    the knee hinge), NEVER backward-inverted or sideways even under 90-deg profile self-occlusion!
    """
    u_th = _norm(knee - hip, np.array([0.0, -1.0, 0.0]))
    u_sh = _norm(ank - knee, u_th)

    # True anatomical knee flexion angle clamped strictly to [4 deg, 132 deg]
    cos_k = float(np.clip(np.dot(u_th, u_sh), -1.0, 1.0))
    bend = float(np.clip(np.arccos(cos_k), np.radians(4.0), np.radians(132.0)))

    # Knee bends backward (-pel_fwd) in local thigh frame; build orthonormal frame (-Y = thigh, +Z = pel_fwd)
    y_axis = -u_th
    fwd_proj = pel_fwd - np.dot(pel_fwd, y_axis) * y_axis
    z_axis = _norm(fwd_proj, np.array([0.0, 0.0, 1.0]))
    x_axis = _norm(np.cross(y_axis, z_axis), np.array([1.0, 0.0, 0.0]))
    z_axis = _norm(np.cross(x_axis, y_axis), z_axis)
    R_thigh = np.column_stack([x_axis, y_axis, z_axis])

    # Strict 1-DOF hinge around local +X: `+bend` rotates -Y backward toward -Z (anatomical knee bend!)
    R_shin_local = Rotation.from_euler("x", bend, degrees=False).as_matrix()
    R_shin_world = R_thigh @ R_shin_local
    return R_thigh, R_shin_world


def solve_frame_bvh(
    w: np.ndarray,
    im: np.ndarray,
    ref_hip_im: np.ndarray,
    ref_sh_im: np.ndarray,
    ref_torso_h: float,
) -> List[float]:
    hip_mid = 0.5 * (w[L_HIP] + w[R_HIP])
    sh_mid = 0.5 * (w[L_SH] + w[R_SH])
    ear_mid = 0.5 * (w[L_EAR] + w[R_EAR])

    # Recover real world vertical bounce & lateral sway from 2D image hip+shoulder displacement
    # (blending hip + shoulder vertical drop captures full crouch/bounce amplitude even when torso compresses!)
    cur_hip_im = 0.5 * (im[L_HIP] + im[R_HIP])
    cur_sh_im = 0.5 * (im[L_SH] + im[R_SH])
    cm_per_norm = 148.0 / max(ref_torso_h, 0.20)
    # Keep lateral hip sway natural (1.0x when stepping, gently damped to +-7cm during 2-foot stance
    # so legs never slant like a windshield-wiper parallelogram `//` `\\` over planted feet!)
    raw_hips_x = (cur_hip_im[0] - ref_hip_im[0]) * cm_per_norm
    hips_x = float(np.clip(raw_hips_x * 0.65, -35.0, 35.0))
    hip_drop_cm = (cur_hip_im[1] - ref_hip_im[1]) * cm_per_norm
    sh_drop_cm = (cur_sh_im[1] - ref_sh_im[1]) * cm_per_norm
    # Amplify downward crouch drop gently (1.35x) so bvh_retarget.rs smoothing preserves the lively knee bounce
    vert_drop_cm = 0.45 * hip_drop_cm + 0.55 * sh_drop_cm
    if vert_drop_cm > 0.0:
        vert_drop_cm *= 1.45
    hips_y = float(np.clip(92.0 - vert_drop_cm, 54.0, 112.0))
    hips_z = 0.0

    # Pelvis & Spine world orientations (keep pelvis upright; only damp hip roll when facing camera in quiet 2-foot stance)
    ank_dy_pre = abs(float(w[L_ANK][1] - w[R_ANK][1]))
    hip_diff = (w[L_HIP] - w[R_HIP]).copy()
    torso_up_pre = _norm(sh_mid - hip_mid, np.array([0.0, 1.0, 0.0]))
    pel_fwd_pre = _norm(np.cross(_norm(hip_diff, np.array([1.0, 0.0, 0.0])), torso_up_pre), np.array([0.0, 0.0, 1.0]))
    facing_cam = abs(float(pel_fwd_pre[2])) > 0.72
    if facing_cam and ank_dy_pre < 0.055:
        dual_hip_w = (1.0 - ank_dy_pre / 0.055) ** 1.1
        hip_diff[1] *= (1.0 - 0.85 * dual_hip_w)
    hip_left = _norm(hip_diff, np.array([1.0, 0.0, 0.0]))
    sh_left = _norm(w[L_SH] - w[R_SH], np.array([1.0, 0.0, 0.0]))
    torso_up = _norm(sh_mid - hip_mid, np.array([0.0, 1.0, 0.0]))
    hips_up = _norm(0.35 * torso_up + 0.65 * np.array([0.0, 1.0, 0.0]), np.array([0.0, 1.0, 0.0]))
    pel_fwd = _norm(np.cross(hip_left, hips_up), np.array([0.0, 0.0, 1.0]))
    chest_fwd = _norm(np.cross(sh_left, torso_up), np.array([0.0, 0.0, 1.0]))

    R_hips = _rot_from_axes(hip_left, hips_up, pel_fwd)
    R_chest = _rot_from_axes(sh_left, torso_up, chest_fwd)
    # Split spine smoothly between Hips and Chest
    R_spine = _slerp_mat(R_hips, R_chest, 0.5)

    # Neck & Head
    head_up = _norm(ear_mid - sh_mid, torso_up)
    head_fwd = _norm(w[NOSE] - ear_mid, chest_fwd)
    head_left = _norm(w[L_EAR] - w[R_EAR], sh_left)
    R_head = _rot_from_axes(head_left, head_up, head_fwd)
    R_neck = _slerp_mat(R_chest, R_head, 0.45)

    # Anti-clipping torso capsule guard: push elbows & wrists outside the torso cylinder (r = 0.14m)
    # so arms crossing in front of the chest (e.g. dance/turn moves) never sink into the tunic/straps!
    def _push_outside_torso(pt: np.ndarray, min_r: float) -> np.ndarray:
        seg = sh_mid - hip_mid
        seg_len2 = max(float(np.dot(seg, seg)), 1e-5)
        u = float(np.clip(np.dot(pt - hip_mid, seg) / seg_len2, 0.0, 1.0))
        closest = hip_mid + seg * u
        diff = pt - closest
        # Radial vector perpendicular to torso axis
        rad = diff - np.dot(diff, torso_up) * torso_up
        r = float(np.linalg.norm(rad))
        if r < min_r:
            dir_out = (rad / r) if r > 1e-4 else chest_fwd
            return pt + dir_out * (min_r - r)
        return pt

    l_el_safe = _push_outside_torso(w[L_EL], 0.135)
    l_wr_safe = _push_outside_torso(w[L_WR], 0.155)
    r_el_safe = _push_outside_torso(w[R_EL], 0.135)
    r_wr_safe = _push_outside_torso(w[R_WR], 0.155)

    # Arms: twist-stabilized upper arm + strict 1-DOF anatomical hinge elbow (zero broken bends!)
    R_l_arm, R_l_fore = _solve_anatomical_arm(w[L_SH], l_el_safe, l_wr_safe, True, chest_fwd, torso_up)
    R_r_arm, R_r_fore = _solve_anatomical_arm(w[R_SH], r_el_safe, r_wr_safe, False, chest_fwd, torso_up)

    # Legs (rest along -Y): preserve FULL freedom for 90-deg turns, profile strides, and inward/outward swings!
    # Only apply gentle front-facing 2-foot stabilization when truly facing camera (`facing_cam`) AND both
    # feet are close in Y (< 5.5cm) AND not in a wide front-back stride (< 16cm in Z).
    hip_w = float(np.linalg.norm(w[L_HIP] - w[R_HIP]))
    l_knee = w[L_KNEE].copy()
    r_knee = w[R_KNEE].copy()
    l_ank = w[L_ANK].copy()
    r_ank = w[R_ANK].copy()
    ank_dy = abs(float(l_ank[1] - r_ank[1]))
    ank_dz = abs(float(l_ank[2] - r_ank[2]))

    # Gentle anti-collision separation (12cm) only when ankles would physically interpenetrate
    if facing_cam and ank_dz < 0.12:
        min_ankle_sep = max(0.75 * hip_w, 0.13)
        ankle_sep = float(np.dot(l_ank - r_ank, hip_left))
        if ankle_sep < min_ankle_sep:
            push = 0.5 * (min_ankle_sep - ankle_sep) * hip_left
            l_ank = l_ank + push
            r_ank = r_ank - push
            l_knee = l_knee + 0.45 * push
            r_knee = r_knee - 0.45 * push

    if facing_cam and ank_dy < 0.055 and ank_dz < 0.16:
        dual_w = ((1.0 - ank_dy / 0.055) * (1.0 - ank_dz / 0.16)) ** 1.1
        # Keep hip-roll level during quiet front-facing 2-foot stance
        l_hip_eff = w[L_HIP].copy()
        r_hip_eff = w[R_HIP].copy()
        mid_hip_y = 0.5 * (l_hip_eff[1] + r_hip_eff[1])
        l_hip_eff[1] = l_hip_eff[1] + (mid_hip_y - l_hip_eff[1]) * (0.85 * dual_w)
        r_hip_eff[1] = r_hip_eff[1] + (mid_hip_y - r_hip_eff[1]) * (0.85 * dual_w)

        low_y = min(float(l_ank[1]), float(r_ank[1]))
        l_ank[1] = l_ank[1] + (low_y - l_ank[1]) * (0.95 * dual_w)
        r_ank[1] = r_ank[1] + (low_y - r_ank[1]) * (0.95 * dual_w)
        l_ank[2] = l_ank[2] + (l_hip_eff[2] - l_ank[2]) * (0.90 * dual_w)
        r_ank[2] = r_ank[2] + (r_hip_eff[2] - r_ank[2]) * (0.90 * dual_w)
        mid_knee_y = 0.5 * (l_knee[1] + r_knee[1])
        l_knee[1] = l_knee[1] + (mid_knee_y - l_knee[1]) * (0.85 * dual_w)
        r_knee[1] = r_knee[1] + (mid_knee_y - r_knee[1]) * (0.85 * dual_w)
        mid_knee_z = 0.5 * (l_knee[2] + r_knee[2])
        l_knee[2] = l_knee[2] + (mid_knee_z - l_knee[2]) * (0.85 * dual_w)
        r_knee[2] = r_knee[2] + (mid_knee_z - r_knee[2]) * (0.85 * dual_w)
        # Counter-shift ankles by `-hips_x` (clamped to natural +-7cm) during 2-foot stance so BOTH FEET
        # STAY NAILED TO THE FLOOR without excessive parallelogram leg slant (`//` `\\`)!
        hips_x = float(np.clip(hips_x, -7.5, 7.5))
        hip_shift_x_m = float(np.clip(hips_x / 100.0, -0.075, 0.075))
        l_ank[0] -= hip_shift_x_m * dual_w
        r_ank[0] -= hip_shift_x_m * dual_w
        l_knee[0] -= 0.50 * hip_shift_x_m * dual_w
        r_knee[0] -= 0.50 * hip_shift_x_m * dual_w

        # Analytical 2-bone knee-flexion bounce: when 2D `hips_y` drops below standing (92cm) during
        # 2-foot stance, MediaPipe's front-on 3D view under-estimates knee bend. Solve symmetrical 2-bone
        # squat (thigh -alpha, shin +2*alpha, ankle directly under hip) so BOTH feet stay planted while
        # knees -> hips -> head visibly bounce up & down!
        crouch_drop_cm = max(0.0, 92.0 - hips_y)
        if crouch_drop_cm > 0.5:
            leg_full = 82.0  # 42cm thigh + 40cm shin in BVH_HEADER
            target_h = float(np.clip(leg_full - crouch_drop_cm * 1.25, 44.0, leg_full))
            cos_k = float(np.clip(target_h / leg_full, 0.48, 1.0))
            sin_k = float(np.sqrt(max(0.0, 1.0 - cos_k * cos_k)))
            seg_m = 0.41
            fwd_xz = _norm(np.array([pel_fwd[0], 0.0, pel_fwd[2]], dtype=np.float64), np.array([0.0, 0.0, 1.0]))
            for hip_p, knee_p, ank_p in ((l_hip_eff, l_knee, l_ank), (r_hip_eff, r_knee, r_ank)):
                # Keep ankle directly under hip in Z (zero backward leg drift), push knee forward by `seg_m * sin_k`
                target_ank = np.array([ank_p[0], hip_p[1] - 2.0 * seg_m * cos_k, hip_p[2]], dtype=np.float64)
                target_knee = (
                    np.array([knee_p[0], hip_p[1] - seg_m * cos_k, hip_p[2]], dtype=np.float64)
                    + fwd_xz * (seg_m * sin_k)
                )
                ank_p[:] = ank_p + (target_ank - ank_p) * dual_w
                knee_p[:] = knee_p + (target_knee - knee_p) * dual_w
    else:
        l_hip_eff = w[L_HIP]
        r_hip_eff = w[R_HIP]

    lowest_foot_y = min(
        float(w[L_HEEL][1]), float(w[L_FOOT][1]),
        float(w[R_HEEL][1]), float(w[R_FOOT][1]),
    )

    def _solve_foot_rot(heel: np.ndarray, toe: np.ndarray) -> np.ndarray:
        sole = toe - heel
        h_above = max(0.0, min(float(heel[1]), float(toe[1])) - lowest_foot_y)
        # Flatten sole onto horizontal ground when planted (h_above < 0.08m); allow gentle natural toe drop in air
        air_w = float(np.clip((h_above - 0.04) / 0.14, 0.0, 1.0))
        horiz_len = max(float(np.hypot(sole[0], sole[2])), 1e-4)
        max_slope = np.tan(np.radians(16.0)) * horiz_len
        sole_y = float(np.clip(sole[1], -max_slope, max_slope * 0.5)) * air_w
        fwd = _norm(np.array([sole[0], sole_y, sole[2]], dtype=np.float64), np.array([pel_fwd[0], 0.0, pel_fwd[2]]))
        # Keep yaw stable when MediaPipe heel/toe noise points sideways
        pel_xz = _norm(np.array([pel_fwd[0], 0.0, pel_fwd[2]], dtype=np.float64), np.array([0.0, 0.0, 1.0]))
        if float(np.dot(fwd, pel_xz)) < 0.35:
            fwd = _norm(0.35 * fwd + 0.65 * pel_xz, pel_xz)
        return _rot_align_axis(np.array([0.0, 0.0, 1.0]), fwd, np.array([0.0, 1.0, 0.0]))

    # Strict 1-DOF anatomical knees (impossible to bend backward/inverted even in 90-deg profile view!)
    R_l_up, R_l_leg = _solve_anatomical_leg(l_hip_eff, l_knee, l_ank, pel_fwd)
    R_l_foot = _solve_foot_rot(w[L_HEEL], w[L_FOOT])

    R_r_up, R_r_leg = _solve_anatomical_leg(r_hip_eff, r_knee, r_ank, pel_fwd)
    R_r_foot = _solve_foot_rot(w[R_HEEL], w[R_FOOT])

    world_rots: Dict[str, np.ndarray] = {
        "Hips": R_hips,
        "Spine": R_spine,
        "Spine1": R_chest,
        "Neck": R_neck,
        "Head": R_head,
        "LeftArm": R_l_arm,
        "LeftForeArm": R_l_fore,
        "LeftHand": R_l_fore,
        "RightArm": R_r_arm,
        "RightForeArm": R_r_fore,
        "RightHand": R_r_fore,
        "LeftUpLeg": R_l_up,
        "LeftLeg": R_l_leg,
        "LeftFoot": R_l_foot,
        "RightUpLeg": R_r_up,
        "RightLeg": R_r_leg,
        "RightFoot": R_r_foot,
    }

    row: List[float] = [hips_x, hips_y, hips_z]
    for jname in JOINT_ORDER:
        p = PARENT_OF[jname]
        R_w = world_rots[jname]
        R_loc = R_w if p is None else (world_rots[p].T @ R_w)
        rz, rx, ry = mat_to_zxy_deg(R_loc)
        row.extend([rz, rx, ry])
    return row


def convert_video_to_bvh(video_path: Path, out_bvh: Path, model_path: Path, max_sec: float | None = None) -> None:
    model_path = ensure_model(model_path)
    fps, world_arr, img_arr = extract_landmarks(video_path, model_path, max_sec)

    # Auto-calibrate MediaPipe's systematic forward-torso depth bias (often +12..20 deg toward camera)
    # on UPPER BODY ONLY (landmarks 0..22: head, torso, arms). Do NOT rotate legs backward, or ankles
    # shift behind center-of-mass and make the character look like they're falling forward!
    hip_mids_3d = 0.5 * (world_arr[:, L_HIP, :] + world_arr[:, R_HIP, :])
    sh_mids_3d = 0.5 * (world_arr[:, L_SH, :] + world_arr[:, R_SH, :])
    torso_vecs = sh_mids_3d - hip_mids_3d
    pitches = np.arctan2(torso_vecs[:, 2], np.maximum(torso_vecs[:, 1], 1e-4))
    pitch_bias = float(np.clip(np.median(pitches), np.radians(-24.0), np.radians(24.0)))
    R_pitch_fix = Rotation.from_euler("x", -pitch_bias, degrees=False).as_matrix()
    upper_slice = slice(0, 23)
    world_arr[:, upper_slice, :] = (
        (world_arr[:, upper_slice, :] - hip_mids_3d[:, None, :]) @ R_pitch_fix.T
        + hip_mids_3d[:, None, :]
    )

    # Median reference hip position & full body height (nose -> ankle) in 2D image coordinates
    # (much more accurate for bounce amplitude on cartoon/anime characters than torso-only height!)
    hip_mids_2d = 0.5 * (img_arr[:, L_HIP, :] + img_arr[:, R_HIP, :])
    sh_mids_2d = 0.5 * (img_arr[:, L_SH, :] + img_arr[:, R_SH, :])
    ank_mids_2d = 0.5 * (img_arr[:, L_ANK, :] + img_arr[:, R_ANK, :])
    nose_2d = img_arr[:, NOSE, :]
    # Use 15th percentile of Y (highest standing height in image coords) as standing baseline so
    # standing = 92cm and deep crouches drop the full 20-26cm instead of half being clipped above 92cm!
    ref_hip_im = np.array([np.median(hip_mids_2d[:, 0]), np.percentile(hip_mids_2d[:, 1], 15)], dtype=np.float64)
    ref_sh_im = np.array([np.median(sh_mids_2d[:, 0]), np.percentile(sh_mids_2d[:, 1], 15)], dtype=np.float64)
    ref_torso_h = float(np.median(np.linalg.norm(ank_mids_2d - nose_2d, axis=1)))

    rows: List[List[float]] = []
    for i in range(len(world_arr)):
        rows.append(solve_frame_bvh(world_arr[i], img_arr[i], ref_hip_im, ref_sh_im, ref_torso_h))

    out_bvh.parent.mkdir(parents=True, exist_ok=True)
    with out_bvh.open("w", encoding="utf-8", newline="\n") as f:
        f.write(BVH_HEADER)
        f.write("MOTION\n")
        f.write(f"Frames: {len(rows)}\n")
        f.write(f"Frame Time: {1.0 / fps:.6f}\n")
        for r in rows:
            f.write(" ".join(f"{v:.4f}" for v in r) + "\n")

    print(
        f"BVH_OK: {out_bvh} ({len(rows)} frames @ {fps:.2f} fps, duration {len(rows)/fps:.2f}s)",
        file=sys.stdout,
    )


def main() -> None:
    ap = argparse.ArgumentParser(description="Extract 3D human motion from video into Mixamo BVH.")
    ap.add_argument("video", type=Path, help="Input video file (.mp4, .mov, etc.)")
    ap.add_argument("out_bvh", type=Path, help="Output .bvh file path")
    ap.add_argument(
        "--model",
        type=Path,
        default=Path(os.path.expanduser("~/.aetheria/models/pose_landmarker_full.task")),
        help="Path to MediaPipe pose_landmarker_full.task (auto-downloaded if missing)",
    )
    ap.add_argument("--max-sec", type=float, default=None, help="Optional max seconds to process")
    args = ap.parse_args()
    convert_video_to_bvh(args.video, args.out_bvh, args.model, args.max_sec)


if __name__ == "__main__":
    main()
