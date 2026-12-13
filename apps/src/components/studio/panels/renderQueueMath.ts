// Pure render-queue monitor helpers (K-WF20) over the K-WF12
// manifest frame-status map (`render_job.json`).

export type FrameStatus = "pending" | "placeholder" | "rendering" | "done" | "failed";

export interface QueueProgress {
  done: number;
  failed: number;
  total: number;
  percent: number;
}

/** Progress summary over a frame→status record. */
export function queueProgress(frames: Record<string, string>): QueueProgress {
  const entries = Object.values(frames);
  const done = entries.filter((s) => s === "done").length;
  const failed = entries.filter((s) => s === "failed").length;
  const total = entries.length;
  return {
    done,
    failed,
    total,
    percent: total === 0 ? 100 : Math.round((done * 1000) / total) / 10,
  };
}

/** Smallest unfinished frame (resume point), or null when complete. */
export function nextFrameToRender(frames: Record<string, string>): number | null {
  const pending = Object.entries(frames)
    .filter(([, s]) => s !== "done")
    .map(([f]) => Number(f))
    .filter((n) => Number.isFinite(n))
    .sort((a, b) => a - b);
  return pending.length > 0 ? pending[0] : null;
}

/** Ordered `{frame, status}` rows for the monitor list. */
export function frameRows(
  frames: Record<string, string>,
): { frame: number; status: string }[] {
  return Object.entries(frames)
    .map(([f, status]) => ({ frame: Number(f), status }))
    .filter((r) => Number.isFinite(r.frame))
    .sort((a, b) => a.frame - b.frame);
}

/** Whether the job can resume (any non-done frame exists). */
export function canResume(frames: Record<string, string>): boolean {
  return nextFrameToRender(frames) !== null;
}
