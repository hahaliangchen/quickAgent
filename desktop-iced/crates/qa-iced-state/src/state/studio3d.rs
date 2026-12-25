//! Elm state & messages for the standalone Pure-Rust WGPU 3D Studio (`ActiveDock::Studio3D`).

mod editing;
pub mod project;
pub use project::ProjectAction;

use qa_3d_core::{Axis, Channel, Edit, Transform3D, Camera3D, Scene3D, ShadingMode, workstation_lab_scene};

const MAX_HISTORY: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMeshFormat {
    Glb,
    Obj,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAssetSave {
    pub id: String,
    pub name: String,
    pub license: String,
    pub selection_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewportTool {
    #[default]
    Orbit,
    Pan,
    Zoom,
    BoxSelect,
    TexturePaint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftSidebarTab {
    #[default]
    Outliner,
    Assets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeEditorTab {
    #[default]
    Material,
    Geometry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Studio3DWorkspace {
    #[default]
    Modeling,
    Nodes,
    Animation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Studio3DInspectorTab {
    #[default]
    Transform,
    Material,
    Modifiers,
    Lighting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Studio3DTopMenu {
    File,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PreviewQuality {
    Performance,
    Balanced,
    #[default]
    High,
    Ultra,
}

#[derive(Debug, Clone)]
pub struct Studio3DSnapshot {
    scene: Scene3D,
    preset: String,
    initial_camera: Option<Camera3D>,
    doc_version: u64,
}

#[derive(Debug, Clone)]
pub struct Studio3DState {
    pub scene: Scene3D,
    /// Optimistic editing token, distinct from the renderer's mesh upload revision.
    pub edit_revision: u64,
    /// Content lineage token restored across undo/redo so reverting to a saved state clears `dirty()`.
    pub(crate) doc_version: u64,
    pub(crate) next_doc_version: u64,
    pub geometry_token:u64,
    pub geometry_pending:bool,
    pub geometry_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub env_request: u64,
    pub active_preset: String,
    pub initial_camera: Option<Camera3D>,
    pub tool: ViewportTool,
    pub gizmo: Channel,
    pub viewport_aspect: f32,
    pub extend_selection: bool,
    pub numeric: Option<(Channel, Axis, String)>,
    pub preview: std::collections::BTreeMap<u64, Transform3D>,
    pub mesh_drag: Option<[f32;3]>,
    pub mesh_step: String,
    pub cut_percent: String,
    pub curve_point:usize,
    pub profile_point:usize,
    pub preview_quality: PreviewQuality,
    pub undo_stack: Vec<Studio3DSnapshot>,
    pub redo_stack: Vec<Studio3DSnapshot>,
    pub collapsed: std::collections::HashSet<u64>,
    pub rename_draft: Option<String>,
    pub modifier_input: Option<(usize, &'static str, String)>,
    pub repair_preview: Option<(u64, qa_3d_core::RepairPreview)>,
    pub show_outliner: bool,
    pub show_inspector: bool,
    pub project: project::Project,
    pub current_file_path: Option<String>,
    pub notice: Option<String>,
    pub error: Option<String>,
    /// Cached offscreen RGBA handle used automatically when running under software rendering
    /// (`--headless` or software fallback mode) where native WGPU shader widgets are unavailable.
    pub offscreen_frame: Option<iced::widget::image::Handle>,
    pub offscreen_sig: u64,
    pub exporting_png: bool,
    pub export_width: u32,
    pub export_height: u32,
    pub export_samples: u32,
    pub export_background: qa_3d_core::ExportBackground,
    pub export_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub offline_rendering: bool,
    pub offline_samples: u32,
    pub offline_bounces: u32,
    pub offline_denoise: bool,
    pub offline_exr: bool,
    pub offline_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Non-destructive deterministic rigid-body preview snapshot; NEVER overwrites rest pose in `scene`.
    pub physics_preview: Option<qa_3d_core::PhysicsSnapshot>,
    /// Pending desktop GLB/OBJ export confirmation when procedural nodes or shared assets require baking.
    pub pending_export_bake: Option<(ExportMeshFormat, Vec<String>)>,
    /// P1-1: Real 3D surface texture painting brush settings.
    pub paint_color: [f32; 4],
    pub paint_radius: f32,
    pub paint_strength: f32,
    pub painting_stroke: bool,
    pub last_paint_hit: Option<(u64, [f32; 2])>,
    /// P1-2: Interactive animation timeline playback & keyframe defaults.
    pub timeline_playing: bool,
    pub timeline_loop: bool,
    pub timeline_interp: qa_3d_core::Interpolation,
    /// P1-3: Visual local asset library browser state.
    pub left_tab: LeftSidebarTab,
    pub asset_entries: Vec<qa_3d_core::AssetEntry>,
    pub asset_diagnostics: Option<qa_3d_core::AssetDiagnostics>,
    pub asset_thumbs: std::collections::HashMap<String, iced::widget::image::Handle>,
    pub asset_save_name: String,
    pub asset_save_license: String,
    pub asset_search: String,
    pub pending_asset_overwrite: Option<PendingAssetSave>,
    /// P1-4: Interactive visual Node Graph editor state.
    pub node_editor_open: bool,
    pub node_editor_tab: NodeEditorTab,
    pub node_editor_selected_id: Option<u32>,
    pub node_editor_positions: std::collections::BTreeMap<u32, [f32; 2]>,
    pub node_editor_pan: [f32; 2],
    pub node_editor_zoom: f32,
    /// Redesigned soft-ceramic UI chrome state (workspace mode, inspector tab, popovers, timeline dock).
    pub workspace: Studio3DWorkspace,
    pub inspector_tab: Studio3DInspectorTab,
    pub open_menu: Option<Studio3DTopMenu>,
    pub timeline_expanded: bool,
    pub action_seq: u64,
    pub action_polling: bool,
}

impl Default for Studio3DState {
    fn default() -> Self {
        let mut st = Self {
            project: Default::default(),
            scene: Self::workstation(),
            edit_revision: 1,
            doc_version: 1,
            next_doc_version: 1,
            active_preset: "workstation".into(),
            initial_camera: None,
            tool: ViewportTool::default(),
            gizmo: Channel::Position,
            viewport_aspect: 16.0 / 9.0,
            extend_selection: false,
            numeric: None,
            preview: Default::default(),
            mesh_drag: None,
            cut_percent: "50".into(),
            curve_point:0,profile_point:0,
            geometry_token:0,geometry_pending:false,
            geometry_cancel: None,
            mesh_step: "0.05".into(),
            preview_quality: PreviewQuality::default(),
            undo_stack: Vec::new(),
            env_request: 0,
            redo_stack: Vec::new(),
            collapsed: Default::default(),
            rename_draft: None,
            modifier_input: None,
            repair_preview: None,
            show_outliner: true,
            show_inspector: true,
            current_file_path: None,
            notice: None,
            error: None,
            offscreen_frame: None,
            offscreen_sig: 0,
            exporting_png: false,
            export_width: 1920,
            export_height: 1080,
            export_samples: 16,
            export_background: qa_3d_core::ExportBackground::Sky,
            export_cancel: None,
            offline_rendering: false,
            offline_samples: 16,
            offline_bounces: 5,
            offline_denoise: true,
            offline_exr: true,
            offline_cancel: None,
            physics_preview: None,
            pending_export_bake: None,
            paint_color: [0.90, 0.28, 0.14, 1.0],
            paint_radius: 0.06,
            paint_strength: 0.90,
            painting_stroke: false,
            last_paint_hit: None,
            timeline_playing: false,
            timeline_loop: true,
            timeline_interp: qa_3d_core::Interpolation::EaseInOut,
            left_tab: LeftSidebarTab::Outliner,
            asset_entries: Vec::new(),
            asset_diagnostics: None,
            asset_thumbs: std::collections::HashMap::new(),
            asset_save_name: String::new(),
            asset_save_license: "Proprietary".into(),
            asset_search: String::new(),
            pending_asset_overwrite: None,
            node_editor_open: false,
            node_editor_tab: NodeEditorTab::Material,
            node_editor_selected_id: None,
            node_editor_positions: std::collections::BTreeMap::new(),
            node_editor_pan: [0.0, 0.0],
            node_editor_zoom: 1.0,
            workspace: Studio3DWorkspace::Modeling,
            inspector_tab: Studio3DInspectorTab::Transform,
            open_menu: None,
            timeline_expanded: false,
            action_seq: 0,
            action_polling: false,
        };
        st.project.clean = Some(st.clean_stamp());
        st
    }
}

impl Studio3DState {
    /// Promote existing workstation categories to editable parents without renumbering meshes.
    pub fn workstation() -> Scene3D {
        let mut scene = workstation_lab_scene();
        let initial = scene.selected_id;
        let mut labels = Vec::new();
        for node in &scene.nodes {
            if !labels.contains(&node.group) { labels.push(node.group.clone()); }
        }
        for label in labels {
            let mut members: Vec<_> = scene.nodes.iter().filter(|n| !n.is_group && n.group == label)
                .map(|n| n.id).collect();
            if members.len() < 2 { continue; }
            scene.selected_id = members.pop();
            scene.secondary_ids = members;
            if scene.group_selection().is_ok() {
                scene.selected_node_mut().unwrap().name = label;
            }
        }
        scene.select_one(initial);
        scene
    }

    // Capture the actual scene camera before the first gesture, not a hard-coded preset.
    pub fn navigation_camera(&mut self) -> &mut Camera3D {
        self.initial_camera.get_or_insert(self.scene.camera);
        &mut self.scene.camera
    }

    fn snapshot(&self) -> Studio3DSnapshot {
        Studio3DSnapshot {
            scene: self.scene.clone(),
            preset: self.active_preset.clone(),
            initial_camera: self.initial_camera,
            doc_version: self.doc_version,
        }
    }

    fn restore(&mut self, snapshot: Studio3DSnapshot) {
        self.clear_transients();
        let revision = self.scene.revision;
        let next_id = self.scene.next_id;
        self.scene = snapshot.scene;
        self.scene.revision = revision;
        self.scene.bump_revision();
        self.scene.next_id = self.scene.next_id.max(next_id);
        self.edit_revision += 1;
        self.doc_version = snapshot.doc_version;
        self.env_request = self.env_request.wrapping_add(1);
        self.active_preset = snapshot.preset;
        self.initial_camera = snapshot.initial_camera;
    }

    pub fn push_undo(&mut self) {
        self.record_undo(self.snapshot());
    }

    fn record_undo(&mut self, previous: Studio3DSnapshot) {
        self.clear_transients();
        self.edit_revision += 1;
        self.next_doc_version += 1;
        self.doc_version = self.next_doc_version;
        self.undo_stack.push(previous);
        if self.undo_stack.len() > MAX_HISTORY {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.snapshot());
        self.restore(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.snapshot());
        self.restore(next);
        true
    }

    /// Cheap fingerprint covering scene revision, camera pose, shading, selection, and overlays
    /// so software/headless offscreen rendering only re-renders when visuals actually changed.
    pub fn visual_signature(&self) -> u64 {
        self.signature(true, true)
    }

    /// Document-state visual fingerprint excluding ephemeral session counters (`scene.revision`),
    /// so undoing back to a saved snapshot matches the saved state cleanly.
    pub fn document_signature(&self) -> u64 {
        self.signature(true, false)
    }

    /// Reproject only across camera motion, never across scene edits.
    pub fn content_signature(&self) -> u64 {
        self.signature(false, true)
    }

    fn signature(&self, include_camera: bool, include_scene_revision: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if include_scene_revision {
            self.scene.revision.hash(&mut h);
        }
        self.scene.selected_id.hash(&mut h);
        self.scene.secondary_ids.hash(&mut h);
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
            self.scene.camera.focal_length_mm,
            self.scene.camera.focus_distance,
            self.scene.camera.f_stop,
            self.scene.ambient_intensity,
            self.scene.sun_diameter_deg,
            self.scene.exposure_ev,
        ] {
            v.to_bits().hash(&mut h);
        }
        self.scene.tone_mapping.as_u32().hash(&mut h);
        self.scene.shadow_catcher.hash(&mut h);
        for v in [
            self.scene.fog_density,
            self.scene.fog_color[0],
            self.scene.fog_color[1],
            self.scene.fog_color[2],
            self.scene.vignette,
            self.scene.bloom_strength,
            self.scene.color_temp,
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
        self.scene.textures.len().hash(&mut h);
        for tex in &self.scene.textures {
            tex.width.hash(&mut h);
            tex.height.hash(&mut h);
            // Fast deterministic stride sample so UV texture painting always invalidates cache/clean_stamp
            let step = (tex.rgba.len() / 64).max(1);
            for b in tex.rgba.iter().step_by(step) {
                b.hash(&mut h);
            }
        }
        self.scene.material_graphs.len().hash(&mut h);
        self.scene.geometry_graphs.len().hash(&mut h);
        self.scene.timeline.current_frame.hash(&mut h);
        self.scene.timeline.node_tracks.len().hash(&mut h);
        self.scene.timeline.camera_track.len().hash(&mut h);
        self.scene.timeline.lighting_track.len().hash(&mut h);
        if let Some(snap) = &self.physics_preview {
            snap.frame.hash(&mut h);
            snap.seed.hash(&mut h);
            for (&id, t) in &snap.poses {
                id.hash(&mut h);
                for v in t.position.into_iter().chain(t.rotation_deg) {
                    v.to_bits().hash(&mut h);
                }
            }
        }
        for n in &self.scene.nodes {
            if let Some(skel) = &n.skeleton {
                for b in &skel.bones {
                    for v in b.pose_rotation_deg.into_iter().chain(b.pose_translation) {
                        v.to_bits().hash(&mut h);
                    }
                }
            }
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
            let transform = self.preview.get(&n.id).unwrap_or(&n.transform);
            for v in transform.position {
                v.to_bits().hash(&mut h);
            }
            for v in transform.rotation_deg {
                v.to_bits().hash(&mut h);
            }
            for v in transform.scale {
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
            n.material.uv_offset[0].to_bits().hash(&mut h);
            n.material.uv_offset[1].to_bits().hash(&mut h);
            n.material.uv_rotation_deg.to_bits().hash(&mut h);
            n.material.transmission.to_bits().hash(&mut h);
            n.material.ior.to_bits().hash(&mut h);
            n.material.anisotropy.to_bits().hash(&mut h);
            n.material.anisotropy_rotation_deg.to_bits().hash(&mut h);
            n.material.sheen.to_bits().hash(&mut h);
            for c in n.material.sheen_tint {
                c.to_bits().hash(&mut h);
            }
            for c in n.material.emissive {
                c.to_bits().hash(&mut h);
            }
        }
        h.finish().max(1)
    }
}

#[derive(Debug, Clone)]
pub enum Studio3DMessage {
    GeometryReady {token:u64,revision:u64,result:std::sync::Arc<Result<qa_3d_core::Scene3D,String>>},
    CancelGeometry,
    Project(ProjectAction),
    Enter,
    BackToHub,
    LoadPreset(String),
    OrbitDelta { dx: f32, dy: f32 },
    PanDelta { dx: f32, dy: f32, height: f32 },
    FlyCamera { forward: f32, right: f32, up: f32 },
    ZoomAt { lines: f32, norm_x: f32, norm_y: f32, aspect: f32 },
    FocusSelected(f32),
    InitialView,
    SetTool(ViewportTool),
    SetPreviewQuality(PreviewQuality),
    PickAt { norm_x: f32, norm_y: f32, aspect: f32 },
    ExtendSelection(bool),
    SetGizmo(Channel),
    MeshStep(String),
    CutPercent(String),
    CurvePoint(usize),
    ProfilePoint(usize),
    PreviewDrag(u64, Edit),
    FinishDrag(u64, Option<Edit>),
    NumberChanged(Channel, Axis, String),
    NumberSubmit(Channel, Axis),
    SetShading(ShadingMode),
    ToggleGrid,
    ToggleGizmo,
    ToggleProjection,
    CameraPreset(String),
    ToggleOutliner,
    ToggleBranch(u64),
    RenameDraft(String),
    ModifierInput(Option<(usize, &'static str, String)>),
    InvalidModifierInput,
    ToggleInspector,
    PreviewRepair(qa_3d_core::RepairOp),
    Edit(qa_3d_core::Edit),
    Agent(qa_iced_kernel::Studio3DRequest),
    PickEnvironment,
    EnvironmentLoaded(u64, Result<Option<std::sync::Arc<qa_3d_core::Environment>>, String>),
    ClearEnvironment,
    PickImageTexture,
    ImageTexturePicked(Option<String>),
    ImportAssetPick,
    ImportAssetPath(Option<String>),
    ExportGlb,
    ExportObj,
    ConfirmExportBake,
    CancelExportBake,
    ExportPng,
    CancelExportPng,
    SetExportResolution(u32, u32),
    SetExportSamples(u32),
    SetExportBackground(qa_3d_core::ExportBackground),
    RenderOffline,
    CancelOfflineRender,
    SetOfflineSamples(u32),
    ToggleOfflineDenoise,
    ToggleOfflineExr,
    OfflineRenderFinished(String, Result<std::path::PathBuf, String>),
    SimulatePhysicsPreview(u32),
    ResetPhysicsPreview,
    /// P1-1: Real 3D surface texture painting messages
    PaintSurfaceAt { norm_x: f32, norm_y: f32, aspect: f32, begin_stroke: bool },
    EndPaintStroke,
    SetPaintColor([f32; 4]),
    SetPaintRadius(f32),
    SetPaintStrength(f32),
    /// P1-2: Interactive timeline playback & scrubbing messages
    ToggleTimelinePlay,
    TimelineTick,
    ScrubFrame(u32),
    SetTimelineInterp(qa_3d_core::Interpolation),
    DeleteKeyframeAtCurrent(String),
    MoveKeyframe { target: String, from_frame: u32, to_frame: u32 },
    /// P1-3: Visual local asset browser messages
    SetLeftTab(LeftSidebarTab),
    RefreshAssetBrowser,
    AssetBrowserLoaded(Result<(Vec<qa_3d_core::AssetEntry>, qa_3d_core::AssetDiagnostics, Vec<(String, Vec<u8>)>), String>),
    AssetSaveNameChanged(String),
    AssetSaveLicenseChanged(String),
    AssetSearchChanged(String),
    SaveCurrentToAssetLibrary { selection_only: bool },
    ConfirmAssetOverwrite,
    CancelAssetOverwrite,
    InstantiateLibraryAsset { id: String, shared: bool },
    ReloadLibraryAsset(String),
    /// P1-4: Interactive Node Graph editor messages
    ToggleNodeEditor,
    SetNodeEditorTab(NodeEditorTab),
    SelectGraphNode(Option<u32>),
    MoveGraphNode(u32, [f32; 2]),
    PanNodeEditor([f32; 2]),
    ZoomNodeEditor(f32),
    ResetNodeEditorView,
    AddGraphNode(String),
    RemoveGraphNode(u32),
    WireGraphNode { target_id: u32, slot: String, source_id: Option<u32> },
    AdjustGraphParam { node_id: u32, param: String, delta: f32 },
    /// Redesigned soft-ceramic chrome & workspace messages
    SetWorkspace(Studio3DWorkspace),
    SetInspectorTab(Studio3DInspectorTab),
    ToggleTopMenu(Option<Studio3DTopMenu>),
    ToggleTimelineExpanded,
    ViewportAspect(f32),
    Capture { multi: bool, selection_only: bool },
    PngFinished(String, Result<std::path::PathBuf, String>),
    RefreshOffscreen,
    ActionPoll(Result<serde_json::Value, String>),
    RefreshFromKernel,
    KernelSceneLoaded(Result<serde_json::Value, String>),
}

#[cfg(test)]
mod render_cache_tests {
    use super::*;

    #[test]
    fn initial_view_belongs_to_the_scene_across_undo_and_redo() {
        let mut st = Studio3DState::default();
        st.scene.camera.yaw_deg = 24.0;
        st.scene.camera.target = [0.1, 0.95, -0.85];
        let initial = st.scene.camera;
        st.navigation_camera().orbit(5.0, 2.0);
        st.navigation_camera().zoom(1.0);
        assert_eq!(st.initial_camera, Some(initial));
        st.push_undo();
        st.scene = qa_3d_core::default_cube_scene();
        st.active_preset = "default_cube".into();
        st.initial_camera = None;
        assert!(st.undo());
        assert_eq!(st.active_preset, "workstation");
        assert_eq!(st.initial_camera, Some(initial));
        assert!(st.redo());
        assert_eq!(st.active_preset, "default_cube");
        assert_eq!(st.initial_camera, None);
    }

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
