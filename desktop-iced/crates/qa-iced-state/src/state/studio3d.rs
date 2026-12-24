//! Elm state & messages for the standalone Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`).

use qa_3d_core::{PrimitiveKind, ProceduralTex, Scene3D, ShadingMode, workstation_lab_scene};

const MAX_HISTORY: usize = 32;

#[derive(Debug, Clone)]
pub struct Studio3DState {
    pub scene: Scene3D,
    pub env_request: u64,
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
    pub exporting_png: bool,
    pub action_seq: u64,
    pub action_polling: bool,
}

impl Default for Studio3DState {
    fn default() -> Self {
        Self {
            scene: workstation_lab_scene(),
            active_preset: "workstation".into(),
            undo_stack: Vec::new(),
            env_request: 0,
            redo_stack: Vec::new(),
            show_outliner: true,
            show_inspector: true,
            current_file_path: None,
            notice: None,
            error: None,
            offscreen_frame: None,
            offscreen_sig: 0,
            exporting_png: false,
            action_seq: 0,
            action_polling: false,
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
        self.signature(true)
    }

    /// Reproject only across camera motion, never across scene edits.
    pub fn content_signature(&self) -> u64 {
        self.signature(false)
    }

    fn signature(&self, include_camera: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.scene.revision.hash(&mut h);
        self.scene.selected_id.hash(&mut h);
        self.scene.shading.as_u32().hash(&mut h);
        self.scene.show_grid.hash(&mut h);
        self.scene.show_gizmo.hash(&mut h);
        self.scene.camera.orthographic.hash(&mut h);
        if include_camera {
            for v in self.scene.camera.target.into_iter().chain([
                self.scene.camera.yaw_deg,
                self.scene.camera.pitch_deg,
                self.scene.camera.distance,
            ]) {
                v.to_bits().hash(&mut h);
            }
        }
        for v in [
            self.scene.camera.fov_y_deg,
            self.scene.ambient_intensity,
            self.scene.sun_diameter_deg,
        ] {
            v.to_bits().hash(&mut h);
        }
        self.scene.environment.as_ref().map(|e| e.id).hash(&mut h);
        self.scene.environment_yaw.to_bits().hash(&mut h);
        self.scene.bounce_strength.to_bits().hash(&mut h);
        self.scene.reflection_strength.to_bits().hash(&mut h);
        self.scene.rect_light.is_some().hash(&mut h);
        if let Some(light) = self.scene.rect_light {
            light.shadows.hash(&mut h);
            for v in light.position.into_iter().chain(light.target).chain(light.size)
                .chain(light.color).chain([light.radiance])
            {
                v.to_bits().hash(&mut h);
            }
        }
        for c in self.scene.sky_top.into_iter().chain(self.scene.sky_horizon) {
            c.to_bits().hash(&mut h);
        }
        for light in self.scene.lights.iter().take(4) {
            std::mem::discriminant(&light.kind).hash(&mut h);
            light.cast_shadows.hash(&mut h);
            light.intensity.to_bits().hash(&mut h);
            for c in light.position_or_dir.into_iter().chain(light.color) {
                c.to_bits().hash(&mut h);
            }
        }
        for n in &self.scene.nodes {
            n.id.hash(&mut h);
            n.visible.hash(&mut h);
            n.cast_shadow.hash(&mut h);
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
            n.material.base_color_tex.hash(&mut h);
            n.material.normal_tex.hash(&mut h);
            n.material.metallic_roughness_tex.hash(&mut h);
            n.material.occlusion_tex.hash(&mut h);
            n.material.emissive_tex.hash(&mut h);
            n.material.normal_scale.to_bits().hash(&mut h);
            n.material.occlusion_strength.to_bits().hash(&mut h);
            n.material.uv_scale.to_bits().hash(&mut h);
            for c in n.material.emissive {
                c.to_bits().hash(&mut h);
            }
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
    SetSunDiameter(f32),
    PickEnvironment,
    EnvironmentLoaded(u64, Result<Option<std::sync::Arc<qa_3d_core::Environment>>, String>),
    ClearEnvironment,
    RotateEnvironment(f32),
    SetRectLight(Option<qa_3d_core::RectLight>),
    SetBounce(f32),
    SetReflection(f32),
    RotateSun(f32),
    SetAmbientIntensity(f32),
    Undo,
    Redo,
    ImportAssetPick,
    ImportAssetPath(Option<String>),
    ExportGlb,
    ExportObj,
    ExportPng,
    PngFinished(Result<std::path::PathBuf, String>),
    RefreshOffscreen,
    ActionPoll(Result<serde_json::Value, String>),
    RefreshFromKernel,
    KernelSceneLoaded(Result<serde_json::Value, String>),
}

#[cfg(test)]
mod render_cache_tests {
    use super::*;

    #[test]
    fn content_key_ignores_orbit_but_tracks_lighting_and_projection() {
        let mut s = Studio3DState::default();
        let key = s.content_signature();
        let frame = s.visual_signature();
        s.scene.camera.orbit(1.0, 2.0);
        assert_eq!(key, s.content_signature());
        assert_ne!(frame, s.visual_signature());
        s.scene.reflection_strength = 0.37;
        assert_ne!(key, s.content_signature());
        let next = s.content_signature();
        s.scene.camera.orthographic = true;
        assert_ne!(next, s.content_signature());
    }

    #[test]
    fn lighting_edits_reset_history_and_undo_restores_it() {
        let mut state = Studio3DState::default();
        let before = state.visual_signature();
        state.push_undo();
        state.scene.rect_light = Some(Default::default());
        let panel = state.visual_signature();
        assert_ne!(before, panel);
        state.scene.rect_light.as_mut().unwrap().target[0] += 0.2;
        assert_ne!(panel, state.visual_signature());
        let moved = state.visual_signature();
        state.scene.bounce_strength = 1.7;
        assert_ne!(moved, state.visual_signature());
        let bounce = state.visual_signature();
        state.scene.environment_yaw = 90.0;
        assert_ne!(bounce, state.visual_signature());
        assert!(state.undo());
        // Undo bumps the geometry revision. Compare restored parameters, not the old revision.
        assert!(state.scene.rect_light.is_none());
        assert_eq!(state.scene.environment_yaw, 0.0);
        assert_eq!(state.scene.bounce_strength, Studio3DState::default().scene.bounce_strength);
    }

    #[test]
    fn stationary_history_tracks_non_geometry_edits() {
        let mut state = Studio3DState::default();
        let mut last = state.visual_signature();
        for change in 0..12 {
            match change {
                0 => state.scene.sun_diameter_deg = 4.0,
                1 => state.scene.sky_horizon[0] = 0.123,
                2 => state.scene.nodes[0].material.emissive[1] = 0.456,
                3 => state.scene.nodes[0].material.uv_scale = 7.89,
                4 => state.scene.nodes[0].material.base_color_tex = Some(3),
                5 => state.scene.nodes[0].material.normal_tex = Some(0),
                6 => state.scene.nodes[0].material.metallic_roughness_tex = Some(1),
                7 => state.scene.nodes[0].material.occlusion_tex = Some(1),
                8 => state.scene.nodes[0].material.emissive_tex = Some(2),
                9 => state.scene.nodes[0].material.normal_scale = 0.5,
                10 => state.scene.nodes[0].material.occlusion_strength = 0.25,
                _ => state.scene.camera.orbit(10.0, 0.0),
            }
            let next = state.visual_signature();
            assert_ne!(next, last);
            last = next;
        }
    }


    #[test]
    fn shadow_switches_invalidate_offscreen_frame() {
        let mut state = Studio3DState::default();
        let before = state.visual_signature();
        state.scene.lights[0].cast_shadows = false;
        assert_ne!(state.visual_signature(), before);
        state.scene.lights[0].cast_shadows = true;
        state.scene.nodes[0].cast_shadow = !state.scene.nodes[0].cast_shadow;
        assert_ne!(state.visual_signature(), before);
    }
}
