//! Persistent document state. Session counters, GPU handles, drafts and undo history are not file data.
mod format;
use super::{PreviewQuality, Studio3DState};
use anyhow::{Result, ensure};
pub use format::{load, save};
use qa_3d_core::{Camera3D, Scene3D};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub scene: Scene3D,
    pub preset: String,
    pub initial_camera: Option<Camera3D>,
    pub quality: PreviewQuality,
}

pub type Stamp = (u64, u64, PreviewQuality);

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub path: Option<PathBuf>,
    pub busy: bool,
    pub clean: Option<Stamp>,
    pub backed_up: Option<Stamp>,
    pub recovery_file: Option<PathBuf>,
    pub previous: Vec<PathBuf>,
    pub autosave_error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ProjectAction {
    Open,
    Save,
    SaveAs,
    Autosave,
    Recover,
    Completed(Box<Completion>),
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Cancelled,
    Saved(PathBuf),
    Loaded(PathBuf, Box<Document>),
}

#[derive(Debug, Clone)]
pub struct Completion {
    pub stamp: Stamp,
    pub clean_stamp: Stamp,
    pub autosave: bool,
    pub recovery: bool,
    pub agent: Option<(String, qa_iced_kernel::Studio3DRequest)>,
    pub result: Result<Outcome, String>,
}

impl Studio3DState {
    pub fn document(&self) -> Document {
        Document {
            scene: self.scene.clone(),
            preset: self.active_preset.clone(),
            initial_camera: self.initial_camera,
            quality: self.preview_quality,
        }
    }

    pub fn stamp(&self) -> Stamp {
        (
            self.edit_revision,
            self.visual_signature(),
            self.preview_quality,
        )
    }

    /// Undo-aware saved/backed-up comparison stamp (uses `doc_version` instead of monotonic `edit_revision`).
    pub fn clean_stamp(&self) -> Stamp {
        (
            self.doc_version,
            self.document_signature(),
            self.preview_quality,
        )
    }

    pub fn dirty(&self) -> bool {
        self.project.clean != Some(self.clean_stamp())
    }

    pub fn needs_backup(&self) -> bool {
        let p = &self.project;
        !p.busy && !self.dragging() && self.dirty() && p.backed_up != Some(self.clean_stamp())
    }

    pub fn replace_document(
        &mut self,
        mut doc: Document,
        stamp: Stamp,
        path: Option<PathBuf>,
    ) -> Result<()> {
        ensure!(
            self.stamp() == stamp
                && !self.dragging()
                && self.numeric.is_none()
                && self.rename_draft.is_none()
                && self.modifier_input.is_none(),
            "读取期间场景或输入已变化，已保留当前工程，请重试"
        );
        doc.scene.revision = self.scene.revision.wrapping_add(1);
        self.scene = doc.scene;
        self.active_preset = doc.preset;
        self.initial_camera = doc.initial_camera;
        self.preview_quality = doc.quality;
        self.edit_revision += 1;
        self.next_doc_version += 1;
        self.doc_version = self.next_doc_version;
        self.bump_document_generation();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.clear_transients();
        self.extend_selection = false;
        self.collapsed.clear();
        self.offscreen_frame = None;
        self.offscreen_sig = 0;
        self.current_file_path = None;
        self.project.clean = path.as_ref().map(|_| self.clean_stamp());
        self.project.path = path;
        self.project.recovery_file = None;
        self.project.backed_up = None;
        self.project.autosave_error = None;
        Ok(())
    }
}

// A separate recovery slot per document. Starting a fresh document must not overwrite
// a previous run's crash backup before the user has a chance to open it.
pub fn recovery_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            uuid::Uuid::parse_str(name.strip_prefix("draft-")?.strip_suffix(".q3d")?).ok()?;
            if !e.file_type().ok()?.is_file() {
                return None;
            }
            Some((e.metadata().ok()?.modified().ok()?, e.path()))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.into_iter().map(|(_, p)| p).collect()
}

pub fn new_slot(dir: &Path) -> PathBuf {
    dir.join(format!("draft-{}.q3d", uuid::Uuid::new_v4()))
}

pub fn backup(document: Document, path: &Path) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("缺少恢复目录"))?;
    std::fs::create_dir_all(dir)?;
    save(document, path, true)?;
    for old in recovery_files(dir).into_iter().skip(5) {
        if old != path {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use qa_3d_core::{Edit, Environment, scene::TextureImage};
    use tempfile::tempdir;

    #[test]
    fn q3d_round_trip_preserves_workstation_and_embedded_assets() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("绿植与办公桌.q3d");
        let mut st = Studio3DState::default();
        st.scene.textures.push(TextureImage {
            width: 1,
            height: 1,
            rgba: vec![127, 3, 4, 255],
        });
        st.scene.nodes[0].material.normal_tex = Some(0);
        st.scene.environment =
            Some(Environment::bake("studio.exr".into(), 4, 2, &[2.; 24])?.into());
        st.navigation_camera().orbit(4., 8.);
        st.preview_quality = PreviewQuality::Ultra;
        st.edit(&[Edit::SetSnap { step: 0.05 }])?;
        let expected = st.document();
        save(st.document(), &path, false)?;
        let restored = load(&path)?;
        assert_eq!(
            serde_json::to_value(&expected)?,
            serde_json::to_value(&restored)?
        );
        assert_eq!(restored.scene.textures[0].rgba, [127, 3, 4, 255]);
        let old = expected.scene.environment.as_ref().unwrap();
        let new = restored.scene.environment.as_ref().unwrap();
        assert_eq!(old.rgba16, new.rgba16);
        assert_eq!(old.diffuse, new.diffuse);
        assert_ne!(old.id, new.id);
        let stamp = st.stamp();
        st.replace_document(restored, stamp, Some(path))?;
        assert!(!st.dirty() && st.undo_stack.is_empty() && st.edit_revision > stamp.0);
        assert!(!st.needs_backup());
        st.navigation_camera().zoom(1.);
        assert!(st.needs_backup());
        Ok(())
    }

    #[test]
    fn professional_scene_reopens_with_live_cut_and_editable_paths() -> Result<()> {
        use qa_3d_core::{
            Element, Modifier, Scene3D,
            boolean::BooleanOp,
            mesh::{box_mesh, cylinder_mesh},
        };
        let dir = tempdir()?;
        let path = dir.path().join("desk.q3d");
        let mut st = Studio3DState::default();
        let mut s = Scene3D::new("综合场景");
        let desk = s.add_node(
            "桌面",
            "",
            Default::default(),
            Default::default(),
            box_mesh(1.6, 0.04, 0.8),
        );
        let hole = s.add_node(
            "穿线孔",
            "",
            Default::default(),
            Default::default(),
            cylinder_mesh(0.05, 0.05, 0.2, 16),
        );
        s.nodes[1].transform.position = [0.48, 0., -0.24];
        s.nodes[1].visible = false;
        s.select_one(Some(desk));
        st.scene = s;
        st.edit(&[
            Edit::Polygonize {},
            Edit::MeshMode {
                mode: Some(Element::Edge),
            },
            Edit::SelectElements {
                ids: (0..12).collect(),
                extend: false,
            },
            Edit::BevelEdges {
                width: 0.003,
                segments: 2,
                profile: 0.5,
                clamp: true,
            },
            Edit::SetBoolean {
                operand: hole,
                operation: BooleanOp::Difference,
            },
            Edit::AddCurve {
                curve: Default::default(),
            },
            Edit::Add {
                kind: qa_3d_core::PrimitiveKind::Cube,
                position: None,
            },
            Edit::Polygonize {},
            Edit::AddModifier {
                modifier: Modifier::CatmullClark {
                    levels: 1,
                    render_levels: Some(2),
                    simple: false,
                },
            },
        ])?;
        save(st.document(), &path, false)?;
        assert_eq!(std::fs::read(&path)?[4], 3);
        let original = st.scene.nodes[0].mesh.vertices.clone();
        st.scene = load(&path)?.scene;
        assert_eq!(st.scene.nodes[0].model.bevel_edges.len(), 12);
        assert_eq!(st.scene.nodes[0].mesh.vertices, original);
        assert_eq!(st.scene.nodes[3].mesh.triangle_count(), 48);
        let final_scene = st.scene.export_geometry()?;
        assert_eq!(final_scene.nodes[3].mesh.triangle_count(), 192);
        qa_3d_core::export_scene_glb(&final_scene, &dir.path().join("desk.glb"))?;
        qa_3d_core::export_scene_obj_mtl(&final_scene, &dir.path().join("desk.obj"))?;
        let mut cable = st.scene.nodes[2].model.curve.clone().unwrap();
        cable.radius = 0.018;
        st.edit(&[
            Edit::Select {
                id: st.scene.nodes[2].id,
            },
            Edit::UpdateCurve {
                curve: cable.clone(),
            },
            Edit::Select { id: hole },
            Edit::Translate {
                delta: [-0.1, 0., 0.],
            },
        ])?;
        assert_ne!(st.scene.nodes[0].mesh.vertices, original);
        assert_eq!(st.scene.nodes[2].model.curve.as_ref(), Some(&cable));
        assert!(st.undo());
        assert_eq!(st.scene.nodes[0].mesh.vertices, original);
        Ok(())
    }

    #[test]
    fn inset_recess_survives_q3d_and_remains_editable() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("drawer.q3d");
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        let select = [
            Edit::MeshMode {
                mode: Some(qa_3d_core::Element::Face),
            },
            Edit::SelectElements {
                ids: vec![0, 1],
                extend: false,
            },
        ];
        st.edit(&[Edit::RemoveModifier { index: 0 }])?;
        st.edit(&select)?;
        st.edit(&[
            Edit::InsetFaces { distance: 0.04 },
            Edit::ExtrudeFaces { distance: -0.025 },
        ])?;
        save(st.document(), &path, false)?;
        let doc = load(&path)?;
        let saved = &doc.scene.nodes[0].mesh;
        assert_eq!(saved.indices, st.scene.nodes[0].mesh.indices);
        assert_eq!(saved.vertices, st.scene.nodes[0].mesh.vertices);
        assert_eq!(saved.triangle_count(), 28);
        st.replace_document(doc, st.stamp(), Some(path))?;
        st.edit(&select)?;
        st.edit(&[Edit::DeleteFaces {}])?;
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), 26);
        st.edit(&[Edit::FillHole {}])?;
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), 28);
        Ok(())
    }

    #[test]
    fn edited_region_round_trip() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("region.q3d");
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.edit(&[
            Edit::RemoveModifier { index: 0 },
            Edit::MeshMode {
                mode: Some(qa_3d_core::Element::Face),
            },
            Edit::SelectElements {
                ids: vec![0],
                extend: false,
            },
            Edit::ExpandElements { axis: None },
            Edit::ExtrudeFaces { distance: 0.1 },
        ])?;
        save(st.document(), &path, false)?;
        let restored = load(&path)?;
        assert_eq!(
            restored.scene.nodes[0].mesh.vertices,
            st.scene.nodes[0].mesh.vertices
        );
        assert_eq!(restored.scene.nodes[0].mesh.triangle_count(), 20);
        assert!(restored.scene.mesh_edit.is_none());
        Ok(())
    }

    #[test]
    fn modifiers_round_trip_from_source_and_legacy_files_still_open() -> Result<()> {
        use qa_3d_core::{Axis, Modifier};
        let dir = tempdir()?;
        let path = dir.path().join("stack.q3d");
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.edit(&[
            Edit::AddModifier {
                modifier: Modifier::Array {
                    axis: Axis::X,
                    count: 3,
                    offset: 1.5,
                },
            },
            Edit::AddModifier {
                modifier: Modifier::WeightedNormal { weight: 60. },
            },
            Edit::SetModifierEnabled {
                index: 2,
                enabled: false,
            },
        ])?;
        save(st.document(), &path, false)?;
        assert_eq!(std::fs::read(&path)?[4], 2);
        let restored = load(&path)?;
        let original = &st.scene.nodes[0];
        let node = &restored.scene.nodes[0];
        assert_eq!(original.modifiers, node.modifiers);
        assert_eq!(original.mesh.vertices, node.mesh.vertices);
        assert_eq!(original.mesh.indices, node.mesh.indices);
        assert_eq!(node.base_mesh().triangle_count(), 12);
        st.replace_document(restored, st.stamp(), Some(path.clone()))?;
        st.edit(&[
            Edit::RemoveModifier { index: 2 },
            Edit::RemoveModifier { index: 1 },
            Edit::RemoveModifier { index: 0 },
        ])?;
        assert_eq!(st.scene.nodes[0].mesh.triangle_count(), 12);
        save(st.document(), &path, true)?;
        assert_eq!(std::fs::read(&path)?[4], 1);
        assert!(load(&path)?.scene.nodes[0].modifiers.is_empty());
        Ok(())
    }

    #[test]
    fn corrupt_or_invalid_files_never_replace_the_last_good_save() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("valid.q3d");
        let mut doc = Studio3DState::default().document();
        doc.scene = qa_3d_core::default_cube_scene();
        save(doc.clone(), &path, false)?;
        let original = std::fs::read(&path)?;
        assert!(save(doc.clone(), &path, false).is_err());
        let mut broken = doc.clone();
        broken.scene.nodes[0].parent_id = Some(1);
        assert!(save(broken, &path, true).is_err());
        doc.scene.nodes[0].mesh.indices[0] = u32::MAX;
        assert!(save(doc, &path, true).is_err());
        assert_eq!(std::fs::read(&path)?, original);
        for offset in [4, original.len() - 8] {
            let mut corrupt = original.clone();
            corrupt[offset] ^= 1;
            std::fs::write(&path, corrupt)?;
            assert!(load(&path).is_err());
        }
        std::fs::write(&path, &original[..original.len() - 1])?;
        assert!(load(&path).is_err());
        Ok(())
    }

    #[test]
    fn restart_recovers_detached_draft_but_cannot_replace_concurrent_edits() -> Result<()> {
        let dir = tempdir()?;
        let path = new_slot(dir.path());
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        st.edit(&[Edit::Duplicate {}])?;
        backup(st.document(), &path)?;
        st.edit(&[Edit::Duplicate {}])?;
        backup(st.document(), &path)?;
        std::fs::write(dir.path().join("ignore.q3d"), b"temp")?;
        drop(st);
        let mut st = Studio3DState::default();
        let slots = recovery_files(dir.path());
        assert_eq!(slots, vec![path]);
        let doc = load(&slots[0])?;
        let stamp = st.stamp();
        st.edit(&[Edit::SetSnap { step: 0.02 }])?;
        assert!(st.replace_document(doc.clone(), stamp, None).is_err());
        assert_eq!(st.scene.snap_step, 0.02);
        st.replace_document(doc, st.stamp(), None)?;
        assert_eq!(st.scene.nodes.len(), 3);
        assert!(st.dirty() && st.project.path.is_none());
        Ok(())
    }

    #[test]
    fn undo_back_to_saved_state_clears_dirty_and_redo_marks_dirty() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("undo_clean.q3d");
        let mut st = Studio3DState::default();
        st.scene = qa_3d_core::default_cube_scene();
        save(st.document(), &path, false)?;
        let doc = load(&path)?;
        st.replace_document(doc, st.stamp(), Some(path))?;
        assert!(!st.dirty());
        let saved_rev = st.edit_revision;

        st.edit(&[Edit::Translate { delta: [0.2, 0.0, 0.0] }])?;
        assert!(st.dirty());
        assert!(st.edit_revision > saved_rev);

        assert!(st.undo());
        assert!(!st.dirty(), "undoing back to the saved state must clear dirty()");
        assert!(!st.needs_backup());
        assert!(st.edit_revision > saved_rev + 1, "edit_revision must remain monotonic");

        assert!(st.redo());
        assert!(st.dirty(), "redoing past the saved state must restore dirty()");
        Ok(())
    }

    #[test]
    fn q3d_v4_deduplicates_high_poly_clones_and_binary_packs_tangents_uv1() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("garden_boulders.q3d");
        let mut st = Studio3DState::default();
        let mut s = Scene3D::new("大园林场景");
        s.textures.push(TextureImage {
            width: 2,
            height: 2,
            rgba: vec![128, 128, 255, 255].repeat(4),
        });

        // Build a high-poly mesh with tangents + uv1 (similar to imported boulder_01.glb).
        // 40 copies × ~8,320 verts would previously emit > 20 MiB of JSON tangents/uv1 and
        // fail the 16 MiB manifest ceiling; Q3D v4 packs them into a single binary pool entry.
        let mut boulder = qa_3d_core::mesh::sphere_mesh(1.2, 128, 64);
        boulder.ensure_tangents();
        boulder.uv1 = boulder
            .vertices
            .iter()
            .map(|v| [v.uv[0] * 0.5, v.uv[1] * 0.5])
            .collect();
        assert_eq!(boulder.tangents.len(), boulder.vertices.len());
        assert_eq!(boulder.uv1.len(), boulder.vertices.len());

        let mut mat = qa_3d_core::PbrMaterial::solid(0.55, 0.54, 0.50, 0.0, 0.82);
        mat.normal_tex = Some(0);
        for i in 0..40 {
            let x = (i % 8) as f32 * 3.0;
            let z = (i / 8) as f32 * 3.0;
            s.add_node(
                format!("boulder_{i:02}"),
                "假山",
                qa_3d_core::Transform3D::from_pos(x, 0.0, z),
                mat,
                boulder.clone(),
            );
        }
        s.select_one(Some(1));
        st.scene = s;

        save(st.document(), &path, false)?;
        let raw = std::fs::read(&path)?;
        assert_eq!(raw[4], 4, "expected Q3D v4 pooled format");
        // Single deduplicated gzipped boulder + 40 node descriptors stays well under 1 MiB.
        assert!(
            raw.len() < 1 << 20,
            "expected deduplicated .q3d < 1 MiB, got {} bytes",
            raw.len()
        );

        let restored = load(&path)?;
        assert_eq!(restored.scene.nodes.len(), 40);
        for (orig, loaded) in st.scene.nodes.iter().zip(&restored.scene.nodes) {
            assert_eq!(loaded.name, orig.name);
            assert_eq!(loaded.transform.position, orig.transform.position);
            assert_eq!(loaded.mesh.vertices, orig.mesh.vertices);
            assert_eq!(loaded.mesh.indices, orig.mesh.indices);
            assert_eq!(loaded.mesh.tangents, orig.mesh.tangents);
            assert_eq!(loaded.mesh.uv1, orig.mesh.uv1);
        }
        Ok(())
    }
}
