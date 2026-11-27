use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Vertex {
    pub pos: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub bone_indices: [u16; 4],
    pub bone_weights: [f32; 4],
    pub edge_scale: f32,
}

impl Default for Vertex {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            normal: Vec3::Y,
            uv: Vec2::ZERO,
            bone_indices: [0; 4],
            bone_weights: [1.0, 0.0, 0.0, 0.0],
            edge_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Material {
    pub name: String,
    pub diffuse: Vec4,
    pub specular: Vec3,
    pub shininess: f32,
    pub ambient: Vec3,
    pub edge_color: Vec4,
    pub edge_size: f32,
    pub draw_edge: bool,
    pub texture: Option<String>,
    pub sphere_texture: Option<String>,
    pub sphere_mode: u8,
    pub toon_index: u8,
    pub toon_texture: Option<String>,
    pub double_sided: bool,
    pub semi_transparent: bool,
    pub index_offset: u32,
    pub index_count: u32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            diffuse: Vec4::ONE,
            specular: Vec3::splat(0.2),
            shininess: 5.0,
            ambient: Vec3::splat(0.5),
            edge_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
            edge_size: 1.0,
            draw_edge: true,
            texture: None,
            sphere_texture: None,
            sphere_mode: 0,
            toon_index: 0,
            toon_texture: None,
            double_sided: false,
            semi_transparent: false,
            index_offset: 0,
            index_count: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IkLink {
    pub bone_index: usize,
    pub has_limit: bool,
    pub min_angle: Vec3,
    pub max_angle: Vec3,
}

#[derive(Debug, Clone)]
pub struct IkData {
    pub target_bone: usize,
    pub iterations: u16,
    pub max_angle_rad: f32,
    pub links: Vec<IkLink>,
}

#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_pos: Vec3,
    pub flags: u16,
    pub ik: Option<IkData>,
    pub inherit_parent: Option<(usize, f32)>,
    pub inherit_rot: bool,
    pub inherit_pos: bool,
}

#[derive(Debug, Clone)]
pub struct Morph {
    pub name: String,
    pub vertex_offsets: Vec<(u32, Vec3)>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelData {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub materials: Vec<Material>,
    pub bones: Vec<Bone>,
    pub morphs: Vec<Morph>,
    /// Embedded or preloaded raw image bytes keyed by relative texture name.
    pub embedded_textures: HashMap<String, Vec<u8>>,
    pub is_character: bool,
}

#[derive(Debug, Clone)]
pub struct BoneKeyframe {
    pub frame: f32,
    pub translation: Vec3,
    pub rotation: Quat,
    /// Bezier curve control points `[x1, y1, x2, y2]` in `[0, 1]` for X, Y, Z, Rot.
    pub interp_x: [f32; 4],
    pub interp_y: [f32; 4],
    pub interp_z: [f32; 4],
    pub interp_r: [f32; 4],
}

impl Default for BoneKeyframe {
    fn default() -> Self {
        let lin = [0.25, 0.25, 0.75, 0.75];
        Self {
            frame: 0.0,
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            interp_x: lin,
            interp_y: lin,
            interp_z: lin,
            interp_r: lin,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MorphKeyframe {
    pub frame: f32,
    pub weight: f32,
}

#[derive(Debug, Clone, Default)]
pub struct AnimationClip {
    pub name: String,
    pub bone_tracks: HashMap<String, Vec<BoneKeyframe>>,
    pub morph_tracks: HashMap<String, Vec<MorphKeyframe>>,
    pub total_frames: f32,
}

fn push_box(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    half: Vec3,
    bone: u16,
    edge_scale: f32,
) {
    let corners = [
        Vec3::new(-half.x, -half.y, -half.z),
        Vec3::new(half.x, -half.y, -half.z),
        Vec3::new(half.x, half.y, -half.z),
        Vec3::new(-half.x, half.y, -half.z),
        Vec3::new(-half.x, -half.y, half.z),
        Vec3::new(half.x, -half.y, half.z),
        Vec3::new(half.x, half.y, half.z),
        Vec3::new(-half.x, half.y, half.z),
    ];
    let faces: [([usize; 4], Vec3); 6] = [
        ([0, 3, 2, 1], Vec3::NEG_Z),
        ([4, 5, 6, 7], Vec3::Z),
        ([0, 1, 5, 4], Vec3::NEG_Y),
        ([3, 7, 6, 2], Vec3::Y),
        ([0, 4, 7, 3], Vec3::NEG_X),
        ([1, 2, 6, 5], Vec3::X),
    ];
    let uvs = [
        Vec2::new(0.0, 1.0),
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(1.0, 1.0),
    ];
    for (quad, n) in faces {
        let base = verts.len() as u32;
        for (i, &ci) in quad.iter().enumerate() {
            verts.push(Vertex {
                pos: center + corners[ci],
                normal: n,
                uv: uvs[i],
                bone_indices: [bone, 0, 0, 0],
                bone_weights: [1.0, 0.0, 0.0, 0.0],
                edge_scale,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Procedural fallback stage (ground plaza + central dais + ramp + pillars) in MMD units.
pub fn create_fallback_stage() -> ModelData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut materials = Vec::new();

    // Main ground slab (y = -0.5..0.0, x/z in [-60..60])
    let start = indices.len() as u32;
    push_box(
        &mut vertices,
        &mut indices,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(60.0, 0.5, 60.0),
        0,
        0.0,
    );
    materials.push(Material {
        name: "plaza_floor".into(),
        diffuse: Vec4::new(0.82, 0.86, 0.88, 1.0),
        ambient: Vec3::new(0.45, 0.50, 0.54),
        draw_edge: false,
        index_offset: start,
        index_count: indices.len() as u32 - start,
        ..Default::default()
    });

    // Raised platform & pillars
    let start2 = indices.len() as u32;
    push_box(
        &mut vertices,
        &mut indices,
        Vec3::new(0.0, 0.5, 14.0),
        Vec3::new(8.0, 0.5, 6.0),
        0,
        0.0,
    );
    // Step blocks leading up to platform
    for s in 0..4 {
        let h = (s + 1) as f32 * 0.22;
        push_box(
            &mut vertices,
            &mut indices,
            Vec3::new(0.0, h * 0.5, 6.0 + s as f32 * 0.7),
            Vec3::new(3.0, h * 0.5, 0.4),
            0,
            0.0,
        );
    }
    // 4 decorative pillars around the plaza
    for &(px, pz) in &[(-14.0, -14.0), (14.0, -14.0), (-14.0, 14.0), (14.0, 14.0)] {
        push_box(
            &mut vertices,
            &mut indices,
            Vec3::new(px, 4.0, pz),
            Vec3::new(1.0, 4.0, 1.0),
            0,
            0.0,
        );
    }
    materials.push(Material {
        name: "plaza_stone".into(),
        diffuse: Vec4::new(0.38, 0.78, 0.73, 1.0),
        ambient: Vec3::new(0.25, 0.45, 0.45),
        draw_edge: false,
        index_offset: start2,
        index_count: indices.len() as u32 - start2,
        ..Default::default()
    });

    // Semi-transparent accent ring
    let start3 = indices.len() as u32;
    push_box(
        &mut vertices,
        &mut indices,
        Vec3::new(0.0, 1.05, 14.0),
        Vec3::new(3.0, 0.05, 3.0),
        0,
        0.0,
    );
    materials.push(Material {
        name: "plaza_glass".into(),
        diffuse: Vec4::new(0.5, 0.9, 0.85, 0.55),
        ambient: Vec3::new(0.4, 0.7, 0.7),
        draw_edge: false,
        semi_transparent: true,
        index_offset: start3,
        index_count: indices.len() as u32 - start3,
        ..Default::default()
    });

    ModelData {
        name: "fallback_stage".into(),
        vertices,
        indices,
        materials,
        bones: vec![Bone {
            name: "root".into(),
            parent: None,
            rest_pos: Vec3::ZERO,
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        }],
        morphs: Vec::new(),
        embedded_textures: HashMap::new(),
        is_character: false,
    }
}

/// Procedural fallback skydome.
pub fn create_fallback_skydome() -> ModelData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let rings = 12usize;
    let segs = 24usize;
    let radius = 12.0f32;

    for r in 0..=rings {
        let phi = (r as f32 / rings as f32) * std::f32::consts::FRAC_PI_2;
        let y = radius * phi.sin() - 2.0;
        let rr = radius * phi.cos();
        for s in 0..=segs {
            let theta = (s as f32 / segs as f32) * std::f32::consts::TAU;
            let pos = Vec3::new(rr * theta.cos(), y, rr * theta.sin());
            vertices.push(Vertex {
                pos,
                normal: -pos.normalize_or_zero(),
                uv: Vec2::new(s as f32 / segs as f32, r as f32 / rings as f32),
                edge_scale: 0.0,
                ..Default::default()
            });
        }
    }

    for r in 0..rings {
        for s in 0..segs {
            let a = (r * (segs + 1) + s) as u32;
            let b = a + 1;
            let c = a + (segs + 1) as u32;
            let d = c + 1;
            // Inward-facing winding
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }

    let mat = Material {
        name: "sky".into(),
        diffuse: Vec4::new(0.45, 0.76, 0.96, 1.0),
        ambient: Vec3::new(0.75, 0.88, 1.0),
        draw_edge: false,
        double_sided: true,
        index_offset: 0,
        index_count: indices.len() as u32,
        ..Default::default()
    };

    ModelData {
        name: "fallback_skydome".into(),
        vertices,
        indices,
        materials: vec![mat],
        bones: Vec::new(),
        morphs: Vec::new(),
        embedded_textures: HashMap::new(),
        is_character: false,
    }
}

/// Procedural fallback warp crystal object.
pub fn create_fallback_warp_object() -> ModelData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    push_box(
        &mut vertices,
        &mut indices,
        Vec3::new(0.0, 0.6, 0.0),
        Vec3::new(0.25, 0.45, 0.25),
        0,
        1.0,
    );
    let mat = Material {
        name: "warp".into(),
        diffuse: Vec4::new(0.2, 0.9, 0.85, 0.85),
        ambient: Vec3::new(0.3, 0.9, 0.85),
        semi_transparent: true,
        index_offset: 0,
        index_count: indices.len() as u32,
        ..Default::default()
    };
    ModelData {
        name: "fallback_warp".into(),
        vertices,
        indices,
        materials: vec![mat],
        bones: Vec::new(),
        morphs: Vec::new(),
        embedded_textures: HashMap::new(),
        is_character: false,
    }
}

/// Procedural articulated Miku-themed humanoid character (~15.8 MMD units tall -> ~1.58m scaled).
pub fn create_fallback_character() -> ModelData {
    // Bones: 0=センター, 1=下半身, 2=上半身, 3=頭, 4=左腕, 5=右腕, 6=左足, 7=右足
    let bones = vec![
        Bone {
            name: "センター".into(),
            parent: None,
            rest_pos: Vec3::new(0.0, 8.0, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "下半身".into(),
            parent: Some(0),
            rest_pos: Vec3::new(0.0, 8.0, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "上半身".into(),
            parent: Some(0),
            rest_pos: Vec3::new(0.0, 8.5, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "頭".into(),
            parent: Some(2),
            rest_pos: Vec3::new(0.0, 12.6, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "左腕".into(),
            parent: Some(2),
            rest_pos: Vec3::new(1.8, 12.2, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "右腕".into(),
            parent: Some(2),
            rest_pos: Vec3::new(-1.8, 12.2, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "左足".into(),
            parent: Some(1),
            rest_pos: Vec3::new(0.9, 7.8, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
        Bone {
            name: "右足".into(),
            parent: Some(1),
            rest_pos: Vec3::new(-0.9, 7.8, 0.0),
            flags: 0,
            ik: None,
            inherit_parent: None,
            inherit_rot: false,
            inherit_pos: false,
        },
    ];

    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut materials = Vec::new();

    // Skin (head + hands)
    let m0 = indices.len() as u32;
    push_box(&mut vertices, &mut indices, Vec3::new(0.0, 14.0, 0.0), Vec3::new(1.2, 1.3, 1.1), 3, 1.0);
    materials.push(Material {
        name: "skin".into(),
        diffuse: Vec4::new(1.0, 0.91, 0.85, 1.0),
        ambient: Vec3::new(0.7, 0.6, 0.55),
        index_offset: m0,
        index_count: indices.len() as u32 - m0,
        ..Default::default()
    });

    // Teal hair + twin-tails
    let m1 = indices.len() as u32;
    push_box(&mut vertices, &mut indices, Vec3::new(0.0, 14.4, 0.15), Vec3::new(1.3, 1.2, 1.25), 3, 1.0);
    push_box(&mut vertices, &mut indices, Vec3::new(1.9, 11.2, 0.5), Vec3::new(0.45, 3.2, 0.45), 3, 1.0);
    push_box(&mut vertices, &mut indices, Vec3::new(-1.9, 11.2, 0.5), Vec3::new(0.45, 3.2, 0.45), 3, 1.0);
    materials.push(Material {
        name: "hair".into(),
        diffuse: Vec4::new(0.22, 0.82, 0.78, 1.0),
        ambient: Vec3::new(0.2, 0.55, 0.55),
        index_offset: m1,
        index_count: indices.len() as u32 - m1,
        ..Default::default()
    });

    // Shirt & sleeves
    let m2 = indices.len() as u32;
    push_box(&mut vertices, &mut indices, Vec3::new(0.0, 10.6, 0.0), Vec3::new(1.3, 2.0, 0.75), 2, 1.0);
    push_box(&mut vertices, &mut indices, Vec3::new(1.9, 10.2, 0.0), Vec3::new(0.45, 2.0, 0.45), 4, 1.0);
    push_box(&mut vertices, &mut indices, Vec3::new(-1.9, 10.2, 0.0), Vec3::new(0.45, 2.0, 0.45), 5, 1.0);
    materials.push(Material {
        name: "outfit_top".into(),
        diffuse: Vec4::new(0.75, 0.78, 0.82, 1.0),
        ambient: Vec3::new(0.5, 0.52, 0.55),
        index_offset: m2,
        index_count: indices.len() as u32 - m2,
        ..Default::default()
    });

    // Dark skirt + boots
    let m3 = indices.len() as u32;
    push_box(&mut vertices, &mut indices, Vec3::new(0.0, 8.0, 0.0), Vec3::new(1.5, 1.2, 1.0), 1, 1.0);
    push_box(&mut vertices, &mut indices, Vec3::new(0.85, 3.9, 0.0), Vec3::new(0.5, 3.9, 0.55), 6, 1.0);
    push_box(&mut vertices, &mut indices, Vec3::new(-0.85, 3.9, 0.0), Vec3::new(0.5, 3.9, 0.55), 7, 1.0);
    materials.push(Material {
        name: "outfit_bottom".into(),
        diffuse: Vec4::new(0.16, 0.19, 0.24, 1.0),
        ambient: Vec3::new(0.15, 0.17, 0.2),
        index_offset: m3,
        index_count: indices.len() as u32 - m3,
        ..Default::default()
    });

    ModelData {
        name: "char:Fallback".into(),
        vertices,
        indices,
        materials,
        bones,
        morphs: Vec::new(),
        embedded_textures: HashMap::new(),
        is_character: true,
    }
}

/// Generate procedural `stand`, `walk`, `run` clips for fallback or un-animated models.
pub fn create_procedural_motions() -> HashMap<String, AnimationClip> {
    let mut map = HashMap::new();

    // Stand: subtle breathing sway
    let mut stand = AnimationClip {
        name: "stand".into(),
        total_frames: 60.0,
        ..Default::default()
    };
    stand.bone_tracks.insert(
        "上半身".into(),
        vec![
            BoneKeyframe {
                frame: 0.0,
                rotation: Quat::from_rotation_x(0.0),
                ..Default::default()
            },
            BoneKeyframe {
                frame: 30.0,
                rotation: Quat::from_rotation_x(0.04),
                ..Default::default()
            },
            BoneKeyframe {
                frame: 60.0,
                rotation: Quat::from_rotation_x(0.0),
                ..Default::default()
            },
        ],
    );
    map.insert("stand".into(), stand);

    // Walk & Run swing legs and arms
    for (name, frames, leg_ang, arm_ang, bounce) in [
        ("walk", 30.0f32, 0.45f32, 0.35f32, 0.25f32),
        ("run", 20.0f32, 0.85f32, 0.70f32, 0.55f32),
    ] {
        let mut clip = AnimationClip {
            name: name.into(),
            total_frames: frames,
            ..Default::default()
        };
        let half = frames * 0.5;
        clip.bone_tracks.insert(
            "左足".into(),
            vec![
                BoneKeyframe { frame: 0.0, rotation: Quat::from_rotation_x(leg_ang), ..Default::default() },
                BoneKeyframe { frame: half, rotation: Quat::from_rotation_x(-leg_ang), ..Default::default() },
                BoneKeyframe { frame: frames, rotation: Quat::from_rotation_x(leg_ang), ..Default::default() },
            ],
        );
        clip.bone_tracks.insert(
            "右足".into(),
            vec![
                BoneKeyframe { frame: 0.0, rotation: Quat::from_rotation_x(-leg_ang), ..Default::default() },
                BoneKeyframe { frame: half, rotation: Quat::from_rotation_x(leg_ang), ..Default::default() },
                BoneKeyframe { frame: frames, rotation: Quat::from_rotation_x(-leg_ang), ..Default::default() },
            ],
        );
        clip.bone_tracks.insert(
            "左腕".into(),
            vec![
                BoneKeyframe { frame: 0.0, rotation: Quat::from_rotation_x(-arm_ang), ..Default::default() },
                BoneKeyframe { frame: half, rotation: Quat::from_rotation_x(arm_ang), ..Default::default() },
                BoneKeyframe { frame: frames, rotation: Quat::from_rotation_x(-arm_ang), ..Default::default() },
            ],
        );
        clip.bone_tracks.insert(
            "右腕".into(),
            vec![
                BoneKeyframe { frame: 0.0, rotation: Quat::from_rotation_x(arm_ang), ..Default::default() },
                BoneKeyframe { frame: half, rotation: Quat::from_rotation_x(-arm_ang), ..Default::default() },
                BoneKeyframe { frame: frames, rotation: Quat::from_rotation_x(arm_ang), ..Default::default() },
            ],
        );
        clip.bone_tracks.insert(
            "センター".into(),
            vec![
                BoneKeyframe { frame: 0.0, translation: Vec3::ZERO, ..Default::default() },
                BoneKeyframe { frame: frames * 0.25, translation: Vec3::new(0.0, bounce, 0.0), ..Default::default() },
                BoneKeyframe { frame: half, translation: Vec3::ZERO, ..Default::default() },
                BoneKeyframe { frame: frames * 0.75, translation: Vec3::new(0.0, bounce, 0.0), ..Default::default() },
                BoneKeyframe { frame: frames, translation: Vec3::ZERO, ..Default::default() },
            ],
        );
        map.insert(name.into(), clip);
    }

    let _ = Mat4::IDENTITY;
    map
}
