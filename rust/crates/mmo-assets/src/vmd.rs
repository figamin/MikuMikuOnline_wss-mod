use crate::mesh::{AnimationClip, BoneKeyframe, MorphKeyframe};
use encoding_rs::SHIFT_JIS;
use glam::{Quat, Vec3};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VmdError {
    #[error("invalid VMD header")]
    InvalidHeader,
    #[error("unexpected end of VMD file")]
    UnexpectedEof,
}

fn decode_sjis_z(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let (cow, _, _) = SHIFT_JIS.decode(&bytes[..end]);
    cow.into_owned()
}

pub fn parse_vmd(name: &str, data: &[u8]) -> Result<AnimationClip, VmdError> {
    if data.len() < 54 {
        return Err(VmdError::InvalidHeader);
    }
    if !data.starts_with(b"Vocaloid Motion Data 0002") {
        return Err(VmdError::InvalidHeader);
    }
    let mut pos = 50usize; // 30 magic + 20 model name

    let read_u32 = |pos: &mut usize| -> Result<u32, VmdError> {
        if *pos + 4 > data.len() {
            return Err(VmdError::UnexpectedEof);
        }
        let v = u32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
        *pos += 4;
        Ok(v)
    };
    let read_f32 = |pos: &mut usize| -> Result<f32, VmdError> {
        Ok(f32::from_bits(read_u32(pos)?))
    };

    let bone_count = read_u32(&mut pos)? as usize;
    let mut clip = AnimationClip {
        name: name.to_string(),
        ..Default::default()
    };

    for _ in 0..bone_count {
        if pos + 111 > data.len() {
            return Err(VmdError::UnexpectedEof);
        }
        let bone_name = decode_sjis_z(&data[pos..pos + 15]);
        pos += 15;
        let frame = read_u32(&mut pos)? as f32;
        let tx = read_f32(&mut pos)?;
        let ty = read_f32(&mut pos)?;
        let tz = read_f32(&mut pos)?;
        let qx = read_f32(&mut pos)?;
        let qy = read_f32(&mut pos)?;
        let qz = read_f32(&mut pos)?;
        let qw = read_f32(&mut pos)?;

        let interp = &data[pos..pos + 64];
        pos += 64;

        let to_bezier = |i: usize| -> [f32; 4] {
            [
                interp[i] as f32 / 127.0,
                interp[i + 4] as f32 / 127.0,
                interp[i + 8] as f32 / 127.0,
                interp[i + 12] as f32 / 127.0,
            ]
        };

        clip.total_frames = clip.total_frames.max(frame);
        let kf = BoneKeyframe {
            frame,
            translation: Vec3::new(tx, ty, tz),
            rotation: Quat::from_xyzw(qx, qy, qz, qw).normalize(),
            interp_x: to_bezier(0),
            interp_y: to_bezier(1),
            interp_z: to_bezier(2),
            interp_r: to_bezier(3),
        };
        clip.bone_tracks.entry(bone_name).or_default().push(kf);
    }

    for track in clip.bone_tracks.values_mut() {
        track.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    }

    if pos + 4 <= data.len() {
        let morph_count = read_u32(&mut pos)? as usize;
        for _ in 0..morph_count {
            if pos + 23 > data.len() {
                break;
            }
            let morph_name = decode_sjis_z(&data[pos..pos + 15]);
            pos += 15;
            let frame = read_u32(&mut pos)? as f32;
            let weight = read_f32(&mut pos)?;
            clip.total_frames = clip.total_frames.max(frame);
            clip.morph_tracks
                .entry(morph_name)
                .or_default()
                .push(MorphKeyframe { frame, weight });
        }
        for track in clip.morph_tracks.values_mut() {
            track.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        }
    }

    Ok(clip)
}
