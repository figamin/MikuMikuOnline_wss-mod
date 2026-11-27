use crate::mesh::{Material, ModelData, Vertex};
use encoding_rs::SHIFT_JIS;
use glam::{Mat4, Vec2, Vec3, Vec4};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum XFileError {
    #[error("invalid DirectX .x header")]
    InvalidHeader,
    #[error("unexpected end of .x file")]
    UnexpectedEof,
}

/// Parse text-format (and basic binary) DirectX `.x` files used by MMD stages and skydomes.
pub fn parse_x(name: &str, data: &[u8]) -> Result<ModelData, XFileError> {
    if data.len() < 16 || !data.starts_with(b"xof ") {
        return Err(XFileError::InvalidHeader);
    }
    let format = &data[8..11];
    if format == b"txt" {
        parse_x_text(name, &data[16..])
    } else if format == b"bin" {
        parse_x_binary(name, &data[16..])
    } else {
        // Fallback: try text parser
        parse_x_text(name, &data[16..])
    }
}

#[derive(Debug, Clone)]
enum Tok {
    Ident(String),
    Str(String),
    Num(f64),
    LBrace,
    RBrace,
}

fn tokenize_x(bytes: &[u8]) -> Vec<Tok> {
    let (cow, _, _) = SHIFT_JIS.decode(bytes);
    let s = cow.as_ref();
    let b = s.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        if ch.is_ascii_whitespace() || ch == b';' || ch == b',' {
            i += 1;
        } else if ch == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if ch == b'#' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if ch == b'{' {
            toks.push(Tok::LBrace);
            i += 1;
        } else if ch == b'}' {
            toks.push(Tok::RBrace);
            i += 1;
        } else if ch == b'"' {
            i += 1;
            let start = i;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            toks.push(Tok::Str(String::from_utf8_lossy(&b[start..i]).into_owned()));
            if i < b.len() {
                i += 1;
            }
        } else if ch == b'-' || ch == b'+' || ch.is_ascii_digit() || ch == b'.' {
            let start = i;
            i += 1;
            while i < b.len()
                && (b[i].is_ascii_digit()
                    || b[i] == b'.'
                    || b[i] == b'e'
                    || b[i] == b'E'
                    || b[i] == b'-'
                    || b[i] == b'+')
            {
                i += 1;
            }
            let num_s = std::str::from_utf8(&b[start..i]).unwrap_or("0");
            if let Ok(v) = num_s.parse::<f64>() {
                toks.push(Tok::Num(v));
            }
        } else {
            let start = i;
            while i < b.len()
                && !b[i].is_ascii_whitespace()
                && b[i] != b'{'
                && b[i] != b'}'
                && b[i] != b';'
                && b[i] != b','
                && b[i] != b'"'
            {
                i += 1;
            }
            toks.push(Tok::Ident(
                String::from_utf8_lossy(&b[start..i]).into_owned(),
            ));
        }
    }
    toks
}

struct XTextParser<'a> {
    toks: &'a [Tok],
    pos: usize,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    materials: Vec<Material>,
}

impl<'a> XTextParser<'a> {
    fn next(&mut self) -> Option<&'a Tok> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }

    fn next_num(&mut self) -> f32 {
        while let Some(t) = self.next() {
            if let Tok::Num(v) = t {
                return *v as f32;
            }
            if matches!(t, Tok::RBrace) {
                self.pos -= 1;
                return 0.0;
            }
        }
        0.0
    }

    fn next_usize(&mut self) -> usize {
        self.next_num().max(0.0) as usize
    }

    fn skip_block(&mut self) {
        let mut depth = 1usize;
        while depth > 0 {
            match self.next() {
                Some(Tok::LBrace) => depth += 1,
                Some(Tok::RBrace) => depth -= 1,
                None => break,
                _ => {}
            }
        }
    }

    fn consume_until_lbrace(&mut self) -> Option<String> {
        let mut opt_name = None;
        while let Some(t) = self.next() {
            match t {
                Tok::LBrace => return opt_name,
                Tok::Ident(id) => opt_name = Some(id.clone()),
                _ => {}
            }
        }
        None
    }

    fn parse_top(&mut self, parent_xf: Mat4) {
        while let Some(t) = self.next() {
            match t {
                Tok::Ident(kw) => match kw.as_str() {
                    "template" => {
                        if self.consume_until_lbrace().is_some() || matches!(self.toks.get(self.pos - 1), Some(Tok::LBrace)) {
                            self.skip_block();
                        }
                    }
                    "Frame" => {
                        let _ = self.consume_until_lbrace();
                        self.parse_frame(parent_xf);
                    }
                    "Mesh" => {
                        let _ = self.consume_until_lbrace();
                        self.parse_mesh(parent_xf);
                    }
                    _ => {
                        if matches!(self.peek(), Some(Tok::Ident(_)) | Some(Tok::LBrace)) {
                            let _ = self.consume_until_lbrace();
                            self.skip_block();
                        }
                    }
                },
                Tok::RBrace => return,
                _ => {}
            }
        }
    }

    fn parse_frame(&mut self, parent_xf: Mat4) {
        let mut local_xf = parent_xf;
        while let Some(t) = self.next() {
            match t {
                Tok::Ident(kw) => match kw.as_str() {
                    "FrameTransformMatrix" => {
                        let _ = self.consume_until_lbrace();
                        let mut m = [0.0f32; 16];
                        for item in &mut m {
                            *item = self.next_num();
                        }
                        local_xf = parent_xf * Mat4::from_cols_array(&m);
                        self.skip_block();
                    }
                    "Frame" => {
                        let _ = self.consume_until_lbrace();
                        self.parse_frame(local_xf);
                    }
                    "Mesh" => {
                        let _ = self.consume_until_lbrace();
                        self.parse_mesh(local_xf);
                    }
                    _ => {
                        let _ = self.consume_until_lbrace();
                        self.skip_block();
                    }
                },
                Tok::RBrace => return,
                _ => {}
            }
        }
    }

    fn parse_mesh(&mut self, xf: Mat4) {
        let n_verts = self.next_usize();
        let mut raw_pos = Vec::with_capacity(n_verts);
        for _ in 0..n_verts {
            let p = Vec3::new(self.next_num(), self.next_num(), self.next_num());
            raw_pos.push(xf.transform_point3(p));
        }

        let n_faces = self.next_usize();
        let mut face_tris: Vec<(usize, [u32; 3])> = Vec::with_capacity(n_faces);
        let mut raw_tris = Vec::with_capacity(n_faces);
        for f_idx in 0..n_faces {
            let count = self.next_usize();
            let mut face_v = Vec::with_capacity(count);
            for _ in 0..count {
                face_v.push(self.next_usize() as u32);
            }
            for k in 1..face_v.len().saturating_sub(1) {
                let tri = [face_v[0], face_v[k], face_v[k + 1]];
                face_tris.push((f_idx, tri));
                raw_tris.push(tri);
            }
        }

        let mut raw_normals = vec![Vec3::Y; raw_pos.len()];
        let mut raw_uvs = vec![Vec2::ZERO; raw_pos.len()];
        let mut face_mats = vec![0usize; n_faces];
        let mut mesh_mats: Vec<Material> = Vec::new();

        while let Some(t) = self.next() {
            match t {
                Tok::RBrace => break,
                Tok::Ident(kw) => match kw.as_str() {
                    "MeshNormals" => {
                        let _ = self.consume_until_lbrace();
                        let nn = self.next_usize();
                        let mut norms = Vec::with_capacity(nn);
                        for _ in 0..nn {
                            let n = Vec3::new(self.next_num(), self.next_num(), self.next_num());
                            norms.push(xf.transform_vector3(n).normalize_or_zero());
                        }
                        let nf = self.next_usize();
                        let mut tri_cursor = 0usize;
                        for f in 0..nf {
                            let cnt = self.next_usize();
                            let mut ni = Vec::with_capacity(cnt);
                            for _ in 0..cnt {
                                ni.push(self.next_usize());
                            }
                            for k in 1..cnt.saturating_sub(1) {
                                if let Some(tri) = raw_tris.get(tri_cursor) {
                                    if let Some(n0) = norms.get(ni[0]) {
                                        raw_normals[tri[0] as usize] = *n0;
                                    }
                                    if let Some(n1) = norms.get(ni[k]) {
                                        raw_normals[tri[1] as usize] = *n1;
                                    }
                                    if let Some(n2) = norms.get(ni[k + 1]) {
                                        raw_normals[tri[2] as usize] = *n2;
                                    }
                                }
                                tri_cursor += 1;
                            }
                            let _ = f;
                        }
                        self.skip_block();
                    }
                    "MeshTextureCoords" => {
                        let _ = self.consume_until_lbrace();
                        let nuv = self.next_usize();
                        for vi in 0..nuv {
                            let u = self.next_num();
                            let v = self.next_num();
                            if let Some(slot) = raw_uvs.get_mut(vi) {
                                *slot = Vec2::new(u, v);
                            }
                        }
                        self.skip_block();
                    }
                    "MeshMaterialList" => {
                        let _ = self.consume_until_lbrace();
                        let _num_mats = self.next_usize();
                        let num_face_idx = self.next_usize();
                        for fi in 0..num_face_idx {
                            let mi = self.next_usize();
                            if fi < face_mats.len() {
                                face_mats[fi] = mi;
                            }
                        }
                        while let Some(mt) = self.next() {
                            match mt {
                                Tok::RBrace => break,
                                Tok::Ident(mkw) if mkw == "Material" => {
                                    let mname = self
                                        .consume_until_lbrace()
                                        .unwrap_or_else(|| format!("mat_{}", mesh_mats.len()));
                                    mesh_mats.push(self.parse_material(mname));
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {
                        let _ = self.consume_until_lbrace();
                        self.skip_block();
                    }
                },
                _ => {}
            }
        }

        if mesh_mats.is_empty() {
            mesh_mats.push(Material {
                name: "default".into(),
                draw_edge: false,
                ..Default::default()
            });
        }

        let base_vert = self.vertices.len() as u32;
        for i in 0..raw_pos.len() {
            self.vertices.push(Vertex {
                pos: raw_pos[i],
                normal: raw_normals[i],
                uv: raw_uvs[i],
                edge_scale: 0.0,
                ..Default::default()
            });
        }

        // Group triangles by material
        for (mi, mut mat) in mesh_mats.into_iter().enumerate() {
            let start = self.indices.len() as u32;
            for &(f_idx, tri) in &face_tris {
                if face_mats.get(f_idx).copied().unwrap_or(0) == mi {
                    self.indices.push(base_vert + tri[0]);
                    self.indices.push(base_vert + tri[1]);
                    self.indices.push(base_vert + tri[2]);
                }
            }
            let count = self.indices.len() as u32 - start;
            if count > 0 {
                mat.index_offset = start;
                mat.index_count = count;
                self.materials.push(mat);
            }
        }
    }

    fn parse_material(&mut self, name: String) -> Material {
        let dr = self.next_num();
        let dg = self.next_num();
        let db = self.next_num();
        let da = self.next_num();
        let power = self.next_num();
        let sr = self.next_num();
        let sg = self.next_num();
        let sb = self.next_num();
        let er = self.next_num();
        let eg = self.next_num();
        let eb = self.next_num();

        let mut texture = None;
        while let Some(t) = self.next() {
            match t {
                Tok::RBrace => break,
                Tok::Ident(kw) if kw == "TextureFilename" => {
                    let _ = self.consume_until_lbrace();
                    while let Some(tt) = self.next() {
                        match tt {
                            Tok::Str(s) => {
                                texture = Some(s.replace('\\', "/"));
                            }
                            Tok::RBrace => break,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        Material {
            name,
            diffuse: Vec4::new(dr, dg, db, da),
            specular: Vec3::new(sr, sg, sb),
            shininess: power,
            ambient: Vec3::new(
                (dr * 0.6 + er * 0.4).min(1.0),
                (dg * 0.6 + eg * 0.4).min(1.0),
                (db * 0.6 + eb * 0.4).min(1.0),
            ),
            draw_edge: false,
            texture,
            semi_transparent: da < 0.99,
            double_sided: da < 0.99,
            ..Default::default()
        }
    }
}

fn parse_x_text(name: &str, body: &[u8]) -> Result<ModelData, XFileError> {
    let toks = tokenize_x(body);
    let mut parser = XTextParser {
        toks: &toks,
        pos: 0,
        vertices: Vec::new(),
        indices: Vec::new(),
        materials: Vec::new(),
    };
    parser.parse_top(Mat4::IDENTITY);
    Ok(ModelData {
        name: name.to_string(),
        vertices: parser.vertices,
        indices: parser.indices,
        materials: parser.materials,
        bones: Vec::new(),
        morphs: Vec::new(),
        embedded_textures: Default::default(),
        is_character: false,
    })
}

/// Minimal DirectX `.x` binary token stream parser (`0x0001..0x0007` tokens).
fn parse_x_binary(name: &str, body: &[u8]) -> Result<ModelData, XFileError> {
    // Convert binary token stream to text tokens and feed to XTextParser!
    let mut toks = Vec::new();
    let mut p = 0usize;
    while p + 2 <= body.len() {
        let tok = u16::from_le_bytes([body[p], body[p + 1]]);
        p += 2;
        match tok {
            1 => {
                // TOKEN_NAME
                if p + 4 > body.len() { break; }
                let len = u32::from_le_bytes(body[p..p + 4].try_into().unwrap()) as usize;
                p += 4;
                if p + len > body.len() { break; }
                let s = String::from_utf8_lossy(&body[p..p + len]).into_owned();
                p += len;
                toks.push(Tok::Ident(s));
            }
            2 => {
                // TOKEN_STRING
                if p + 4 > body.len() { break; }
                let len = u32::from_le_bytes(body[p..p + 4].try_into().unwrap()) as usize;
                p += 4;
                if p + len > body.len() { break; }
                let (cow, _, _) = SHIFT_JIS.decode(&body[p..p + len]);
                p += len;
                if p + 2 <= body.len() { p += 2; } // terminator token
                toks.push(Tok::Str(cow.into_owned()));
            }
            3 => {
                // TOKEN_INTEGER
                if p + 4 > body.len() { break; }
                let v = i32::from_le_bytes(body[p..p + 4].try_into().unwrap());
                p += 4;
                toks.push(Tok::Num(v as f64));
            }
            6 => {
                // TOKEN_INTEGER_LIST
                if p + 4 > body.len() { break; }
                let cnt = u32::from_le_bytes(body[p..p + 4].try_into().unwrap()) as usize;
                p += 4;
                for _ in 0..cnt {
                    if p + 4 > body.len() { break; }
                    let v = i32::from_le_bytes(body[p..p + 4].try_into().unwrap());
                    p += 4;
                    toks.push(Tok::Num(v as f64));
                }
            }
            7 => {
                // TOKEN_FLOAT_LIST
                if p + 4 > body.len() { break; }
                let cnt = u32::from_le_bytes(body[p..p + 4].try_into().unwrap()) as usize;
                p += 4;
                for _ in 0..cnt {
                    if p + 4 > body.len() { break; }
                    let v = f32::from_le_bytes(body[p..p + 4].try_into().unwrap());
                    p += 4;
                    toks.push(Tok::Num(v as f64));
                }
            }
            10 => toks.push(Tok::LBrace),
            11 => toks.push(Tok::RBrace),
            40..=44 => {
                // GUID / OBRACE / CBRACE / punctuation
            }
            5 => {
                // TOKEN_GUID (16 bytes)
                p = (p + 16).min(body.len());
            }
            _ => {}
        }
    }

    let mut parser = XTextParser {
        toks: &toks,
        pos: 0,
        vertices: Vec::new(),
        indices: Vec::new(),
        materials: Vec::new(),
    };
    parser.parse_top(Mat4::IDENTITY);
    Ok(ModelData {
        name: name.to_string(),
        vertices: parser.vertices,
        indices: parser.indices,
        materials: parser.materials,
        bones: Vec::new(),
        morphs: Vec::new(),
        embedded_textures: Default::default(),
        is_character: false,
    })
}
