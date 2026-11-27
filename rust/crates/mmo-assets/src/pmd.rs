use crate::mesh::{Bone, IkData, IkLink, Material, ModelData, Morph, Vertex};
use encoding_rs::SHIFT_JIS;
use glam::{Vec2, Vec3, Vec4};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PmdError {
    #[error("invalid PMD header")]
    InvalidHeader,
    #[error("unexpected end of PMD file")]
    UnexpectedEof,
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], PmdError> {
        if self.pos + n > self.data.len() {
            return Err(PmdError::UnexpectedEof);
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, PmdError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, PmdError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, PmdError> {
        Ok(self.read_u16()? as i16)
    }

    fn read_u32(&mut self) -> Result<u32, PmdError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f32(&mut self) -> Result<f32, PmdError> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    fn read_vec3(&mut self) -> Result<Vec3, PmdError> {
        Ok(Vec3::new(
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
        ))
    }

    fn read_sjis(&mut self, len: usize) -> Result<String, PmdError> {
        let b = self.read_bytes(len)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        let (cow, _, _) = SHIFT_JIS.decode(&b[..end]);
        Ok(cow.into_owned())
    }
}

pub fn parse_pmd(name: &str, data: &[u8]) -> Result<ModelData, PmdError> {
    let mut c = Cursor::new(data);
    let magic = c.read_bytes(3)?;
    if magic != b"Pmd" {
        return Err(PmdError::InvalidHeader);
    }
    let _version = c.read_f32()?;
    let model_name = c.read_sjis(20)?;
    let _comment = c.read_sjis(256)?;

    let vert_count = c.read_u32()? as usize;
    let mut vertices = Vec::with_capacity(vert_count);
    for _ in 0..vert_count {
        let pos = c.read_vec3()?;
        let normal = c.read_vec3()?;
        let u = c.read_f32()?;
        let v = c.read_f32()?;
        let b0 = c.read_u16()?;
        let b1 = c.read_u16()?;
        let w0 = c.read_u8()? as f32 / 100.0;
        let edge_flag = c.read_u8()?;
        vertices.push(Vertex {
            pos,
            normal,
            uv: Vec2::new(u, v),
            bone_indices: [b0, b1, 0, 0],
            bone_weights: [w0, 1.0 - w0, 0.0, 0.0],
            edge_scale: if edge_flag == 0 { 1.0 } else { 0.0 },
        });
    }

    let idx_count = c.read_u32()? as usize;
    let mut indices = Vec::with_capacity(idx_count);
    for _ in 0..idx_count {
        indices.push(c.read_u16()? as u32);
    }

    let mat_count = c.read_u32()? as usize;
    let mut materials = Vec::with_capacity(mat_count);
    let mut offset = 0u32;
    for i in 0..mat_count {
        let dr = c.read_f32()?;
        let dg = c.read_f32()?;
        let db = c.read_f32()?;
        let da = c.read_f32()?;
        let shininess = c.read_f32()?;
        let sr = c.read_f32()?;
        let sg = c.read_f32()?;
        let sb = c.read_f32()?;
        let ar = c.read_f32()?;
        let ag = c.read_f32()?;
        let ab = c.read_f32()?;
        let toon_index = c.read_u8()?;
        let edge_flag = c.read_u8()?;
        let face_vert_count = c.read_u32()?;
        let tex_raw = c.read_sjis(20)?;

        let mut tex = None;
        let mut sph = None;
        let mut sph_mode = 0u8;
        for part in tex_raw.split('*') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.ends_with(".sph") {
                sph = Some(trimmed.replace('\\', "/"));
                sph_mode = 1;
            } else if lower.ends_with(".spa") {
                sph = Some(trimmed.replace('\\', "/"));
                sph_mode = 2;
            } else if tex.is_none() {
                tex = Some(trimmed.replace('\\', "/"));
            }
        }

        materials.push(Material {
            name: format!("mat_{}", i),
            diffuse: Vec4::new(dr, dg, db, da),
            specular: Vec3::new(sr, sg, sb),
            shininess,
            ambient: Vec3::new(ar, ag, ab),
            edge_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
            edge_size: if edge_flag != 0 { 1.0 } else { 0.0 },
            draw_edge: edge_flag != 0,
            texture: tex,
            sphere_texture: sph,
            sphere_mode: sph_mode,
            toon_index,
            toon_texture: None,
            double_sided: da < 1.0,
            semi_transparent: da < 0.99,
            index_offset: offset,
            index_count: face_vert_count,
        });
        offset += face_vert_count;
    }

    // Bones
    let mut bones = Vec::new();
    if c.pos + 2 <= data.len() {
        let bone_count = c.read_u16()? as usize;
        for _ in 0..bone_count {
            let bname = c.read_sjis(20)?;
            let parent_raw = c.read_i16()?;
            let _tail_bone = c.read_i16()?;
            let bone_type = c.read_u8()?;
            let _ik_parent = c.read_i16()?;
            let rest_pos = c.read_vec3()?;
            bones.push(Bone {
                name: bname,
                parent: if parent_raw >= 0 {
                    Some(parent_raw as usize)
                } else {
                    None
                },
                rest_pos,
                flags: bone_type as u16,
                ik: None,
                inherit_parent: None,
                inherit_rot: false,
                inherit_pos: false,
            });
        }
    }

    // IK chains
    if c.pos + 2 <= data.len() {
        let ik_count = c.read_u16()? as usize;
        for _ in 0..ik_count {
            let ik_bone = c.read_u16()? as usize;
            let target_bone = c.read_u16()? as usize;
            let chain_len = c.read_u8()? as usize;
            let iterations = c.read_u16()?;
            let control_weight = c.read_f32()?;
            let mut links = Vec::with_capacity(chain_len);
            for _ in 0..chain_len {
                let link_idx = c.read_u16()? as usize;
                links.push(IkLink {
                    bone_index: link_idx,
                    has_limit: false,
                    min_angle: Vec3::ZERO,
                    max_angle: Vec3::ZERO,
                });
            }
            if let Some(b) = bones.get_mut(ik_bone) {
                b.ik = Some(IkData {
                    target_bone,
                    iterations,
                    max_angle_rad: control_weight * 4.0,
                    links,
                });
            }
        }
    }

    // Morphs
    let mut morphs = Vec::new();
    if c.pos + 2 <= data.len() {
        let morph_count = c.read_u16()? as usize;
        let mut base_verts: Vec<u32> = Vec::new();
        for m_idx in 0..morph_count {
            let mname = c.read_sjis(20)?;
            let vcount = c.read_u32()? as usize;
            let _mtype = c.read_u8()?;
            let mut offsets = Vec::with_capacity(vcount);
            for _ in 0..vcount {
                let idx = c.read_u32()?;
                let dv = c.read_vec3()?;
                if m_idx == 0 {
                    base_verts.push(idx);
                } else if let Some(&real_idx) = base_verts.get(idx as usize) {
                    offsets.push((real_idx, dv));
                }
            }
            if m_idx > 0 {
                morphs.push(Morph {
                    name: mname,
                    vertex_offsets: offsets,
                });
            }
        }
    }

    Ok(ModelData {
        name: if model_name.is_empty() {
            name.to_string()
        } else {
            model_name
        },
        vertices,
        indices,
        materials,
        bones,
        morphs,
        embedded_textures: Default::default(),
        is_character: true,
    })
}
