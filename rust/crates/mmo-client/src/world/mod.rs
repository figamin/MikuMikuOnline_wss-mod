use crate::config::ClientConfig;
#[cfg(not(target_arch = "wasm32"))]
use crate::embedded::DEFAULT_INFO_JSON;
use crate::net::{ChannelInfo, CommandManager};
use crate::plugins::PluginManager;
use chrono::{Datelike, Local, Timelike};
use glam::{Mat4, Vec3, Vec4};
use mmo_assets::{
    compute_skin_matrices, create_fallback_character, create_fallback_skydome,
    create_fallback_stage, create_fallback_warp_object, create_procedural_motions, parse_pmd,
    parse_pmx, parse_vmd, parse_x, skin_model_vertices, AnimationClip, ChainEntry, ModelCatalog,
    ModelData, ModelEntry, MotionPlayer, MotionSpec, StageCollider,
};
use mmo_protocol::{
    encode_theta, AccountProperty, Packet, PlayerPosition, WireReader, THETA_DEGTBL,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct CameraState {
    pub theta: f32,
    pub phi: f32,
    pub radius: f32,
    pub default_radius: f32,
    pub fov_deg: f32,
    pub target_height: f32,
    pub manual_control: bool,
    pub current_pos: Vec3,
    pub current_target: Vec3,
    pub wall_camera_cnt: i32,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            theta: 0.0,
            phi: 20.0f32.to_radians(),
            radius: 7.0,
            default_radius: 7.0,
            fov_deg: 60.0,
            target_height: 0.8,
            manual_control: false,
            current_pos: Vec3::new(0.0, 20.0, -140.0),
            current_target: Vec3::new(0.0, 15.0, 0.0),
            wall_camera_cnt: 0,
        }
    }
}

impl CameraState {
    pub fn fix_position(
        &mut self,
        player_pos: Vec3,
        player_roty: f32,
        model_height: f32,
        map_scale: f32,
        camera_dir_mode: i32,
        collider: &StageCollider,
    ) {
        if camera_dir_mode == 0 && !self.manual_control {
            self.theta = player_roty;
        }
        let target_pos =
            player_pos + Vec3::new(0.0, model_height * self.target_height + 0.2, 0.0) * map_scale;

        let phi_sin_arg = if self.phi >= std::f32::consts::PI {
            self.phi + std::f32::consts::FRAC_PI_2
        } else {
            self.phi
        };
        let mut cam_pos = target_pos
            + Vec3::new(
                self.phi.cos() * self.theta.sin(),
                phi_sin_arg.sin(),
                self.phi.cos() * self.theta.cos(),
            ) * (self.radius * map_scale);

        let model_coll_size = (model_height
            * if self.target_height < 0.5 {
                1.0 - self.target_height
            } else {
                self.target_height
            }
            + 0.25)
            * map_scale;

        if let Some(hit) = collider.raycast_segment(target_pos, cam_pos) {
            if cam_pos.distance(player_pos) > 4.0 {
                self.wall_camera_cnt += 1;
                if self.wall_camera_cnt > 15 && cam_pos.distance(player_pos) < 7.0 {
                    cam_pos.x = hit.hit_point.x;
                    cam_pos.z = hit.hit_point.z;
                } else {
                    cam_pos = hit.hit_point - (hit.hit_point - target_pos) * 0.2;
                }
            }
        } else {
            self.wall_camera_cnt = 0;
        }

        let d = cam_pos.distance(target_pos);
        if d <= model_coll_size {
            let dir = if d > 1e-5 {
                (cam_pos - target_pos) / d
            } else {
                Vec3::NEG_Z
            };
            cam_pos = target_pos + dir * model_coll_size;
        }

        let delta = (cam_pos - self.current_pos) * 0.3;
        self.current_pos += delta;
        self.current_target = target_pos;
    }

    pub fn view_proj_lh(&self, aspect: f32) -> Mat4 {
        let view = Mat4::look_at_lh(self.current_pos, self.current_target, Vec3::Y);
        let proj = Mat4::perspective_lh(
            self.fov_deg.to_radians(),
            aspect.max(0.1),
            1.0,
            20000.0,
        );
        proj * view
    }

    pub fn world_to_screen(&self, world: Vec3, w: f32, h: f32) -> Option<[f32; 2]> {
        let vp = self.view_proj_lh(w / h.max(1.0));
        let clip = vp * Vec4::new(world.x, world.y, world.z, 1.0);
        if clip.w <= 0.001 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.z < 0.0 || ndc.z > 1.0 {
            return None;
        }
        let sx = (ndc.x * 0.5 + 0.5) * w;
        let sy = (1.0 - (ndc.y * 0.5 + 0.5)) * h;
        Some([sx, sy])
    }
}

#[derive(Debug, Clone)]
pub struct LightState {
    pub direction: Vec3,
    pub diffuse: Vec3,
    pub ambient: Vec3,
    pub sky_tint: Vec3,
}

impl Default for LightState {
    fn default() -> Self {
        Self {
            direction: Vec3::new(-0.4, -0.8, 0.45).normalize(),
            diffuse: Vec3::splat(0.65),
            ambient: Vec3::splat(0.55),
            sky_tint: Vec3::ONE,
        }
    }
}

impl LightState {
    pub fn update_from_clock(&mut self) {
        let now = Local::now();
        let secs = (now.hour() * 3600 + now.minute() * 60 + now.second()) as f32;
        let day_t = secs / 86400.0; // 0..1
        let sun_angle = (day_t - 0.25) * std::f32::consts::TAU; // sunrise ~6:00, noon ~12:00
        let elev = sun_angle.sin();
        let azim = sun_angle.cos();
        self.direction = Vec3::new(-azim * 0.6, -elev.max(0.15), 0.45).normalize();

        let _ = now.day();
        if elev > 0.15 {
            // Day
            self.diffuse = Vec3::splat(0.68);
            self.ambient = Vec3::splat(0.58);
            self.sky_tint = Vec3::new(1.0, 1.0, 1.0);
        } else if elev > -0.15 {
            // Sunrise / sunset warm glow
            let t = ((elev + 0.15) / 0.30).clamp(0.0, 1.0);
            self.diffuse = Vec3::new(0.72, 0.42 + 0.25 * t, 0.28 + 0.35 * t);
            self.ambient = Vec3::new(0.45, 0.35 + 0.2 * t, 0.38 + 0.2 * t);
            self.sky_tint = Vec3::new(0.95, 0.65 + 0.35 * t, 0.55 + 0.45 * t);
        } else {
            // Night
            self.diffuse = Vec3::new(0.18, 0.22, 0.35);
            self.ambient = Vec3::new(0.22, 0.25, 0.38);
            self.sky_tint = Vec3::new(0.18, 0.22, 0.38);
        }
    }
}

#[derive(Debug, Clone)]
pub struct InputState {
    pub forward: bool,
    pub backward: bool,
    pub turn_left: bool,
    pub turn_right: bool,
    pub jump: bool,
    pub walk_held: bool,
    pub walk_toggled: bool,
    pub numpad_motion: Option<String>,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            forward: false,
            backward: false,
            turn_left: false,
            turn_right: false,
            jump: false,
            walk_held: false,
            walk_toggled: false,
            numpad_motion: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalPlayer {
    pub pos: Vec3,
    pub vel: Vec3,
    pub acc: Vec3,
    pub roty: f32,
    pub roty_speed: f32,
    pub is_walking: bool,
    pub any_move: bool,
    pub model_name: String,
    pub model_height: f32,
    pub shadow_size: f32,
    pub flight_duration_ideal: f32,
    pub jump_height: f32,
    pub current_motion: String,
    pub motion_player: MotionPlayer,
    pub motion_allocation: HashMap<String, String>,
    pub motion_modes: HashMap<String, MotionSpec>,
    pub camera_linked_roty: bool,
    dummy_move_count: i32,
}

impl Default for LocalPlayer {
    fn default() -> Self {
        let model_height = 1.58f32;
        Self {
            pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            acc: Vec3::ZERO,
            roty: 0.0,
            roty_speed: 0.0,
            is_walking: false,
            any_move: false,
            model_name: "char:初音ミク".into(),
            model_height,
            shadow_size: 0.35,
            flight_duration_ideal: (model_height * 2.0 / 9.8).sqrt()
                + (model_height * 0.8 / 9.8).sqrt(),
            jump_height: 15.0f32.sqrt() * 2.0,
            current_motion: "stand".into(),
            motion_player: MotionPlayer::new("stand"),
            motion_allocation: HashMap::new(),
            motion_modes: HashMap::new(),
            camera_linked_roty: false,
            dummy_move_count: 2,
        }
    }
}

impl LocalPlayer {
    pub fn reset_position(&mut self, start_points: &[Vec3], collider: &StageCollider, init_pos: Option<Vec3>) {
        self.pos = init_pos.unwrap_or_else(|| start_points.first().copied().unwrap_or(Vec3::ZERO));
        self.pos.y = collider
            .get_floor_y(self.pos + Vec3::new(0.0, 20.0, 0.0), self.pos - Vec3::new(0.0, 20.0, 0.0))
            .unwrap_or(self.pos.y);
        self.vel = Vec3::ZERO;
        self.acc = Vec3::ZERO;
    }

    pub fn rescue_position(&mut self, start_points: &[Vec3], collider: &StageCollider) {
        let p = start_points.first().copied().unwrap_or(Vec3::ZERO);
        self.pos = p;
        self.pos.y = collider
            .get_floor_y(p - Vec3::new(0.0, 100.0, 0.0), p + Vec3::new(0.0, 100.0, 0.0))
            .unwrap_or(p.y);
        self.vel = Vec3::ZERO;
        self.acc = Vec3::ZERO;
    }

    pub fn play_motion(&mut self, name: &str, is_loop: bool) {
        if let Some(MotionSpec::Chain { mode, files }) = self.motion_modes.get(name) {
            let mut entries = Vec::with_capacity(files.len());
            for (i, _) in files.iter().enumerate() {
                let last = i + 1 == files.len();
                entries.push(ChainEntry {
                    clip_name: format!("{}@{}", name, i),
                    is_loop: mode == "el" && last,
                    blend_ms: 200,
                    connect_prev: false,
                });
            }
            self.motion_player.chain_play(entries);
        } else {
            self.motion_player.play(name, false, 200, is_loop);
        }
    }

    pub fn update(
        &mut self,
        dt_sec: f32,
        input: &InputState,
        walk_change_type: i32,
        map_scale: f32,
        min_height: f32,
        start_points: &[Vec3],
        collider: &StageCollider,
        clips: &HashMap<String, AnimationClip>,
        camera_theta: &mut f32,
    ) -> Option<String> {
        let dt_sec = dt_sec.clamp(0.001, 0.05);
        if self.pos.y < min_height {
            self.rescue_position(start_points, collider);
        }

        let prev_pos = self.pos;
        let prev_vel = self.vel;
        let prev_acc = self.acc;
        let prev_roty_speed = self.roty_speed;
        let prev_motion = self.current_motion.clone();

        let mut tmp_vel = prev_vel * dt_sec;
        tmp_vel.y *= self.jump_height / 5.0;
        self.pos = prev_pos + tmp_vel;

        let mut tmp_acc = prev_acc * dt_sec;
        tmp_acc.y *= (1.0 / self.flight_duration_ideal) * (self.jump_height / 5.0);
        self.vel = prev_vel + tmp_acc;
        self.acc = prev_acc;
        self.roty += prev_roty_speed * dt_sec;

        if self.camera_linked_roty {
            if prev_roty_speed != 0.0 {
                *camera_theta = self.roty;
            } else {
                self.roty = *camera_theta;
            }
        }

        let (front_hit, slid_pos) = collider.front_collides(
            0.4,
            self.pos,
            prev_pos,
            1.0 * map_scale,
            (self.model_height - 0.1) * map_scale,
            map_scale,
        );
        if front_hit {
            if self.acc.y == 0.0 {
                self.pos = slid_pos;
            } else {
                self.pos.x = slid_pos.x;
                self.pos.z = slid_pos.z;
            }
            self.vel.x = 0.0;
            self.vel.z = 0.0;
        }

        let floor_exists = collider.floor_exists(self.pos, self.model_height, 50.0, map_scale);
        if floor_exists.is_none() {
            self.pos.x = slid_pos.x;
            self.pos.z = slid_pos.z;
            self.vel.x = 0.0;
            self.vel.z = 0.0;
        }

        let foot_floor = collider.floor_exists(self.pos, self.model_height, 0.0, map_scale);
        let pos_diff_len = (self.pos - prev_pos).length();
        if pos_diff_len > 0.0 {
            if prev_acc.y == 0.0 {
                let y_max = (45.0f32.to_radians()).sin() * pos_diff_len;
                let y_min = (-45.0f32.to_radians()).sin() * pos_diff_len;
                let slope_hit = collider.raycast_segment(
                    self.pos + Vec3::new(0.0, y_max, 0.0),
                    self.pos + Vec3::new(0.0, y_min, 0.0),
                );
                if let (Some(hit), Some(fl)) = (slope_hit, floor_exists) {
                    if (hit.hit_point.y - fl.y).abs() <= 0.001 * fl.y.abs().max(1.0) {
                        let diff = hit.hit_point - prev_pos;
                        if diff.length() > 0.0 {
                            self.pos = prev_pos + diff.normalize() * pos_diff_len;
                        }
                    }
                } else if let Some(fl) = floor_exists {
                    if fl.y < self.pos.y {
                        self.acc.y = -9.8 * map_scale;
                    } else if fl.y < self.pos.y + 0.6 * map_scale {
                        let mut delta = prev_pos - self.pos;
                        delta.y = fl.y - self.pos.y;
                        let xz = Vec3::new(delta.x, 0.0, delta.z).length();
                        if xz > 0.0 && (delta.y / xz) < 1.0 {
                            self.pos.y = fl.y;
                        } else {
                            self.pos = prev_pos;
                        }
                    } else {
                        self.pos = prev_pos;
                    }
                } else {
                    self.pos = prev_pos;
                }
            } else if prev_acc.y < 0.0 {
                if self.pos.y <= prev_pos.y {
                    if let Some(fl) = foot_floor {
                        self.pos = fl;
                        self.acc.y = 0.0;
                        self.vel.y = 0.0;
                    }
                } else {
                    let top = Vec3::new(0.0, self.model_height * map_scale, 0.0);
                    if let Some(ceil) = collider.raycast_segment(prev_pos + top, self.pos + top) {
                        self.pos = ceil.hit_point - top;
                        self.vel.y = -prev_vel.y;
                    }
                }
            }
        }

        self.any_move = false;
        if self.acc.y == 0.0 {
            self.vel = Vec3::ZERO;
        }

        // Apply user input
        let move_speed: f32 = match self.current_motion.as_str() {
            "walk" => 2.0,
            "run" => 8.0,
            _ => 0.0,
        };
        let rot_speed = match self.current_motion.as_str() {
            "run" => 180.0f32.to_radians(),
            _ => 90.0f32.to_radians(),
        };

        let mut move_dir = 0i32;
        if self.dummy_move_count > 0 {
            self.dummy_move_count -= 1;
            if self.dummy_move_count == 1 {
                move_dir += 1;
            }
        } else {
            if input.forward {
                move_dir += 1;
            }
            if input.backward {
                move_dir -= 1;
            }
        }

        if walk_change_type == 0 {
            self.is_walking = input.walk_held;
        } else {
            self.is_walking = input.walk_toggled;
        }

        if self.acc.y == 0.0 && move_dir != 0 {
            self.any_move = true;
            self.vel = Vec3::new(self.roty.sin(), 0.0, self.roty.cos())
                * (-move_dir as f32 * move_speed.max(2.0) * map_scale);
            self.current_motion = if self.is_walking { "walk" } else { "run" }.into();
        } else if self.acc.y != 0.0 {
            self.any_move = true;
            let mut vel = self.vel
                + Vec3::new(self.roty.sin(), 0.0, self.roty.cos())
                    * (-move_dir as f32 * 5.0 * map_scale);
            let old_y = self.vel.y;
            vel.y = 0.0;
            let max_s = move_speed.max(1.0) * map_scale;
            if vel.length() > max_s {
                vel = vel.normalize() * max_s;
            }
            vel.y = old_y;
            self.vel = vel;
        } else {
            self.current_motion = "stand".into();
        }

        let mut rot_dir = 0i32;
        if input.turn_right {
            rot_dir += 1;
        }
        if input.turn_left {
            rot_dir -= 1;
        }
        if rot_dir != 0 {
            self.any_move = true;
            self.roty_speed = rot_dir as f32 * rot_speed;
        } else {
            self.roty_speed = 0.0;
        }

        if self.acc.y == 0.0 && input.jump {
            self.any_move = true;
            self.acc.y = -9.8 * map_scale;
            self.vel.y += self.jump_height * map_scale;
        }

        if prev_motion != self.current_motion {
            let connect_prev = (self.current_motion == "walk" || self.current_motion == "run")
                && (prev_motion == "walk" || prev_motion == "run");
            self.motion_player
                .play(&self.current_motion, connect_prev, 200, true);
        }

        let mut motion_json_to_send = None;
        if let Some(slot) = &input.numpad_motion {
            if let Some(mname) = self.motion_allocation.get(slot).cloned() {
                let is_lp = matches!(self.motion_modes.get(&mname), Some(MotionSpec::Single(_)));
                self.play_motion(&mname, is_lp);
                motion_json_to_send =
                    Some(serde_json::json!({"type": "motion", "data": mname}).to_string());
            }
        }

        self.motion_player
            .next((dt_sec * 1000.0).round() as i32, clips);

        motion_json_to_send
    }
}

#[derive(Debug, Clone)]
pub struct RemotePlayer {
    pub user_id: u32,
    pub pos: Vec3,
    pub target_pos: Vec3,
    pub prev_target_pos: Vec3,
    pub roty: f32,
    pub target_theta: u8,
    pub target_vy: i8,
    pub move_vy: f32,
    pub jump_flag: bool,
    pub jump_end: bool,
    pub time_now: f32,
    pub model_height: f32,
    pub shadow_size: f32,
    pub current_motion: String,
    pub motion_player: MotionPlayer,
}

impl RemotePlayer {
    pub fn new(user_id: u32, pos: Vec3, model_height: f32) -> Self {
        Self {
            user_id,
            pos,
            target_pos: pos,
            prev_target_pos: pos,
            roty: 0.0,
            target_theta: 0,
            target_vy: 0,
            move_vy: 0.0,
            jump_flag: false,
            jump_end: false,
            time_now: 0.0,
            model_height,
            shadow_size: 0.35,
            current_motion: "stand".into(),
            motion_player: MotionPlayer::new("stand"),
        }
    }

    pub fn update(
        &mut self,
        dt_sec: f32,
        map_scale: f32,
        clips: &HashMap<String, AnimationClip>,
    ) {
        let dt_sec = dt_sec.clamp(0.001, 0.05);
        if self.target_pos != self.prev_target_pos {
            self.time_now = 0.0;
            self.jump_end = false;
            self.prev_target_pos = self.target_pos;
        }

        let dist = self.target_pos.distance(self.pos);
        let prev_motion = self.current_motion.clone();
        if dist < 200.0 {
            let speed = (dist * 3.0).min(80.0);
            if (dist > 0.5 || (self.target_pos.y - self.pos.y) > 0.0) && !self.jump_end {
                let mut dir = self.target_pos - self.pos;
                if self.target_vy != 0 {
                    dir.y = 0.0;
                }
                let step = speed * dt_sec;
                let diff = if dir.length() > step && dir.length() > 1e-5 {
                    dir.normalize() * step
                } else {
                    dir
                };
                self.roty = (-dir.x).atan2(-dir.z);
                self.time_now += dt_sec;
                self.pos += diff;
                if self.target_vy != 0 && !self.jump_flag {
                    self.move_vy = 15.0f32.sqrt() * 2.0 * map_scale;
                    self.jump_flag = true;
                }
                if self.jump_flag {
                    self.move_vy -= 9.8 * map_scale * dt_sec;
                    self.pos.y = (self.pos.y + self.move_vy * dt_sec).max(self.target_pos.y);
                    if self.pos.y <= self.target_pos.y + 0.05 {
                        self.pos.y = self.target_pos.y;
                        self.jump_flag = false;
                        self.move_vy = 0.0;
                    }
                }
                if THETA_DEGTBL.contains(&self.target_theta) {
                    self.roty = self.target_theta as f32;
                }
                self.current_motion = if step > 0.205 { "run" } else { "walk" }.into();
            } else {
                if THETA_DEGTBL.contains(&self.target_theta) {
                    self.roty = self.target_theta as f32;
                }
                self.current_motion = "stand".into();
            }
        } else {
            self.pos = self.target_pos;
        }

        if prev_motion != self.current_motion {
            self.motion_player
                .play(&self.current_motion, false, 200, true);
        }
        self.motion_player
            .next((dt_sec * 1000.0).round() as i32, clips);
    }
}

#[derive(Debug, Clone)]
pub struct PlayerRecord {
    pub id: u32,
    pub name: String,
    pub trip: String,
    pub model_name: String,
    pub login: bool,
    pub channel: u8,
    pub revision: u32,
    pub ping: i32,
    pub pos: Vec3,
    pub roty: f32,
}

pub struct WorldState {
    pub catalog: ModelCatalog,
    pub model_cache: HashMap<String, Arc<ModelData>>,
    pub clips_cache: HashMap<String, HashMap<String, AnimationClip>>,
    pub fallback_character: Arc<ModelData>,
    pub fallback_clips: HashMap<String, AnimationClip>,

    pub stage_model: Arc<ModelData>,
    pub skydome_model: Arc<ModelData>,
    pub warp_model: Arc<ModelData>,
    pub collider: StageCollider,
    pub map_scale: f32,
    pub min_height: f32,
    pub start_points: Vec<Vec3>,
    pub skydome_scale: f32,
    pub skydome_rot_y: f32,
    pub warp_scale: f32,

    pub camera: CameraState,
    pub light: LightState,
    pub local: LocalPlayer,
    pub players: HashMap<u32, PlayerRecord>,
    pub remotes: HashMap<u32, RemotePlayer>,
    pub pos_broadcast_acc: f32,
}

impl WorldState {
    pub fn new() -> Self {
        let fallback_stage = Arc::new(create_fallback_stage());
        let map_scale = 20.0;
        let collider = StageCollider::build(&fallback_stage, map_scale);
        let fallback_character = Arc::new(create_fallback_character());
        let fallback_clips = create_procedural_motions();

        Self {
            catalog: ModelCatalog::default(),
            model_cache: HashMap::new(),
            clips_cache: HashMap::new(),
            fallback_character,
            fallback_clips,
            stage_model: fallback_stage,
            skydome_model: Arc::new(create_fallback_skydome()),
            warp_model: Arc::new(create_fallback_warp_object()),
            collider,
            map_scale,
            min_height: -200.0,
            start_points: vec![Vec3::ZERO],
            skydome_scale: 80.0,
            skydome_rot_y: 0.0,
            warp_scale: 80.0,
            camera: CameraState::default(),
            light: LightState::default(),
            local: LocalPlayer::default(),
            players: HashMap::new(),
            remotes: HashMap::new(),
            pos_broadcast_acc: 0.0,
        }
    }

    pub fn scan_models(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.catalog = ModelCatalog::scan(std::path::Path::new("./models"), DEFAULT_INFO_JSON);
        }
    }

    pub fn load_stage_for_channel(&mut self, channel: &ChannelInfo, init_pos: Option<[f32; 3]>) {
        if let Some(entry) = self.catalog.resolve(&channel.stage).cloned() {
            if let Some(model) = self.load_entry_model(&entry) {
                self.map_scale = entry.map_scale;
                self.min_height = entry.min_height;
                self.start_points = entry
                    .start_points
                    .iter()
                    .map(|p| Vec3::from_array(*p))
                    .collect();
                self.collider = StageCollider::build(&model, self.map_scale);
                self.stage_model = model;
            }
        } else {
            let st = Arc::new(create_fallback_stage());
            self.map_scale = 20.0;
            self.min_height = -200.0;
            self.start_points = vec![Vec3::ZERO];
            self.collider = StageCollider::build(&st, self.map_scale);
            self.stage_model = st;
        }

        if let Some(sky) = self.catalog.resolve("skydome").cloned() {
            if let Some(m) = self.load_entry_model(&sky) {
                self.skydome_scale = sky.info.get("scale").and_then(|v| v.as_f64()).unwrap_or(80.0) as f32;
                self.skydome_model = m;
            }
        }

        if let Some(warp) = self.catalog.resolve("warpobj").cloned() {
            if let Some(m) = self.load_entry_model(&warp) {
                self.warp_scale = warp.info.get("scale").and_then(|v| v.as_f64()).unwrap_or(80.0) as f32;
                self.warp_model = m;
            }
        }

        self.local.reset_position(
            &self.start_points,
            &self.collider,
            init_pos.map(Vec3::from_array),
        );
    }

    pub fn set_local_character_model(&mut self, model_name: &str) {
        self.local.model_name = model_name.to_string();
        if let Some(entry) = self.catalog.resolve(model_name).cloned() {
            let _ = self.load_entry_model(&entry);
            self.local.model_height = entry.height;
            self.local.shadow_size = entry.shadow_size;
            self.local.motion_allocation = entry.motion_allocation;
            self.local.motion_modes = entry.motions;
        } else {
            self.local.model_height = 1.58;
            self.local.shadow_size = 0.35;
        }
    }

    pub fn load_dropped_model_bytes(&mut self, filename: &str, bytes: &[u8]) -> Option<String> {
        let lower = filename.to_ascii_lowercase();
        let model = if lower.ends_with(".pmx") {
            parse_pmx(filename, bytes).ok()
        } else if lower.ends_with(".pmd") {
            parse_pmd(filename, bytes).ok()
        } else if lower.ends_with(".x") {
            parse_x(filename, bytes).ok()
        } else if lower.ends_with(".vmd") {
            if let Ok(clip) = parse_vmd(filename, bytes) {
                let mut map = self
                    .clips_cache
                    .remove(&self.local.model_name)
                    .unwrap_or_else(|| self.fallback_clips.clone());
                map.insert("custom".into(), clip);
                self.clips_cache.insert(self.local.model_name.clone(), map);
                self.local.play_motion("custom", true);
            }
            return None;
        } else {
            None
        }?;

        let key = format!("char:{}", filename);
        self.model_cache.insert(key.clone(), Arc::new(model));
        self.clips_cache
            .insert(key.clone(), self.fallback_clips.clone());
        self.local.model_name = key.clone();
        Some(key)
    }

    pub fn get_character_model_and_clips(
        &self,
        model_name: &str,
    ) -> (&Arc<ModelData>, &HashMap<String, AnimationClip>) {
        if let Some(m) = self.model_cache.get(model_name) {
            let clips = self
                .clips_cache
                .get(model_name)
                .unwrap_or(&self.fallback_clips);
            (m, clips)
        } else {
            (&self.fallback_character, &self.fallback_clips)
        }
    }

    fn load_entry_model(&mut self, entry: &ModelEntry) -> Option<Arc<ModelData>> {
        if let Some(cached) = self.model_cache.get(&entry.name) {
            return Some(cached.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let bytes = std::fs::read(&entry.model_path).ok()?;
            let ext = entry
                .model_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let mut model = match ext.as_str() {
                "pmx" => parse_pmx(&entry.name, &bytes).ok()?,
                "pmd" => parse_pmd(&entry.name, &bytes).ok()?,
                "x" => parse_x(&entry.name, &bytes).ok()?,
                _ => return None,
            };
            // Preload local textures from entry.dir_path
            let mut tex_names: Vec<String> = model
                .materials
                .iter()
                .flat_map(|m| {
                    [m.texture.clone(), m.sphere_texture.clone(), m.toon_texture.clone()]
                        .into_iter()
                        .flatten()
                })
                .collect();
            tex_names.sort();
            tex_names.dedup();
            for tn in tex_names {
                let candidates = [
                    entry.dir_path.join(&tn),
                    entry.dir_path.join("toon").join(&tn),
                ];
                for cand in candidates {
                    if let Ok(tb) = std::fs::read(&cand) {
                        model.embedded_textures.insert(tn.clone(), tb);
                        break;
                    }
                }
            }

            let arc = Arc::new(model);
            self.model_cache.insert(entry.name.clone(), arc.clone());

            // Load VMD motions
            let mut clips = self.fallback_clips.clone();
            for (mname, spec) in &entry.motions {
                match spec {
                    MotionSpec::Single(f) => {
                        if let Some(clip) = load_vmd_file(&entry.dir_path, mname, f) {
                            clips.insert(mname.clone(), clip);
                        }
                    }
                    MotionSpec::Chain { files, .. } => {
                        for (i, f) in files.iter().enumerate() {
                            let cname = format!("{}@{}", mname, i);
                            if let Some(clip) = load_vmd_file(&entry.dir_path, &cname, f) {
                                clips.insert(cname, clip);
                            }
                        }
                    }
                }
            }
            self.clips_cache.insert(entry.name.clone(), clips);
            return Some(arc);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = entry;
            None
        }
    }

    pub fn apply_revision_patch(&mut self, patch: &[u8], my_id: u32, plugins: &mut PluginManager) {
        let mut r = WireReader::new(patch);
        let Ok(uid) = r.read_u32() else { return; };
        let Ok(new_rev) = r.read_u32() else { return; };
        if uid == 0 {
            return;
        }
        let mut pending_remote_model: Option<(String, glam::Vec3)> = None;
        {
            let rec = self.players.entry(uid).or_insert_with(|| PlayerRecord {
                id: uid,
                name: String::new(),
                trip: String::new(),
                model_name: String::new(),
                login: false,
                channel: 0,
                revision: 0,
                ping: -1,
                pos: Vec3::ZERO,
                roty: 0.0,
            });
            rec.revision = new_rev;

            while r.remaining() >= 2 {
                let Ok(prop_u16) = r.read_u16() else { break; };
                let Some(prop) = AccountProperty::from_u16(prop_u16) else { break; };
                match prop {
                    AccountProperty::Login => {
                        let v = r.read_u8().unwrap_or(0) != 0;
                        if !rec.login && v && !rec.name.is_empty() {
                            plugins.on_login(uid, &rec.name);
                        } else if rec.login && !v {
                            plugins.on_logout(uid, &rec.name);
                            rec.model_name.clear();
                            self.remotes.remove(&uid);
                        }
                        rec.login = v;
                    }
                    AccountProperty::Channel => {
                        rec.channel = r.read_u8().unwrap_or(0);
                    }
                    AccountProperty::Name => {
                        let was_empty = rec.name.is_empty();
                        if let Ok(s) = r.read_string_lossy() {
                            rec.name = s;
                            if was_empty && rec.login {
                                plugins.on_login(uid, &rec.name);
                            }
                        }
                    }
                    AccountProperty::Trip => {
                        if let Ok(s) = r.read_string_lossy() {
                            rec.trip = s;
                        }
                    }
                    AccountProperty::ModelName => {
                        if let Ok(s) = r.read_string_lossy() {
                            rec.model_name = s.clone();
                            if uid != my_id && !s.is_empty() {
                                pending_remote_model = Some((s, rec.pos));
                            }
                        }
                    }
                    AccountProperty::IpAddress => {
                        let _ = r.read_string_lossy();
                    }
                    AccountProperty::UdpPort => {
                        let _ = r.read_u16();
                    }
                    AccountProperty::Revision => {
                        let _ = r.read_u32();
                    }
                    AccountProperty::PublicKey => {
                        let _ = r.read_bytes();
                    }
                }
            }
        }
        if let Some((s, pos)) = pending_remote_model {
            if let Some(entry) = self.catalog.resolve(&s).cloned() {
                let _ = self.load_entry_model(&entry);
            }
            self.remotes
                .entry(uid)
                .or_insert_with(|| RemotePlayer::new(uid, pos, 1.58));
        }
    }

    pub fn update(
        &mut self,
        dt_sec: f32,
        input: &InputState,
        cfg: &ClientConfig,
        cmd_mgr: &mut CommandManager,
        plugins: &mut PluginManager,
    ) {
        self.light.update_from_clock();
        self.skydome_rot_y += 0.0001;

        let (_, local_clips) = self.get_character_model_and_clips(&self.local.model_name);
        let local_clips_cloned = local_clips.clone();
        if let Some(motion_json) = self.local.update(
            dt_sec,
            input,
            cfg.walk_change_type,
            self.map_scale,
            self.min_height,
            &self.start_points,
            &self.collider,
            &local_clips_cloned,
            &mut self.camera.theta,
        ) {
            cmd_mgr.send_json(&motion_json);
        }

        if self.camera.manual_control && self.local.any_move && !self.local.camera_linked_roty {
            self.camera.manual_control = false;
        }

        self.camera.fix_position(
            self.local.pos,
            self.local.roty,
            self.local.model_height,
            self.map_scale,
            cfg.camera_direction,
            &self.collider,
        );

        let my_id = cmd_mgr.user_id;
        if let Some(me) = self.players.get_mut(&my_id) {
            me.pos = self.local.pos;
            me.roty = self.local.roty;
        }

        let map_scale = self.map_scale;
        for (&uid, remote) in &mut self.remotes {
            let mname = self
                .players
                .get(&uid)
                .map(|p| p.model_name.as_str())
                .unwrap_or("");
            let clips = self
                .clips_cache
                .get(mname)
                .unwrap_or(&self.fallback_clips);
            remote.update(dt_sec, map_scale, clips);
            if let Some(rec) = self.players.get_mut(&uid) {
                rec.pos = remote.pos;
                rec.roty = remote.roty;
            }
        }

        // Broadcast local position every 0.5s (30 frames @ 60fps)
        self.pos_broadcast_acc += dt_sec;
        if self.pos_broadcast_acc >= 0.5 {
            self.pos_broadcast_acc = 0.0;
            let p = self.local.pos;
            let pos_pkt = Packet::ServerUpdatePlayerPosition(PlayerPosition {
                x: p.x.clamp(i16::MIN as f32, i16::MAX as f32) as i16,
                y: p.y.clamp(i16::MIN as f32, i16::MAX as f32) as i16,
                z: p.z.clamp(i16::MIN as f32, i16::MAX as f32) as i16,
                theta: encode_theta(self.local.roty),
                vy: self.local.vel.y.clamp(i8::MIN as f32, i8::MAX as f32) as i8,
            });
            cmd_mgr.send(pos_pkt);
        }

        plugins.update(dt_sec);
    }

    pub fn skinned_vertices_for(&self, model_name: &str, player: &MotionPlayer) -> (Arc<ModelData>, Vec<(Vec3, Vec3)>) {
        let (model, clips) = self.get_character_model_and_clips(model_name);
        let pose = player.sample_pose(&model.bones, clips);
        let mats = compute_skin_matrices(&model.bones, &pose);
        let skinned = skin_model_vertices(model, &mats);
        (model.clone(), skinned)
    }

    pub fn player_name_trip_map(&self) -> HashMap<u32, (String, String)> {
        self.players
            .iter()
            .map(|(&id, r)| (id, (r.name.clone(), r.trip.clone())))
            .collect()
    }
}

impl Default for WorldState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_vmd_file(model_dir: &std::path::Path, name: &str, filename: &str) -> Option<AnimationClip> {
    let p1 = model_dir.join(filename);
    let p2 = std::path::Path::new("./motions").join(filename);
    let bytes = std::fs::read(&p1).or_else(|_| std::fs::read(&p2)).ok()?;
    parse_vmd(name, &bytes).ok()
}
