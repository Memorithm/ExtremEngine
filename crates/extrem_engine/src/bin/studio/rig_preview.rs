//! Non-destructive preview of a project's exported native rig.
mod native_mesh;

use super::{Result, projects::plain_project_entry};
use extrem_animation::affine_skinning::AffinePalette;
use extrem_animation::rig::{Rig, RigDefinition};
use extrem_animation::{
    AnimationClip, InterpolationMode, Keyframe, LocalPose, ModelPose, Track, sample_clip,
};
use extrem_math::{Quat, Vec3};
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 512 * 1024;

type MeshFrame = (Vec<[Vec3; 3]>, usize);

pub(super) struct Preview {
    rig: Rig,
    clip: AnimationClip,
    mesh: Option<native_mesh::Mesh>,
    pub source: String,
    pub time: f32,
    pub playing: bool,
}

impl Preview {
    pub fn open(scene_dir: &Path) -> Result<Self> {
        let assets = scene_dir.with_file_name("Assets");
        let root = assets.join("Personnages");
        for dir in [&assets, &root] {
            let metadata = dir.symlink_metadata()?;
            if !metadata.is_dir() || !plain_project_entry(&metadata) {
                return Err("Dossier d’export invalide".into());
            }
        }
        for index in (1..=128).rev() {
            let name = format!("Export-{index:03}");
            let dir = root.join(&name);
            let meta = match dir.symlink_metadata() {
                Ok(meta) => meta,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if !meta.is_dir() || !plain_project_entry(&meta) {
                return Err("Dossier d’export invalide".into());
            }
            let file = dir.join("Personnage.rig.json");
            let meta = file.symlink_metadata()?;
            if !meta.is_file() || !plain_project_entry(&meta) || meta.len() > MAX_BYTES {
                return Err("Fichier de squelette invalide".into());
            }
            let mut bytes = Vec::new();
            std::fs::File::open(file)?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_BYTES {
                return Err("Fichier de squelette trop grand".into());
            }
            let mut preview = Self::decode(&bytes, name)?;
            let mesh = dir.join("Personnage.glb");
            match mesh.symlink_metadata() {
                Ok(meta) => {
                    let max = native_mesh::MAX_GLB;
                    if !meta.is_file() || !plain_project_entry(&meta) || meta.len() > max {
                        return Err("GLB de personnage invalide".into());
                    }
                    let mut glb = Vec::new();
                    std::fs::File::open(mesh)?
                        .take(max + 1)
                        .read_to_end(&mut glb)?;
                    preview.ingest_mesh(&glb)?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
            return Ok(preview);
        }
        Err("Exportez d’abord un personnage".into())
    }

    fn decode(bytes: &[u8], source: String) -> Result<Self> {
        let spec: RigDefinition = serde_json::from_slice(bytes)?;
        let rig = Rig::from_definition(spec)?;
        let mut tracks = Vec::new();
        // Demo exercise on the fitted rig itself; not an imported animation.
        for (name, sign) in [
            ("upper_arm.L", 1.),
            ("upper_arm.R", -1.),
            ("thigh.L", -1.),
            ("thigh.R", 1.),
        ] {
            if let Some(joint) = rig.joint(name) {
                let bind = rig.skeleton().joints()[joint.0].bind_pose.rotation;
                tracks.push(Track {
                    joint,
                    interpolation: InterpolationMode::Slerp,
                    keyframes: [(0., 0.), (0.25, 0.3), (0.75, -0.3), (1., 0.)]
                        .into_iter()
                        .map(|(time, angle)| Keyframe {
                            time,
                            value: bind * Quat::from_axis_angle(Vec3::X, angle * sign),
                        })
                        .collect(),
                });
            }
        }
        if tracks.is_empty() {
            return Err("Squelette non compatible avec l’exercice de marche".into());
        }
        let clip = AnimationClip::new("Exercice de marche", 1., vec![], tracks, vec![])?;
        let preview = Self {
            rig,
            clip,
            mesh: None,
            source,
            time: 0.,
            playing: true,
        };
        preview.points()?;
        Ok(preview)
    }

    pub fn advance(&mut self, dt: f32) {
        if self.playing {
            self.time = (self.time + dt.clamp(0., 0.1)).rem_euclid(1.);
        }
    }

    fn pose(&self) -> Result<LocalPose> {
        let mut pose = sample_clip(&self.clip, self.rig.skeleton(), self.time, true)?;
        self.rig.constrain(&mut pose)?;
        Ok(pose)
    }

    fn ingest_mesh(&mut self, glb: &[u8]) -> Result<()> {
        self.mesh = Some(native_mesh::Mesh::decode(
            glb,
            self.rig.definition(),
            self.rig.skeleton(),
        )?);
        Ok(())
    }

    pub fn mesh_triangles(&self) -> Result<Option<MeshFrame>> {
        let Some(mesh) = &self.mesh else {
            return Ok(None);
        };
        let palette = AffinePalette::from_local_pose(self.rig.skeleton(), &self.pose()?)?;
        Ok(Some((mesh.posed(palette.skin_matrices())?, mesh.total)))
    }

    pub fn points(&self) -> Result<Vec<(Vec3, Option<usize>)>> {
        let skeleton = self.rig.skeleton();
        let pose = self.pose()?;
        let model = ModelPose::from_local_pose(&pose, skeleton)?;
        if model.transforms.iter().any(|t| {
            let p = t.translation;
            [p.x, p.y, p.z]
                .into_iter()
                .any(|coordinate| coordinate.abs() > 10_000.)
        }) {
            return Err("Squelette hors limites de l’aperçu".into());
        }
        Ok(model
            .transforms
            .iter()
            .zip(skeleton.joints())
            .map(|(t, j)| (t.translation, j.parent.map(|p| p.0)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use extrem_animation::rig::templates::humanoid;

    #[test]
    fn rig_preview_reads_latest_project_export_and_refuses_a_bad_newer_export() -> Result<()> {
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let data = Cleanup(
            std::env::temp_dir().join(format!("extrem-rig-{}-{unique}", std::process::id())),
        );
        let exports = data.0.join("Assets/Personnages");
        let run = exports.join("Export-001");
        std::fs::create_dir_all(&run)?;
        std::fs::write(
            run.join("Personnage.rig.json"),
            serde_json::to_vec(&humanoid(Default::default()))?,
        )?;
        let scenes = data.0.join("Scenes");
        assert_eq!(Preview::open(&scenes)?.source, "Export-001");
        let broken = exports.join("Export-002");
        std::fs::create_dir(&broken)?;
        std::fs::write(broken.join("Personnage.rig.json"), b"broken")?;
        assert!(Preview::open(&scenes).is_err());
        Ok(())
    }

    #[test]
    fn rig_preview_animates_the_native_glb_mesh_and_rejects_malformed_skin() -> Result<()> {
        use extrem_character::{CharacterOptions, RgbaImage, character_from_image};
        let mut image = RgbaImage::filled(192, 224, [248, 248, 248, 255])?;
        for (x0, x1, y0, y1) in [
            (83, 109, 16, 44),
            (90, 102, 43, 61),
            (72, 120, 55, 121),
            (20, 72, 61, 76),
            (120, 172, 61, 76),
            (72, 91, 119, 197),
            (101, 120, 119, 197),
        ] {
            for y in y0..y1 {
                for x in x0..x1 {
                    image.set_pixel(x, y, [43, 76, 130, 255]);
                }
            }
        }
        let character = character_from_image(&image, &CharacterOptions::default())?;
        let glb = character.to_glb("Personnage")?;
        let mut preview = Preview::decode(character.rig_json()?.as_bytes(), "Export-001".into())?;
        preview.ingest_mesh(&glb)?;
        let (bind, total) = preview.mesh_triangles()?.ok_or("Maillage requis")?;
        assert_eq!(total, character.mesh.indices.len() / 3);
        assert_eq!(bind.len(), total.min(512));
        let sample_idx = (0..total)
            .find(|i| total <= 512 || i * 512 / total != (i + 1) * 512 / total)
            .ok_or("Pas de triangle")?;
        for (a, &idx) in bind[0]
            .iter()
            .zip(&character.mesh.indices[sample_idx * 3..][..3])
        {
            let [x, y, z] = character.mesh.positions[idx as usize];
            assert!((*a - Vec3::new(x, y, z)).length() < 1e-4);
        }
        for _ in 0..5 {
            preview.advance(0.05);
        }
        assert_ne!(preview.mesh_triangles()?.ok_or("Maillage requis")?.0, bind);
        assert!(preview.ingest_mesh(&glb[..glb.len() - 1]).is_err());
        let json_len = u32::from_le_bytes(glb[12..16].try_into()?) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len])?;
        for attr in ["JOINTS_0", "WEIGHTS_0", "indices"] {
            let prim = &json["meshes"][0]["primitives"][0];
            let idx = if attr == "indices" {
                &prim[attr]
            } else {
                &prim["attributes"][attr]
            };
            let view =
                &json["accessors"][idx.as_u64().ok_or("Accesseur requis")? as usize]["bufferView"];
            let offset =
                json["bufferViews"][view.as_u64().ok_or("Vue requise")? as usize]["byteOffset"]
                    .as_u64()
                    .ok_or("Position requise")? as usize;
            let mut corrupted = glb.clone();
            corrupted[28 + json_len + offset..][..4].fill(0xff);
            assert!(preview.ingest_mesh(&corrupted).is_err(), "{attr}");
        }
        Ok(())
    }

    #[test]
    fn rig_preview_uses_the_export_format_and_actually_moves_joints() -> Result<()> {
        let bytes = serde_json::to_vec(&humanoid(Default::default()))?;
        let mut preview = Preview::decode(&bytes, "Export-001".into())?;
        let bind = preview.points()?;
        assert!(bind.len() >= 20);
        for _ in 0..5 {
            preview.advance(0.05);
        }
        assert_ne!(preview.points()?, bind);
        preview.playing = false;
        let paused = preview.points()?;
        preview.advance(0.1);
        assert_eq!(preview.points()?, paused);
        assert!(Preview::decode(b"{}", "défectueux".into()).is_err());
        Ok(())
    }
}
