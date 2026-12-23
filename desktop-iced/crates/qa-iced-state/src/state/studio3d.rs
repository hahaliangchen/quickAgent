//! Elm state & messages for the standalone Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`).

use qa_3d_core::{PrimitiveKind, ProceduralTex, Scene3D, ShadingMode, workstation_lab_scene};

const MAX_HISTORY: usize = 32;

#[derive(Debug, Clone)]
pub struct Studio3DState {
    pub scene: Scene3D,
    pub active_preset: String,
    pub undo_stack: Vec<Scene3D>,
    pub redo_stack: Vec<Scene3D>,
    pub show_outliner: bool,
    pub show_inspector: bool,
    pub current_file_path: Option<String>,
    pub notice: Option<String>,
    pub error: Option<String>,
    /// Cached offscreen RGBA handle used automatically when running under software rendering
    /// (`--headless` or software fallback mode) where native WGPU shader widgets are unavailable.
    pub offscreen_frame: Option<iced::widget::image::Handle>,
    pub offscreen_sig: u64,
}

impl Default for Studio3DState {
    fn default() -> Self {
        Self {
            scene: workstation_lab_scene(),
            active_preset: "workstation".into(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            show_outliner: true,
            show_inspector: true,
            current_file_path: None,
            notice: None,
            error: None,
            offscreen_frame: None,
            offscreen_sig: 0,
        }
    }
}

impl Studio3DState {
    pub fn push_undo(&mut self) {
        self.undo_stack.push(self.scene.clone());
        if self.undo_stack.len() > MAX_HISTORY {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.scene.clone());
        self.scene = prev;
        self.scene.bump_revision();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.scene.clone());
        self.scene = next;
        self.scene.bump_revision();
        true
    }

    /// Cheap fingerprint covering scene revision, camera pose, shading, selection, and overlays
    /// so software/headless offscreen rendering only re-renders when visuals actually changed.
    pub fn visual_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.scene.revision.hash(&mut h);
        self.scene.selected_id.hash(&mut h);
        self.scene.shading.as_u32().hash(&mut h);
        self.scene.show_grid.hash(&mut h);
        self.scene.show_gizmo.hash(&mut h);
        self.scene.camera.orthographic.hash(&mut h);
        for v in [
            self.scene.camera.target[0],
            self.scene.camera.target[1],
            self.scene.camera.target[2],
            self.scene.camera.yaw_deg,
            self.scene.camera.pitch_deg,
            self.scene.camera.distance,
            self.scene.camera.fov_y_deg,
            self.scene.ambient_intensity,
        ] {
            v.to_bits().hash(&mut h);
        }
        if let Some(l0) = self.scene.lights.first() {
            l0.intensity.to_bits().hash(&mut h);
            for c in l0.position_or_dir {
                c.to_bits().hash(&mut h);
            }
        }
        for n in &self.scene.nodes {
            n.id.hash(&mut h);
            n.visible.hash(&mut h);
            for v in n.transform.position {
                v.to_bits().hash(&mut h);
            }
            for v in n.transform.rotation_deg {
                v.to_bits().hash(&mut h);
            }
            for v in n.transform.scale {
                v.to_bits().hash(&mut h);
            }
            for v in n.material.base_color {
                v.to_bits().hash(&mut h);
            }
            n.material.metallic.to_bits().hash(&mut h);
            n.material.roughness.to_bits().hash(&mut h);
            n.material.tex.id().hash(&mut h);
        }
        h.finish().max(1)
    }
}

#[derive(Debug, Clone)]
pub enum Studio3DMessage {
    Enter,
    BackToHub,
    LoadPreset(String),
    OrbitDelta { dx: f32, dy: f32 },
    PanDelta { dx: f32, dy: f32 },
    ZoomDelta(f32),
    PickAt { norm_x: f32, norm_y: f32, aspect: f32 },
    SetShading(ShadingMode),
    ToggleGrid,
    ToggleGizmo,
    ToggleProjection,
    CameraPreset(String),
    ToggleOutliner,
    ToggleInspector,
    AddPrimitive(PrimitiveKind),
    SelectNode(Option<u64>),
    ToggleNodeVisible(u64),
    DuplicateSelected,
    DeleteSelected,
    NudgePos { axis: u8, delta: f32 },
    NudgeRot { axis: u8, delta: f32 },
    ScaleUniform(f32),
    ResetTransform,
    SetMaterialColor([f32; 4]),
    SetMaterialMetallic(f32),
    SetMaterialRoughness(f32),
    SetMaterialTex(ProceduralTex),
    SetSunIntensity(f32),
    RotateSun(f32),
    SetAmbientIntensity(f32),
    Undo,
    Redo,
    ImportAssetPick,
    ImportAssetPath(Option<String>),
    ExportGlb,
    ExportObj,
    ExportPng,
    RefreshOffscreen,
}
