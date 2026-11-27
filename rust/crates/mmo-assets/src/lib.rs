pub mod collision;
pub mod mesh;
pub mod model_tree;
pub mod pmd;
pub mod pmx;
pub mod skinning;
pub mod vmd;
pub mod xfile;

pub use collision::{StageCollider, TriHit};
pub use mesh::{
    create_fallback_character, create_fallback_skydome, create_fallback_stage,
    create_fallback_warp_object, create_procedural_motions, AnimationClip, Bone, BoneKeyframe,
    Material, ModelData, Morph, MorphKeyframe, Vertex,
};
pub use model_tree::{ModelCatalog, ModelEntry, MotionSpec};
pub use pmd::{parse_pmd, PmdError};
pub use pmx::{parse_pmx, PmxError};
pub use skinning::{compute_skin_matrices, skin_model_vertices, ChainEntry, MotionPlayer};
pub use vmd::{parse_vmd, VmdError};
pub use xfile::{parse_x, XFileError};

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn fallback_assets_and_collision() {
        let stage = create_fallback_stage();
        let collider = StageCollider::build(&stage, 20.0);

        let floor = collider.floor_exists(Vec3::new(0.0, 5.0, 0.0), 1.58, 50.0, 20.0);
        assert!(floor.is_some());
        assert!((floor.unwrap().y - 0.0).abs() < 1e-3);

        // Raised dais at z = 14 * 20 = 280, x = 5 * 20 = 100 -> y = 1.0 * 20 = 20
        let dais_floor = collider.floor_exists(Vec3::new(100.0, 25.0, 280.0), 1.58, 50.0, 20.0);
        assert!(dais_floor.is_some());
        assert!((dais_floor.unwrap().y - 20.0).abs() < 1.0);
        // Center fountain top at (0, 25, 280) -> y = 1.1 * 20 = 22
        let center_floor = collider.floor_exists(Vec3::new(0.0, 25.0, 280.0), 1.58, 50.0, 20.0);
        assert!((center_floor.unwrap().y - 22.0).abs() < 1.0);

        // Front wall collision against pillar at (14, 4, 14) * 20 = (280, 80, 280)
        let prev = Vec3::new(250.0, 0.0, 280.0);
        let curr = Vec3::new(265.0, 0.0, 280.0);
        let (hit, _slid) = collider.front_collides(0.4, curr, prev, 20.0, 29.6, 20.0);
        assert!(hit);
    }

    #[test]
    fn fallback_character_and_skinning() {
        let ch = create_fallback_character();
        let clips = create_procedural_motions();
        let mut mp = MotionPlayer::new("stand");
        mp.play("walk", false, 200, true);
        mp.next(100, &clips);
        let pose = mp.sample_pose(&ch.bones, &clips);
        let mats = compute_skin_matrices(&ch.bones, &pose);
        let skinned = skin_model_vertices(&ch, &mats);
        assert_eq!(skinned.len(), ch.vertices.len());
    }

    #[test]
    fn parse_synthetic_x_text() {
        let x_txt = b"xof 0302txt 0032
Mesh test_mesh {
  3;
  0.0; 0.0; 0.0;,
  1.0; 0.0; 0.0;,
  0.0; 1.0; 0.0;;
  1;
  3; 0, 1, 2;;
  MeshMaterialList {
    1; 1; 0;;
    Material mat0 {
      1.0; 0.5; 0.25; 1.0;;
      10.0;
      0.0; 0.0; 0.0;;
      0.1; 0.1; 0.1;;
      TextureFilename { \"tex.png\"; }
    }
  }
}
";
        let model = parse_x("test", x_txt).unwrap();
        assert_eq!(model.vertices.len(), 3);
        assert_eq!(model.indices.len(), 3);
        assert_eq!(model.materials.len(), 1);
        assert_eq!(model.materials[0].texture.as_deref(), Some("tex.png"));
    }

    #[test]
    fn parse_synthetic_pmd_and_vmd() {
        let mut pmd = Vec::new();
        pmd.extend_from_slice(b"Pmd");
        pmd.extend_from_slice(&1.0f32.to_le_bytes());
        pmd.extend_from_slice(&[0u8; 20 + 256]);
        pmd.extend_from_slice(&3u32.to_le_bytes());
        for _ in 0..3 {
            pmd.extend_from_slice(&0.0f32.to_le_bytes());
            pmd.extend_from_slice(&1.0f32.to_le_bytes());
            pmd.extend_from_slice(&0.0f32.to_le_bytes());
            pmd.extend_from_slice(&0.0f32.to_le_bytes());
            pmd.extend_from_slice(&1.0f32.to_le_bytes());
            pmd.extend_from_slice(&0.0f32.to_le_bytes());
            pmd.extend_from_slice(&0.0f32.to_le_bytes());
            pmd.extend_from_slice(&0.0f32.to_le_bytes());
            pmd.extend_from_slice(&0u16.to_le_bytes());
            pmd.extend_from_slice(&0u16.to_le_bytes());
            pmd.push(100);
            pmd.push(0);
        }
        pmd.extend_from_slice(&3u32.to_le_bytes());
        pmd.extend_from_slice(&0u16.to_le_bytes());
        pmd.extend_from_slice(&1u16.to_le_bytes());
        pmd.extend_from_slice(&2u16.to_le_bytes());
        pmd.extend_from_slice(&1u32.to_le_bytes());
        for _ in 0..11 {
            pmd.extend_from_slice(&1.0f32.to_le_bytes());
        }
        pmd.push(0);
        pmd.push(1);
        pmd.extend_from_slice(&3u32.to_le_bytes());
        pmd.extend_from_slice(&[0u8; 20]);

        let model = parse_pmd("syn", &pmd).unwrap();
        assert_eq!(model.vertices.len(), 3);
        assert_eq!(model.indices.len(), 3);
        assert_eq!(model.materials.len(), 1);

        let mut vmd = Vec::new();
        let mut magic = [0u8; 30];
        magic[..25].copy_from_slice(b"Vocaloid Motion Data 0002");
        vmd.extend_from_slice(&magic);
        vmd.extend_from_slice(&[0u8; 20]);
        vmd.extend_from_slice(&1u32.to_le_bytes());
        let mut bname = [0u8; 15];
        bname[..4].copy_from_slice(b"root");
        vmd.extend_from_slice(&bname);
        vmd.extend_from_slice(&10u32.to_le_bytes());
        for f in [0.0f32, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
            vmd.extend_from_slice(&f.to_le_bytes());
        }
        vmd.extend_from_slice(&[20u8; 64]);
        vmd.extend_from_slice(&0u32.to_le_bytes());

        let clip = parse_vmd("stand", &vmd).unwrap();
        assert_eq!(clip.total_frames, 10.0);
        assert!(clip.bone_tracks.contains_key("root"));
    }

    #[test]
    fn parse_synthetic_pmx() {
        let mut pmx = Vec::new();
        pmx.extend_from_slice(b"PMX ");
        pmx.extend_from_slice(&2.0f32.to_le_bytes());
        pmx.push(8);
        pmx.extend_from_slice(&[1, 0, 1, 1, 1, 1, 1, 1]); // utf8, 1-byte indices
        // 4 text headers empty
        for _ in 0..4 {
            pmx.extend_from_slice(&0i32.to_le_bytes());
        }
        // 3 verts
        pmx.extend_from_slice(&3u32.to_le_bytes());
        for _ in 0..3 {
            for f in [0.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0] {
                pmx.extend_from_slice(&f.to_le_bytes());
            }
            pmx.push(0); // BDEF1
            pmx.push(0); // bone 0
            pmx.extend_from_slice(&1.0f32.to_le_bytes());
        }
        // 3 indices
        pmx.extend_from_slice(&3u32.to_le_bytes());
        pmx.extend_from_slice(&[0, 1, 2]);
        // 0 textures
        pmx.extend_from_slice(&0u32.to_le_bytes());
        // 1 material
        pmx.extend_from_slice(&1u32.to_le_bytes());
        pmx.extend_from_slice(&0i32.to_le_bytes());
        pmx.extend_from_slice(&0i32.to_le_bytes());
        for f in [1.0f32; 11] {
            pmx.extend_from_slice(&f.to_le_bytes());
        }
        pmx.push(0x10);
        for f in [0.0f32, 0.0, 0.0, 1.0, 1.0] {
            pmx.extend_from_slice(&f.to_le_bytes());
        }
        pmx.push(255u8);
        pmx.push(255u8);
        pmx.push(0);
        pmx.push(1);
        pmx.push(0);
        pmx.extend_from_slice(&0i32.to_le_bytes());
        pmx.extend_from_slice(&3u32.to_le_bytes());
        // 0 bones
        pmx.extend_from_slice(&0u32.to_le_bytes());
        // 0 morphs
        pmx.extend_from_slice(&0u32.to_le_bytes());

        let m = parse_pmx("pmx_syn", &pmx).unwrap();
        assert_eq!(m.vertices.len(), 3);
        assert_eq!(m.indices.len(), 3);
        assert_eq!(m.materials.len(), 1);
    }
}
