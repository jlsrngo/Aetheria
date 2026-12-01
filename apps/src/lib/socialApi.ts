import { apiFetch } from "./api";
import type { ScheduleStatus } from "../types/schedule";

export interface EngineSocialAccountSummary {
  provider: string;
  connected: boolean;
  handle: string;
  authMethod: string;
  tokenPreview: string;
  updatedAt: string;
}

export interface EngineScheduledPost {
  id: string;
  title: string;
  videoPath: string;
  caption: string;
  tags: string[];
  platform: string;
  scheduledTime: number;
  status: string;
  error?: string | null;
  createdAt: number;
}

export interface AnalyticsSyncResponse {
  platform: string;
  source: string;
  synced: boolean;
  message: string;
  queuedCount: number;
  publishedCount: number;
  failedCount: number;
  metrics?: Record<string, unknown> | null;
}

export interface SocialCopyAssistResponse {
  hook: string;
  caption: string;
  tags: string[];
  bestTimeHint: string;
}

export function mapEngineStatusToUi(status: string): ScheduleStatus {
  const s = status.trim().toLowerCase();
  if (s === "published" || s === "posted") return "posted";
  if (s === "failed") return "failed";
  return "queued";
}

export function parseScheduleTimestampMs(dateLabel: string, timeLabel: string, nowMs = Date.now()): number {
  const base = new Date(nowMs);
  const upper = dateLabel.trim().toUpperCase();
  if (upper === "TOMORROW") {
    base.setDate(base.getDate() + 1);
  } else if (upper === "YESTERDAY") {
    base.setDate(base.getDate() - 1);
  } else if (/^\d{4}-\d{2}-\d{2}$/.test(upper)) {
    const parsed = Date.parse(`${upper}T00:00:00`);
    if (!Number.isNaN(parsed)) {
      base.setTime(parsed);
    }
  }
  const match = timeLabel.match(/(\d{1,2}):(\d{2})/);
  if (match) {
    const hh = Math.min(23, Math.max(0, Number(match[1])));
    const mm = Math.min(59, Math.max(0, Number(match[2])));
    base.setHours(hh, mm, 0, 0);
  }
  return base.getTime();
}

async function parseJsonOrThrow<T>(res: Response): Promise<T> {
  const body = (await res.json().catch(() => ({}))) as { data?: T; error?: string };
  if (!res.ok) {
    throw new Error(body.error || `Engine HTTP ${res.status}`);
  }
  return (body.data ?? body) as T;
}

export async function listSocialAccounts(): Promise<EngineSocialAccountSummary[]> {
  const res = await apiFetch("/api/studio/social/accounts");
  const data = await parseJsonOrThrow<{ accounts?: EngineSocialAccountSummary[] }>(res);
  return data.accounts ?? [];
}

export async function connectSocialAccount(payload: {
  provider: string;
  handle: string;
  accessToken: string;
  authMethod?: string;
}): Promise<EngineSocialAccountSummary> {
  const res = await apiFetch("/api/studio/social/accounts", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  return parseJsonOrThrow<EngineSocialAccountSummary>(res);
}

export async function revokeSocialAccount(provider: string): Promise<void> {
  const res = await apiFetch(`/api/studio/social/accounts/${encodeURIComponent(provider)}`, {
    method: "DELETE",
  });
  await parseJsonOrThrow<unknown>(res);
}

export async function syncSocialAnalytics(platform: string): Promise<AnalyticsSyncResponse> {
  const res = await apiFetch("/api/studio/social/analytics-sync", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ platform }),
  });
  return parseJsonOrThrow<AnalyticsSyncResponse>(res);
}

export async function fetchEngineScheduleList(): Promise<EngineScheduledPost[]> {
  const res = await apiFetch("/api/studio/schedule-list");
  const data = await parseJsonOrThrow<EngineScheduledPost[]>(res);
  return Array.isArray(data) ? data : [];
}

export async function schedulePostOnEngine(payload: {
  title: string;
  videoPath: string;
  caption: string;
  tags: string[];
  platform: string;
  scheduledTime: number;
}): Promise<EngineScheduledPost> {
  const res = await apiFetch("/api/studio/schedule-post", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  return parseJsonOrThrow<EngineScheduledPost>(res);
}

export async function cancelPostOnEngine(id: string): Promise<void> {
  const res = await apiFetch("/api/studio/schedule-cancel", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id }),
  });
  await parseJsonOrThrow<unknown>(res);
}

export async function publishPostNowOnEngine(post: EngineScheduledPost): Promise<{
  provider: string;
  externalId?: string | null;
  status: string;
  message: string;
}> {
  const res = await apiFetch("/api/studio/schedule-publish-now", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ post }),
  });
  return parseJsonOrThrow(res);
}

export async function assistSocialCopy(payload: {
  title: string;
  platform?: string;
  niche?: string;
}): Promise<SocialCopyAssistResponse> {
  const res = await apiFetch("/api/studio/social/assist-copy", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  return parseJsonOrThrow<SocialCopyAssistResponse>(res);
}
