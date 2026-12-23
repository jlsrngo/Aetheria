
export interface PhysicsTab {
  id: string;
  label: string;
  kernel: string;
}

export const PHYSICS_TABS: PhysicsTab[] = [
  { id: "cloth", label: "Cloth", kernel: "K-SIM1 xpbd_softbody" },
  { id: "softbody", label: "Soft Body", kernel: "K-SIM2 softbody" },
  { id: "rigid_body", label: "Rigid Body", kernel: "K-SIM8 jolt_physics" },
  { id: "rigid_constraint", label: "Rigid Constraint", kernel: "K-SIM9 jolt_physics/joint" },
  { id: "fluid_domain", label: "Fluid Domain", kernel: "K-SIM5 fluid_liquid / K-SIM7 volume_sim" },
  { id: "fluid_flow", label: "Fluid Flow", kernel: "K-SIM5/K-SIM7 emitters" },
  { id: "fluid_effector", label: "Fluid Effector", kernel: "K-SIM5/K-SIM7 solids" },
  { id: "particles", label: "Particles + Boids", kernel: "K-SIM10/K-SIM11" },
  { id: "force_fields", label: "Force Fields", kernel: "K-SIM12 force_fields" },
  { id: "dynamic_paint", label: "Dynamic Paint", kernel: "K-SIM13 dynamicpaint" },
  { id: "ocean", label: "Ocean", kernel: "K-SIM14 ocean" },
  { id: "collision", label: "Collision", kernel: "K-SIM8 collections" },
];

export const FORCE_FIELD_KINDS = [
  "force",
  "wind",
  "vortex",
  "magnetic",
  "harmonic",
  "charge",
  "lennard_jones",
  "texture",
  "curve_guide",
  "boid",
  "turbulence",
  "drag",
  "fluid_flow",
] as const;

export type ForceFieldKind = (typeof FORCE_FIELD_KINDS)[number];

export interface PhysicsPreset {
  id: string;
  label: string;
  params: Record<string, number>;
}

export const PHYSICS_PRESETS: PhysicsPreset[] = [
  { id: "silk", label: "Silk", params: { stiffness: 0.35, damping: 0.08, stretch: 0.15 } },
  { id: "cotton", label: "Cotton", params: { stiffness: 0.55, damping: 0.12, stretch: 0.3 } },
  { id: "leather", label: "Leather", params: { stiffness: 0.8, damping: 0.06, stretch: 0.05 } },
  { id: "rubber", label: "Rubber", params: { stiffness: 0.25, damping: 0.04, stretch: 0.9 } },
  { id: "water", label: "Water", params: { viscosityBase: 1e-6, surfaceTension: 0.072 } },
  { id: "honey", label: "Honey", params: { viscosityBase: 0.01, surfaceTension: 0.05 } },
  { id: "campfire_smoke", label: "Campfire Smoke", params: { buoyancy: 2.4, dissipation: 0.05, burnRate: 1.8 } },
];

export type BakeMode = "bake" | "bake_all" | "free_bake" | "bake_to_keyframes";

export function bakeProgress(currentFrame: number, totalFrames: number): number {
  if (!Number.isFinite(currentFrame) || !Number.isFinite(totalFrames) || totalFrames <= 0) return 1;
  return Math.min(1, Math.max(0, currentFrame / totalFrames));
}

export function cacheFrameLabel(frame: number, fps: number): string {
  const safeFps = fps > 0 && Number.isFinite(fps) ? fps : 30;
  const t = Math.max(0, frame) / safeFps;
  return `${Math.round(t * safeFps)} / ${t.toFixed(2)}s`;
}
