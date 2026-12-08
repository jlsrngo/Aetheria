/**
 * Zero-dependency 60fps WebGL2 Interactive 3D Viewport for Aetheria Studio (`MVC §2.7`).
 *
 * - Camera math (`computeStudioCamera`) matches Rust `unified_scene_bridge::build_studio_camera` 1:1.
 * - Renders evaluated Forma/Rig meshes at 60fps with directional PBR-toon shading & ground grid.
 * - Streams live deformed cloth vertices directly from `TinyNedoClothAdapter` (WebGPU / CPU XPBD)
 *   into the 3D scene every frame with recomputed smooth normals.
 * - Draws an interactive 3D Transform Gizmo (Red X, Green Y, Blue Z axis arrows) with direct
 *   screen-space hit-testing and ray-axis drag projection.
 */

import type { UnifiedMeshPartSnapshot } from "../unifiedSceneClient";

export type Vec3Tuple = [number, number, number];
export type GizmoAxis = 0 | 1 | 2;

export interface StudioCameraState {
  orbitDeg: number;
  pitchDeg: number;
  distance: number;
  pan: [number, number];
}

export interface StudioCameraVectors {
  eye: Vec3Tuple;
  target: Vec3Tuple;
  up: Vec3Tuple;
  fovDeg: number;
  near: number;
  far: number;
}

function sub3(a: Vec3Tuple, b: Vec3Tuple): Vec3Tuple {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}

function cross3(a: Vec3Tuple, b: Vec3Tuple): Vec3Tuple {
  return [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
}

function dot3(a: Vec3Tuple, b: Vec3Tuple): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function norm3(a: Vec3Tuple): Vec3Tuple {
  const len = Math.hypot(a[0], a[1], a[2]);
  return len > 1e-7 ? [a[0] / len, a[1] / len, a[2] / len] : [0, 0, 1];
}

/** Exact 1:1 parity with Rust `unified_scene_bridge::build_studio_camera`. */
export function computeStudioCamera(state: StudioCameraState): StudioCameraVectors {
  const yaw = (state.orbitDeg * Math.PI) / 180;
  const pitch = (Math.max(-70, Math.min(75, state.pitchDeg)) * Math.PI) / 180;
  const dist = Math.max(1.0, Math.min(12.0, state.distance));
  const panX = Math.max(-3.0, Math.min(3.0, state.pan[0]));
  const panY = Math.max(-1.0, Math.min(3.5, 0.95 + state.pan[1]));
  const target: Vec3Tuple = [panX, panY, 0.0];
  const cosP = Math.cos(pitch);
  const eye: Vec3Tuple = [
    target[0] + Math.sin(yaw) * cosP * dist,
    target[1] + Math.sin(pitch) * dist,
    target[2] + Math.cos(yaw) * cosP * dist,
  ];
  return { eye, target, up: [0, 1, 0], fovDeg: 40.0, near: 0.05, far: 100.0 };
}

/** Column-major 4x4 matrix multiply `out = a * b`. */
export function mulMat4(a: Float32Array, b: Float32Array): Float32Array {
  const out = new Float32Array(16);
  for (let col = 0; col < 4; col++) {
    for (let row = 0; row < 4; row++) {
      out[col * 4 + row] =
        a[0 * 4 + row] * b[col * 4 + 0] +
        a[1 * 4 + row] * b[col * 4 + 1] +
        a[2 * 4 + row] * b[col * 4 + 2] +
        a[3 * 4 + row] * b[col * 4 + 3];
    }
  }
  return out;
}

export function buildViewProjMatrix(cam: StudioCameraVectors, aspect: number): Float32Array {
  const f = norm3(sub3(cam.target, cam.eye));
  const s = norm3(cross3(f, cam.up));
  const u = cross3(s, f);
  const view = new Float32Array([
    s[0], u[0], -f[0], 0,
    s[1], u[1], -f[1], 0,
    s[2], u[2], -f[2], 0,
    -dot3(s, cam.eye), -dot3(u, cam.eye), dot3(f, cam.eye), 1,
  ]);
  const fovRad = (cam.fovDeg * Math.PI) / 180;
  const tanHalf = Math.tan(fovRad * 0.5);
  const safeAspect = Math.max(0.25, aspect);
  const nf = 1.0 / (cam.near - cam.far);
  const proj = new Float32Array([
    1.0 / (safeAspect * tanHalf), 0, 0, 0,
    0, 1.0 / tanHalf, 0, 0,
    0, 0, (cam.far + cam.near) * nf, -1,
    0, 0, 2 * cam.far * cam.near * nf, 0,
  ]);
  return mulMat4(proj, view);
}

/** Projects a 3D world point into canvas pixel coordinates `[x, y, ndcZ]`. */
export function projectWorldToScreen(
  pt: Vec3Tuple,
  viewProj: Float32Array,
  width: number,
  height: number
): [number, number, number] | null {
  const x =
    viewProj[0] * pt[0] + viewProj[4] * pt[1] + viewProj[8] * pt[2] + viewProj[12];
  const y =
    viewProj[1] * pt[0] + viewProj[5] * pt[1] + viewProj[9] * pt[2] + viewProj[13];
  const z =
    viewProj[2] * pt[0] + viewProj[6] * pt[1] + viewProj[10] * pt[2] + viewProj[14];
  const w =
    viewProj[3] * pt[0] + viewProj[7] * pt[1] + viewProj[11] * pt[2] + viewProj[15];
  if (w <= 1e-5) return null;
  const ndcX = x / w;
  const ndcY = y / w;
  const ndcZ = z / w;
  return [(ndcX * 0.5 + 0.5) * width, (0.5 - ndcY * 0.5) * height, ndcZ];
}

function distPointToSegment2D(
  px: number,
  py: number,
  ax: number,
  ay: number,
  bx: number,
  by: number
): number {
  const dx = bx - ax;
  const dy = by - ay;
  const lenSq = dx * dx + dy * dy;
  if (lenSq < 1e-6) return Math.hypot(px - ax, py - ay);
  const t = Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / lenSq));
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}

/** Hit-tests the 3D Transform Gizmo X/Y/Z axis arrows in canvas pixel space. */
export function hitTestGizmoAxis(
  mouseX: number,
  mouseY: number,
  origin: Vec3Tuple,
  viewProj: Float32Array,
  width: number,
  height: number,
  gizmoLen = 0.28,
  thresholdPx = 12
): GizmoAxis | null {
  const o2 = projectWorldToScreen(origin, viewProj, width, height);
  if (!o2) return null;
  const axes: Vec3Tuple[] = [
    [origin[0] + gizmoLen, origin[1], origin[2]],
    [origin[0], origin[1] + gizmoLen, origin[2]],
    [origin[0], origin[1], origin[2] + gizmoLen],
  ];
  let bestAxis: GizmoAxis | null = null;
  let bestDist = thresholdPx;
  for (let i = 0; i < 3; i++) {
    const end2 = projectWorldToScreen(axes[i], viewProj, width, height);
    if (!end2) continue;
    const d = distPointToSegment2D(mouseX, mouseY, o2[0], o2[1], end2[0], end2[1]);
    if (d < bestDist) {
      bestDist = d;
      bestAxis = i as GizmoAxis;
    }
  }
  return bestAxis;
}

/** Projects a 2D mouse drag `[dx, dy]` onto world-space meters along `axis` (X=0, Y=1, Z=2). */
export function computeAxisDragDelta(
  axis: GizmoAxis,
  dxPx: number,
  dyPx: number,
  origin: Vec3Tuple,
  viewProj: Float32Array,
  width: number,
  height: number,
  unitLen = 0.28
): number {
  const o2 = projectWorldToScreen(origin, viewProj, width, height);
  if (!o2) return 0;
  const tip: Vec3Tuple = [...origin];
  tip[axis] += unitLen;
  const t2 = projectWorldToScreen(tip, viewProj, width, height);
  if (!t2) return 0;
  const ax = t2[0] - o2[0];
  const ay = t2[1] - o2[1];
  const screenLenSq = ax * ax + ay * ay;
  if (screenLenSq < 4.0) return 0;
  const proj = (dxPx * ax + dyPx * ay) / screenLenSq;
  return proj * unitLen;
}

/** Recomputes smooth per-vertex normals for a live deformed mesh (e.g. `TinyNedoClothAdapter`). */
export function recomputeSmoothNormals(
  positions: Float32Array,
  indices: Uint32Array
): Float32Array {
  const normals = new Float32Array(positions.length);
  for (let i = 0; i + 2 < indices.length; i += 3) {
    const i0 = indices[i] * 3;
    const i1 = indices[i + 1] * 3;
    const i2 = indices[i + 2] * 3;
    if (i0 + 2 >= positions.length || i1 + 2 >= positions.length || i2 + 2 >= positions.length) {
      continue;
    }
    const e1x = positions[i1] - positions[i0];
    const e1y = positions[i1 + 1] - positions[i0 + 1];
    const e1z = positions[i1 + 2] - positions[i0 + 2];
    const e2x = positions[i2] - positions[i0];
    const e2y = positions[i2 + 1] - positions[i0 + 1];
    const e2z = positions[i2 + 2] - positions[i0 + 2];
    const nx = e1y * e2z - e1z * e2y;
    const ny = e1z * e2x - e1x * e2z;
    const nz = e1x * e2y - e1y * e2x;
    normals[i0] += nx; normals[i0 + 1] += ny; normals[i0 + 2] += nz;
    normals[i1] += nx; normals[i1 + 1] += ny; normals[i1 + 2] += nz;
    normals[i2] += nx; normals[i2 + 1] += ny; normals[i2 + 2] += nz;
  }
  for (let v = 0; v + 2 < normals.length; v += 3) {
    const l = Math.hypot(normals[v], normals[v + 1], normals[v + 2]);
    if (l > 1e-6) {
      normals[v] /= l;
      normals[v + 1] /= l;
      normals[v + 2] /= l;
    } else {
      normals[v] = 0;
      normals[v + 1] = 1;
      normals[v + 2] = 0;
    }
  }
  return normals;
}

const MESH_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_normal;
uniform mat4 u_viewProj;
uniform vec3 u_offset;
out vec3 v_normal;
out vec3 v_worldPos;
void main() {
  vec3 wp = a_pos + u_offset;
  v_worldPos = wp;
  v_normal = a_normal;
  gl_Position = u_viewProj * vec4(wp, 1.0);
}`;

const MESH_FS = `#version 300 es
precision highp float;
in vec3 v_normal;
in vec3 v_worldPos;
uniform vec4 u_baseColor;
uniform float u_metallic;
uniform float u_roughness;
uniform float u_selected;
uniform vec3 u_eyePos;
out vec4 o_color;
void main() {
  vec3 N = normalize(v_normal);
  vec3 V = normalize(u_eyePos - v_worldPos);
  vec3 L = normalize(vec3(0.45, 0.78, 0.42));
  vec3 H = normalize(L + V);
  float ndl = max(dot(N, L), 0.0);
  // Stylized smooth anime-PBR shading matching Aetheria NprV2 aesthetic
  float toonRamp = smoothstep(0.08, 0.58, ndl);
  vec3 hemi = mix(vec3(0.24, 0.27, 0.34), vec3(0.95, 0.96, 1.0), N.y * 0.5 + 0.5);
  vec3 diffuse = u_baseColor.rgb * mix(hemi * 0.55, vec3(1.0), toonRamp);
  float specPow = mix(96.0, 8.0, clamp(u_roughness, 0.05, 1.0));
  float spec = pow(max(dot(N, H), 0.0), specPow) * mix(0.18, 0.85, u_metallic);
  float rim = pow(1.0 - max(dot(N, V), 0.0), 3.0) * 0.24;
  vec3 col = diffuse + vec3(spec) + vec3(0.65, 0.78, 1.0) * rim;
  if (u_selected > 0.5) {
    col = mix(col, vec3(1.0, 0.56, 0.18), 0.22 + rim * 0.6);
  }
  o_color = vec4(col, u_baseColor.a);
}`;

const LINE_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_color;
uniform mat4 u_viewProj;
out vec3 v_color;
void main() {
  v_color = a_color;
  gl_Position = u_viewProj * vec4(a_pos, 1.0);
}`;

const LINE_FS = `#version 300 es
precision highp float;
in vec3 v_color;
out vec4 o_color;
void main() {
  o_color = vec4(v_color, 1.0);
}`;

interface GpuPartBuffers {
  id: string;
  vao: WebGLVertexArrayObject;
  posBuf: WebGLBuffer;
  nrmBuf: WebGLBuffer;
  idxBuf: WebGLBuffer;
  indexCount: number;
  baseColor: [number, number, number, number];
  metallic: number;
  roughness: number;
  isCloth: boolean;
  centroid: Vec3Tuple;
}

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader {
  const sh = gl.createShader(type);
  if (!sh) throw new Error("Failed to create WebGL2 shader");
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh);
    gl.deleteShader(sh);
    throw new Error(`WebGL2 shader compile error: ${log}`);
  }
  return sh;
}

function linkProgram(gl: WebGL2RenderingContext, vsSrc: string, fsSrc: string): WebGLProgram {
  const vs = compileShader(gl, gl.VERTEX_SHADER, vsSrc);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
  const prog = gl.createProgram();
  if (!prog) throw new Error("Failed to create WebGL2 program");
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    const log = gl.getProgramInfoLog(prog);
    gl.deleteProgram(prog);
    throw new Error(`WebGL2 link error: ${log}`);
  }
  return prog;
}

export class UnifiedWebglViewport {
  readonly gl: WebGL2RenderingContext;
  private meshProg: WebGLProgram;
  private lineProg: WebGLProgram;
  private parts: Map<string, GpuPartBuffers> = new Map();
  private gridVao: WebGLVertexArrayObject;
  private gridBuf: WebGLBuffer;
  private gridVertCount: number;
  private gizmoVao: WebGLVertexArrayObject;
  private gizmoBuf: WebGLBuffer;

  constructor(canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", {
      antialias: true,
      alpha: true,
      premultipliedAlpha: false,
    });
    if (!gl) {
      throw new Error("WebGL2 context unavailable");
    }
    this.gl = gl;
    this.meshProg = linkProgram(gl, MESH_VS, MESH_FS);
    this.lineProg = linkProgram(gl, LINE_VS, LINE_FS);

    // Static y=0 studio floor grid
    const gridData: number[] = [];
    const extent = 2.0;
    const step = 0.25;
    for (let v = -extent; v <= extent + 1e-4; v += step) {
      const major = Math.abs(v) < 1e-4;
      const c = major ? 0.34 : 0.20;
      gridData.push(v, 0, -extent, c, c, c + 0.04, v, 0, extent, c, c, c + 0.04);
      gridData.push(-extent, 0, v, c, c, c + 0.04, extent, 0, v, c, c, c + 0.04);
    }
    this.gridVertCount = gridData.length / 6;
    this.gridVao = gl.createVertexArray()!;
    this.gridBuf = gl.createBuffer()!;
    gl.bindVertexArray(this.gridVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.gridBuf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(gridData), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 24, 0);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 24, 12);

    // Dynamic 3D gizmo line buffer
    this.gizmoVao = gl.createVertexArray()!;
    this.gizmoBuf = gl.createBuffer()!;
    gl.bindVertexArray(this.gizmoVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.gizmoBuf);
    gl.bufferData(gl.ARRAY_BUFFER, 18 * 6 * 4, gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 24, 0);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 24, 12);
    gl.bindVertexArray(null);
  }

  uploadParts(snapshots: UnifiedMeshPartSnapshot[]) {
    const gl = this.gl;
    const seen = new Set<string>();
    for (const snap of snapshots) {
      seen.add(snap.id);
      let gpu = this.parts.get(snap.id);
      if (!gpu) {
        const vao = gl.createVertexArray()!;
        const posBuf = gl.createBuffer()!;
        const nrmBuf = gl.createBuffer()!;
        const idxBuf = gl.createBuffer()!;
        gl.bindVertexArray(vao);
        gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
        gl.enableVertexAttribArray(0);
        gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
        gl.bindBuffer(gl.ARRAY_BUFFER, nrmBuf);
        gl.enableVertexAttribArray(1);
        gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf);
        gl.bindVertexArray(null);
        gpu = {
          id: snap.id,
          vao,
          posBuf,
          nrmBuf,
          idxBuf,
          indexCount: 0,
          baseColor: snap.baseColor,
          metallic: snap.metallic,
          roughness: snap.roughness,
          isCloth: snap.isCloth,
          centroid: snap.centroid,
        };
        this.parts.set(snap.id, gpu);
      }
      gpu.baseColor = snap.baseColor;
      gpu.metallic = snap.metallic;
      gpu.roughness = snap.roughness;
      gpu.isCloth = snap.isCloth;
      gpu.centroid = snap.centroid;
      gpu.indexCount = snap.indices.length;

      gl.bindBuffer(gl.ARRAY_BUFFER, gpu.posBuf);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(snap.positions), gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ARRAY_BUFFER, gpu.nrmBuf);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(snap.normals), gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gpu.idxBuf);
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(snap.indices), gl.DYNAMIC_DRAW);
    }

    for (const [id, gpu] of this.parts.entries()) {
      if (!seen.has(id)) {
        gl.deleteVertexArray(gpu.vao);
        gl.deleteBuffer(gpu.posBuf);
        gl.deleteBuffer(gpu.nrmBuf);
        gl.deleteBuffer(gpu.idxBuf);
        this.parts.delete(id);
      }
    }
  }

  /** Streams live `TinyNedoClothAdapter` deformed positions directly into the cloth GPU mesh. */
  updateClothGeometry(entityId: string, positionsXyz: Float32Array, indices: Uint32Array) {
    const gpu = this.parts.get(entityId);
    if (!gpu) return;
    const gl = this.gl;
    const normals = recomputeSmoothNormals(positionsXyz, indices);
    gpu.indexCount = indices.length;
    gl.bindBuffer(gl.ARRAY_BUFFER, gpu.posBuf);
    gl.bufferData(gl.ARRAY_BUFFER, positionsXyz, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, gpu.nrmBuf);
    gl.bufferData(gl.ARRAY_BUFFER, normals, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gpu.idxBuf);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.DYNAMIC_DRAW);
  }

  getEntityCentroid(entityId: string | null): Vec3Tuple | null {
    if (!entityId) return null;
    return this.parts.get(entityId)?.centroid ?? null;
  }

  render(opts: {
    camera: StudioCameraState;
    selectedEntityId: string | null;
    activeGizmoAxis: GizmoAxis | null;
    dragOffset?: Vec3Tuple;
    transparentBackground?: boolean;
  }) {
    const gl = this.gl;
    const canvas = gl.canvas as HTMLCanvasElement;
    const width = Math.max(1, canvas.width);
    const height = Math.max(1, canvas.height);
    gl.viewport(0, 0, width, height);
    if (opts.transparentBackground) {
      gl.clearColor(0.0, 0.0, 0.0, 0.0);
    } else {
      gl.clearColor(0.09, 0.11, 0.15, 1.0);
    }
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);

    const cam = computeStudioCamera(opts.camera);
    const viewProj = buildViewProjMatrix(cam, width / height);

    // 1. Draw y=0 studio grid
    gl.useProgram(this.lineProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(this.lineProg, "u_viewProj"), false, viewProj);
    gl.bindVertexArray(this.gridVao);
    gl.drawArrays(gl.LINES, 0, this.gridVertCount);

    // 2. Draw all character & cloth parts
    gl.useProgram(this.meshProg);
    const uVp = gl.getUniformLocation(this.meshProg, "u_viewProj");
    const uOff = gl.getUniformLocation(this.meshProg, "u_offset");
    const uCol = gl.getUniformLocation(this.meshProg, "u_baseColor");
    const uMet = gl.getUniformLocation(this.meshProg, "u_metallic");
    const uRgh = gl.getUniformLocation(this.meshProg, "u_roughness");
    const uSel = gl.getUniformLocation(this.meshProg, "u_selected");
    const uEye = gl.getUniformLocation(this.meshProg, "u_eyePos");

    gl.uniformMatrix4fv(uVp, false, viewProj);
    gl.uniform3fv(uEye, cam.eye);

    for (const gpu of this.parts.values()) {
      if (gpu.indexCount === 0) continue;
      const isSelected = gpu.id === opts.selectedEntityId;
      const offset = isSelected && opts.dragOffset ? opts.dragOffset : [0, 0, 0];
      gl.uniform3fv(uOff, offset);
      gl.uniform4fv(uCol, gpu.baseColor);
      gl.uniform1f(uMet, gpu.metallic);
      gl.uniform1f(uRgh, gpu.roughness);
      gl.uniform1f(uSel, isSelected ? 1.0 : 0.0);
      gl.bindVertexArray(gpu.vao);
      gl.drawElements(gl.TRIANGLES, gpu.indexCount, gl.UNSIGNED_INT, 0);
    }

    // 3. Draw 3D Transform Gizmo (Red X, Green Y, Blue Z) on top of selected part
    const baseCentroid = this.getEntityCentroid(opts.selectedEntityId);
    if (baseCentroid) {
      const off = opts.dragOffset ?? [0, 0, 0];
      const o: Vec3Tuple = [
        baseCentroid[0] + off[0],
        baseCentroid[1] + off[1],
        baseCentroid[2] + off[2],
      ];
      const L = 0.28;
      const cx = opts.activeGizmoAxis === 0 ? [1.0, 0.85, 0.25] : [0.95, 0.25, 0.25];
      const cy = opts.activeGizmoAxis === 1 ? [1.0, 0.85, 0.25] : [0.22, 0.88, 0.38];
      const cz = opts.activeGizmoAxis === 2 ? [1.0, 0.85, 0.25] : [0.25, 0.55, 0.98];
      const lines = new Float32Array([
        o[0], o[1], o[2], cx[0], cx[1], cx[2], o[0] + L, o[1], o[2], cx[0], cx[1], cx[2],
        o[0], o[1], o[2], cy[0], cy[1], cy[2], o[0], o[1] + L, o[2], cy[0], cy[1], cy[2],
        o[0], o[1], o[2], cz[0], cz[1], cz[2], o[0], o[1], o[2] + L, cz[0], cz[1], cz[2],
      ]);
      gl.disable(gl.DEPTH_TEST);
      gl.useProgram(this.lineProg);
      gl.uniformMatrix4fv(gl.getUniformLocation(this.lineProg, "u_viewProj"), false, viewProj);
      gl.bindVertexArray(this.gizmoVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.gizmoBuf);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, lines);
      gl.drawArrays(gl.LINES, 0, 6);
      gl.enable(gl.DEPTH_TEST);
    }
    gl.bindVertexArray(null);
  }

  dispose() {
    const gl = this.gl;
    for (const gpu of this.parts.values()) {
      gl.deleteVertexArray(gpu.vao);
      gl.deleteBuffer(gpu.posBuf);
      gl.deleteBuffer(gpu.nrmBuf);
      gl.deleteBuffer(gpu.idxBuf);
    }
    this.parts.clear();
    gl.deleteVertexArray(this.gridVao);
    gl.deleteBuffer(this.gridBuf);
    gl.deleteVertexArray(this.gizmoVao);
    gl.deleteBuffer(this.gizmoBuf);
    gl.deleteProgram(this.meshProg);
    gl.deleteProgram(this.lineProg);
  }
}
