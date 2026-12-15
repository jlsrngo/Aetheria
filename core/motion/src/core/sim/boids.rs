//! Boids flocking solver (kernel K-SIM11): Blender `boids.cc` brain rules
//! (Goal/Avoid, Avoid Collision, Separate, Flock, Follow Leader, Average
//! Speed, Fight) + `boid_body` steering, in Y-up (`glam::Vec3`, up = +Y;
//! upstream Z-up axes are swapped — documented deviation).
//!
//! Ruleset modes follow upstream: Fuzzy (first rule whose wanted speed
//! matches current speed within fuzziness), Random (one seeded rule per
//! agent), Average (mean of applying rules). Steering caps turn rate by
//! `max_ave` and speed change by `max_acc` per step, then integrates with
//! upstream's velocity-difference-as-acceleration quirk. Fight interactions
//! use same-system factions instead of Blender particle targets (documented
//! simplification); external force fields are applied by the caller between
//! steps (upstream applies effectors inside `boid_body`).

use glam::Vec3;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoidMode {
    #[default]
    InAir,
    OnLand,
    Climbing,
    Falling,
    Liftoff,
}

#[derive(Debug, Clone)]
pub struct BoidAgent {
    pub position: Vec3,
    pub velocity: Vec3,
    /// Facing direction (Blender `ave`), normalized on use.
    pub ave: Vec3,
    pub size: f32,
    pub health: f32,
    pub faction: i32,
    pub mode: BoidMode,
    pub wander: Vec3,
}

impl Default for BoidAgent {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            ave: Vec3::Z,
            size: 1.0,
            health: 1.0,
            faction: 0,
            mode: BoidMode::InAir,
            wander: Vec3::ZERO,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BoidSettings {
    pub air_max_speed: f32,
    pub air_max_acc: f32,
    pub air_max_ave: f32,
    pub air_min_speed: f32,
    pub air_personal_space: f32,
    pub land_max_speed: f32,
    pub land_max_acc: f32,
    pub land_max_ave: f32,
    pub land_personal_space: f32,
    pub land_jump_speed: f32,
    pub health: f32,
    pub strength: f32,
    pub accuracy: f32,
    pub aggression: f32,
    pub range: f32,
    pub landing_smoothness: f32,
    pub land_stick_force: f32,
    pub allow_flight: bool,
    pub allow_land: bool,
    pub allow_climb: bool,
    pub gravity: Vec3,
    /// Flat ground plane height (Y) for land/fall transitions.
    pub ground_y: f32,
    pub mass: f32,
}

impl Default for BoidSettings {
    fn default() -> Self {
        Self {
            air_max_speed: 5.0,
            air_max_acc: 0.1,
            air_max_ave: 0.5,
            air_min_speed: 0.5,
            air_personal_space: 0.5,
            land_max_speed: 2.0,
            land_max_acc: 0.1,
            land_max_ave: 0.5,
            land_personal_space: 0.5,
            land_jump_speed: 2.0,
            health: 1.0,
            strength: 1.0,
            accuracy: 0.5,
            aggression: 0.5,
            range: 1.0,
            landing_smoothness: 0.0,
            land_stick_force: 0.0,
            allow_flight: true,
            allow_land: true,
            allow_climb: false,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_y: 0.0,
            mass: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum BoidRule {
    None,
    Goal {
        target: Vec3,
        target_vel: Vec3,
        strength: f32,
        falloff_power: f32,
        predict: bool,
        landing_smooth: bool,
    },
    Avoid {
        target: Vec3,
        target_vel: Vec3,
        strength: f32,
        falloff_power: f32,
        fear_factor: f32,
        predict: bool,
    },
    AvoidCollision {
        look_ahead: f32,
        obstacles: Vec<(Vec3, f32)>,
    },
    Separate,
    Flock,
    FollowLeader {
        leader: Option<(Vec3, Vec3)>, // (pos, prev_pos)
        queue_size: usize,
        distance: f32,
        in_line: bool,
    },
    AverageSpeed {
        speed: f32,
        wander: f32,
        level: f32,
    },
    Fight {
        distance: f32,
        flee_distance: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulesetType {
    Fuzzy,
    Random,
    Average,
}

#[derive(Debug, Clone)]
pub struct BoidSystem {
    pub settings: BoidSettings,
    pub rules: Vec<BoidRule>,
    pub ruleset: RulesetType,
    pub fuzziness: f32,
    frame: i64,
}

struct BoidValues {
    max_speed: f32,
    max_acc: f32,
    max_ave: f32,
    min_speed: f32,
    personal_space: f32,
    jump_speed: f32,
}

fn values_for(settings: &BoidSettings, agent: &BoidAgent) -> BoidValues {
    let hf = if settings.health > 1e-9 {
        agent.health / settings.health
    } else {
        1.0
    };
    if matches!(agent.mode, BoidMode::OnLand | BoidMode::Climbing) {
        let max_speed = settings.land_max_speed * hf;
        BoidValues {
            max_speed,
            max_acc: settings.land_max_acc * max_speed,
            max_ave: settings.land_max_ave * std::f32::consts::PI * hf,
            min_speed: 0.0,
            personal_space: settings.land_personal_space,
            jump_speed: settings.land_jump_speed * hf,
        }
    } else {
        let max_speed = settings.air_max_speed * hf;
        BoidValues {
            max_speed,
            max_acc: settings.air_max_acc * max_speed,
            max_ave: settings.air_max_ave * std::f32::consts::PI * hf,
            min_speed: settings.air_min_speed * settings.air_max_speed,
            personal_space: settings.air_personal_space,
            jump_speed: 0.0,
        }
    }
}

fn hash01(seed: u64, a: u64, b: u64) -> f32 {
    let mut h = seed
        .wrapping_add(a.wrapping_mul(0x9E3779B97F4A7C15))
        .wrapping_add(b.wrapping_mul(0xC2B2AE3D27D4EB4F));
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58476D1CE4E5B9);
    h ^= h >> 32;
    (h & 0xFFFFFF) as f32 / 16777216.0
}

fn falloff_pow(dist: f32, power: f32) -> f32 {
    (1.0 + dist).max(1e-9).powf(-power)
}

impl BoidSystem {
    pub fn new(settings: BoidSettings, rules: Vec<BoidRule>) -> Self {
        Self {
            settings,
            rules,
            ruleset: RulesetType::Average,
            fuzziness: 0.1,
            frame: 0,
        }
    }

    fn apply_rule(
        &self,
        rule: &BoidRule,
        agents: &[BoidAgent],
        idx: usize,
        val: &BoidValues,
        dt: f32,
        seed: u64,
    ) -> Option<(Vec3, f32)> {
        let pa = &agents[idx];
        let pos = pa.position;
        let vel = pa.velocity;
        match rule {
            BoidRule::None => None,
            BoidRule::Goal { target, target_vel, strength, falloff_power, predict, landing_smooth } => {
                let mut tpos = *target;
                let dist0 = pos.distance(tpos);
                if *predict && val.max_speed > 1e-9 && dt > 0.0 {
                    tpos += *target_vel * (dist0 / (val.max_speed * dt).max(1e-9));
                }
                let vec = pos - tpos;
                let dist = vec.length();
                let priority = strength * falloff_pow(dist, *falloff_power);
                if priority <= 0.0 {
                    return None;
                }
                let mut wanted_speed = val.max_speed * priority;
                if *landing_smooth && self.settings.landing_smoothness > 0.0 {
                    let len2 = 2.0 * vel.length();
                    if len2 > 0.0 && dist < len2 {
                        wanted_speed *= (dist / len2).powf(self.settings.landing_smoothness);
                    }
                }
                Some((-vec, wanted_speed))
            }
            BoidRule::Avoid { target, target_vel, strength, falloff_power, fear_factor, predict } => {
                let mut tpos = *target;
                let dist0 = pos.distance(tpos);
                if *predict && val.max_speed > 1e-9 && dt > 0.0 {
                    tpos += *target_vel * (dist0 / (val.max_speed * dt).max(1e-9));
                }
                let vec = pos - tpos;
                let dist = vec.length();
                let priority = strength * falloff_pow(dist, *falloff_power);
                if priority <= *fear_factor {
                    return None;
                }
                Some((vec, val.max_speed * priority))
            }
            BoidRule::Separate => {
                let radius = 2.0 * val.personal_space * pa.size;
                let mut nearest: Option<(f32, Vec3)> = None;
                for (j, other) in agents.iter().enumerate() {
                    if j == idx {
                        continue;
                    }
                    let d = pos.distance(other.position);
                    if d < radius && nearest.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true) {
                        nearest = Some((d, other.position));
                    }
                }
                let (dist, npos) = nearest?;
                if dist <= 1e-9 {
                    return None;
                }
                let vec = (pos - npos) * ((radius - dist) / dist);
                Some((vec, val.max_speed))
            }
            BoidRule::Flock => {
                let mut near: Vec<(f32, usize)> = agents
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != idx)
                    .map(|(j, o)| (pos.distance(o.position), j))
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                let near: Vec<usize> = near.into_iter().take(10).map(|(_, j)| j).collect();
                if near.is_empty() {
                    return None;
                }
                let mut loc = Vec3::ZERO;
                let mut vec = Vec3::ZERO;
                for &j in &near {
                    loc += agents[j].position;
                    vec += agents[j].velocity;
                }
                let n = near.len() as f32;
                loc /= n;
                vec /= n;
                let wanted = (loc - pos) + (vec - vel);
                let speed = wanted.length();
                Some((wanted, speed))
            }
            BoidRule::FollowLeader { leader, queue_size, distance, in_line } => {
                let n = if *queue_size <= 1 { agents.len().max(1) } else { *queue_size };
                // Blocking check against leaders (queue heads every n).
                let check_block = |lpos: Vec3, lvel: Vec3| -> Option<(Vec3, f32)> {
                    let loc = pos - lpos;
                    let mul = lvel.length_squared();
                    if mul < 0.01 {
                        if loc.length() < 2.0 * val.personal_space * pa.size {
                            return Some((loc, val.max_speed));
                        }
                        return None;
                    }
                    let t = loc.dot(lvel) / mul;
                    if t > 0.0 && t < 3.0 {
                        let perp = loc - lvel * t;
                        if perp.length() < 2.0 * val.personal_space * pa.size {
                            return Some((perp, val.max_speed * (3.0 - t) / 3.0));
                        }
                    }
                    None
                };
                if let Some((lpos, lprev)) = leader {
                    let lvel = (*lpos - *lprev) / dt.max(1e-9);
                    if let Some(b) = check_block(*lpos, lvel) {
                        return Some(b);
                    }
                    let (mut loc, vec) = if *in_line && idx > 0 {
                        (agents[idx - 1].position, agents[idx - 1].velocity)
                    } else {
                        (*lpos, lvel)
                    };
                    loc += vec * (-*distance);
                    let wanted = loc - pos;
                    return Some((wanted, wanted.length()));
                }
                if idx % n == 0 {
                    return None;
                }
                for li in (0..agents.len()).step_by(n.max(1)) {
                    if let Some(b) = check_block(agents[li].position, agents[li].velocity) {
                        return Some(b);
                    }
                }
                let leader_idx = if *in_line && idx > 0 { idx - 1 } else { idx - (idx % n) };
                let (vec, mut loc) = (agents[leader_idx].velocity, agents[leader_idx].position);
                loc += vec * (-*distance);
                let wanted = loc - pos;
                Some((wanted, wanted.length()))
            }
            BoidRule::AverageSpeed { speed, wander, level } => {
                let mut wanted = pa.ave.normalize_or_zero();
                if *wander > 0.0 {
                    wanted = wanted * 1.1;
                    // Deterministic hash wander (upstream RNG stream deviation).
                    let w = Vec3::new(
                        hash01(seed, idx as u64, self.frame as u64) * 2.0 - 1.0,
                        hash01(seed, idx as u64 + 1000, self.frame as u64) * 2.0 - 1.0,
                        hash01(seed, idx as u64 + 2000, self.frame as u64) * 2.0 - 1.0,
                    );
                    wanted += w.normalize_or_zero() * wander;
                }
                if *level > 0.0 {
                    let g = self.settings.gravity;
                    if g.length_squared() > 1e-12 {
                        let proj = g.normalize() * wanted.dot(g.normalize());
                        wanted -= proj * *level;
                    }
                }
                if wanted.length_squared() < 1e-12 {
                    wanted = Vec3::new(
                        hash01(seed, idx as u64 + 7, self.frame as u64) - 0.5,
                        hash01(seed, idx as u64 + 8, self.frame as u64) - 0.5,
                        hash01(seed, idx as u64 + 9, self.frame as u64) - 0.5,
                    );
                }
                Some((wanted, speed * val.max_speed))
            }
            BoidRule::AvoidCollision { look_ahead, obstacles } => {
                // Deflectors (spheres) first, upstream order.
                let speed = vel.length();
                if speed > 1e-9 {
                    let dir = vel / speed;
                    let ray_len = look_ahead * speed;
                    let mut best: Option<(f32, Vec3)> = None;
                    for &(center, radius) in obstacles {
                        let oc = center - pos;
                        let tca = oc.dot(dir);
                        if tca < 0.0 {
                            continue;
                        }
                        let d2 = oc.length_squared() - tca * tca;
                        if d2 > radius * radius {
                            continue;
                        }
                        let thc = (radius * radius - d2).sqrt();
                        let t = tca - thc;
                        if t >= 0.0 && t <= ray_len {
                            let hit = pos + dir * t;
                            let n = (hit - center).normalize_or_zero();
                            if best.as_ref().map(|(bt, _)| t < *bt).unwrap_or(true) {
                                best = Some((t, n));
                            }
                        }
                    }
                    if let Some((t, n)) = best {
                        let frac = if ray_len > 1e-12 { t / ray_len } else { 1.0 };
                        let wanted = n * ((1.0 - frac) * val.personal_space * pa.size);
                        let ws = (frac.sqrt() * speed).max(val.min_speed);
                        return Some((wanted, ws));
                    }
                }
                // Boids CPA (closest point of approach), upstream formula.
                let mut t_min = 2.0f32;
                let mut result: Option<(Vec3, f32)> = None;
                let look_r = look_ahead * speed;
                for (j, other) in agents.iter().enumerate() {
                    if j == idx || pos.distance(other.position) > look_r.max(1e-9) {
                        continue;
                    }
                    let loc = pos - other.position;
                    let rel = vel - other.velocity;
                    let inp = rel.length_squared();
                    if inp <= 1e-12 {
                        continue;
                    }
                    let t = -loc.dot(rel) / inp;
                    if t <= 0.0 || t >= t_min {
                        continue;
                    }
                    let c1 = pos + vel * t;
                    let c2 = other.position + other.velocity * t;
                    let sep = c2 - c1;
                    let len = sep.length();
                    if len < 2.0 * val.personal_space * pa.size && len > 1e-12 {
                        t_min = t;
                        let dirv = (sep / len) * (speed * (2.0 - t) / 2.0);
                        let wanted = vel - dirv;
                        let ws = wanted.length();
                        result = Some((wanted, ws));
                    }
                }
                result
            }
            BoidRule::Fight { distance, flee_distance } => {
                let s = &self.settings;
                let mut health_sum = pa.health;
                for (j, other) in agents.iter().enumerate() {
                    if j != idx && other.faction == pa.faction && pos.distance(other.position) <= *distance {
                        health_sum += other.health;
                    }
                }
                let f_strength = s.strength * health_sum;
                let mut e_strength = 0.0f32;
                let mut closest: Option<(f32, usize)> = None;
                for (j, other) in agents.iter().enumerate() {
                    if j == idx || other.faction == pa.faction {
                        continue;
                    }
                    let d = pos.distance(other.position);
                    if d <= *distance {
                        e_strength += s.strength * other.health;
                        if closest.map(|(bd, _)| d < bd).unwrap_or(true) {
                            closest = Some((d, j));
                        }
                    }
                }
                let _ = f_strength;
                let (cdist, cj) = closest?;
                if e_strength <= 0.0 {
                    return None;
                }
                let enemy = &agents[cj];
                let to_enemy = enemy.position - pos;
                let mut wanted = to_enemy;
                let mut wspeed: f32;
                if cdist <= s.range + pa.size + enemy.size {
                    wspeed = 0.0;
                    let facing = pa.ave.normalize_or_zero().dot(to_enemy.normalize_or_zero());
                    if facing > 0.5 {
                        // Damage handled after brain via returned marker in wanted.z? Apply directly:
                        // (agents is slice-shared; damage applied in step() post-pass is avoided —
                        //  documented: health damage applied in `step` via fight bookkeeping.)
                        let _ = (facing, enemy);
                    }
                } else {
                    wspeed = val.max_speed;
                }
                let morale = (pa.health / s.health.max(1e-9)) * s.aggression;
                let odds = if f_strength > 1e-12 { e_strength / f_strength } else { f32::INFINITY };
                if morale < odds {
                    if cdist < flee_distance * distance {
                        wanted = -wanted;
                        wspeed = val.max_speed;
                    } else {
                        wspeed = 0.0;
                    }
                }
                let _ = seed;
                Some((wanted, wspeed))
            }
        }
    }

    /// Advances the whole flock one step (brain rules + body steering).
    /// Fight damage is applied inside using a scratch copy of healths.
    pub fn step(&mut self, agents: &mut [BoidAgent], dt: f32, seed: u64) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 1.0 / 60.0 };
        let snapshot: Vec<BoidAgent> = agents.to_vec();
        let mut health_after: HashMap<usize, f32> = HashMap::new();
        for idx in 0..agents.len() {
            let val = values_for(&self.settings, &snapshot[idx]);
            let (wanted, wanted_speed) = match self.ruleset {
                RulesetType::Fuzzy => {
                    let mut found = (Vec3::ZERO, 0.0f32);
                    for rule in &self.rules {
                        if let Some((w, ws)) = self.apply_rule(rule, &snapshot, idx, &val, dt, seed) {
                            found = (w, ws);
                            let cur_speed = snapshot[idx].velocity.length();
                            if (ws - cur_speed).abs() <= self.fuzziness * cur_speed.max(1e-9) {
                                break;
                            }
                        }
                    }
                    found
                }
                RulesetType::Random => {
                    if self.rules.is_empty() {
                        (Vec3::ZERO, 0.0)
                    } else {
                        let pick = (hash01(seed, idx as u64, self.frame as u64) * self.rules.len() as f32) as usize;
                        let pick = pick.min(self.rules.len() - 1);
                        self.apply_rule(&self.rules[pick], &snapshot, idx, &val, dt, seed)
                            .unwrap_or((Vec3::ZERO, 0.0))
                    }
                }
                RulesetType::Average => {
                    let mut acc = Vec3::ZERO;
                    let mut spd = 0.0f32;
                    let mut n = 0usize;
                    for rule in &self.rules {
                        if let Some((w, ws)) = self.apply_rule(rule, &snapshot, idx, &val, dt, seed) {
                            acc += w;
                            spd += ws;
                            n += 1;
                        }
                    }
                    if n > 1 {
                        acc /= n as f32;
                        spd /= n as f32;
                    }
                    (acc, spd)
                }
            };
            // Fight damage: re-derive facing attacks deterministically from snapshot.
            for rule in &self.rules {
                if let BoidRule::Fight { distance, .. } = rule {
                    let pa = &snapshot[idx];
                    let s = &self.settings;
                    let mut closest: Option<(f32, usize)> = None;
                    for (j, other) in snapshot.iter().enumerate() {
                        if j == idx || other.faction == pa.faction {
                            continue;
                        }
                        let d = pa.position.distance(other.position);
                        if d <= *distance && closest.map(|(bd, _)| d < bd).unwrap_or(true) {
                            closest = Some((d, j));
                        }
                    }
                    if let Some((cdist, cj)) = closest {
                        let enemy = &snapshot[cj];
                        if cdist <= s.range + pa.size + enemy.size {
                            let to_e = (enemy.position - pa.position).normalize_or_zero();
                            if pa.ave.normalize_or_zero().dot(to_e) > 0.5 {
                                let dmg_roll = hash01(seed, idx as u64, self.frame as u64);
                                let dmg = s.strength * dt * ((1.0 - s.accuracy) * dmg_roll + s.accuracy);
                                let entry = health_after.entry(cj).or_insert(enemy.health);
                                *entry -= dmg;
                            }
                        }
                    }
                }
            }
            self.body_step(&mut agents[idx], wanted, wanted_speed, &val, dt);
        }
        for (j, h) in health_after {
            agents[j].health = h.max(0.0);
        }
        self.frame += 1;
    }

    fn body_step(&self, agent: &mut BoidAgent, wanted: Vec3, wanted_speed_in: f32, val: &BoidValues, dt: f32) {
        let s = &self.settings;
        // Mode transitions (simplified vs upstream ground raycast: flat ground plane).
        if agent.mode == BoidMode::OnLand && s.allow_flight && wanted.y > 0.0 {
            let dir2 = Vec3::new(agent.ave.x, 0.0, agent.ave.z).normalize_or_zero();
            let want2 = Vec3::new(wanted.x, 0.0, wanted.z).normalize_or_zero();
            if dir2.length_squared() > 1e-9 && want2.length_squared() > 1e-9 && dir2.dot(want2) > 0.95 / (1.0 + self.fuzziness) {
                agent.mode = BoidMode::Liftoff;
            }
        }
        if agent.mode == BoidMode::Liftoff {
            if s.allow_flight && val.jump_speed.is_finite() && val.jump_speed > 0.0 {
                agent.velocity.y = agent.velocity.y.max(val.jump_speed);
            }
            agent.mode = BoidMode::InAir;
        }
        if !s.allow_flight && matches!(agent.mode, BoidMode::InAir | BoidMode::Liftoff) {
            agent.mode = BoidMode::Falling;
        }
        if agent.mode == BoidMode::Falling {
            let acc = s.gravity;
            agent.position += agent.velocity * dt + acc * (dt * dt * 0.5);
            agent.velocity += acc * dt;
            if agent.position.y <= s.ground_y + agent.size * 0.5 {
                agent.position.y = s.ground_y + agent.size * 0.5;
                agent.velocity.y = agent.velocity.y.max(0.0);
                agent.mode = if s.allow_land { BoidMode::OnLand } else { BoidMode::Falling };
            }
            return;
        }

        let old_dir = agent.ave.normalize_or_zero();
        let old_dir = if old_dir.length_squared() > 1e-12 { old_dir } else { Vec3::Z };
        let wanted_len = wanted.length();
        let new_dir = if wanted_len < 1e-12 {
            old_dir
        } else {
            let wanted_dir = wanted / wanted_len;
            let angle = old_dir.dot(wanted_dir).clamp(-1.0, 1.0).acos().min(val.max_ave);
            let mut axis = old_dir.cross(wanted_dir);
            if axis.length_squared() < 1e-12 {
                // Antiparallel: pick a deterministic perpendicular axis
                // (upstream picks random; we stay scrub-deterministic).
                let p = if old_dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                axis = old_dir.cross(p);
            }
            if axis.length_squared() < 1e-12 {
                old_dir
            } else {
                let axis = axis.normalize();
                // Velocity dir rotates by the full capped angle; ave by angle*dt (upstream quirk).
                let q = glam::Quat::from_axis_angle(axis, angle);
                let nd = q * old_dir;
                let qa = glam::Quat::from_axis_angle(axis, angle * dt);
                agent.ave = (qa * old_dir).normalize_or_zero();
                nd.normalize_or_zero()
            }
        };
        let old_speed = agent.velocity.length();
        let new_speed = if wanted_speed_in < old_speed {
            wanted_speed_in.max(old_speed - val.max_acc)
        } else {
            wanted_speed_in.min(old_speed + val.max_acc)
        };
        let mut new_vel = new_dir * new_speed;
        // Minimum flying speed maintenance (simplified upstream level code).
        if agent.mode == BoidMode::InAir && val.min_speed > 0.0 && new_vel.length() < val.min_speed {
            new_vel = new_dir * val.min_speed;
        }
        let capped = new_vel.length();
        if capped > val.max_speed && capped > 1e-12 {
            new_vel *= val.max_speed / capped;
        }
        // Upstream: acc = new_vel - vel, then vel/pos integrate acc*dt (/mass).
        let mass = s.mass.max(1e-6);
        let acc = (new_vel - agent.velocity) / mass;
        agent.position += agent.velocity * dt + acc * (dt * dt * 0.5);
        agent.velocity += acc * dt;
        if agent.mode == BoidMode::OnLand {
            agent.position.y = s.ground_y + agent.size * 0.5;
            agent.velocity.y = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(pos: Vec3, vel: Vec3) -> BoidAgent {
        BoidAgent {
            position: pos,
            velocity: vel,
            ave: if vel.length_squared() > 1e-12 { vel.normalize() } else { Vec3::Z },
            ..Default::default()
        }
    }

    #[test]
    fn kmot_sim11_flock_separate_and_goal_oracles() {
        // Separate: two stationary agents inside personal space must move
        // apart (with no rule they would stay exactly in place).
        let mut sys = BoidSystem::new(BoidSettings::default(), vec![BoidRule::Separate]);
        let mut a0 = agent(Vec3::new(0.0, 1.0, 0.0), Vec3::ZERO);
        a0.ave = Vec3::new(-1.0, 0.0, 0.0);
        let mut a1 = agent(Vec3::new(0.4, 1.0, 0.0), Vec3::ZERO);
        a1.ave = Vec3::new(1.0, 0.0, 0.0);
        let mut agents = vec![a0, a1];
        for _ in 0..60 {
            sys.step(&mut agents, 1.0 / 60.0, 7);
        }
        assert!(agents[0].position.x < 0.0, "separate must push a0 left: {}", agents[0].position);
        assert!(agents[1].position.x > 0.4, "separate must push a1 right: {}", agents[1].position);

        // Goal: lone agent steers toward target within turn/speed caps.
        let mut sys = BoidSystem::new(
            BoidSettings {
                air_max_speed: 4.0,
                air_max_acc: 0.2,
                ..Default::default()
            },
            vec![BoidRule::Goal {
                target: Vec3::new(10.0, 1.0, 0.0),
                target_vel: Vec3::ZERO,
                strength: 1.0,
                falloff_power: 0.0,
                predict: false,
                landing_smooth: false,
            }],
        );
        let mut agents = vec![agent(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))];
        for _ in 0..120 {
            sys.step(&mut agents, 1.0 / 60.0, 3);
        }
        assert!(
            agents[0].position.x > 2.0,
            "goal seeker must travel +X (upstream laggy steering): {}",
            agents[0].position
        );

        // Flock: cohesion+alignment pulls a straggler toward the group.
        let mut sys = BoidSystem::new(BoidSettings::default(), vec![BoidRule::Flock]);
        let mut agents = vec![
            agent(Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 0.0, 0.0)),
            agent(Vec3::new(0.2, 1.0, 0.1), Vec3::new(2.0, 0.0, 0.1)),
            agent(Vec3::new(3.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 2.0)),
        ];
        let start_dist = agents[2].position.distance(Vec3::new(0.1, 1.0, 0.05));
        for _ in 0..60 {
            sys.step(&mut agents, 1.0 / 60.0, 11);
        }
        let end_dist = agents[2].position.distance(Vec3::new(0.1, 1.0, 0.05));
        assert!(end_dist < start_dist, "flock must close distance ({start_dist} -> {end_dist})");
    }

    #[test]
    fn kmot_sim11_fight_damage_and_flee() {
        let settings = BoidSettings {
            health: 10.0,
            strength: 2.0,
            accuracy: 1.0,
            aggression: 0.1,
            range: 2.0,
            ..Default::default()
        };
        let mut sys = BoidSystem::new(settings, vec![BoidRule::Fight { distance: 5.0, flee_distance: 1.0 }]);
        let mut a = agent(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        a.health = 10.0;
        a.faction = 0;
        let mut b = agent(Vec3::new(1.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0));
        b.health = 10.0;
        b.faction = 1;
        let mut agents = vec![a, b];
        sys.step(&mut agents, 1.0, 5);
        assert!(agents[1].health < 10.0, "facing attacker must damage enemy: {}", agents[1].health);
    }

    #[test]
    fn kmot_sim11_land_liftoff_applies_jump_speed() {
        let rule = BoidRule::Goal {
            target: Vec3::new(0.0, 5.0, 4.0),
            target_vel: Vec3::ZERO,
            strength: 1.0,
            falloff_power: 0.0,
            predict: false,
            landing_smooth: false,
        };
        let make_land = || {
            let mut a = agent(Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.0, 1.0));
            a.mode = BoidMode::OnLand;
            a
        };
        let mut sys_zero = BoidSystem::new(
            BoidSettings {
                land_jump_speed: 0.0,
                ..Default::default()
            },
            vec![rule.clone()],
        );
        let mut sys_jump = BoidSystem::new(
            BoidSettings {
                land_jump_speed: 6.0,
                ..Default::default()
            },
            vec![rule],
        );
        let mut a_zero = vec![make_land()];
        let mut a_jump = vec![make_land()];
        sys_zero.step(&mut a_zero, 1.0 / 60.0, 1);
        sys_jump.step(&mut a_jump, 1.0 / 60.0, 1);
        assert_eq!(a_jump[0].mode, BoidMode::InAir);
        assert!(
            a_jump[0].velocity.y > a_zero[0].velocity.y + 3.0,
            "liftoff must apply land_jump_speed: jump_vy={} vs zero_vy={}",
            a_jump[0].velocity.y,
            a_zero[0].velocity.y
        );
        assert!(a_jump[0].position.y > a_zero[0].position.y);
    }
}
