use crate::mesh::{Bone, IkData, IkLink, Material, ModelData, Morph, Vertex};
use encoding_rs::UTF_16LE;
use glam::{Vec2, Vec3, Vec4};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PmxError {
    #[error("invalid PMX header")]
    InvalidHeader,
    #[error("unexpected end of PMX file")]
    UnexpectedEof,
    #[error("unsupported PMX encoding")]
    UnsupportedEncoding,
}

struct PmxReader<'a> {
    data: &'a [u8],
    pos: usize,
    utf8: bool,
    vert_idx_size: u8,
    tex_idx_size: u8,
    mat_idx_size: u8,
    bone_idx_size: u8,
    morph_idx_size: u8,
}

impl<'a> PmxReader<'a> {
    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], PmxError> {
        if self.pos + n > self.data.len() {
            return Err(PmxError::UnexpectedEof);
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, PmxError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_i32(&mut self) -> Result<i32, PmxError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u32(&mut self) -> Result<u32, PmxError> {
        Ok(self.read_i32()? as u32)
    }

    fn read_f32(&mut self) -> Result<f32, PmxError> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    fn read_vec2(&mut self) -> Result<Vec2, PmxError> {
        Ok(Vec2::new(self.read_f32()?, self.read_f32()?))
    }

    fn read_vec3(&mut self) -> Result<Vec3, PmxError> {
        Ok(Vec3::new(
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
        ))
    }

    fn read_vec4(&mut self) -> Result<Vec4, PmxError> {
        Ok(Vec4::new(
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
        ))
    }

    fn read_text(&mut self) -> Result<String, PmxError> {
        let len = self.read_i32()?.max(0) as usize;
        let bytes = self.read_bytes(len)?;
        if self.utf8 {
            Ok(String::from_utf8_lossy(bytes).into_owned())
        } else {
            let (cow, _, _) = UTF_16LE.decode(bytes);
            Ok(cow.into_owned())
        }
    }

    fn read_signed_index(&mut self, size: u8) -> Result<i32, PmxError> {
        match size {
            1 => Ok(self.read_u8()? as i8 as i32),
            2 => {
                let b = self.read_bytes(2)?;
                Ok(i16::from_le_bytes([b[0], b[1]]) as i32)
            }
            4 => self.read_i32(),
            _ => Err(PmxError::UnexpectedEof),
        }
    }

    fn read_unsigned_index(&mut self, size: u8) -> Result<u32, PmxError> {
        match size {
            1 => Ok(self.read_u8()? as u32),
            2 => {
                let b = self.read_bytes(2)?;
                Ok(u16::from_le_bytes([b[0], b[1]]) as u32)
            }
            4 => self.read_u32(),
            _ => Err(PmxError::UnexpectedEof),
        }
    }
}

pub fn parse_pmx(name: &str, data: &[u8]) -> Result<ModelData, PmxError> {
    if data.len() < 17 || &data[0..4] != b"PMX " {
        return Err(PmxError::InvalidHeader);
    }
    let version = f32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if version < 2.0 {
        return Err(PmxError::InvalidHeader);
    }
    let globals_count = data[8] as usize;
    if 9 + globals_count > data.len() || globals_count < 8 {
        return Err(PmxError::UnexpectedEof);
    }
    let globals = &data[9..9 + globals_count];

    let mut r = PmxReader {
        data,
        pos: 9 + globals_count,
        utf8: globals[0] == 1,
        vert_idx_size: globals[2],
        tex_idx_size: globals[3],
        mat_idx_size: globals[4],
        bone_idx_size: globals[5],
        morph_idx_size: globals[6],
    };
    let additional_uvs = globals[1] as usize;

    let model_name_jp = r.read_text()?;
    let _model_name_en = r.read_text()?;
    let _comment_jp = r.read_text()?;
    let _comment_en = r.read_text()?;

    // Vertices
    let vert_count = r.read_u32()? as usize;
    let mut vertices = Vec::with_capacity(vert_count);
    for _ in 0..vert_count {
        let pos = r.read_vec3()?;
        let normal = r.read_vec3()?;
        let uv = r.read_vec2()?;
        for _ in 0..additional_uvs {
            let _ = r.read_vec4()?;
        }
        let weight_type = r.read_u8()?;
        let mut bone_indices = [0u16; 4];
        let mut bone_weights = [0.0f32; 4];
        match weight_type {
            0 => {
                // BDEF1
                bone_indices[0] = r.read_signed_index(r.bone_idx_size)?.max(0) as u16;
                bone_weights[0] = 1.0;
            }
            1 => {
                // BDEF2
                bone_indices[0] = r.read_signed_index(r.bone_idx_size)?.max(0) as u16;
                bone_indices[1] = r.read_signed_index(r.bone_idx_size)?.max(0) as u16;
                let w = r.read_f32()?;
                bone_weights[0] = w;
                bone_weights[1] = 1.0 - w;
            }
            2 | 4 => {
                // BDEF4 or QDEF
                for i in 0..4 {
                    bone_indices[i] = r.read_signed_index(r.bone_idx_size)?.max(0) as u16;
                }
                for i in 0..4 {
                    bone_weights[i] = r.read_f32()?;
                }
            }
            3 => {
                // SDEF (approximate as BDEF2 after consuming SDEF vectors)
                bone_indices[0] = r.read_signed_index(r.bone_idx_size)?.max(0) as u16;
                bone_indices[1] = r.read_signed_index(r.bone_idx_size)?.max(0) as u16;
                let w = r.read_f32()?;
                bone_weights[0] = w;
                bone_weights[1] = 1.0 - w;
                let _c = r.read_vec3()?;
                let _r0 = r.read_vec3()?;
                let _r1 = r.read_vec3()?;
            }
            _ => return Err(PmxError::UnsupportedEncoding),
        }
        let edge_scale = r.read_f32()?;
        vertices.push(Vertex {
            pos,
            normal,
            uv,
            bone_indices,
            bone_weights,
            edge_scale,
        });
    }

    // Indices
    let idx_count = r.read_u32()? as usize;
    let mut indices = Vec::with_capacity(idx_count);
    for _ in 0..idx_count {
        indices.push(r.read_unsigned_index(r.vert_idx_size)?);
    }

    // Textures
    let tex_count = r.read_u32()? as usize;
    let mut textures = Vec::with_capacity(tex_count);
    for _ in 0..tex_count {
        textures.push(r.read_text()?.replace('\\', "/"));
    }

    // Materials
    let mat_count = r.read_u32()? as usize;
    let mut materials = Vec::with_capacity(mat_count);
    let mut offset = 0u32;
    for _ in 0..mat_count {
        let mname = r.read_text()?;
        let _mname_en = r.read_text()?;
        let diffuse = r.read_vec4()?;
        let specular = r.read_vec3()?;
        let shininess = r.read_f32()?;
        let ambient = r.read_vec3()?;
        let draw_flags = r.read_u8()?;
        let edge_color = r.read_vec4()?;
        let edge_size = r.read_f32()?;
        let tex_idx = r.read_signed_index(r.tex_idx_size)?;
        let sph_idx = r.read_signed_index(r.tex_idx_size)?;
        let sph_mode = r.read_u8()?;
        let toon_flag = r.read_u8()?;
        let (toon_index, toon_texture) = if toon_flag == 0 {
            let ti = r.read_signed_index(r.tex_idx_size)?;
            let tt = if ti >= 0 {
                textures.get(ti as usize).cloned()
            } else {
                None
            };
            (255u8, tt)
        } else {
            (r.read_u8()?, None)
        };
        let _memo = r.read_text()?;
        let face_vert_count = r.read_u32()?;

        let texture = if tex_idx >= 0 {
            textures.get(tex_idx as usize).cloned()
        } else {
            None
        };
        let sphere_texture = if sph_idx >= 0 {
            textures.get(sph_idx as usize).cloned()
        } else {
            None
        };

        materials.push(Material {
            name: mname,
            diffuse,
            specular,
            shininess,
            ambient,
            edge_color,
            edge_size,
            draw_edge: (draw_flags & 0x10) != 0,
            texture,
            sphere_texture,
            sphere_mode: sph_mode,
            toon_index,
            toon_texture,
            double_sided: (draw_flags & 0x01) != 0,
            semi_transparent: diffuse.w < 0.99,
            index_offset: offset,
            index_count: face_vert_count,
        });
        offset += face_vert_count;
    }

    // Bones
    let bone_count = r.read_u32()? as usize;
    let mut bones = Vec::with_capacity(bone_count);
    for _ in 0..bone_count {
        let bname = r.read_text()?;
        let _bname_en = r.read_text()?;
        let rest_pos = r.read_vec3()?;
        let parent_raw = r.read_signed_index(r.bone_idx_size)?;
        let _layer = r.read_i32()?;
        let flags = r.read_bytes(2)?;
        let flags = u16::from_le_bytes([flags[0], flags[1]]);

        if (flags & 0x0001) != 0 {
            let _ = r.read_signed_index(r.bone_idx_size)?;
        } else {
            let _ = r.read_vec3()?;
        }

        let inherit_rot = (flags & 0x0100) != 0;
        let inherit_pos = (flags & 0x0200) != 0;
        let inherit_parent = if inherit_rot || inherit_pos {
            let p = r.read_signed_index(r.bone_idx_size)?;
            let rate = r.read_f32()?;
            if p >= 0 {
                Some((p as usize, rate))
            } else {
                None
            }
        } else {
            None
        };

        if (flags & 0x0400) != 0 {
            let _ = r.read_vec3()?; // fixed axis
        }
        if (flags & 0x0800) != 0 {
            let _ = r.read_vec3()?;
            let _ = r.read_vec3()?;
        }
        if (flags & 0x2000) != 0 {
            let _ = r.read_i32()?;
        }

        let ik = if (flags & 0x0020) != 0 {
            let target_bone = r.read_signed_index(r.bone_idx_size)?.max(0) as usize;
            let iterations = r.read_i32()?.max(0) as u16;
            let max_angle_rad = r.read_f32()?;
            let link_count = r.read_u32()? as usize;
            let mut links = Vec::with_capacity(link_count);
            for _ in 0..link_count {
                let bone_index = r.read_signed_index(r.bone_idx_size)?.max(0) as usize;
                let has_limit = r.read_u8()? != 0;
                let (min_angle, max_angle) = if has_limit {
                    (r.read_vec3()?, r.read_vec3()?)
                } else {
                    (Vec3::ZERO, Vec3::ZERO)
                };
                links.push(IkLink {
                    bone_index,
                    has_limit,
                    min_angle,
                    max_angle,
                });
            }
            Some(IkData {
                target_bone,
                iterations,
                max_angle_rad,
                links,
            })
        } else {
            None
        };

        bones.push(Bone {
            name: bname,
            parent: if parent_raw >= 0 {
                Some(parent_raw as usize)
            } else {
                None
            },
            rest_pos,
            flags,
            ik,
            inherit_parent,
            inherit_rot,
            inherit_pos,
        });
    }

    // Morphs (optional parse if remaining)
    let mut morphs = Vec::new();
    if r.pos + 4 <= data.len() {
        if let Ok(morph_count) = r.read_u32() {
            for _ in 0..morph_count {
                let Ok(mname) = r.read_text() else { break; };
                let Ok(_mname_en) = r.read_text() else { break; };
                let Ok(_panel) = r.read_u8() else { break; };
                let Ok(mtype) = r.read_u8() else { break; };
                let Ok(offset_count) = r.read_u32() else { break; };
                let mut vertex_offsets = Vec::new();
                for _ in 0..offset_count {
                    match mtype {
                        1 => {
                            // Vertex morph
                            let Ok(vi) = r.read_unsigned_index(r.vert_idx_size) else { break; };
                            let Ok(dv) = r.read_vec3() else { break; };
                            vertex_offsets.push((vi, dv));
                        }
                        0 => {
                            let _ = r.read_signed_index(r.morph_idx_size);
                            let _ = r.read_f32();
                        }
                        2 => {
                            let _ = r.read_signed_index(r.bone_idx_size);
                            let _ = r.read_vec3();
                            let _ = r.read_vec4();
                        }
                        3..=7 => {
                            let _ = r.read_unsigned_index(r.vert_idx_size);
                            let _ = r.read_vec4();
                        }
                        8 => {
                            let _ = r.read_signed_index(r.mat_idx_size);
                            let _ = r.read_u8();
                            for _ in 0..7 {
                                let _ = r.read_vec4();
                            }
                            let _ = r.read_f32();
                        }
                        _ => break,
                    }
                }
                if mtype == 1 && !vertex_offsets.is_empty() {
                    morphs.push(Morph {
                        name: mname,
                        vertex_offsets,
                    });
                }
            }
        }
    }

    Ok(ModelData {
        name: if model_name_jp.is_empty() {
            name.to_string()
        } else {
            model_name_jp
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
