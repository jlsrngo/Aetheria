#!/usr/bin/env node
/**
 * Live-Engine E2E test for Social Vault (U-28), SocialPublisher + Rolling Queue (U-29),
 * Analytics Sync (U-05), Schedule Publish Now & Copy Assist (U-06/U-16/U-17).
 */

import assert from "node:assert/strict";
import path from "node:path";
import { pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const { startLiveStack } = await import(pathToFileURL(path.join(REPO_ROOT, "e2e", "live-stack.mjs")).href);

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const { engineUrl, authHeader } = stack;
    const headers = { Authorization: authHeader, "Content-Type": "application/json" };

    // 1. Health check
    const hr = await fetch(`${engineUrl}/api/health`, { headers: { Authorization: authHeader } });
    assert.equal(hr.status, 200);
    const hj = await hr.json();
    assert.equal(hj?.healthy, true);

    // 2. Failure path: invalid provider rejected with [PERIKSA]
    const badAcc = await fetch(`${engineUrl}/api/studio/social/accounts`, {
      method: "POST",
      headers,
      body: JSON.stringify({ provider: "invalid_social_xyz", accessToken: "tok" }),
    });
    assert.equal(badAcc.status, 400);
    const badTxt = await badAcc.text();
    assert.ok(badTxt.includes("[PERIKSA]"), `expected [PERIKSA], got: ${badTxt}`);

    // 3. Connect social account -> verify masked token preview (never leaks raw secret)
    const secret = "tok_test_e2e_secret_987654321";
    const conn = await fetch(`${engineUrl}/api/studio/social/accounts`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        provider: "metricool",
        handle: "@e2e_creator",
        accessToken: secret,
        authMethod: "api_key",
      }),
    });
    assert.equal(conn.status, 200);
    const connJson = await conn.json();
    assert.equal(connJson.data.connected, true);
    assert.ok(!JSON.stringify(connJson).includes("e2e_secret"), "raw token must never leak in response");

    const listRes = await fetch(`${engineUrl}/api/studio/social/accounts`, { headers: { Authorization: authHeader } });
    assert.equal(listRes.status, 200);
    const listJson = await listRes.json();
    const mc = listJson.data.accounts.find((a) => a.provider === "metricool");
    assert.equal(mc?.connected, true);

    // 4. Analytics Sync uses connected account cleanly
    const syncRes = await fetch(`${engineUrl}/api/studio/social/analytics-sync`, {
      method: "POST",
      headers,
      body: JSON.stringify({ platform: "tiktok" }),
    });
    assert.equal(syncRes.status, 200);
    const syncJson = await syncRes.json();
    assert.equal(syncJson.data.synced, true);

    // 5. On-demand Copy Assist
    const copyRes = await fetch(`${engineUrl}/api/studio/social/assist-copy`, {
      method: "POST",
      headers,
      body: JSON.stringify({ title: "Cara Bangun Studio Animasi Lokal", platform: "TikTok", niche: "animasi" }),
    });
    assert.equal(copyRes.status, 200);
    const copyJson = await copyRes.json();
    assert.ok(copyJson.data.hook.length > 10 && copyJson.data.tags.length >= 3);

    // 6. Schedule post -> Publish Now without TikTok/Buffer/Publer token fails honestly (no fake success) -> Cancel
    const schedRes = await fetch(`${engineUrl}/api/studio/schedule-post`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        title: "E2E Test Short",
        videoPath: "output/e2e.mp4",
        caption: "E2E caption",
        tags: ["#fyp"],
        platform: "TikTok (P0)",
        scheduledTime: Date.now() + 3600_000,
      }),
    });
    assert.equal(schedRes.status, 200);
    const schedJson = await schedRes.json();
    const postId = schedJson.data.id;
    assert.ok(postId);

    const pubRes = await fetch(`${engineUrl}/api/studio/schedule-publish-now`, {
      method: "POST",
      headers,
      body: JSON.stringify({ id: postId }),
    });
    assert.notEqual(pubRes.status, 200, "publish-now without live TikTok/Buffer/Publer creds must not fake 200");

    // Cleanup scheduled post & revoke test credential
    await fetch(`${engineUrl}/api/studio/schedule-cancel`, {
      method: "POST",
      headers,
      body: JSON.stringify({ id: postId }),
    });
    const revRes = await fetch(`${engineUrl}/api/studio/social/accounts/metricool`, {
      method: "DELETE",
      headers: { Authorization: authHeader },
    });
    assert.equal(revRes.status, 200);
    console.log("SOCIAL_SCHEDULER_E2E_PASSED");
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error("SOCIAL_SCHEDULER_E2E_FAILED:", err);
  process.exit(1);
});
