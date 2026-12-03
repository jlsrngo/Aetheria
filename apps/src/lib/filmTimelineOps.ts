import type {
  AudioArrangementSchema,
  FilmTimelineSchema,
  TimelineTransition,
  TimelineVideoClip,
} from "../types/filmProject";

export interface FilmTimelineSnapshot {
  timeline: FilmTimelineSchema;
  audio: AudioArrangementSchema;
}

export interface FilmTimelineCheckpoint {
  id: string;
  label: string;
  createdAt: string;
  snapshot: FilmTimelineSnapshot;
}

export interface FilmTimelineHistory {
  past: FilmTimelineSnapshot[];
  present: FilmTimelineSnapshot;
  future: FilmTimelineSnapshot[];
  checkpoints: FilmTimelineCheckpoint[];
  maxDepth: number;
}

export interface TimelineEditWarning {
  code: "DIALOGUE_OVERRUN" | "DIALOGUE_OVERLAP";
  clipId: string;
  message: string;
}

function reflowVideoClips(clips: TimelineVideoClip[]): TimelineVideoClip[] {
  let cursor = 0;
  return clips.map((clip) => {
    const span = Math.max(1, clip.outFrame - clip.inFrame);
    const updated: TimelineVideoClip = {
      ...clip,
      startFrame: cursor,
      outFrame: clip.inFrame + span,
    };
    cursor += span;
    return updated;
  });
}

export function reorderTimelineShot(
  timeline: FilmTimelineSchema,
  clipId: string,
  targetIndex: number
): FilmTimelineSchema {
  const fromIdx = timeline.videoClips.findIndex((c) => c.id === clipId);
  if (fromIdx < 0) return timeline;
  const clampedTarget = Math.max(0, Math.min(timeline.videoClips.length - 1, targetIndex));
  if (fromIdx === clampedTarget) return timeline;
  const next = [...timeline.videoClips];
  const [moved] = next.splice(fromIdx, 1);
  next.splice(clampedTarget, 0, moved);
  return {
    ...timeline,
    videoClips: reflowVideoClips(next),
    revision: timeline.revision + 1,
  };
}

export function trimTimelineShot(
  timeline: FilmTimelineSchema,
  audio: AudioArrangementSchema,
  clipId: string,
  nextInFrame: number,
  nextOutFrame: number
): { timeline: FilmTimelineSchema; warnings: TimelineEditWarning[] } {
  if (nextInFrame < 0 || nextOutFrame <= nextInFrame) {
    throw new Error(`[PERIKSA] Invalid trim bounds (${nextInFrame}..${nextOutFrame}) for '${clipId}'`);
  }
  const target = timeline.videoClips.find((c) => c.id === clipId);
  if (!target) {
    throw new Error(`[PERIKSA] Video clip '${clipId}' not found`);
  }
  const newDurSec = (nextOutFrame - nextInFrame) / Math.max(1, timeline.fps);
  const warnings: TimelineEditWarning[] = [];
  for (const ac of audio.clips) {
    if (ac.track === "dialogue" && ac.shotId === target.shotId) {
      const acDur = ac.endSec - ac.startSec;
      if (acDur > newDurSec + 1e-4) {
        warnings.push({
          code: "DIALOGUE_OVERRUN",
          clipId: ac.id,
          message: `Dialogue clip '${ac.id}' (${acDur.toFixed(2)}s) exceeds trimmed shot '${target.shotId}' (${newDurSec.toFixed(2)}s)`,
        });
      }
    }
  }
  const updatedClips = timeline.videoClips.map((c) =>
    c.id === clipId ? { ...c, inFrame: nextInFrame, outFrame: nextOutFrame } : c
  );
  return {
    timeline: {
      ...timeline,
      videoClips: reflowVideoClips(updatedClips),
      revision: timeline.revision + 1,
    },
    warnings,
  };
}

export function splitTimelineShot(
  timeline: FilmTimelineSchema,
  clipId: string,
  offsetFrameInClip: number
): FilmTimelineSchema {
  const idx = timeline.videoClips.findIndex((c) => c.id === clipId);
  if (idx < 0) {
    throw new Error(`[PERIKSA] Video clip '${clipId}' not found`);
  }
  const target = timeline.videoClips[idx];
  const span = target.outFrame - target.inFrame;
  if (offsetFrameInClip <= 0 || offsetFrameInClip >= span) {
    throw new Error(
      `[PERIKSA] Split offset ${offsetFrameInClip} must be strictly within 1..${span - 1}`
    );
  }
  const splitAbs = target.inFrame + offsetFrameInClip;
  const firstHalf: TimelineVideoClip = {
    ...target,
    id: `${target.id}_a`,
    outFrame: splitAbs,
  };
  const secondHalf: TimelineVideoClip = {
    ...target,
    id: `${target.id}_b`,
    inFrame: splitAbs,
    transitionIn: undefined,
  };
  const next = [...timeline.videoClips];
  next.splice(idx, 1, firstHalf, secondHalf);
  return {
    ...timeline,
    videoClips: reflowVideoClips(next),
    revision: timeline.revision + 1,
  };
}

export function setShotTransition(
  timeline: FilmTimelineSchema,
  clipId: string,
  transition: TimelineTransition | undefined
): FilmTimelineSchema {
  return {
    ...timeline,
    videoClips: timeline.videoClips.map((c) =>
      c.id === clipId ? { ...c, transitionIn: transition } : c
    ),
    revision: timeline.revision + 1,
  };
}

export function moveOrTrimAudioClip(
  audio: AudioArrangementSchema,
  clipId: string,
  nextStartSec: number,
  nextEndSec: number
): AudioArrangementSchema {
  if (!Number.isFinite(nextStartSec) || !Number.isFinite(nextEndSec) || nextStartSec < 0 || nextEndSec <= nextStartSec) {
    throw new Error(`[PERIKSA] Invalid audio clip range ${nextStartSec}..${nextEndSec}`);
  }
  const target = audio.clips.find((c) => c.id === clipId);
  if (!target) {
    throw new Error(`[PERIKSA] Audio clip '${clipId}' not found`);
  }
  if (target.track === "dialogue" && !target.allowDialogueOverlap) {
    for (const other of audio.clips) {
      if (other.id !== clipId && other.track === "dialogue" && !other.allowDialogueOverlap) {
        if (nextStartSec < other.endSec - 1e-4 && nextEndSec > other.startSec + 1e-4) {
          throw new Error(
            `[PERIKSA] Dialogue overlap with '${other.id}' (${other.startSec.toFixed(2)}s..${other.endSec.toFixed(2)}s)`
          );
        }
      }
    }
  }
  return {
    ...audio,
    clips: audio.clips.map((c) =>
      c.id === clipId ? { ...c, startSec: nextStartSec, endSec: nextEndSec } : c
    ),
    revision: audio.revision + 1,
  };
}

export function createTimelineHistory(
  initial: FilmTimelineSnapshot,
  maxDepth = 50
): FilmTimelineHistory {
  return {
    past: [],
    present: structuredClone(initial),
    future: [],
    checkpoints: [],
    maxDepth,
  };
}

export function pushTimelineSnapshot(
  history: FilmTimelineHistory,
  nextSnapshot: FilmTimelineSnapshot
): FilmTimelineHistory {
  const past = [...history.past, structuredClone(history.present)].slice(-history.maxDepth);
  return {
    ...history,
    past,
    present: structuredClone(nextSnapshot),
    future: [],
  };
}

export function undoTimelineSnapshot(history: FilmTimelineHistory): FilmTimelineHistory {
  if (history.past.length === 0) return history;
  const previous = history.past[history.past.length - 1];
  return {
    ...history,
    past: history.past.slice(0, -1),
    present: structuredClone(previous),
    future: [structuredClone(history.present), ...history.future].slice(0, history.maxDepth),
  };
}

export function redoTimelineSnapshot(history: FilmTimelineHistory): FilmTimelineHistory {
  if (history.future.length === 0) return history;
  const next = history.future[0];
  return {
    ...history,
    past: [...history.past, structuredClone(history.present)].slice(-history.maxDepth),
    present: structuredClone(next),
    future: history.future.slice(1),
  };
}

export function saveTimelineCheckpoint(
  history: FilmTimelineHistory,
  id: string,
  label: string,
  createdAt: string
): FilmTimelineHistory {
  const checkpoint: FilmTimelineCheckpoint = {
    id,
    label,
    createdAt,
    snapshot: structuredClone(history.present),
  };
  return {
    ...history,
    checkpoints: [...history.checkpoints.filter((c) => c.id !== id), checkpoint],
  };
}

export function restoreTimelineCheckpoint(
  history: FilmTimelineHistory,
  checkpointId: string
): FilmTimelineHistory {
  const cp = history.checkpoints.find((c) => c.id === checkpointId);
  if (!cp) {
    throw new Error(`[PERIKSA] Checkpoint '${checkpointId}' not found`);
  }
  return pushTimelineSnapshot(history, cp.snapshot);
}
