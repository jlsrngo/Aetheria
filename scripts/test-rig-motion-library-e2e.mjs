#!/usr/bin/env node
/**
 * Live API E2E test for closed motion-clip vocabulary (`motion_library.json`),
 * `[PERIKSA]` validator, `GET /api/studio/rig/clips`, and `TimelineBeat.clip_id`
 * QA + GPU MP4 render through a real `aetheria-engine` instance.
 *
 * Prerequisite:
 *   node scripts/fetch-motion-samples.mjs
 *   npm run build:engine
 *
 * Usage:
 *   node scripts/test-rig-motion-library-e2e.mjs
 */

import fs from 'node:fs';
import { startLiveStack } from '../e2e/live-stack.mjs';

function assert(cond, msg) {
  if (!cond) throw new Error(`Assertion failed: ${msg}`);
}

async function main() {
  const stack = await startLiveStack({ startWeb: false });
  try {
    const authHeaders = { Authorization: stack.authHeader };
    const jsonHeaders = { ...authHeaders, 'Content-Type': 'application/json' };

    // 1. Engine health check
    const healthRes = await fetch(`${stack.engineUrl}/api/health`, { headers: authHeaders });
    assert(healthRes.ok, `GET /api/health failed: ${healthRes.status}`);
    const health = await healthRes.json();
    assert(health.healthy === true, `Expected healthy: true, got ${JSON.stringify(health)}`);

    // 2. Failure path 1: unauthenticated request blocked with 401
    const unauth = await fetch(`${stack.engineUrl}/api/studio/rig/clips`);
    assert(unauth.status === 401, `Expected 401 without auth, got ${unauth.status}`);

    // 3. Happy path 1: GET /api/studio/rig/clips exposes ONLY id, tag, durasiDetik
    const clipsRes = await fetch(`${stack.engineUrl}/api/studio/rig/clips`, { headers: authHeaders });
    assert(clipsRes.ok, `GET /api/studio/rig/clips failed: ${clipsRes.status}`);
    const clipsJson = await clipsRes.json();
    const clips = clipsJson?.data?.clips;
    assert(Array.isArray(clips) && clips.length >= 7, `Expected >=7 clips, got ${JSON.stringify(clipsJson)}`);
    const rawStr = JSON.stringify(clips);
    assert(!rawStr.includes('.bvh') && !rawStr.includes('berkas') && !rawStr.includes('atribusi'), 'LLM clip view leaked restricted fields');
    for (const c of clips) {
      const keys = Object.keys(c).sort().join(',');
      assert(keys === 'durasiDetik,id,tag', `Unexpected keys in LLM clip view: ${keys}`);
    }

    // 4. Happy path 2: POST /api/studio/rig/qa with real mocap clip_id sequence
    const qaSpec = {
      version: 1,
      mode: '3d-stickman',
      width: 480,
      height: 360,
      fps: 24,
      stage: { preset: 'studio_putih', props: [] },
      actors: [{ id: 'a', preset: 'mannequin', start_pos: [0, 0, 0], start_yaw: 0, scale: 1.0 }],
      timeline: [
        { t: [0.0, 2.0], actor: 'a', base: 'walk', clip_id: 's2_walk_neutral' },
        { t: [2.0, 3.0], actor: 'a', base: 'idle', clip_id: 's2_idle_neutral', move_to: [0, 0, 1.1] },
      ],
      camera: [{ t: [0.0, 3.0], mode: 'track', target: 'a', dist: 2.8, height: 0.9, angle_deg: 38, fov: 36 }],
    };
    const qaRes = await fetch(`${stack.engineUrl}/api/studio/rig/qa`, {
      method: 'POST',
      headers: jsonHeaders,
      body: JSON.stringify({ workspaceDir: stack.workspaceDir, spec: qaSpec }),
    });
    const qaBody = await qaRes.json();
    const report = qaBody?.data?.report;
    assert(qaRes.ok && report?.schema === 'aetheria.rig_qa.v1', `QA failed: ${qaRes.status} ${JSON.stringify(qaBody)}`);
    assert(report.actors?.[0]?.groundPenetrationMaxM <= 0.005, `Unexpected ground penetration: ${JSON.stringify(report)}`);
    assert(report.actors?.[0]?.contralateralWalkOk === true, `Expected contralateralWalkOk=true: ${JSON.stringify(report)}`);

    // 5. Happy path 3: POST /api/studio/rig/render GPU MP4 using clip_id
    const renderSpec = {
      ...qaSpec,
      width: 320,
      height: 240,
      timeline: [{ t: [0.0, 1.2], actor: 'a', base: 'walk', clip_id: 's2_walk_proud' }],
      camera: [{ t: [0.0, 1.2], mode: 'track', target: 'a', dist: 2.8, height: 0.9, angle_deg: 90, fov: 36 }],
    };
    const renderRes = await fetch(`${stack.engineUrl}/api/studio/rig/render`, {
      method: 'POST',
      headers: jsonHeaders,
      body: JSON.stringify({
        workspaceDir: stack.workspaceDir,
        spec: renderSpec,
        outputName: 'e2e-mocap-clip.mp4',
      }),
    });
    const renderBody = await renderRes.json();
    assert(renderRes.ok && renderBody?.data?.outputPath, `Render failed: ${renderRes.status} ${JSON.stringify(renderBody)}`);
    const outStat = fs.statSync(renderBody.data.outputPath);
    assert(outStat.size > 5000, `Rendered MP4 too small: ${outStat.size} bytes`);

    // 6. Failure path 2: [PERIKSA] rejects unknown clip_id cleanly without crashing engine
    const badSpec = {
      ...qaSpec,
      timeline: [{ t: [0.0, 1.0], actor: 'a', base: 'walk', clip_id: 'wild_unknown_backflip' }],
    };
    const badRes = await fetch(`${stack.engineUrl}/api/studio/rig/qa`, {
      method: 'POST',
      headers: jsonHeaders,
      body: JSON.stringify({ workspaceDir: stack.workspaceDir, spec: badSpec }),
    });
    const badBody = await badRes.json();
    assert(!badRes.ok && String(badBody?.error || '').includes('[PERIKSA]'), `Expected [PERIKSA] rejection, got ${badRes.status} ${JSON.stringify(badBody)}`);

    // Confirm engine still healthy after error path
    const healthAfter = await (await fetch(`${stack.engineUrl}/api/health`, { headers: authHeaders })).json();
    assert(healthAfter.healthy === true, 'Engine unhealthy after rejected clip_id');

    console.log(
      `PASS rig-motion-library E2E: clips=${clips.length} | qaStatus=${report.status} | renderBytes=${outStat.size} | periksaReject=OK`,
    );
  } finally {
    await stack.stop();
  }
}

main().catch((err) => {
  console.error(`FAIL rig-motion-library E2E: ${err.message}`);
  process.exit(1);
});
