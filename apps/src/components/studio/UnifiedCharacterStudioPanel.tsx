import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  Box,
  ChevronLeft,
  ChevronRight,
  Download,
  Grid,
  Layers,
  Loader2,
  Move,
  Palette,
  Pause,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  RotateCw,
  Scale,
  ShieldCheck,
  Sparkles,
  Trash2,
  Wind,
} from "lucide-react";
import {
  buildUnifiedScene,
  clampUnifiedTime,
  createClothPreviewSolver,
  DEFAULT_CHARACTER_ACTIONS,
  editUnifiedScene,
  evaluateUnifiedScene,
  exportUnifiedSceneGlb,
  fetchUnifiedSceneMesh,
  formatUnifiedTimecode,
  pickUnifiedSceneEntity,
  renderUnifiedSceneFrame,
  stepUnifiedFrame,
  type BoneKeyframe,
  type CharacterActionKind,
  type CharacterActionSequence,
  type CharacterActionStep,
  type UnifiedBuildResponse,
  type UnifiedEvaluateResponse,
  type UnifiedExportResponse,
  type UnifiedRenderBackend,
} from "../../lib/unifiedSceneClient";
import {
  buildViewProjMatrix,
  computeAxisDragDelta,
  computeStudioCamera,
  hitTestGizmoAxis,
  UnifiedWebglViewport,
  type GizmoAxis,
  type Vec3Tuple,
} from "../../lib/studio/unifiedWebglViewport";

const ACTION_VERBS: CharacterActionKind[] = [
  "idle",
  "walk",
  "run",
  "turn",
  "look_at",
  "look_around",
  "raise_hand",
  "bend",
  "squat",
  "stop",
];

const MATERIAL_PRESETS = [
  "woven_plain",
  "draped_weave",
  "matte_subsurface",
  "anisotropic_fiber",
  "anisotropic_alloy",
  "pebbled_hide",
  "veined_mineral",
];

type GizmoMode = "translate" | "rotate" | "scale";

function rgb01ToHex(rgb?: [number, number, number, number]): string {
  if (!rgb) return "#b8bcc4";
  const toByte = (v: number) =>
    Math.max(0, Math.min(255, Math.round(v * 255)))
      .toString(16)
      .padStart(2, "0");
  return `#${toByte(rgb[0])}${toByte(rgb[1])}${toByte(rgb[2])}`;
}

function hexToRgb01(hex: string): [number, number, number] {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) return [0.75, 0.75, 0.78];
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  return [r, g, b];
}

export const UnifiedCharacterStudioPanel: React.FC = () => {
  const [scene, setScene] = useState<UnifiedBuildResponse | null>(null);
  const [evalState, setEvalState] = useState<UnifiedEvaluateResponse | null>(null);
  const [building, setBuilding] = useState(false);
  const [rendering, setRendering] = useState(false);
  const [editing, setEditing] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [isPlaying, setIsPlaying] = useState(false);
  const [timeSec, setTimeSec] = useState(0.8);

  // Interactive 3D camera state (Orbit + Pitch + Zoom + Pan)
  const [orbitDeg, setOrbitDeg] = useState(20);
  const [pitchDeg, setPitchDeg] = useState(8);
  const [cameraDist, setCameraDist] = useState(3.1);
  const [cameraPan, setCameraPan] = useState<[number, number]>([0, 0]);
  const [renderBump, setRenderBump] = useState(0);

  const [promptInput, setPromptInput] = useState("");
  const [actionSequence, setActionSequence] = useState<CharacterActionSequence>(
    DEFAULT_CHARACTER_ACTIONS
  );
  const [newActionVerb, setNewActionVerb] = useState<CharacterActionKind>("squat");

  const [backend, setBackend] = useState<UnifiedRenderBackend>("webgl2");
  const [clothEnabled, setClothEnabled] = useState(true);
  const [ragdollEnabled, setRagdollEnabled] = useState(false);
  const [transparentBg, setTransparentBg] = useState(false);
  const [boneKeyframes, setBoneKeyframes] = useState<BoneKeyframe[]>([]);
  const [kfBone, setKfBone] = useState("head");
  const [kfYawDeg, setKfYawDeg] = useState(25);
  const [clothSimDisp, setClothSimDisp] = useState<number>(0);
  const [clothBackendLabel, setClothBackendLabel] = useState<string>("cpu-xpbd-fallback");
  const [previewSrc, setPreviewSrc] = useState<string | null>(null);
  const [renderMeta, setRenderMeta] = useState<string | null>(null);
  const [exportResult, setExportResult] = useState<UnifiedExportResponse | null>(null);
  const [selectedEntityId, setSelectedEntityId] = useState<string | null>(null);
  const [gizmoMode, setGizmoMode] = useState<GizmoMode>("translate");
  const [activeGizmoAxis, setActiveGizmoAxis] = useState<GizmoAxis | null>(null);
  const [matColorHex, setMatColorHex] = useState("#9e2e38");
  const [matRoughness, setMatRoughness] = useState(0.6);
  const [matMetallic, setMatMetallic] = useState(0.05);
  const [matPreset, setMatPreset] = useState("woven_plain");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const clothSolverRef = useRef<ReturnType<typeof createClothPreviewSolver> | null>(null);
  const bodyCapsulesRef = useRef<UnifiedEvaluateResponse["bodyCapsules"]>(undefined);
  const clothPinTargetsRef = useRef<Record<string, [number, number, number][]>>({});
  const viewportImgRef = useRef<HTMLImageElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const glViewportRef = useRef<UnifiedWebglViewport | null>(null);
  const gizmoDragOffsetRef = useRef<Vec3Tuple>([0, 0, 0]);

  const cameraStateRef = useRef({ orbitDeg, pitchDeg, distance: cameraDist, pan: cameraPan });
  cameraStateRef.current = { orbitDeg, pitchDeg, distance: cameraDist, pan: cameraPan };
  const selectedEntityRef = useRef<string | null>(selectedEntityId);
  selectedEntityRef.current = selectedEntityId;
  const activeGizmoAxisRef = useRef<GizmoAxis | null>(activeGizmoAxis);
  activeGizmoAxisRef.current = activeGizmoAxis;
  const clothEnabledRef = useRef<boolean>(clothEnabled);
  clothEnabledRef.current = clothEnabled;
  const transparentBgRef = useRef<boolean>(transparentBg);
  transparentBgRef.current = transparentBg;

  const dragRef = useRef<{
    active: boolean;
    moved: boolean;
    mode: "orbit" | "pan" | "gizmo";
    gizmoAxis?: GizmoAxis;
    startX: number;
    startY: number;
    prevX: number;
    prevY: number;
    initOrbit: number;
    initPitch: number;
    initPan: [number, number];
  } | null>(null);

  const handleBuild = useCallback(async (overridePrompt?: string) => {
    setBuilding(true);
    setErrorMsg(null);
    setExportResult(null);
    try {
      const cleanPrompt = (overridePrompt ?? "").trim();
      const built = await buildUnifiedScene({
        objectId: cleanPrompt ? "prompted_character" : "hero_character",
        prompt: cleanPrompt || undefined,
        conditionTorso: true,
        bakeMaterials: true,
        sequence: cleanPrompt ? undefined : actionSequence,
      });
      setScene(built);
      setRagdollEnabled(Boolean(built.ragdollEnabled));
      setBoneKeyframes(built.boneKeyframes ?? []);
      if (built.sequence && built.sequence.sequence.length > 0) {
        setActionSequence(built.sequence);
      }
      setSelectedEntityId(built.entities[0]?.id ?? null);
      clothSolverRef.current?.adapter.dispose();
      clothSolverRef.current = null;
      if (built.clothBindings.length > 0) {
        const solver = createClothPreviewSolver(built.clothBindings[0]);
        clothSolverRef.current = solver;
        setClothBackendLabel(solver.adapter.backend);
        void solver.adapter.initWebGPU().then((ok) => {
          if (ok && clothSolverRef.current === solver) {
            setClothBackendLabel(solver.adapter.backend);
          }
        });
      }
      const ev = await evaluateUnifiedScene({
        sceneId: built.sceneId,
        timeS: 0.8,
        stepPhysics: true,
        stepCloth: true,
      });
      setEvalState(ev);
      bodyCapsulesRef.current = ev.bodyCapsules;
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Gagal membangun Unified 3D Character");
    } finally {
      setBuilding(false);
    }
  }, [actionSequence]);

  useEffect(() => {
    void handleBuild();
    return () => {
      clothSolverRef.current?.adapter.dispose();
      clothSolverRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const selectedEntity = scene?.entities.find((e) => e.id === selectedEntityId) ?? null;

  useEffect(() => {
    if (!selectedEntity) return;
    setMatColorHex(rgb01ToHex(selectedEntity.baseColor));
    setMatRoughness(selectedEntity.roughness ?? 0.55);
    setMatMetallic(selectedEntity.metallic ?? 0.05);
  }, [selectedEntity]);

  const duration = scene?.durationSec ?? actionSequence.duration;

  // Mount/unmount 60fps WebGL2 client viewport + live tinyNeDO cloth streaming
  useEffect(() => {
    if (backend !== "webgl2" || !canvasRef.current) return;
    let vp: UnifiedWebglViewport;
    try {
      vp = new UnifiedWebglViewport(canvasRef.current);
      glViewportRef.current = vp;
    } catch {
      // Headless / WebGL2-unavailable environment: fall back cleanly to server wgpu
      setBackend("wgpu");
      return;
    }

    let rafId = 0;
    let prev = performance.now();
    let frameCounter = 0;
    const loop = (now: number) => {
      const dt = Math.min((now - prev) / 1000, 0.05);
      prev = now;
      if (clothEnabledRef.current && clothSolverRef.current) {
        const solver = clothSolverRef.current;
        const pins = clothPinTargetsRef.current[solver.entityId];
        const st = solver.stepPreview(
          dt,
          Math.sin(now * 0.0025) * 0.35,
          bodyCapsulesRef.current,
          pins
        );
        vp.updateClothGeometry(solver.entityId, st.positions, solver.indices);
        frameCounter++;
        if (frameCounter % 12 === 0) {
          setClothSimDisp(st.maxDisplacement);
        }
      }
      vp.render({
        camera: cameraStateRef.current,
        selectedEntityId: selectedEntityRef.current,
        activeGizmoAxis: activeGizmoAxisRef.current,
        dragOffset: gizmoDragOffsetRef.current,
        transparentBackground: transparentBgRef.current,
      });
      rafId = window.requestAnimationFrame(loop);
    };
    rafId = window.requestAnimationFrame(loop);
    setRenderMeta("WEBGL2 60FPS · LIVE TINY-NEDO");

    return () => {
      window.cancelAnimationFrame(rafId);
      vp.dispose();
      glViewportRef.current = null;
    };
  }, [backend]);

  // Fetch evaluated 3D mesh snapshot for 60fps WebGL2 mode (does NOT refetch on camera orbit/pan/zoom!)
  useEffect(() => {
    if (!scene || backend !== "webgl2") return;
    const ctrl = new AbortController();
    const timer = window.setTimeout(async () => {
      try {
        const safeT = clampUnifiedTime(timeSec, duration);
        const [ev, mesh] = await Promise.all([
          evaluateUnifiedScene({
            sceneId: scene.sceneId,
            timeS: safeT,
            stepPhysics: ragdollEnabled,
            stepCloth: false,
          }),
          fetchUnifiedSceneMesh({
            sceneId: scene.sceneId,
            timeS: safeT,
            signal: ctrl.signal,
          }),
        ]);
        if (ctrl.signal.aborted) return;
        setEvalState(ev);
        bodyCapsulesRef.current = mesh.bodyCapsules;
        clothPinTargetsRef.current = mesh.clothPinTargets;
        glViewportRef.current?.uploadParts(mesh.parts);
      } catch (err) {
        if (!ctrl.signal.aborted) {
          setErrorMsg(err instanceof Error ? err.message : "Sync mesh 3D gagal");
        }
      }
    }, isPlaying ? 75 : 35);

    return () => {
      ctrl.abort();
      window.clearTimeout(timer);
    };
  }, [scene, timeSec, duration, backend, isPlaying, renderBump, ragdollEnabled]);

  // Timeline playback loop (`AT-11`)
  useEffect(() => {
    if (!isPlaying || !scene) return;
    let rafId = 0;
    let prev = performance.now();
    const tick = (now: number) => {
      const dt = Math.min((now - prev) / 1000, 0.1);
      prev = now;
      setTimeSec((t) => {
        const next = t + dt;
        return next >= duration ? 0 : next;
      });
      if (backend !== "webgl2" && clothEnabled && clothSolverRef.current) {
        const st = clothSolverRef.current.stepPreview(
          dt,
          Math.sin(now * 0.003) * 0.25,
          bodyCapsulesRef.current
        );
        setClothSimDisp(st.maxDisplacement);
      }
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [isPlaying, scene, duration, clothEnabled, backend]);

  // Server-rendered PNG sync for `wgpu` GPU Final & `Jolteon` CPU backends
  useEffect(() => {
    if (!scene || backend === "webgl2") return;
    const ctrl = new AbortController();
    const timer = window.setTimeout(async () => {
      setRendering(true);
      try {
        const safeT = clampUnifiedTime(timeSec, duration);
        const [ev, rendered] = await Promise.all([
          evaluateUnifiedScene({
            sceneId: scene.sceneId,
            timeS: safeT,
            stepPhysics: ragdollEnabled,
            stepCloth: clothEnabled,
          }),
          renderUnifiedSceneFrame({
            sceneId: scene.sceneId,
            timeS: safeT,
            width: backend === "jolteon" ? 240 : 384,
            height: backend === "jolteon" ? 288 : 448,
            backend,
            spp: backend === "jolteon" ? 1 : undefined,
            cameraOrbitDeg: orbitDeg,
            cameraPitchDeg: pitchDeg,
            cameraDistance: cameraDist,
            cameraPan,
            transparentBackground: transparentBg,
            signal: ctrl.signal,
          }),
        ]);
        if (ctrl.signal.aborted) return;
        setEvalState(ev);
        bodyCapsulesRef.current = ev.bodyCapsules;
        setPreviewSrc(`data:image/png;base64,${rendered.pngBase64}`);
        setRenderMeta(
          `${rendered.backend.toUpperCase()} · ${rendered.width}x${rendered.height} · ${rendered.renderMs}ms`
        );
      } catch (err) {
        if (!ctrl.signal.aborted) {
          setErrorMsg(err instanceof Error ? err.message : "Render preview gagal");
        }
      } finally {
        if (!ctrl.signal.aborted) setRendering(false);
      }
    }, isPlaying ? 180 : 85);

    return () => {
      ctrl.abort();
      window.clearTimeout(timer);
    };
  }, [
    scene,
    timeSec,
    duration,
    orbitDeg,
    pitchDeg,
    cameraDist,
    cameraPan,
    backend,
    clothEnabled,
    ragdollEnabled,
    transparentBg,
    isPlaying,
    renderBump,
  ]);

  const handleViewportPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    // In WebGL2 mode, check direct hit on the 3D X/Y/Z Transform Gizmo arrows first
    if (backend === "webgl2" && canvasRef.current && glViewportRef.current && selectedEntityId) {
      const origin = glViewportRef.current.getEntityCentroid(selectedEntityId);
      if (origin) {
        const rect = canvasRef.current.getBoundingClientRect();
        const mx = e.clientX - rect.left;
        const my = e.clientY - rect.top;
        const cam = computeStudioCamera(cameraStateRef.current);
        const vp = buildViewProjMatrix(cam, rect.width / Math.max(1, rect.height));
        const hitAxis = hitTestGizmoAxis(mx, my, origin, vp, rect.width, rect.height);
        if (hitAxis !== null) {
          setActiveGizmoAxis(hitAxis);
          gizmoDragOffsetRef.current = [0, 0, 0];
          dragRef.current = {
            active: true,
            moved: false,
            mode: "gizmo",
            gizmoAxis: hitAxis,
            startX: e.clientX,
            startY: e.clientY,
            prevX: e.clientX,
            prevY: e.clientY,
            initOrbit: orbitDeg,
            initPitch: pitchDeg,
            initPan: cameraPan,
          };
          return;
        }
      }
    }

    const isPan = e.shiftKey || e.button === 1 || e.button === 2;
    dragRef.current = {
      active: true,
      moved: false,
      mode: isPan ? "pan" : "orbit",
      startX: e.clientX,
      startY: e.clientY,
      prevX: e.clientX,
      prevY: e.clientY,
      initOrbit: orbitDeg,
      initPitch: pitchDeg,
      initPan: cameraPan,
    };
  };

  const handleViewportPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || !drag.active) return;
    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;
    if (Math.hypot(dx, dy) > 4) {
      drag.moved = true;
    }
    if (!drag.moved) return;

    if (drag.mode === "gizmo" && drag.gizmoAxis !== undefined && canvasRef.current && glViewportRef.current) {
      const origin = glViewportRef.current.getEntityCentroid(selectedEntityId);
      if (origin) {
        const rect = canvasRef.current.getBoundingClientRect();
        const cam = computeStudioCamera(cameraStateRef.current);
        const vp = buildViewProjMatrix(cam, rect.width / Math.max(1, rect.height));
        const stepDx = e.clientX - drag.prevX;
        const stepDy = e.clientY - drag.prevY;
        const delta = computeAxisDragDelta(drag.gizmoAxis, stepDx, stepDy, origin, vp, rect.width, rect.height);
        const nextOff: Vec3Tuple = [...gizmoDragOffsetRef.current];
        nextOff[drag.gizmoAxis] += delta;
        gizmoDragOffsetRef.current = nextOff;
      }
      drag.prevX = e.clientX;
      drag.prevY = e.clientY;
      return;
    }

    if (drag.mode === "orbit") {
      setOrbitDeg(Math.round((drag.initOrbit - dx * 0.6) % 360));
      setPitchDeg(Math.max(-65, Math.min(70, Math.round(drag.initPitch + dy * 0.45))));
    } else {
      const scale = cameraDist * 0.0025;
      setCameraPan([
        Number((drag.initPan[0] - dx * scale).toFixed(3)),
        Number((drag.initPan[1] + dy * scale).toFixed(3)),
      ]);
    }
    drag.prevX = e.clientX;
    drag.prevY = e.clientY;
  };

  const handleViewportPointerUp = async (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    dragRef.current = null;
    if (!drag) return;

    if (drag.mode === "gizmo") {
      const off = gizmoDragOffsetRef.current;
      gizmoDragOffsetRef.current = [0, 0, 0];
      setActiveGizmoAxis(null);
      const mag = Math.hypot(off[0], off[1], off[2]);
      if (mag > 0.003 && scene && selectedEntityId) {
        setEditing(true);
        try {
          const res = await editUnifiedScene({
            sceneId: scene.sceneId,
            entityId: selectedEntityId,
            translate: off,
            rebakeMaterial: false,
          });
          setScene((prev) =>
            prev
              ? {
                  ...prev,
                  entities: res.entities,
                  clothBindings: res.clothBindings ?? prev.clothBindings,
                  bakedMaterialCount: res.bakedMaterialCount,
                }
              : prev
          );
          if (res.clothBindings && res.clothBindings.length > 0 && selectedEntityId === res.clothBindings[0].entityId) {
            clothSolverRef.current?.adapter.dispose();
            const solver = createClothPreviewSolver(res.clothBindings[0]);
            clothSolverRef.current = solver;
            setClothBackendLabel(solver.adapter.backend);
            void solver.adapter.initWebGPU();
          }
          setRenderBump((n) => n + 1);
        } catch (err) {
          setErrorMsg(err instanceof Error ? err.message : "3D Gizmo drag gagal");
        } finally {
          setEditing(false);
        }
      }
      return;
    }

    if (drag.moved || !scene) return;
    const targetEl = backend === "webgl2" ? canvasRef.current : viewportImgRef.current;
    if (!targetEl) return;
    const rect = targetEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const u = (e.clientX - rect.left) / rect.width;
    const v = (e.clientY - rect.top) / rect.height;
    if (u < 0 || u > 1 || v < 0 || v > 1) return;
    try {
      const pick = await pickUnifiedSceneEntity({
        sceneId: scene.sceneId,
        timeS: clampUnifiedTime(timeSec, duration),
        u,
        v,
        aspect: rect.width / rect.height,
        cameraOrbitDeg: orbitDeg,
        cameraPitchDeg: pitchDeg,
        cameraDistance: cameraDist,
        cameraPan,
      });
      if (pick.entityId) {
        setSelectedEntityId(pick.entityId);
      }
    } catch {
      // Ignore transient pick errors during rebuild
    }
  };

  const handleViewportWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    e.preventDefault();
    setCameraDist((d) => Number(Math.max(1.2, Math.min(8.0, d + e.deltaY * 0.0025)).toFixed(2)));
  };

  const handleGizmoStep = async (axis: 0 | 1 | 2, sign: -1 | 1) => {
    if (!scene || !selectedEntityId) return;
    setEditing(true);
    setErrorMsg(null);
    try {
      const payload: Parameters<typeof editUnifiedScene>[0] = {
        sceneId: scene.sceneId,
        entityId: selectedEntityId,
        rebakeMaterial: false,
      };
      if (gizmoMode === "translate") {
        const delta: [number, number, number] = [0, 0, 0];
        delta[axis] = sign * 0.04;
        payload.translate = delta;
      } else if (gizmoMode === "rotate") {
        const delta: [number, number, number] = [0, 0, 0];
        delta[axis] = sign * 12;
        payload.rotateDeg = delta;
      } else {
        const sc: [number, number, number] = [1, 1, 1];
        sc[axis] = sign > 0 ? 1.08 : 0.92;
        payload.scale = sc;
      }
      const res = await editUnifiedScene(payload);
      setScene((prev) =>
        prev
          ? {
              ...prev,
              entities: res.entities,
              clothBindings: res.clothBindings ?? prev.clothBindings,
              bakedMaterialCount: res.bakedMaterialCount,
            }
          : prev
      );
      if (res.clothBindings && res.clothBindings.length > 0) {
        clothSolverRef.current?.adapter.dispose();
        const solver = createClothPreviewSolver(res.clothBindings[0]);
        clothSolverRef.current = solver;
        setClothBackendLabel(solver.adapter.backend);
        void solver.adapter.initWebGPU().then((ok) => {
          if (ok && clothSolverRef.current === solver) {
            setClothBackendLabel(solver.adapter.backend);
          }
        });
      }
      setRenderBump((n) => n + 1);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Transform gizmo gagal");
    } finally {
      setEditing(false);
    }
  };

  const handleApplyMaterial = async () => {
    if (!scene || !selectedEntityId) return;
    setEditing(true);
    setErrorMsg(null);
    try {
      const res = await editUnifiedScene({
        sceneId: scene.sceneId,
        entityId: selectedEntityId,
        material: {
          baseColor: hexToRgb01(matColorHex),
          roughness: matRoughness,
          metallic: matMetallic,
          preset: matPreset,
        },
        rebakeMaterial: true,
      });
      setScene((prev) =>
        prev
          ? { ...prev, entities: res.entities, bakedMaterialCount: res.bakedMaterialCount }
          : prev
      );
      setRenderBump((n) => n + 1);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Update material gagal");
    } finally {
      setEditing(false);
    }
  };

  const commitSequence = async (steps: CharacterActionStep[]) => {
    let cursor = 0;
    const normalized = steps.map((s) => {
      const len = Math.max(0.25, Number((s.end - s.start).toFixed(2)));
      const next: CharacterActionStep = {
        ...s,
        start: Number(cursor.toFixed(2)),
        end: Number((cursor + len).toFixed(2)),
      };
      cursor += len;
      return next;
    });
    const nextSeq: CharacterActionSequence = {
      actor: scene?.objectId ?? actionSequence.actor,
      duration: Math.max(0.5, Number(cursor.toFixed(2))),
      sequence: normalized,
    };
    setActionSequence(nextSeq);
    if (!scene) return;
    setEditing(true);
    try {
      const res = await editUnifiedScene({
        sceneId: scene.sceneId,
        sequence: nextSeq,
        rebakeMaterial: false,
      });
      setScene((prev) => (prev ? { ...prev, durationSec: res.durationSec } : prev));
      setRenderBump((n) => n + 1);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Update timeline gagal");
    } finally {
      setEditing(false);
    }
  };

  const handleAddActionStep = () => {
    const lastEnd = actionSequence.sequence[actionSequence.sequence.length - 1]?.end ?? 0;
    const added: CharacterActionStep = {
      action: newActionVerb,
      start: lastEnd,
      end: lastEnd + 1.0,
      speed: newActionVerb === "run" ? 2.2 : newActionVerb === "walk" ? 1.15 : undefined,
      direction: newActionVerb === "walk" || newActionVerb === "run" ? [0, 1, 0] : undefined,
      targetDirection: newActionVerb === "look_at" ? [1, 0, 0.25] : undefined,
    };
    void commitSequence([...actionSequence.sequence, added]);
  };

  const handleRemoveActionStep = (index: number) => {
    if (actionSequence.sequence.length <= 1) return;
    void commitSequence(actionSequence.sequence.filter((_, i) => i !== index));
  };

  const handleToggleRagdoll = async () => {
    if (!scene) return;
    const next = !ragdollEnabled;
    setEditing(true);
    setErrorMsg(null);
    try {
      const res = await editUnifiedScene({
        sceneId: scene.sceneId,
        ragdollEnabled: next,
        rebakeMaterial: false,
      });
      setRagdollEnabled(Boolean(res.ragdollEnabled));
      if (next) {
        // Step Jolt ragdoll immediately so visible collapse shows on toggle
        const ev = await evaluateUnifiedScene({
          sceneId: scene.sceneId,
          timeS: clampUnifiedTime(timeSec, duration),
          stepPhysics: true,
          stepCloth: clothEnabled,
        });
        setEvalState(ev);
      }
      setRenderBump((n) => n + 1);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Toggle ragdoll gagal");
    } finally {
      setEditing(false);
    }
  };

  const commitBoneKeyframes = async (nextKeys: BoneKeyframe[]) => {
    setBoneKeyframes(nextKeys);
    if (!scene) return;
    setEditing(true);
    setErrorMsg(null);
    try {
      const res = await editUnifiedScene({
        sceneId: scene.sceneId,
        boneKeyframes: nextKeys,
        rebakeMaterial: false,
      });
      setBoneKeyframes(res.boneKeyframes ?? nextKeys);
      setRenderBump((n) => n + 1);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Update bone keyframe gagal");
    } finally {
      setEditing(false);
    }
  };

  const handleAddBoneKeyframe = () => {
    const t = Number(clampUnifiedTime(timeSec, duration).toFixed(2));
    const entry: BoneKeyframe = {
      bone: kfBone,
      timeS: t,
      rotationDeg: [0, 0, kfYawDeg],
      ease: "smoothstep",
    };
    const filtered = boneKeyframes.filter(
      (k) => !(k.bone === entry.bone && Math.abs(k.timeS - entry.timeS) < 0.02)
    );
    void commitBoneKeyframes([...filtered, entry]);
  };

  const handleStepFrame = (deltaFrames: number) => {
    setIsPlaying(false);
    setTimeSec((prev) => stepUnifiedFrame(prev, deltaFrames, duration, 30));
  };

  const handleExportGlb = async () => {
    if (!scene) return;
    setExporting(true);
    setErrorMsg(null);
    try {
      const out = await exportUnifiedSceneGlb({
        sceneId: scene.sceneId,
        format: "glb",
        timeS: timeSec,
        outputPath: `exports/${scene.objectId}.glb`,
      });
      setExportResult(out);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Export GLB gagal");
    } finally {
      setExporting(false);
    }
  };

  return (
    <div
      data-testid="unified-character-studio-panel"
      className="flex-1 min-h-0 flex flex-col gap-2.5 overflow-y-auto"
    >
      {/* Top Toolbar + Natural-Language AI Prompt Bar */}
      <div className="flex flex-col gap-2 px-3 py-2 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <Box className="w-3.5 h-3.5 text-[#cf6613] shrink-0" />
            <span className="text-xs font-semibold">Unified 3D Character</span>
            {scene && (
              <span className="px-2 py-0.5 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono text-[var(--text-secondary)]">
                {scene.entities.length} parts · {scene.rigHygiene.boneCount} bones · {scene.bakedMaterialCount} PBR
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 flex-wrap">
            <select
              aria-label="Backend Render 3D"
              value={backend}
              onChange={(e) => setBackend(e.target.value as UnifiedRenderBackend)}
              className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)]"
            >
              <option value="webgl2">WebGL2 60fps + tinyNeDO</option>
              <option value="wgpu">wgpu GPU Final</option>
              <option value="jolteon">Jolteon CPU</option>
            </select>

            <button
              type="button"
              onClick={() => setClothEnabled((v) => !v)}
              className={`h-7 px-2.5 rounded-[var(--radius-control)] border text-[11px] inline-flex items-center gap-1 cursor-pointer ${
                clothEnabled
                  ? "border-[#cf6613]/60 bg-[#cf6613]/15 text-[var(--text-primary)]"
                  : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
              }`}
              title={`Cloth adapter: ${clothBackendLabel}`}
            >
              <Wind className="w-3 h-3" />
              <span>Cloth</span>
            </button>

            <button
              type="button"
              data-testid="unified-ragdoll-toggle"
              disabled={!scene || editing}
              onClick={() => void handleToggleRagdoll()}
              className={`h-7 px-2.5 rounded-[var(--radius-control)] border text-[11px] inline-flex items-center gap-1 cursor-pointer disabled:opacity-50 ${
                ragdollEnabled
                  ? "border-[#cf6613]/60 bg-[#cf6613]/20 text-[var(--text-primary)]"
                  : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
              }`}
              title="Aktifkan/nonaktifkan Jolt Ragdoll Physics"
            >
              <Activity className="w-3 h-3" />
              <span>Ragdoll</span>
            </button>

            <button
              type="button"
              data-testid="unified-transparent-bg-toggle"
              onClick={() => setTransparentBg((v) => !v)}
              className={`h-7 px-2.5 rounded-[var(--radius-control)] border text-[11px] inline-flex items-center gap-1 cursor-pointer ${
                transparentBg
                  ? "border-[#cf6613]/60 bg-[#cf6613]/15 text-[var(--text-primary)]"
                  : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
              }`}
              title="Render dengan background transparan (Alpha=0)"
            >
              <Grid className="w-3 h-3" />
              <span>Alpha BG</span>
            </button>

            <button
              type="button"
              onClick={() => {
                setOrbitDeg(20);
                setPitchDeg(8);
                setCameraDist(3.1);
                setCameraPan([0, 0]);
              }}
              className="h-7 px-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-secondary)] inline-flex items-center gap-1 cursor-pointer"
              title="Reset Orbit/Pan/Zoom"
            >
              <RotateCcw className="w-3 h-3" />
              <span>Cam</span>
            </button>

            <button
              type="button"
              onClick={() => void handleBuild(promptInput)}
              disabled={building}
              className="h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer disabled:opacity-50"
            >
              <RefreshCw className={`w-3 h-3 ${building ? "animate-spin" : ""}`} />
              <span>Rebuild</span>
            </button>

            <button
              type="button"
              onClick={() => void handleExportGlb()}
              disabled={!scene || exporting}
              className="h-7 px-3 rounded-[var(--radius-control)] bg-[#cf6613] text-white text-[11px] font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
            >
              {exporting ? <Loader2 className="w-3 h-3 animate-spin" /> : <Download className="w-3 h-3" />}
              <span>Export GLB</span>
            </button>
          </div>
        </div>

        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleBuild(promptInput);
          }}
          className="flex items-center gap-1.5"
        >
          <input
            type="text"
            aria-label="Prompt Karakter & Aksi 3D"
            value={promptInput}
            onChange={(e) => setPromptInput(e.target.value)}
            placeholder="Prompt AI: mis. knight in blue cloak with silver hair walking, squatting, raising hand..."
            className="flex-1 h-7 px-2.5 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)]"
          />
          <button
            type="submit"
            disabled={building}
            className="h-7 px-2.5 rounded-[var(--radius-control)] border border-[#cf6613]/60 bg-[#cf6613]/15 text-[11px] text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer disabled:opacity-50"
          >
            <Sparkles className="w-3 h-3 text-[#cf6613]" />
            <span>Generate</span>
          </button>
        </form>
      </div>

      {/* Main Split: Interactive 3D Viewport + Inspector */}
      <div className="flex-1 min-h-[280px] grid grid-cols-1 lg:grid-cols-[1fr_290px] gap-2.5">
        {/* Interactive Viewport (WebGL2 60fps Canvas + Live tinyNeDO + 3D Gizmo OR Server wgpu/Jolteon PNG) */}
        <div
          onPointerDown={handleViewportPointerDown}
          onPointerMove={handleViewportPointerMove}
          onPointerUp={(e) => void handleViewportPointerUp(e)}
          onWheel={handleViewportWheel}
          onContextMenu={(e) => e.preventDefault()}
          className="flex flex-col items-center justify-center rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] relative overflow-hidden p-2 min-h-[280px] select-none cursor-grab active:cursor-grabbing"
          style={
            transparentBg
              ? {
                  backgroundImage:
                    "linear-gradient(45deg, rgba(148,163,184,0.16) 25%, transparent 25%), linear-gradient(-45deg, rgba(148,163,184,0.16) 25%, transparent 25%), linear-gradient(45deg, transparent 75%, rgba(148,163,184,0.16) 75%), linear-gradient(-45deg, transparent 75%, rgba(148,163,184,0.16) 75%)",
                  backgroundSize: "16px 16px",
                  backgroundPosition: "0 0, 0 8px, 8px -8px, -8px 0px",
                }
              : undefined
          }
          title="Drag: Orbit · Shift/Right-Drag: Pan · Wheel: Zoom · Click: Pick 3D Part · Drag X/Y/Z Arrows: 3D Gizmo"
        >
          {backend === "webgl2" ? (
            <canvas
              ref={canvasRef}
              width={560}
              height={420}
              className="w-full h-full max-h-[420px] rounded-[var(--radius-control)] object-contain"
            />
          ) : building && !previewSrc ? (
            <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
              <Loader2 className="w-4 h-4 animate-spin" />
              <span>Membangun Forma + Hullyeah + BoneDry + Material Core...</span>
            </div>
          ) : previewSrc ? (
            <img
              ref={viewportImgRef}
              src={previewSrc}
              alt="Unified 3D Character Viewport"
              draggable={false}
              className="max-w-full max-h-full object-contain rounded-[var(--radius-control)] pointer-events-none"
            />
          ) : (
            <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
              <Sparkles className="w-4 h-4" />
              <span>Klik Rebuild untuk memulai Unified 3D Character</span>
            </div>
          )}

          <span className="absolute top-2 left-2 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)]/90 border border-[var(--border-color)] text-[10px] font-mono text-[var(--text-secondary)]">
            Orbit {orbitDeg}° · Pitch {pitchDeg}° · Zoom {cameraDist.toFixed(1)}m
          </span>

          {renderMeta && (
            <span className="absolute bottom-2 left-2 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)]/90 border border-[var(--border-color)] text-[10px] font-mono text-[var(--text-secondary)]">
              {renderMeta}
            </span>
          )}
          {(rendering || editing || building) && (
            <span className="absolute top-2 right-2 px-2 py-0.5 rounded-[var(--radius-pill)] bg-[var(--bg-card)] border border-[var(--border-color)] text-[10px] text-[var(--text-secondary)] inline-flex items-center gap-1">
              <RefreshCw className="w-3 h-3 animate-spin" />
              {building ? "Build" : editing ? "Edit" : "Render"}
            </span>
          )}
        </div>

        {/* Inspector Sidebar: Entities + Transform Gizmo + Material Inspector */}
        <div className="flex flex-col gap-2 p-2.5 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)] text-[11px] overflow-y-auto max-h-[460px]">
          <div className="flex items-center justify-between">
            <span className="font-semibold inline-flex items-center gap-1">
              <Layers className="w-3.5 h-3.5 text-[#cf6613]" />
              Entities &amp; Gizmo
            </span>
            {scene?.rigHygiene.passed && (
              <span className="inline-flex items-center gap-0.5 text-[10px] text-emerald-400">
                <ShieldCheck className="w-3 h-3" />
                BoneDry OK
              </span>
            )}
          </div>

          {evalState && (
            <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-0.5 font-mono text-[10px]">
              <div>
                Jolt: {ragdollEnabled ? "RAGDOLL" : evalState.groundState} (y={evalState.footY.toFixed(2)})
              </div>
              <div>
                Cloth ({clothBackendLabel}): {Math.max(evalState.clothMaxDisplacement, clothSimDisp).toFixed(3)}m
              </div>
              <div>Active Bones: {evalState.motionAppliedBones.length}</div>
            </div>
          )}

          <div className="flex flex-wrap gap-1">
            {scene?.entities.map((ent) => (
              <button
                key={ent.id}
                type="button"
                onClick={() => setSelectedEntityId(ent.id)}
                className={`px-1.5 py-0.5 rounded border text-[10px] font-mono cursor-pointer ${
                  selectedEntityId === ent.id
                    ? "border-[#cf6613] bg-[#cf6613]/15 text-[var(--text-primary)]"
                    : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
                }`}
              >
                {ent.id}
              </button>
            ))}
          </div>

          {selectedEntity && (
            <>
              <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono space-y-0.5">
                <div className="font-semibold text-[var(--text-primary)]">{selectedEntity.id}</div>
                <div>type: {selectedEntity.partType} · rev: {selectedEntity.meshRevision}</div>
                <div>rig: {selectedEntity.rigGroup ?? "none"} · PBR: {selectedEntity.hasBakedMaterial ? "baked" : "raw"}</div>
                {selectedEntity.conditioningProvenance && (
                  <div className="text-emerald-400">
                    Hullyeah ({selectedEntity.conditioningProvenance.operation}): {selectedEntity.conditioningProvenance.outputVerts}v / {selectedEntity.conditioningProvenance.outputFaces}f · UV {selectedEntity.conditioningProvenance.preservedUvs ? "OK" : "rebuilt"}
                  </div>
                )}
              </div>

              {/* Transform Gizmo */}
              <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-1.5">
                <div className="flex items-center justify-between gap-1">
                  <span className="text-[10px] font-semibold">Transform Gizmo</span>
                  <div className="flex gap-1">
                    {(
                      [
                        ["translate", Move, "Move"],
                        ["rotate", RotateCw, "Rotate"],
                        ["scale", Scale, "Scale"],
                      ] as const
                    ).map(([mode, Icon, label]) => (
                      <button
                        key={mode}
                        type="button"
                        onClick={() => setGizmoMode(mode)}
                        className={`px-1.5 py-0.5 rounded border text-[10px] inline-flex items-center gap-0.5 cursor-pointer ${
                          gizmoMode === mode
                            ? "border-[#cf6613] bg-[#cf6613]/20 text-[var(--text-primary)]"
                            : "border-[var(--border-color)] text-[var(--text-secondary)]"
                        }`}
                        title={label}
                      >
                        <Icon className="w-2.5 h-2.5" />
                      </button>
                    ))}
                  </div>
                </div>
                <div className="grid grid-cols-3 gap-1 font-mono text-[10px]">
                  {(["X", "Y", "Z"] as const).map((axisLabel, axisIdx) => (
                    <div key={axisLabel} className="flex items-center justify-between gap-0.5">
                      <button
                        type="button"
                        disabled={editing}
                        onClick={() => void handleGizmoStep(axisIdx as 0 | 1 | 2, -1)}
                        className="px-1.5 py-0.5 rounded border border-[var(--border-color)] bg-[var(--bg-panel)] cursor-pointer disabled:opacity-50"
                      >
                        -{axisLabel}
                      </button>
                      <button
                        type="button"
                        disabled={editing}
                        onClick={() => void handleGizmoStep(axisIdx as 0 | 1 | 2, 1)}
                        className="px-1.5 py-0.5 rounded border border-[var(--border-color)] bg-[var(--bg-panel)] cursor-pointer disabled:opacity-50"
                      >
                        +{axisLabel}
                      </button>
                    </div>
                  ))}
                </div>
              </div>

              {/* Material Parameter Inspector */}
              <div className="p-2 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] space-y-1.5 text-[10px]">
                <div className="flex items-center justify-between">
                  <span className="font-semibold inline-flex items-center gap-1">
                    <Palette className="w-3 h-3 text-[#cf6613]" />
                    Material Inspector
                  </span>
                  <input
                    type="color"
                    aria-label="Warna Material"
                    value={matColorHex}
                    onChange={(e) => setMatColorHex(e.target.value)}
                    className="w-6 h-5 rounded border border-[var(--border-color)] bg-transparent cursor-pointer"
                  />
                </div>
                <select
                  aria-label="Preset Material Core"
                  value={matPreset}
                  onChange={(e) => setMatPreset(e.target.value)}
                  className="w-full h-6 px-1.5 rounded border border-[var(--border-color)] bg-[var(--bg-panel)] font-mono text-[10px]"
                >
                  {MATERIAL_PRESETS.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </select>
                <div className="flex items-center justify-between gap-2 font-mono">
                  <span>Rough {matRoughness.toFixed(2)}</span>
                  <input
                    type="range"
                    aria-label="Roughness Material"
                    min={0.05}
                    max={1}
                    step={0.05}
                    value={matRoughness}
                    onChange={(e) => setMatRoughness(Number(e.target.value))}
                    className="w-24 accent-[#cf6613]"
                  />
                </div>
                <div className="flex items-center justify-between gap-2 font-mono">
                  <span>Metal {matMetallic.toFixed(2)}</span>
                  <input
                    type="range"
                    aria-label="Metallic Material"
                    min={0}
                    max={1}
                    step={0.05}
                    value={matMetallic}
                    onChange={(e) => setMatMetallic(Number(e.target.value))}
                    className="w-24 accent-[#cf6613]"
                  />
                </div>
                <button
                  type="button"
                  disabled={editing}
                  onClick={() => void handleApplyMaterial()}
                  className="w-full h-6 rounded border border-[#cf6613]/60 bg-[#cf6613]/15 text-[var(--text-primary)] font-medium cursor-pointer disabled:opacity-50"
                >
                  Apply &amp; Re-Bake PBR
                </button>
              </div>
            </>
          )}
        </div>
      </div>

      {/* Play / Pause / Scrub Timeline + Editable Action Tracks */}
      <div className="flex flex-col gap-1.5 px-3 py-2 rounded-[var(--radius-card)] border border-[var(--border-color)] bg-[var(--bg-panel)]">
        <div className="flex items-center gap-2">
          <button
            type="button"
            aria-label="Prev Frame 3D"
            onClick={() => handleStepFrame(-1)}
            disabled={!scene}
            className="w-7 h-7 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer disabled:opacity-50"
            title="Prev Frame (-1/30s)"
          >
            <ChevronLeft className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={isPlaying ? "Pause Timeline 3D" : "Play Timeline 3D"}
            onClick={() => setIsPlaying((p) => !p)}
            disabled={!scene}
            className="w-7 h-7 rounded-[var(--radius-control)] bg-[#cf6613] text-white inline-flex items-center justify-center cursor-pointer disabled:opacity-50"
          >
            {isPlaying ? <Pause className="w-3.5 h-3.5" /> : <Play className="w-3.5 h-3.5" />}
          </button>
          <button
            type="button"
            aria-label="Next Frame 3D"
            onClick={() => handleStepFrame(1)}
            disabled={!scene}
            className="w-7 h-7 rounded-[var(--radius-control)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer disabled:opacity-50"
            title="Next Frame (+1/30s)"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
          <span
            data-testid="unified-frame-readout"
            className="font-mono text-[11px] tabular-nums whitespace-nowrap"
          >
            {formatUnifiedTimecode(timeSec, 30)} · F{String(Math.round(timeSec * 30)).padStart(3, "0")}
          </span>
          <input
            type="range"
            aria-label="Scrub Unified Character Timeline"
            min={0}
            max={duration}
            step={0.05}
            value={timeSec}
            onChange={(e) => {
              setIsPlaying(false);
              setTimeSec(Number(e.target.value));
            }}
            className="flex-1 accent-[#cf6613] cursor-pointer"
          />
          <span className="font-mono text-[11px] text-[var(--text-secondary)] tabular-nums">
            {duration.toFixed(1)}s
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1">
          {actionSequence.sequence.map((step, idx) => {
            const active = timeSec >= step.start && timeSec <= step.end;
            return (
              <div
                key={`${step.action}-${idx}`}
                className={`inline-flex items-center gap-1 pl-2 pr-1 py-0.5 rounded-[var(--radius-pill)] border text-[10px] font-mono ${
                  active
                    ? "border-[#cf6613] bg-[#cf6613]/20 text-[var(--text-primary)]"
                    : "border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-secondary)]"
                }`}
              >
                <button
                  type="button"
                  onClick={() => {
                    setIsPlaying(false);
                    setTimeSec(step.start + 0.05);
                  }}
                  className="cursor-pointer"
                >
                  {step.action} ({step.start.toFixed(1)}–{step.end.toFixed(1)}s)
                </button>
                {actionSequence.sequence.length > 1 && (
                  <button
                    type="button"
                    aria-label={`Hapus aksi ${step.action}`}
                    onClick={() => handleRemoveActionStep(idx)}
                    className="opacity-60 hover:opacity-100 cursor-pointer"
                  >
                    <Trash2 className="w-2.5 h-2.5" />
                  </button>
                )}
              </div>
            );
          })}

          <div className="inline-flex items-center gap-1 ml-auto">
            <select
              aria-label="Tambah Aksi Animasi"
              value={newActionVerb}
              onChange={(e) => setNewActionVerb(e.target.value as CharacterActionKind)}
              className="h-6 px-1.5 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono"
            >
              {ACTION_VERBS.map((v) => (
                <option key={v} value={v}>
                  {v}
                </option>
              ))}
            </select>
            <button
              type="button"
              disabled={editing}
              onClick={handleAddActionStep}
              className="h-6 px-2 rounded border border-[#cf6613]/60 bg-[#cf6613]/15 text-[10px] inline-flex items-center gap-0.5 cursor-pointer disabled:opacity-50"
            >
              <Plus className="w-3 h-3" />
              <span>Track</span>
            </button>
          </div>
        </div>

        {/* Editable Per-Bone Keyframe Track (MVC §2.7) */}
        <div className="flex flex-wrap items-center gap-1 pt-1 border-t border-[var(--border-color)]/60">
          <span className="text-[10px] font-mono text-[var(--text-secondary)] mr-1">
            Bone Keys:
          </span>
          {boneKeyframes.map((kf, idx) => (
            <span
              key={`${kf.bone}-${kf.timeS}-${idx}`}
              className="inline-flex items-center gap-1 pl-1.5 pr-1 py-0.5 rounded-[var(--radius-pill)] border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono"
            >
              <button
                type="button"
                onClick={() => {
                  setIsPlaying(false);
                  setTimeSec(kf.timeS);
                }}
                className="cursor-pointer"
              >
                {kf.bone}@{kf.timeS.toFixed(2)}s ({kf.rotationDeg[2]}°)
              </button>
              <button
                type="button"
                aria-label={`Hapus keyframe ${kf.bone}`}
                onClick={() => void commitBoneKeyframes(boneKeyframes.filter((_, i) => i !== idx))}
                className="opacity-60 hover:opacity-100 cursor-pointer"
              >
                <Trash2 className="w-2.5 h-2.5" />
              </button>
            </span>
          ))}
          <div className="inline-flex items-center gap-1 ml-auto">
            <select
              aria-label="Bone Keyframe Target"
              value={kfBone}
              onChange={(e) => setKfBone(e.target.value)}
              className="h-6 px-1.5 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono"
            >
              {["head", "neck", "chest", "spine", "arm_r", "arm_l", "thigh_l", "thigh_r"].map(
                (b) => (
                  <option key={b} value={b}>
                    {b}
                  </option>
                )
              )}
            </select>
            <input
              type="number"
              aria-label="Sudut Keyframe Bone"
              value={kfYawDeg}
              onChange={(e) => setKfYawDeg(Number(e.target.value) || 0)}
              className="w-12 h-6 px-1 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] font-mono"
            />
            <button
              type="button"
              data-testid="unified-add-bone-keyframe"
              disabled={!scene || editing}
              onClick={handleAddBoneKeyframe}
              className="h-6 px-2 rounded border border-[var(--border-color)] bg-[var(--bg-card)] text-[10px] inline-flex items-center gap-0.5 cursor-pointer disabled:opacity-50"
            >
              <Plus className="w-3 h-3" />
              <span>Key</span>
            </button>
          </div>
        </div>
      </div>

      {errorMsg && (
        <div role="alert" className="p-2 rounded-[var(--radius-card)] border border-red-500/40 bg-red-500/10 text-xs text-red-400">
          {errorMsg}
        </div>
      )}

      {exportResult && (
        <div className="p-2 rounded-[var(--radius-card)] border border-emerald-500/40 bg-emerald-500/10 text-xs font-mono">
          GLB Validated ({exportResult.meshCount} meshes, {exportResult.byteLength} bytes)
          {exportResult.savedPath ? ` -> ${exportResult.savedPath}` : ""}
        </div>
      )}
    </div>
  );
};
