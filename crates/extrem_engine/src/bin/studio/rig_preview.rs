//! Non-destructive preview of a project's exported native rig.
mod face_view;
mod native_mesh;
mod preview_clips;

pub(crate) use face_view::GRID as FACE_GRID;
pub(crate) use preview_clips::{ClipSlot, Command};

use super::{Result, projects::plain_project_entry};
use extrem_animation::affine_skinning::AffinePalette;
use extrem_animation::rig::{Rig, RigDefinition};
use extrem_animation::{AnimationClip, LocalPose, ModelPose, sample_clip};
use extrem_engine::get_up::GetUp;
use extrem_engine::ragdoll_rig::{RagdollOptions, RigRagdoll};
use extrem_math::{Quat, Transform, Vec3};
use extrem_physics::rigid::{CollisionLayer, RagdollSettings};
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 512 * 1024;

type MeshFrame = (Vec<[Vec3; 3]>, usize);

pub(super) struct Preview {
    rig: Rig,
    walk: AnimationClip,
    wave: Option<AnimationClip>,
    custom: Option<AnimationClip>,
    custom_invalid: bool,
    selection: ClipSlot,
    mesh: Option<native_mesh::Mesh>,
    face: Option<face_view::Face>,
    expression: usize,
    pub source: String,
    pub time: f32,
    pub playing: bool,
}

fn export_root(scene_dir: &Path) -> Result<std::path::PathBuf> {
    let assets = scene_dir.with_file_name("Assets");
    let root = assets.join("Personnages");
    for dir in [&assets, &root] {
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || !plain_project_entry(&meta) {
            return Err("Dossier d’export invalide".into());
        }
    }
    Ok(root)
}

fn read_native(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !plain_project_entry(&meta) || meta.len() > max {
        return Err("Fichier de personnage invalide".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err("Fichier de personnage trop grand".into());
    }
    Ok(bytes)
}

fn check_directory(meta: &std::fs::Metadata) -> Result<()> {
    if !meta.is_dir() || !plain_project_entry(meta) {
        return Err("Dossier d’export invalide".into());
    }
    Ok(())
}

pub(super) fn latest_link(scene_dir: &Path) -> Result<extrem_scene::CharacterLink> {
    let root = export_root(scene_dir)?;
    for slot in (1..=128).rev() {
        let dir = root.join(format!("Export-{slot:03}"));
        match dir.symlink_metadata() {
            Ok(meta) => {
                check_directory(&meta)?;
                return Ok(extrem_scene::CharacterLink::try_from(slot)?);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    Err("Exportez d’abord un personnage".into())
}

pub(super) struct PlaySkin {
    pub(super) rest: std::sync::Arc<extrem_engine::MeshData>,
    pub(super) walk: [std::sync::Arc<extrem_engine::MeshData>; 8],
    pub(super) limp: LimpSkin,
}

/// What it takes to drape the character over a ragdoll.
pub(super) struct LimpSkin {
    rig: Rig,
    source: native_mesh::Source,
    /// Normalisation of the displayed meshes: centre and scale to a height of one.
    center: Vec3,
    scale: f32,
    ragdoll: RigRagdoll,
    /// Local poses matching `rest`, then each frame of `walk`.
    poses: Vec<LocalPose>,
}

impl LimpSkin {
    /// Ragdoll of the character at `height` metres, standing on its origin.
    pub(super) fn settings(
        &self,
        height: f32,
        mass: f32,
        layer: CollisionLayer,
    ) -> Result<RagdollSettings> {
        let feet = self.center - Vec3::Y * (0.5 / self.scale);
        let mut settings = self.ragdoll.scaled_settings(self.scale * height, feet)?;
        settings.layer = layer;
        for part in &mut settings.parts {
            part.mass *= mass / RagdollOptions::default().mass;
        }
        Ok(settings)
    }

    /// The way back on their feet from the ragdoll made by [`Self::settings`].
    pub(super) fn get_up(&self, settings: &RagdollSettings) -> GetUp {
        let get_up = GetUp::new(settings, &self.ragdoll.roles(&self.rig));
        // End standing at rest, arms along the body, as the displayed rest mesh.
        match self.poses.first().map(|rest| {
            self.ragdoll
                .body_targets(&self.rig, rest, Transform::IDENTITY)
        }) {
            Some(Ok(bodies)) => {
                let rotations: Vec<Quat> = bodies.into_iter().map(|(_, q)| q).collect();
                get_up.ending_in(&rotations)
            }
            _ => get_up,
        }
    }

    /// Model space placed so that a displayed mesh at `at` lands on it.
    fn model(&self, at: Transform) -> Transform {
        let scale = self.scale * at.scale.y;
        Transform {
            translation: at.translation - at.rotation.rotate_vec3(self.center * scale),
            rotation: at.rotation,
            scale: Vec3::ONE * scale,
        }
    }

    /// Bodies matching the displayed frame (0 at rest, then the walk) placed at `at`.
    pub(super) fn bodies(&self, frame: usize, at: Transform) -> Result<Vec<(Vec3, Quat)>> {
        let pose = self.poses.get(frame).ok_or("Image d’animation absente")?;
        Ok(self.ragdoll.body_targets(&self.rig, pose, self.model(at))?)
    }

    /// Mesh to display at `at` for the given bodies.
    pub(super) fn drape(
        &self,
        bodies: &[(Vec3, Quat)],
        at: Transform,
    ) -> Result<std::sync::Arc<extrem_engine::MeshData>> {
        let base = self.poses.first().ok_or("Pose de repos absente")?;
        let pose = self
            .ragdoll
            .pose_from_bodies(&self.rig, bodies, self.model(at), base)?;
        let palette = AffinePalette::from_local_pose(self.rig.skeleton(), &pose)?;
        self.source
            .runtime_mesh(palette.skin_matrices(), self.center, self.scale)
    }
}

fn play_source(
    scene_dir: &Path,
    link: extrem_scene::CharacterLink,
) -> Result<(Rig, native_mesh::Source)> {
    let dir = export_root(scene_dir)?.join(format!("Export-{:03}", link.slot()));
    check_directory(&dir.symlink_metadata()?)?;
    let spec: RigDefinition =
        serde_json::from_slice(&read_native(&dir.join("Personnage.rig.json"), MAX_BYTES)?)?;
    let rig = Rig::from_definition(spec)?;
    let glb = read_native(&dir.join("Personnage.glb"), native_mesh::MAX_GLB)?;
    let source = native_mesh::Source::decode(&glb, rig.definition(), rig.skeleton())?;
    Ok((rig, source))
}

pub(super) fn validate_play_skin(
    scene_dir: &Path,
    link: extrem_scene::CharacterLink,
) -> Result<()> {
    let (rig, source) = play_source(scene_dir, link)?;
    source.normalizer()?;
    preview_clips::walk(&rig)?;
    Ok(())
}

pub(super) fn play_skin(scene_dir: &Path, link: extrem_scene::CharacterLink) -> Result<PlaySkin> {
    let (rig, source) = play_source(scene_dir, link)?;
    let (center, scale) = source.normalizer()?;
    let clip = preview_clips::walk(&rig)?;
    let mut poses = Vec::with_capacity(9);
    let mut build = |mut pose: LocalPose| -> Result<_> {
        rig.constrain(&mut pose)?;
        poses.push(pose.clone());
        let palette = AffinePalette::from_local_pose(rig.skeleton(), &pose)?;
        source.runtime_mesh(palette.skin_matrices(), center, scale)
    };
    let rest = build(preview_clips::rest(&rig))?;
    let mut frames = Vec::with_capacity(8);
    for step in 0..8 {
        frames.push(build(sample_clip(
            &clip,
            rig.skeleton(),
            step as f32 / 8.,
            false,
        )?)?);
    }
    let walk = frames
        .try_into()
        .map_err(|_| "Images d’animation incohérentes")?;
    let ragdoll = RigRagdoll::build(&rig, RagdollOptions::default())?;
    Ok(PlaySkin {
        rest,
        walk,
        limp: LimpSkin {
            rig,
            source,
            center,
            scale,
            ragdoll,
            poses,
        },
    })
}

impl Preview {
    pub fn open(scene_dir: &Path) -> Result<Self> {
        let name = format!("Export-{:03}", latest_link(scene_dir)?.slot());
        let dir = export_root(scene_dir)?.join(&name);
        check_directory(&dir.symlink_metadata()?)?;
        let bytes = read_native(&dir.join("Personnage.rig.json"), MAX_BYTES)?;
        let mut preview = Self::decode(&bytes, name)?;
        let mesh = dir.join("Personnage.glb");
        match mesh.symlink_metadata() {
            Ok(_) => preview.ingest_mesh(&read_native(&mesh, native_mesh::MAX_GLB)?)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
        match preview_clips::load(&dir, &preview.rig) {
            Ok(clip) => preview.custom = clip,
            Err(_) => preview.custom_invalid = true,
        }
        Ok(preview)
    }

    fn decode(bytes: &[u8], source: String) -> Result<Self> {
        let spec: RigDefinition = serde_json::from_slice(bytes)?;
        let rig = Rig::from_definition(spec)?;
        let walk = preview_clips::walk(&rig)?;
        let wave = preview_clips::wave(&rig)?;
        let preview = Self {
            rig,
            walk,
            wave,
            custom: None,
            custom_invalid: false,
            selection: ClipSlot::Walk,
            mesh: None,
            face: None,
            expression: 0,
            source,
            time: 0.,
            playing: true,
        };
        preview.points()?;
        Ok(preview)
    }

    pub fn clip(&self, slot: ClipSlot) -> Option<&AnimationClip> {
        match slot {
            ClipSlot::Walk => Some(&self.walk),
            ClipSlot::Wave => self.wave.as_ref(),
            ClipSlot::Custom => self.custom.as_ref(),
        }
    }

    pub fn active(&self) -> ClipSlot {
        self.selection
    }

    pub fn custom_invalid(&self) -> bool {
        self.custom_invalid
    }

    pub fn duration(&self) -> f32 {
        self.clip(self.selection).unwrap_or(&self.walk).duration
    }

    pub fn command(&mut self, command: Command) {
        match command {
            Command::Toggle => self.playing = !self.playing,
            Command::Choose(slot) if self.clip(slot).is_some() => {
                self.selection = slot;
                self.time = 0.;
            }
            Command::Choose(_) => (),
            Command::Seek(percent) => {
                self.time = self.duration() * f32::from(percent.min(100)) / 100.;
                self.playing = false;
            }
            Command::Expression(i) => {
                if usize::from(i) < self.expressions().len() {
                    self.expression = usize::from(i);
                }
            }
        }
    }

    pub fn advance(&mut self, dt: f32) {
        if self.playing && dt.is_finite() {
            self.time = (self.time + dt.clamp(0., 0.1)).rem_euclid(self.duration());
        }
    }

    fn pose(&self) -> Result<LocalPose> {
        let clip = self.clip(self.selection).unwrap_or(&self.walk);
        let mut pose = sample_clip(clip, self.rig.skeleton(), self.time, false)?;
        self.rig.constrain(&mut pose)?;
        Ok(pose)
    }

    fn ingest_mesh(&mut self, glb: &[u8]) -> Result<()> {
        let source = native_mesh::Source::decode(glb, self.rig.definition(), self.rig.skeleton())?;
        let face = match &source.face {
            Some(data) => Some(face_view::Face::new(&source, data, &self.rig)?),
            None => None,
        };
        self.mesh = Some(source.sample());
        self.face = face;
        self.expression = 0;
        Ok(())
    }

    /// Expressions of the exported face, neutral first; empty without one.
    pub fn expressions(&self) -> &[String] {
        self.face.as_ref().map_or(&[], |face| face.names())
    }

    pub fn expression(&self) -> usize {
        self.expression
    }

    /// Shaded face close-up (`FACE_GRID`² cells, 0 = empty) with the chosen
    /// expression and the shapes driven by the current clip.
    pub fn face_cells(&self) -> Result<Option<Vec<u8>>> {
        let Some(face) = &self.face else {
            return Ok(None);
        };
        let pose = self.pose()?;
        let palette = AffinePalette::from_local_pose(self.rig.skeleton(), &pose)?;
        Ok(Some(face.cells(
            palette.skin_matrices(),
            &pose,
            self.expression,
        )?))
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
    fn rig_preview_loads_latest_project_export_and_operates_clip_controls() -> Result<()> {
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
        let path = run.join("Personnage.clip.json");
        let clip = br#"{
            "version":1,"name":"Pas test","duration_seconds":3,
            "rotations":[{"joint":"thigh.L","keys":[
                {"at":0,"delta_xyzw":[0,0,0,1]},
                {"at":3,"delta_xyzw":[0.24740396,0,0,0.96891242]}
            ]}]
        }"#;
        std::fs::write(&path, clip)?;
        let mut preview = Preview::open(&scenes)?;
        let size = Vec3::new(800., 640., 0.);
        let at = |x, y| Vec3::new(x + (size.x - 540.) * 0.5, y + (size.y - 570.) * 0.5, 0.);
        let use_ui = |p: &mut Preview, mouse| -> Result<()> {
            let mut ui = crate::ui::Ui::new();
            ui.rig_preview(p, size);
            let Some(crate::Action::RigPreview(command)) = ui.hit(mouse) else {
                return Err("Commande de clip inaccessible dans Studio".into());
            };
            p.command(command);
            Ok(())
        };
        use_ui(&mut preview, at(208., 95.))?;
        assert_eq!(preview.active(), ClipSlot::Wave);
        let start = preview.points()?;
        use_ui(&mut preview, at(259., 480.))?;
        assert_eq!(preview.time, 1.);
        assert!(!preview.playing);
        assert_ne!(preview.points()?, start);

        use_ui(&mut preview, at(390., 95.))?;
        assert_eq!(preview.active(), ClipSlot::Custom);
        assert_eq!(preview.duration(), 3.);
        let start = preview.points()?;
        use_ui(&mut preview, at(490., 480.))?;
        assert_eq!(preview.time, 3.);
        assert_ne!(preview.points()?, start);
        use_ui(&mut preview, at(42., 529.))?;
        assert!(preview.playing);
        preview.advance(0.05);
        assert!(preview.time > 0. && preview.time < 0.1);

        for replacement in [
            ("thigh.L", "unknown"),
            ("0.96891242", "3"),
            (r#""at":3"#, r#""at":0"#),
        ] {
            let invalid = std::str::from_utf8(clip)?.replace(replacement.0, replacement.1);
            std::fs::write(&path, invalid)?;
            let p = Preview::open(&scenes)?;
            assert!(p.custom_invalid());
            assert!(p.clip(ClipSlot::Custom).is_none());
        }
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
        preview.command(Command::Choose(ClipSlot::Wave));
        let wave_rest = preview.mesh_triangles()?.ok_or("Maillage requis")?.0;
        preview.command(Command::Seek(50));
        assert_ne!(
            preview.mesh_triangles()?.ok_or("Maillage requis")?.0,
            wave_rest
        );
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

    #[test]
    fn rig_preview_shows_the_exported_facial_expressions() -> Result<()> {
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
        assert!(preview.expressions().is_empty());
        preview.ingest_mesh(&glb)?;
        let names = preview.expressions().to_vec();
        assert_eq!(names[0], "neutre");
        let joy = names
            .iter()
            .position(|n| n == "joy")
            .ok_or("joie absente")?;
        let blink = names
            .iter()
            .position(|n| n == "blink")
            .ok_or("clignement absent")?;
        preview.playing = false;
        let neutral = preview.face_cells()?.ok_or("visage requis")?;
        assert_eq!(neutral.len(), FACE_GRID * FACE_GRID);
        assert!(neutral.iter().filter(|c| **c > 0).count() > FACE_GRID * FACE_GRID / 8);

        // The buttons of the face panel choose the expression.
        let size = Vec3::new(1000., 640., 0.);
        let (x, y) = ((size.x - 798.) * 0.5 + 548., (size.y - 570.) * 0.5);
        let mouse = Vec3::new(
            x + 17. + (joy % 2) as f32 * 110. + 50.,
            y + 290. + (joy / 2) as f32 * 23. + 10.,
            0.,
        );
        let mut ui = crate::ui::Ui::new();
        ui.rig_preview(&preview, size);
        let Some(crate::Action::RigPreview(command)) = ui.hit(mouse) else {
            return Err("Bouton d’expression inaccessible".into());
        };
        preview.command(command);
        assert_eq!(preview.expression(), joy);
        let smiling = preview.face_cells()?.ok_or("visage requis")?;
        assert_ne!(smiling, neutral);
        preview.command(Command::Expression(blink as u8));
        assert_ne!(preview.face_cells()?.ok_or("visage requis")?, smiling);
        preview.command(Command::Expression(200));
        assert_eq!(preview.expression(), blink);

        // A clip that opens the jaw plays the matching shape on the face.
        preview.command(Command::Expression(0));
        let jaw = preview
            .rig
            .skeleton()
            .joints()
            .iter()
            .position(|j| j.name == "jaw");
        let jaw = jaw.ok_or("mâchoire absente")?;
        let open = AnimationClip::new(
            "Bouche",
            1.,
            Vec::new(),
            vec![extrem_animation::Track {
                joint: extrem_animation::JointId(jaw),
                interpolation: extrem_animation::InterpolationMode::Linear,
                keyframes: vec![extrem_animation::Keyframe {
                    time: 0.,
                    value: preview.rig.skeleton().joints()[jaw].bind_pose.rotation
                        * extrem_math::Quat::from_axis_angle(Vec3::X, 0.45),
                }],
            }],
            Vec::new(),
        )?;
        preview.custom = Some(open);
        preview.command(Command::Choose(ClipSlot::Custom));
        assert_ne!(preview.face_cells()?.ok_or("visage requis")?, neutral);

        // A broken sparse index is refused.
        let json_len = u32::from_le_bytes(glb[12..16].try_into()?) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len])?;
        let target = &json["meshes"][0]["primitives"][0]["targets"][1]["POSITION"];
        let sparse = &json["accessors"][target.as_u64().ok_or("cible")? as usize]["sparse"];
        let view = sparse["indices"]["bufferView"].as_u64().ok_or("vue")? as usize;
        let offset = json["bufferViews"][view]["byteOffset"]
            .as_u64()
            .ok_or("position")? as usize;
        let mut corrupted = glb.clone();
        corrupted[28 + json_len + offset..][..4].fill(0xff);
        assert!(preview.ingest_mesh(&corrupted).is_err());
        Ok(())
    }

    #[test]
    fn exported_characters_rest_with_arms_down_and_swing_them_while_walking() -> Result<()> {
        let rig = Rig::from_definition(humanoid(Default::default()))?;
        let skeleton = rig.skeleton();
        let at = |pose: &LocalPose, name: &str| -> Result<Vec3> {
            let model = ModelPose::from_local_pose(pose, skeleton)?;
            Ok(model.transforms[rig.joint(name).ok_or("articulation")?.0].translation)
        };
        let mut rest = preview_clips::rest(&rig);
        // The template holds its arms out; at rest they hang within the limits.
        assert_eq!(rig.constrain(&mut rest)?, 0);
        for side in ["L", "R"] {
            let shoulder = at(&rest, &format!("upper_arm.{side}"))?;
            let elbow = at(&rest, &format!("forearm.{side}"))?;
            let d = (elbow - shoulder).normalized();
            assert!(d.y < -0.95, "{side} {d:?}");
            let outwards = if side == "L" { d.x } else { -d.x };
            assert!(outwards > 0.0, "{side} {d:?}");
        }
        // While walking, each arm swings opposite to the leg on its side.
        let walk = preview_clips::walk(&rig)?;
        for time in [0.25, 0.75] {
            let pose = sample_clip(&walk, skeleton, time, false)?;
            let knee = at(&pose, "shin.L")?.z - at(&pose, "thigh.L")?.z;
            let left = at(&pose, "forearm.L")?.z - at(&pose, "upper_arm.L")?.z;
            let right = at(&pose, "forearm.R")?.z - at(&pose, "upper_arm.R")?.z;
            assert!(
                knee * left < 0. && left * right < 0.,
                "{knee} {left} {right}"
            );
            assert!(left.abs() > 0.03, "{left}");
        }
        let start = sample_clip(&walk, skeleton, 0., false)?;
        for (a, b) in start.transforms.iter().zip(&rest.transforms) {
            assert!(a.rotation.dot(b.rotation).abs() > 1. - 1e-5);
        }
        // Waving keeps the other arm along the body.
        let wave = preview_clips::wave(&rig)?.ok_or("salut")?;
        let pose = sample_clip(&wave, skeleton, 1., false)?;
        let d = (at(&pose, "forearm.L")? - at(&pose, "upper_arm.L")?).normalized();
        assert!(d.y < -0.95, "{d:?}");
        Ok(())
    }
}
