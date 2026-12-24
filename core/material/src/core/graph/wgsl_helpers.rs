pub(super) const HSV_HELPERS: &str = r#"
fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
  let mx = max(c.x, max(c.y, c.z));
  let mn = min(c.x, min(c.y, c.z));
  let d = mx - mn;
  var h = 0.0;
  if (d > 1e-12) {
    if (mx == c.x) { h = (c.y - c.z) / d; if (h < 0.0) { h += 6.0; } }
    else if (mx == c.y) { h = (c.z - c.x) / d + 2.0; }
    else { h = (c.x - c.y) / d + 4.0; }
    h /= 6.0;
  }
  let s = select(0.0, d / mx, mx > 1e-12);
  return vec3<f32>(h, s, mx);
}
fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
  let h = (hsv.x - floor(hsv.x)) * 6.0;
  let c = hsv.z * clamp(hsv.y, 0.0, 1.0);
  let x = c * (1.0 - abs(((h % 2.0) - 1.0)));
  let m = hsv.z - c;
  var rgb = vec3<f32>(0.0);
  if (h < 1.0) { rgb = vec3<f32>(c, x, 0.0); }
  else if (h < 2.0) { rgb = vec3<f32>(x, c, 0.0); }
  else if (h < 3.0) { rgb = vec3<f32>(0.0, c, x); }
  else if (h < 4.0) { rgb = vec3<f32>(0.0, x, c); }
  else if (h < 5.0) { rgb = vec3<f32>(x, 0.0, c); }
  else { rgb = vec3<f32>(c, 0.0, x); }
  return rgb + vec3<f32>(m);
}
fn rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
  let mx = max(c.x, max(c.y, c.z));
  let mn = min(c.x, min(c.y, c.z));
  let d = mx - mn;
  let l = (mx + mn) * 0.5;
  var s = 0.0;
  if (d > 1e-12) { s = clamp(d / max(1.0 - abs(2.0 * l - 1.0), 1e-12), 0.0, 1.0); }
  return vec3<f32>(rgb_to_hsv(c).x, s, l);
}
fn hsl_to_rgb(hsl: vec3<f32>) -> vec3<f32> {
  let l = hsl.z;
  let c = (1.0 - abs(2.0 * l - 1.0)) * clamp(hsl.y, 0.0, 1.0);
  let h6 = (hsl.x - floor(hsl.x)) * 6.0;
  let x = c * (1.0 - abs(((h6 % 2.0) - 1.0)));
  let m = l - c * 0.5;
  var rgb = vec3<f32>(0.0);
  if (h6 < 1.0) { rgb = vec3<f32>(c, x, 0.0); }
  else if (h6 < 2.0) { rgb = vec3<f32>(x, c, 0.0); }
  else if (h6 < 3.0) { rgb = vec3<f32>(0.0, c, x); }
  else if (h6 < 4.0) { rgb = vec3<f32>(0.0, x, c); }
  else if (h6 < 5.0) { rgb = vec3<f32>(x, 0.0, c); }
  else { rgb = vec3<f32>(c, 0.0, x); }
  return rgb + vec3<f32>(m);
}
fn blend_non_sep(mode: u32, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
  let ha = rgb_to_hsv(max(a, vec3<f32>(0.0)));
  let hb = rgb_to_hsv(max(b, vec3<f32>(0.0)));
  if (mode == 0u) { return hsv_to_rgb(vec3<f32>(hb.x, ha.y, ha.z)); }
  if (mode == 1u) { return hsv_to_rgb(vec3<f32>(ha.x, hb.y, ha.z)); }
  if (mode == 2u) { return hsv_to_rgb(vec3<f32>(hb.x, hb.y, ha.z)); }
  return hsv_to_rgb(vec3<f32>(ha.x, ha.y, hb.z));
}
fn catmull_rom_vec3(p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>, p3: vec3<f32>, t: f32) -> vec3<f32> {
  let t2 = t * t;
  let t3 = t2 * t;
  return clamp(0.5 * ((2.0 * p1) + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn bspline_vec3(p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>, p3: vec3<f32>, t: f32) -> vec3<f32> {
  let it = 1.0 - t;
  let b0 = (it * it * it) / 6.0;
  let b1 = (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0;
  let b2 = (-3.0 * t * t * t + 3.0 * t * t + 3.0 * t + 1.0) / 6.0;
  let b3 = (t * t * t) / 6.0;
  return clamp(p0 * b0 + p1 * b1 + p2 * b2 + p3 * b3, vec3<f32>(0.0), vec3<f32>(1.0));
}
fn magic_tex_rgb(c: vec3<f32>, sc: f32, dist: f32, depth: u32) -> vec3<f32> {
  let p = c * sc;
  var x = sin((p.x + p.y + p.z) * 5.0);
  var y = cos((-p.x + p.y - p.z) * 5.0);
  var z = -cos((-p.x - p.y + p.z) * 5.0);
  if (depth > 0u) {
    let d = dist * 0.1;
    for (var i = 0u; i < depth; i = i + 1u) {
      let nx = cos(y * 5.0 + z * 5.0);
      let ny = sin(x * 5.0 - z * 5.0);
      let nz = cos(x * 5.0 + y * 5.0);
      x = mix(x, nx, d);
      y = mix(y, ny, d);
      z = mix(z, nz, d);
    }
  }
  return clamp(vec3<f32>(x, y, z) * 0.5 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn voronoi_hash33(p: vec3<f32>, seed: f32) -> vec3<f32> {
  return vec3<f32>(
    wave_hash3(p, seed + 1.0),
    wave_hash3(p, seed + 17.0),
    wave_hash3(p, seed + 53.0)
  );
}
fn voronoi_cells_eval(c: vec3<f32>, sc: f32, jit: f32, seed: f32, mode: u32, sm: f32) -> f32 {
  let p = c * sc;
  let ip = floor(p);
  let fp = p - ip;
  var f1 = 8.0;
  var f2 = 8.0;
  var sf1 = 0.0;
  let h = clamp(sm * 0.5, 0.0, 0.5);
  for (var dz = -1; dz <= 1; dz = dz + 1) {
    for (var dy = -1; dy <= 1; dy = dy + 1) {
      for (var dx = -1; dx <= 1; dx = dx + 1) {
        let off = vec3<f32>(f32(dx), f32(dy), f32(dz));
        let rnd = voronoi_hash33(ip + off, seed);
        let pt = off + mix(vec3<f32>(0.5), rnd, clamp(jit, 0.0, 1.0)) - fp;
        let d = length(pt);
        if (d < f1) {
          f2 = f1;
          f1 = d;
        } else if (d < f2) {
          f2 = d;
        }
        if (mode == 2u && h > 1e-5) {
          let t = clamp(0.5 + 0.5 * (sf1 - d) / h, 0.0, 1.0);
          sf1 = mix(sf1, d, t) - h * t * (1.0 - t);
        }
      }
    }
  }
  if (mode == 1u) { return clamp(f2, 0.0, 1.0); }
  if (mode == 2u && h > 1e-5) { return clamp(sf1, 0.0, 1.0); }
  if (mode == 3u) { return clamp(f2 - f1, 0.0, 1.0); }
  return clamp(f1, 0.0, 1.0);
}
fn radial_tiling_eval(c: vec3<f32>, sides_in: f32, roundness: f32, norm_flag: u32) -> vec3<f32> {
  let n = max(round(sides_in), 1.0);
  let r = length(c.xy);
  let theta = atan2(c.y, c.x);
  let sector = 6.2831853 / n;
  let sh = sector * 0.5;
  let la_raw = (theta + sh) - floor((theta + sh) / sector) * sector - sh;
  let poly_r = cos(sh) / max(cos(la_raw), 1e-5);
  let eff_r = r / (1.0 + (poly_r - 1.0) * (1.0 - clamp(roundness, 0.0, 1.0)));
  let seg_id = floor((theta + 3.14159265) / sector);
  var u = la_raw;
  if (norm_flag != 0u) {
    u = clamp((la_raw / sh) * 0.5 + 0.5, 0.0, 1.0);
  }
  return vec3<f32>(u, eff_r, seg_id / n);
}
fn hsv_adjust(c: vec3<f32>, hue: f32, saturation: f32, value: f32) -> vec3<f32> {
  var hsv = rgb_to_hsv(c);
  hsv.x = hsv.x + (hue - 0.5);
  hsv.y = clamp(hsv.y * saturation, 0.0, 1.0);
  hsv.z = hsv.z * value;
  return hsv_to_rgb(hsv);
}
"#;


pub(super) const TEX_HELPERS: &str = r#"
fn tex_wrap_coord(u: f32, ext_mode: u32) -> f32 {
  if (ext_mode == 1u) { return clamp(u, 0.0, 1.0); }
  if (ext_mode == 2u) { return u; }
  if (ext_mode == 3u) {
    let m = u - 2.0 * floor(u * 0.5);
    return select(2.0 - m, m, m <= 1.0);
  }
  return u - floor(u);
}
fn tex_sample_2d(t: texture_2d<f32>, uv_in: vec2<f32>, ext_mode: u32) -> vec3<f32> {
  if (ext_mode == 2u && (uv_in.x < 0.0 || uv_in.x > 1.0 || uv_in.y < 0.0 || uv_in.y > 1.0)) {
    return vec3<f32>(0.0);
  }
  let dims = vec2<i32>(textureDimensions(t, 0));
  let u = tex_wrap_coord(uv_in.x, ext_mode);
  let v = tex_wrap_coord(uv_in.y, ext_mode);
  let fx = select(
    clamp(u, 0.0, 1.0) * f32(max(dims.x, 1)) - 0.5,
    u * f32(max(dims.x, 1)) - 0.5,
    ext_mode == 0u
  );
  let fy = select(
    clamp(v, 0.0, 1.0) * f32(max(dims.y, 1)) - 0.5,
    v * f32(max(dims.y, 1)) - 0.5,
    ext_mode == 0u
  );
  let ix0 = i32(floor(fx));
  let iy0 = i32(floor(fy));
  let tx = fx - floor(fx);
  let ty = fy - floor(fy);
  let dx = max(dims.x, 1);
  let dy = max(dims.y, 1);
  let x0 = select(clamp(ix0, 0, dx - 1), ((ix0 % dx) + dx) % dx, ext_mode == 0u);
  let y0 = select(clamp(iy0, 0, dy - 1), ((iy0 % dy) + dy) % dy, ext_mode == 0u);
  let x1 = select(clamp(ix0 + 1, 0, dx - 1), (((ix0 + 1) % dx) + dx) % dx, ext_mode == 0u);
  let y1 = select(clamp(iy0 + 1, 0, dy - 1), (((iy0 + 1) % dy) + dy) % dy, ext_mode == 0u);
  let c00 = textureLoad(t, vec2<i32>(x0, y0), 0).rgb;
  let c10 = textureLoad(t, vec2<i32>(x1, y0), 0).rgb;
  let c01 = textureLoad(t, vec2<i32>(x0, y1), 0).rgb;
  let c11 = textureLoad(t, vec2<i32>(x1, y1), 0).rgb;
  return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}
fn tex_sample_env(t: texture_2d<f32>, dir_in: vec3<f32>, proj_mode: u32) -> vec3<f32> {
  let d = normalize_or_zero(dir_in);
  var uv_e = vec2<f32>(0.5, 0.5);
  if (proj_mode == 1u) {
    let md = vec3<f32>(d.x, d.y - 1.0, d.z);
    let len = length(md);
    if (len > 1e-12) {
      let inv_r = 0.5 * (2.0 * acos(clamp(-md.y / len, -1.0, 1.0))) / 3.14159265;
      let r2 = length(vec2<f32>(md.x, md.z));
      let scale = select(0.0, inv_r / r2, r2 > 1e-12);
      uv_e = vec2<f32>(0.5 + md.x * scale, 0.5 + md.z * scale);
    }
  } else {
    let u = -atan2(d.y, d.x) / 6.2831853 + 0.5;
    let v = atan2(d.z, length(vec2<f32>(d.x, d.y))) / 3.14159265 + 0.5;
    uv_e = vec2<f32>(u, v);
  }
  return tex_sample_2d(t, uv_e, 0u);
}
"#;

pub(super) const SKY_HELPERS: &str = r#"
fn sky_perez_wgsl(lam: array<f32, 5>, theta: f32, gamma: f32) -> f32 {
  let ct = cos(theta);
  let cg = cos(gamma);
  return (1.0 + lam[0] * exp(lam[1] / ct)) * (1.0 + lam[2] * exp(lam[3] * gamma) + lam[4] * cg * cg);
}
fn preetham_sky(dir: vec3<f32>, sun_dir: vec3<f32>, turbidity: f32) -> vec3<f32> {
  let t = max(turbidity, 0.1);
  let theta = acos(clamp(sun_dir.z, -1.0, 1.0));
  let theta2 = theta * theta;
  let theta3 = theta2 * theta;
  let t2 = t * t;
  let chi = (4.0 / 9.0 - t / 120.0) * (3.14159265 - 2.0 * theta);
  var radiance = vec3<f32>(
    ((4.0453 * t - 4.9710) * tan(chi) - 0.2155 * t + 2.4192) * 0.06,
    (0.00166 * theta3 - 0.00375 * theta2 + 0.00209 * theta) * t2
      + (-0.02903 * theta3 + 0.06377 * theta2 - 0.03202 * theta + 0.00394) * t
      + (0.11693 * theta3 - 0.21196 * theta2 + 0.06052 * theta + 0.25886),
    (0.00275 * theta3 - 0.00610 * theta2 + 0.00317 * theta) * t2
      + (-0.04214 * theta3 + 0.08970 * theta2 - 0.04153 * theta + 0.00516) * t
      + (0.15346 * theta3 - 0.26756 * theta2 + 0.06670 * theta + 0.26688));
  let cy = array<f32, 5>(0.1787 * t - 1.4630, -0.3554 * t + 0.4275, -0.0227 * t + 5.3251, 0.1206 * t - 2.5771, -0.0670 * t + 0.3703);
  let cx = array<f32, 5>(-0.0193 * t - 0.2592, -0.0665 * t + 0.0008, -0.0004 * t + 0.2125, -0.0641 * t - 0.8989, -0.0033 * t + 0.0452);
  let cy2 = array<f32, 5>(-0.0167 * t - 0.2608, -0.0950 * t + 0.0092, -0.0079 * t + 0.2102, -0.0441 * t - 1.6537, -0.0109 * t + 0.0529);
  radiance.x /= sky_perez_wgsl(cy, theta, 0.0);
  radiance.y /= sky_perez_wgsl(cx, theta, 0.0);
  radiance.z /= sky_perez_wgsl(cy2, theta, 0.0);
  let vt = acos(clamp(dir.z, -1.0, 1.0));
  let gamma = acos(clamp(dot(dir, sun_dir), -1.0, 1.0));
  let big_y = radiance.x * sky_perez_wgsl(cy, vt, gamma);
  let x = radiance.y * sky_perez_wgsl(cx, vt, gamma);
  let y = radiance.z * sky_perez_wgsl(cy2, vt, gamma);
  var xyz = vec3<f32>(0.0);
  if (abs(y) > 1e-12) { xyz = vec3<f32>(big_y * x / y, big_y, big_y * (1.0 - x - y) / y); }
  let m0 = vec3<f32>(3.2404542, -1.5371385, -0.4985314);
  let m1 = vec3<f32>(-0.9692660, 1.8760108, 0.0415560);
  let m2 = vec3<f32>(0.0556434, -0.2040259, 1.0572252);
  return max(vec3<f32>(dot(m0, xyz), dot(m1, xyz), dot(m2, xyz)), vec3<f32>(0.0));
}
fn nishita_sky(dir: vec3<f32>, sun_dir: vec3<f32>, turbidity: f32) -> vec3<f32> {
  let rd = normalize_or_zero(dir);
  let sd = normalize_or_zero(sun_dir);
  let earth_r = 6360e3;
  let atmo_r = 6420e3;
  let ro = vec3<f32>(0.0, 0.0, earth_r + 1.0);
  let b = dot(ro, rd);
  let c = dot(ro, ro) - atmo_r * atmo_r;
  let disc = b * b - c;
  if (disc <= 0.0) { return vec3<f32>(0.0); }
  let t_max = -b + sqrt(disc);
  if (t_max <= 0.0) { return vec3<f32>(0.0); }
  let steps = 8;
  let dt = t_max / f32(steps);
  let h_r = 8000.0;
  let h_m = 1200.0;
  let beta_r = vec3<f32>(5.8e-6, 13.5e-6, 33.1e-6);
  let beta_m = 21e-6 * max(turbidity, 0.1) * 0.5;
  let beta_o = vec3<f32>(0.650e-6, 1.881e-6, 0.085e-6);
  let mu = dot(rd, sd);
  let phase_r = (3.0 / (16.0 * 3.14159265)) * (1.0 + mu * mu);
  let g = 0.76;
  let g2 = g * g;
  let denom = max(pow(max(1.0 + g2 - 2.0 * g * mu, 1e-4), 1.5), 1e-4);
  let phase_m = (3.0 / (8.0 * 3.14159265)) * ((1.0 - g2) * (1.0 + mu * mu)) / ((2.0 + g2) * denom);
  var opt_r = 0.0;
  var opt_m = 0.0;
  var opt_o = 0.0;
  var sum_r = vec3<f32>(0.0);
  var sum_m = vec3<f32>(0.0);
  for (var i = 0; i < 8; i = i + 1) {
    let p = ro + rd * ((f32(i) + 0.5) * dt);
    let h = max(length(p) - earth_r, 0.0);
    let hr = exp(-h / h_r) * dt;
    let hm = exp(-h / h_m) * dt;
    let ho = max(0.0, 1.0 - abs(h - 25000.0) / 15000.0) * dt;
    opt_r += hr;
    opt_m += hm;
    opt_o += ho;
    let sb = dot(p, sd);
    let sc = dot(p, p) - atmo_r * atmo_r;
    let sdisc = sb * sb - sc;
    let st_max = select(0.0, max(-sb + sqrt(max(sdisc, 0.0)), 0.0), sdisc > 0.0);
    let sdt = st_max * 0.25;
    var sopt_r = 0.0;
    var sopt_m = 0.0;
    var sopt_o = 0.0;
    for (var j = 0; j < 4; j = j + 1) {
      let sp = p + sd * ((f32(j) + 0.5) * sdt);
      let sh = max(length(sp) - earth_r, 0.0);
      sopt_r += exp(-sh / h_r) * sdt;
      sopt_m += exp(-sh / h_m) * sdt;
      sopt_o += max(0.0, 1.0 - abs(sh - 25000.0) / 15000.0) * sdt;
    }
    let tau = beta_r * (opt_r + sopt_r) + vec3<f32>(beta_m * 1.1 * (opt_m + sopt_m)) + beta_o * (opt_o + sopt_o);
    let atten = exp(-tau);
    sum_r += hr * atten;
    sum_m += hm * atten;
  }
  return max((sum_r * beta_r * phase_r + sum_m * beta_m * phase_m) * 20.0, vec3<f32>(0.0));
}
"#;
