use crate::mesh::{AnimationClip, Bone, BoneKeyframe, ModelData};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct ChainEntry {
    pub clip_name: String,
    pub is_loop: bool,
    pub blend_ms: i32,
    pub connect_prev: bool,
}

/// Playback & crossfade controller matching `client/3d/MotionPlayer.cpp`.
#[derive(Debug, Clone)]
pub struct MotionPlayer {
    current_clip: String,
    current_frame: f32,
    is_loop: bool,
    prev_clip: Option<String>,
    prev_frame: f32,
    blend_ms: i32,
    prev_blend_ms: i32,
    connect_prev: bool,
    chain: Vec<ChainEntry>,
    chain_idx: usize,
    base_loop_clip: String,
    pub play_ended: bool,
}

impl MotionPlayer {
    pub fn new(initial_clip: &str) -> Self {
        Self {
            current_clip: initial_clip.to_string(),
            current_frame: 0.0,
            is_loop: true,
            prev_clip: None,
            prev_frame: 0.0,
            blend_ms: 0,
            prev_blend_ms: 0,
            connect_prev: false,
            chain: Vec::new(),
            chain_idx: 0,
            base_loop_clip: initial_clip.to_string(),
            play_ended: false,
        }
    }

    pub fn current_clip(&self) -> &str {
        &self.current_clip
    }

    pub fn play(&mut self, clip: &str, connect_prev: bool, blend_ms: i32, is_loop: bool) {
        if clip.is_empty() {
            return;
        }
        self.chain.clear();
        self.start_clip(clip, connect_prev, blend_ms, is_loop);
        if is_loop {
            self.base_loop_clip = clip.to_string();
        }
    }

    pub fn chain_play(&mut self, entries: Vec<ChainEntry>) {
        if entries.is_empty() {
            return;
        }
        self.chain = entries;
        self.chain_idx = 0;
        let first = self.chain[0].clone();
        self.start_clip(&first.clip_name, first.connect_prev, first.blend_ms, first.is_loop);
    }

    fn start_clip(&mut self, clip: &str, connect_prev: bool, blend_ms: i32, is_loop: bool) {
        if blend_ms > 0 && !self.current_clip.is_empty() {
            self.prev_clip = Some(self.current_clip.clone());
            self.prev_frame = self.current_frame;
        } else {
            self.prev_clip = None;
        }
        self.current_clip = clip.to_string();
        self.current_frame = 0.0;
        self.connect_prev = connect_prev;
        self.blend_ms = blend_ms;
        self.prev_blend_ms = blend_ms;
        self.is_loop = is_loop;
        self.play_ended = false;
    }

    pub fn stop(&mut self) {
        self.chain.clear();
        let base = self.base_loop_clip.clone();
        self.start_clip(&base, false, 200, true);
    }

    /// Advance animation time by `diff_ms` milliseconds (30 fps MMD frames).
    pub fn next(&mut self, diff_ms: i32, clips: &HashMap<String, AnimationClip>) {
        let total = clips
            .get(&self.current_clip)
            .map(|c| c.total_frames.max(1.0))
            .unwrap_or(1.0);
        self.current_frame += (diff_ms as f32 * 30.0) / 1000.0;

        if self.current_frame > total {
            if !self.is_loop {
                self.play_ended = true;
                if self.chain_idx + 1 < self.chain.len() {
                    self.chain_idx += 1;
                    let next_entry = self.chain[self.chain_idx].clone();
                    self.start_clip(
                        &next_entry.clip_name,
                        next_entry.connect_prev,
                        next_entry.blend_ms,
                        next_entry.is_loop,
                    );
                } else {
                    self.chain.clear();
                    let base = self.base_loop_clip.clone();
                    self.start_clip(&base, false, 200, true);
                }
                return;
            }
            self.current_frame %= total;
        }

        if self.prev_clip.is_some() {
            if self.connect_prev {
                let prev_total = self
                    .prev_clip
                    .as_ref()
                    .and_then(|n| clips.get(n))
                    .map(|c| c.total_frames.max(1.0))
                    .unwrap_or(1.0);
                self.prev_frame = self.current_frame * prev_total / total;
            }
            self.prev_blend_ms -= diff_ms;
            if self.prev_blend_ms <= 0 {
                self.prev_blend_ms = 0;
                self.prev_clip = None;
            }
        }
    }

    /// Sample blended bone transforms `(translation, rotation)` for the current state.
    pub fn sample_pose(
        &self,
        bones: &[Bone],
        clips: &HashMap<String, AnimationClip>,
    ) -> Vec<(Vec3, Quat)> {
        let cur_clip = clips.get(&self.current_clip);
        let prev_clip = self.prev_clip.as_ref().and_then(|n| clips.get(n));
        let prev_weight = if prev_clip.is_some() && self.blend_ms > 0 {
            (self.prev_blend_ms as f32 / self.blend_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        bones
            .iter()
            .map(|b| {
                let (ct, cr) = cur_clip
                    .and_then(|c| c.bone_tracks.get(&b.name))
                    .map(|tr| sample_track(tr, self.current_frame))
                    .unwrap_or((Vec3::ZERO, Quat::IDENTITY));
                if let Some(pc) = prev_clip {
                    if prev_weight > 0.0 {
                        let (pt, pr) = pc
                            .bone_tracks
                            .get(&b.name)
                            .map(|tr| sample_track(tr, self.prev_frame))
                            .unwrap_or((Vec3::ZERO, Quat::IDENTITY));
                        let t = ct.lerp(pt, prev_weight);
                        let r = cr.slerp(pr, prev_weight);
                        return (t, r);
                    }
                }
                (ct, cr)
            })
            .collect()
    }
}

/// Evaluate cubic Bezier X->Y curve used by VMD keyframes.
fn eval_bezier(x: f32, cp: [f32; 4]) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let [x1, y1, x2, y2] = cp;
    let mut t = x;
    for _ in 0..8 {
        let inv = 1.0 - t;
        let bx = 3.0 * inv * inv * t * x1 + 3.0 * inv * t * t * x2 + t * t * t;
        let dbx = 3.0 * inv * inv * x1 + 6.0 * inv * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        if dbx.abs() < 1e-5 {
            break;
        }
        t = (t - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - t;
    3.0 * inv * inv * t * y1 + 3.0 * inv * t * t * y2 + t * t * t
}

fn sample_track(track: &[BoneKeyframe], frame: f32) -> (Vec3, Quat) {
    if track.is_empty() {
        return (Vec3::ZERO, Quat::IDENTITY);
    }
    if frame <= track[0].frame || track.len() == 1 {
        return (track[0].translation, track[0].rotation);
    }
    let last = &track[track.len() - 1];
    if frame >= last.frame {
        return (last.translation, last.rotation);
    }
    let idx = track.partition_point(|k| k.frame <= frame).saturating_sub(1);
    let k0 = &track[idx];
    let k1 = &track[idx + 1];
    let span = (k1.frame - k0.frame).max(1e-4);
    let t = ((frame - k0.frame) / span).clamp(0.0, 1.0);

    let tx = k0.translation.x + (k1.translation.x - k0.translation.x) * eval_bezier(t, k1.interp_x);
    let ty = k0.translation.y + (k1.translation.y - k0.translation.y) * eval_bezier(t, k1.interp_y);
    let tz = k0.translation.z + (k1.translation.z - k0.translation.z) * eval_bezier(t, k1.interp_z);
    let tr = eval_bezier(t, k1.interp_r);
    let rot = k0.rotation.slerp(k1.rotation, tr);
    (Vec3::new(tx, ty, tz), rot)
}

/// Compute global bone skinning matrices (`world * inv_bind_pose`) and run CPU vertex skinning.
pub fn compute_skin_matrices(bones: &[Bone], local_pose: &[(Vec3, Quat)]) -> Vec<Mat4> {
    let n = bones.len();
    if n == 0 {
        return Vec::new();
    }
    let mut local_mats = vec![Mat4::IDENTITY; n];
    let mut world_mats = vec![Mat4::IDENTITY; n];

    for (i, b) in bones.iter().enumerate() {
        let (t, r) = local_pose.get(i).copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        let rel_pos = match b.parent {
            Some(pi) if pi < n => b.rest_pos - bones[pi].rest_pos,
            _ => b.rest_pos,
        };
        local_mats[i] = Mat4::from_rotation_translation(r, rel_pos + t);
    }

    // Apply inherit-parent rotation/translation (PMX append flags)
    for (i, b) in bones.iter().enumerate() {
        if let Some((src_idx, rate)) = b.inherit_parent {
            if src_idx < n {
                let (st, sr) = local_pose.get(src_idx).copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
                let (mut t, mut r) = local_pose.get(i).copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
                if b.inherit_rot {
                    r = r * Quat::IDENTITY.slerp(sr, rate);
                }
                if b.inherit_pos {
                    t += st * rate;
                }
                let rel_pos = match b.parent {
                    Some(pi) if pi < n => b.rest_pos - bones[pi].rest_pos,
                    _ => b.rest_pos,
                };
                local_mats[i] = Mat4::from_rotation_translation(r, rel_pos + t);
            }
        }
    }

    for i in 0..n {
        world_mats[i] = match bones[i].parent {
            Some(pi) if pi < i => world_mats[pi] * local_mats[i],
            Some(pi) if pi < n => world_mats[pi] * local_mats[i],
            _ => local_mats[i],
        };
    }

    // Simple CCD IK pass for leg/foot IK chains
    for (ik_idx, b) in bones.iter().enumerate() {
        let Some(ik) = &b.ik else { continue; };
        let ik_pos = world_mats[ik_idx].w_axis.truncate();
        let target_idx = ik.target_bone;
        if target_idx >= n {
            continue;
        }
        let iters = ik.iterations.min(16);
        for _ in 0..iters {
            let eff_pos = world_mats[target_idx].w_axis.truncate();
            if eff_pos.distance_squared(ik_pos) < 1e-4 {
                break;
            }
            for link in &ik.links {
                let li = link.bone_index;
                if li >= n {
                    continue;
                }
                let link_pos = world_mats[li].w_axis.truncate();
                let to_eff = (world_mats[target_idx].w_axis.truncate() - link_pos).normalize_or_zero();
                let to_ik = (ik_pos - link_pos).normalize_or_zero();
                if to_eff.length_squared() < 0.5 || to_ik.length_squared() < 0.5 {
                    continue;
                }
                let dot = to_eff.dot(to_ik).clamp(-1.0, 1.0);
                let ang = dot.acos().min(ik.max_angle_rad);
                if ang < 1e-4 {
                    continue;
                }
                let axis = to_eff.cross(to_ik);
                if axis.length_squared() < 1e-6 {
                    continue;
                }
                let delta_rot = Quat::from_axis_angle(axis.normalize(), ang);
                let delta_mat = Mat4::from_quat(delta_rot);
                let (_, cur_rot, cur_tr) = world_mats[li].to_scale_rotation_translation();
                let _ = (cur_rot, cur_tr);
                // Rotate link world matrix around link_pos
                let rot_only = delta_mat * Mat4::from_cols(
                    world_mats[li].x_axis,
                    world_mats[li].y_axis,
                    world_mats[li].z_axis,
                    VEC4_W_UNIT,
                );
                world_mats[li].x_axis = rot_only.x_axis;
                world_mats[li].y_axis = rot_only.y_axis;
                world_mats[li].z_axis = rot_only.z_axis;
                // Re-propagate descendants from li
                for j in 0..n {
                    if let Some(p) = bones[j].parent {
                        if p == li || (p > li && j > li) {
                            world_mats[j] = world_mats[p] * local_mats[j];
                        }
                    }
                }
            }
        }
    }

    // Multiply by inverse bind pose (rest_pos translation inverse)
    let mut skin_mats = Vec::with_capacity(n);
    for (i, b) in bones.iter().enumerate() {
        let inv_bind = Mat4::from_translation(-b.rest_pos);
        skin_mats.push(world_mats[i] * inv_bind);
    }
    skin_mats
}

const VEC4_W_UNIT: glam::Vec4 = glam::Vec4::new(0.0, 0.0, 0.0, 1.0);

/// Skin all vertices into `(position, normal)` pairs on CPU.
pub fn skin_model_vertices(model: &ModelData, skin_mats: &[Mat4]) -> Vec<(Vec3, Vec3)> {
    if skin_mats.is_empty() {
        return model.vertices.iter().map(|v| (v.pos, v.normal)).collect();
    }
    model
        .vertices
        .iter()
        .map(|v| {
            let mut p = Vec3::ZERO;
            let mut n = Vec3::ZERO;
            let mut w_sum = 0.0f32;
            for k in 0..4 {
                let w = v.bone_weights[k];
                if w <= 0.0 {
                    continue;
                }
                let bi = v.bone_indices[k] as usize;
                if let Some(m) = skin_mats.get(bi) {
                    p += m.transform_point3(v.pos) * w;
                    n += m.transform_vector3(v.normal) * w;
                    w_sum += w;
                }
            }
            if w_sum > 0.001 {
                (p, n.normalize_or_zero())
            } else {
                (v.pos, v.normal)
            }
        })
        .collect()
}
