//! The scene edit vocabulary. UI inputs and deserialized agent commands use the same operations.
use crate::{PrimitiveKind, ProceduralTex, RectLight, Scene3D, SceneNode, Transform3D};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];
    pub fn vector(self, value: f32) -> [f32; 3] {
        let mut v = [0.0; 3];
        v[self as usize] = value;
        v
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Position,
    Rotation,
    Scale,
}

impl Channel {
    pub fn values(self, t: &Transform3D) -> [f32; 3] {
        match self {
            Self::Position => t.position,
            Self::Rotation => t.rotation_deg,
            Self::Scale => t.scale,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Polygonize {},
    BakeGeometry {},
    SelectStrip {},
    SetCrease {
        enabled: bool,
    },
    BevelEdges {
        width: f32,
        segments: u32,
        profile: f32,
        clamp: bool,
    },
    AddCurve {
        curve: crate::curve::Curve,
    },
    UpdateCurve {
        curve: crate::curve::Curve,
    },
    UpdatePrimitive {
        primitive: crate::ParametricPrimitive,
    },
    SetBoolean {
        operand: u64,
        operation: crate::boolean::BooleanOp,
    },
    ClearBoolean {},
    MeshMode {
        mode: Option<crate::Element>,
    },
    SelectElements {
        ids: Vec<usize>,
        #[serde(default)]
        extend: bool,
    },
    ExpandElements {
        axis: Option<Axis>,
    },
    MoveElements {
        delta: [f32; 3],
    },
    ScaleElements {
        factor: f32,
    },
    InsetFaces {
        distance: f32,
    },
    SubdivideEdges {},
    LoopCut {
        axis: Option<Axis>,
        ratio: Option<f32>,
    },
    MergeVertices {},
    FillHole {},
    DeleteFaces {},
    ExtrudeFaces {
        distance: f32,
    },
    Select {
        id: u64,
    },
    ToggleSelect {
        id: u64,
    },
    SelectAll {},
    Align {
        axis: Axis,
        anchor: crate::Anchor,
    },
    Ground {},
    SnapGrid {
        step: f32,
        axis: Option<Axis>,
    },
    SetSnap {
        step: f32,
    },
    SetSnapTarget {
        target: crate::SnapTarget,
    },
    SnapTo {
        target_id: u64,
        mode: crate::SnapTarget,
        #[serde(default)]
        align_normal: bool,
    },
    SetView {
        view: crate::StandardView,
        #[serde(default)]
        orthographic: Option<bool>,
    },
    Group {},
    Ungroup {},
    SetParent {
        parent_id: u64,
    },
    ClearParent {},
    Rename {
        name: String,
    },
    SetPivot {
        pivot: crate::Pivot,
    },
    SelectBox {
        from: [f32; 2],
        to: [f32; 2],
        aspect: f32,
        #[serde(default)]
        extend: bool,
    },
    SetAxis {
        channel: Channel,
        axis: Axis,
        value: f32,
    },
    ScaleAxis {
        axis: Axis,
        factor: f32,
    },
    Deselect {},
    Add {
        kind: PrimitiveKind,
    },
    AddModifier {
        modifier: crate::Modifier,
    },
    UpdateModifier {
        index: usize,
        modifier: crate::Modifier,
    },
    SetModifierEnabled {
        index: usize,
        enabled: bool,
    },
    MoveModifier {
        index: usize,
        to_index: usize,
    },
    RemoveModifier {
        index: usize,
    },
    ApplyModifiers {},
    Duplicate {},
    Delete {},
    SetVisible {
        id: u64,
        visible: bool,
    },
    Translate {
        delta: [f32; 3],
    },
    Rotate {
        degrees: [f32; 3],
    },
    Scale {
        factor: f32,
    },
    ResetTransform {},
    SetColor {
        rgba: [f32; 4],
    },
    SetMetallic {
        value: f32,
    },
    SetRoughness {
        value: f32,
    },
    SetTexture {
        texture: ProceduralTex,
    },
    UpdateMaterial {
        #[serde(default)]
        uv_scale: Option<f32>,
        #[serde(default)]
        uv_offset: Option<[f32; 2]>,
        #[serde(default)]
        uv_rotation_deg: Option<f32>,
        #[serde(default)]
        transmission: Option<f32>,
        #[serde(default)]
        ior: Option<f32>,
        #[serde(default)]
        anisotropy: Option<f32>,
        #[serde(default)]
        anisotropy_rotation_deg: Option<f32>,
        #[serde(default)]
        sheen: Option<f32>,
        #[serde(default)]
        sheen_tint: Option<[f32; 3]>,
    },
    UnwrapUv {
        mode: crate::UvProjection,
        #[serde(default = "default_uv_unwrap_scale")]
        scale: f32,
    },
    SaveSharedMaterial {
        name: String,
    },
    AssignSharedMaterial {
        name: String,
    },
    SyncSharedMaterial {
        name: String,
    },
    SetCameraLens {
        #[serde(default)]
        focal_length_mm: Option<f32>,
        #[serde(default)]
        focus_distance: Option<f32>,
        #[serde(default)]
        f_stop: Option<f32>,
    },
    SetCameraPose {
        #[serde(default)]
        target: Option<[f32; 3]>,
        #[serde(default)]
        yaw_deg: Option<f32>,
        #[serde(default)]
        pitch_deg: Option<f32>,
        #[serde(default)]
        distance: Option<f32>,
        #[serde(default)]
        orthographic: Option<bool>,
    },
    SetExposure {
        ev: f32,
    },
    SetToneMapping {
        mode: crate::ToneMapping,
    },
    SetLightingPreset {
        preset: crate::LightingPreset,
    },
    SetSunIntensity {
        value: f32,
    },
    SetSunDiameter {
        value: f32,
    },
    RotateSun {
        value: f32,
    },
    SetAmbientIntensity {
        value: f32,
    },
    SetReflection {
        value: f32,
    },
    SetBounce {
        value: f32,
    },
    RotateEnvironment {
        value: f32,
    },
    SetRectLight {
        light: RectLight,
    },
    RemoveRectLight {},
    RepairMesh {
        repair: crate::RepairOp,
    },
    Undo {},
    Redo {},
}

fn default_uv_unwrap_scale() -> f32 {
    1.0
}

fn finite(v: f32) -> Result<f32> {
    ensure!(v.is_finite(), "expected a finite number");
    Ok(v)
}

fn selected(scene: &mut Scene3D) -> Result<&mut SceneNode> {
    scene
        .selected_node_mut()
        .context("no selected object; select an object by id first")
}

impl Edit {
    /// The same calculation drives both the live overlay preview and the committed edit.
    pub fn transformed(&self, mut t: Transform3D, active: Transform3D) -> Result<Transform3D> {
        match *self {
            Self::SetAxis {
                channel,
                axis,
                value,
            } => {
                let i = axis as usize;
                let value = finite(value)?;
                match channel {
                    Channel::Position => {
                        // Set the active object's coordinate without collapsing the selection.
                        t.position[i] = value + (t.position[i] - active.position[i]);
                    }
                    Channel::Rotation => t.rotation_deg[i] = value % 360.0,
                    Channel::Scale => {
                        ensure!((0.05..=20.0).contains(&value), "scale must be in 0.05..=20");
                        t.scale[i] = value;
                    }
                }
            }
            Self::Translate { delta } => {
                for (v, d) in t.position.iter_mut().zip(delta) {
                    *v += d;
                }
            }
            Self::Rotate { degrees } => {
                for (v, d) in t.rotation_deg.iter_mut().zip(degrees) {
                    if d != 0.0 {
                        *v = finite(*v + d)? % 360.0;
                    }
                }
            }
            Self::Scale { factor } | Self::ScaleAxis { factor, .. } => {
                ensure!(finite(factor)? > 0.0, "scale factor must be positive");
                for (i, v) in t.scale.iter_mut().enumerate() {
                    if matches!(*self, Self::ScaleAxis { axis, .. } if axis as usize != i) {
                        continue;
                    }
                    *v = (*v * factor).clamp(0.05, 20.0);
                }
            }
            Self::ResetTransform {} => {
                t = Transform3D {
                    position: t.position,
                    ..Default::default()
                }
            }
            _ => anyhow::bail!("not a transform command"),
        }
        ensure!(
            t.position.iter().all(|v| v.abs() <= 1e6),
            "position outside supported range"
        );
        Ok(t)
    }
    pub fn selection_only(&self) -> bool {
        matches!(
            self,
            Self::MeshMode { .. }
                | Self::SelectStrip {}
                | Self::SelectElements { .. }
                | Self::ExpandElements { .. }
                | Self::Select { .. }
                | Self::ToggleSelect { .. }
                | Self::SelectAll {}
                | Self::SelectBox { .. }
                | Self::Deselect {}
                | Self::SetView { .. }
                | Self::SetCameraPose { .. }
        )
    }

    /// Apply to a transaction's private draft. Never publish a partially edited draft.
    pub fn apply_to_draft(self, scene: &mut Scene3D, workstation: bool) -> Result<()> {
        let linked = scene.nodes.iter().any(|n| n.model.boolean.is_some());
        let refresh = !self.selection_only() && (linked || matches!(self, Self::SetBoolean { .. }));
        let mut cache = vec![];
        if refresh {
            if matches!(self, Self::BakeGeometry {})
                && let Some(n) = scene.selected_node_mut()
            {
                n.uncut = None;
            }
            cache = scene.detach_links();
        }
        self.apply_inner(scene, workstation)?;
        if refresh {
            scene.resolve_cached(cache)?;
        }
        Ok(())
    }
    fn apply_inner(self, scene: &mut Scene3D, workstation: bool) -> Result<()> {
        if scene
            .mesh_edit
            .as_ref()
            .is_some_and(|m| m.topology.polygonal())
            && matches!(
                self,
                Self::MoveElements { .. }
                    | Self::ScaleElements { .. }
                    | Self::ExtrudeFaces { .. }
                    | Self::InsetFaces { .. }
                    | Self::LoopCut { .. }
                    | Self::MergeVertices {}
                    | Self::DeleteFaces {}
                    | Self::FillHole {}
                    | Self::SubdivideEdges {}
            )
        {
            return scene.poly_edit(self);
        }
        if matches!(
            self,
            Self::SetCrease { .. } | Self::BevelEdges { .. } | Self::SelectStrip {}
        ) {
            return scene.poly_edit(self);
        }
        if !self.selection_only()
            && !matches!(
                self,
                Self::MoveElements { .. }
                    | Self::ScaleElements { .. }
                    | Self::ExtrudeFaces { .. }
                    | Self::InsetFaces { .. }
                    | Self::SubdivideEdges {}
                    | Self::LoopCut { .. }
                    | Self::MergeVertices {}
                    | Self::FillHole {}
                    | Self::DeleteFaces {}
                    | Self::RepairMesh { .. }
            )
        {
            scene.mesh_edit = None;
        }
        match self {
            op @ (Self::Polygonize {}
            | Self::BakeGeometry {}
            | Self::SetBoolean { .. }
            | Self::ClearBoolean {}
            | Self::AddCurve { .. }
            | Self::UpdateCurve { .. }
            | Self::UpdatePrimitive { .. }) => scene.model_edit(op)?,
            Self::SetCrease { .. } | Self::BevelEdges { .. } | Self::SelectStrip {} => {
                unreachable!()
            }
            op @ (Self::InsetFaces { .. }
            | Self::SubdivideEdges {}
            | Self::LoopCut { .. }
            | Self::MergeVertices {}
            | Self::FillHole {}
            | Self::DeleteFaces {}) => scene.reshape(op)?,
            Self::MeshMode { mode } => scene.set_mesh_mode(mode)?,
            Self::SelectElements { ids, extend } => scene.elements_mut()?.select(ids, extend)?,
            Self::ExpandElements { axis } => scene.elements_mut()?.expand(axis)?,
            op @ (Self::MoveElements { .. }
            | Self::ScaleElements { .. }
            | Self::ExtrudeFaces { .. }) => scene.deform(op)?,
            Self::Select { id } | Self::ToggleSelect { id } => {
                ensure!(
                    scene.nodes.iter().any(|n| n.id == id),
                    "unknown object {id}"
                );
                if matches!(self, Self::Select { .. }) {
                    scene.select_one(Some(id));
                } else {
                    scene.toggle_selection(id);
                }
            }
            Self::Align { axis, anchor } => scene.place(Some((axis, anchor)))?,
            Self::Ground {} => scene.place(None)?,
            Self::SnapGrid { step, axis } => scene.snap_grid(step, axis)?,
            Self::SetSnap { step } => scene.set_snap(step)?,
            Self::SetSnapTarget { target } => scene.set_snap_target(target),
            Self::SnapTo {
                target_id,
                mode,
                align_normal,
            } => scene.snap_to(target_id, mode, align_normal)?,
            Self::SetView { view, orthographic } => {
                scene.camera.set_standard_view(view, orthographic);
            }
            Self::Group {} => scene.group_selection()?,
            Self::Ungroup {} => scene.ungroup()?,
            Self::SetParent { parent_id } => {
                scene.reparent(Some(parent_id))?;
                scene.select_one(Some(parent_id));
            }
            Self::ClearParent {} => scene.reparent(None)?,
            Self::Rename { name } => {
                let name = name.trim();
                ensure!(
                    !name.is_empty()
                        && name.chars().count() <= 80
                        && !name.chars().any(char::is_control),
                    "名称需要 1 到 80 个可见字符"
                );
                selected(scene)?.name = name.to_owned();
            }
            Self::SetPivot { pivot } => scene.pivot = pivot,
            Self::Deselect {} => scene.select_one(None),
            Self::SelectAll {} => scene.select_matching(false, |_| true),
            Self::SelectBox {
                from,
                to,
                aspect,
                extend,
            } => {
                ensure!(
                    from.into_iter().chain(to).all(|v| (0.0..=1.0).contains(&v))
                        && finite(aspect)? > 0.0,
                    "invalid selection rectangle"
                );
                let projection = scene.camera.view_proj(aspect);
                scene.select_matching(extend, |node| {
                    let center = node
                        .transform
                        .matrix()
                        .transform_point3(node.mesh.aabb.center());
                    let clip = projection * center.extend(1.0);
                    if clip.w <= 0.0 || clip.z < 0.0 || clip.z > clip.w {
                        return false;
                    }
                    let p = [0.5 + 0.5 * clip.x / clip.w, 0.5 - 0.5 * clip.y / clip.w];
                    (0..2).all(|i| (from[i].min(to[i])..=from[i].max(to[i])).contains(&p[i]))
                });
            }
            Self::Add { kind } => {
                scene.add_primitive(kind);
                if workstation {
                    let transform = &mut selected(scene)?.transform;
                    transform.position = [0.0, 0.92, -0.34];
                    transform.scale = [0.42; 3];
                }
            }
            op @ (Self::AddModifier { .. }
            | Self::UpdateModifier { .. }
            | Self::SetModifierEnabled { .. }
            | Self::MoveModifier { .. }
            | Self::RemoveModifier { .. }
            | Self::ApplyModifiers {}) => {
                selected(scene)?.change_stack(op)?;
                scene.bump_revision();
            }
            Self::Duplicate {} => {
                ensure!(
                    scene.nodes.len() + scene.selected_subtrees().len() <= 100_000,
                    "too many objects"
                );
                scene
                    .duplicate_selected()
                    .context("no selected object to duplicate")?;
            }
            Self::Delete {} => ensure!(scene.delete_selected(), "no selected object to delete"),
            Self::SetVisible { id, visible } => {
                let node = scene
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == id)
                    .with_context(|| format!("unknown object {id}"))?;
                if node.visible != visible {
                    node.visible = visible;
                    scene.bump_revision();
                }
            }
            Self::Translate { .. }
            | Self::Rotate { .. }
            | Self::Scale { .. }
            | Self::ScaleAxis { .. }
            | Self::SetAxis { .. }
            | Self::ResetTransform {} => {
                let changes = scene.transform_selection(&self)?;
                for n in &mut scene.nodes {
                    if let Some(t) = changes.get(&n.id) {
                        n.transform = *t;
                    }
                }
            }
            Self::SetColor { .. }
            | Self::SetMetallic { .. }
            | Self::SetRoughness { .. }
            | Self::SetTexture { .. } => {
                selected(scene)?;
                let targets = scene.selected_subtrees();
                for n in &mut scene.nodes {
                    if !targets.contains(&n.id) {
                        continue;
                    }
                    match self {
                        Self::SetColor { rgba } => {
                            ensure!(
                                rgba.iter().all(|x| (0.0..=1.0).contains(x)),
                                "rgba must be in 0..=1"
                            );
                            n.material.base_color = rgba;
                        }
                        Self::SetMetallic { value } => {
                            n.material.metallic = finite(value)?.clamp(0.0, 1.0)
                        }
                        Self::SetRoughness { value } => {
                            n.material.roughness = finite(value)?.clamp(0.06, 1.0)
                        }
                        Self::SetTexture { texture } => n.material.tex = texture,
                        _ => unreachable!(),
                    }
                }
            }
            Self::UpdateMaterial {
                uv_scale,
                uv_offset,
                uv_rotation_deg,
                transmission,
                ior,
                anisotropy,
                anisotropy_rotation_deg,
                sheen,
                sheen_tint,
            } => {
                selected(scene)?;
                if let Some(s) = uv_scale {
                    ensure!(finite(s)? >= 0.01 && s <= 1000.0, "uv_scale 需在 0.01–1000 之间");
                }
                if let Some(off) = uv_offset {
                    ensure!(off.into_iter().all(|x| x.is_finite() && x.abs() <= 1000.0), "uv_offset 无效");
                }
                if let Some(r) = uv_rotation_deg {
                    finite(r)?;
                }
                if let Some(t) = transmission {
                    ensure!((0.0..=1.0).contains(&finite(t)?), "transmission 需在 0..=1");
                }
                if let Some(n_ior) = ior {
                    ensure!((1.0..=2.5).contains(&finite(n_ior)?), "ior 需在 1.0..=2.5");
                }
                if let Some(a) = anisotropy {
                    ensure!((-1.0..=1.0).contains(&finite(a)?), "anisotropy 需在 -1..=1");
                }
                if let Some(ar) = anisotropy_rotation_deg {
                    finite(ar)?;
                }
                if let Some(sh) = sheen {
                    ensure!((0.0..=1.0).contains(&finite(sh)?), "sheen 需在 0..=1");
                }
                if let Some(st) = sheen_tint {
                    ensure!(st.into_iter().all(|x| (0.0..=1.0).contains(&x)), "sheen_tint 需在 0..=1");
                }
                let targets = scene.selected_subtrees();
                for n in &mut scene.nodes {
                    if !targets.contains(&n.id) {
                        continue;
                    }
                    if let Some(s) = uv_scale {
                        n.material.uv_scale = s;
                    }
                    if let Some(off) = uv_offset {
                        n.material.uv_offset = off;
                    }
                    if let Some(r) = uv_rotation_deg {
                        n.material.uv_rotation_deg = r.rem_euclid(360.0);
                    }
                    if let Some(t) = transmission {
                        n.material.transmission = t;
                    }
                    if let Some(n_ior) = ior {
                        n.material.ior = n_ior;
                    }
                    if let Some(a) = anisotropy {
                        n.material.anisotropy = a;
                    }
                    if let Some(ar) = anisotropy_rotation_deg {
                        n.material.anisotropy_rotation_deg = ar.rem_euclid(360.0);
                    }
                    if let Some(sh) = sheen {
                        n.material.sheen = sh;
                    }
                    if let Some(st) = sheen_tint {
                        n.material.sheen_tint = st;
                    }
                }
            }
            Self::UnwrapUv { mode, scale } => {
                let node = selected(scene)?;
                crate::uv::unwrap_node(node, mode, scale)?;
                scene.bump_revision();
            }
            Self::SaveSharedMaterial { name } => {
                let name = name.trim();
                ensure!(
                    !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
                    "材质名称需要 1 到 64 个可见字符"
                );
                let mat = {
                    let node = selected(scene)?;
                    ensure!(!node.is_group, "请选择具体网格保存共享材质");
                    node.material_slot = Some(name.to_owned());
                    node.material
                };
                scene.shared_materials.insert(name.to_owned(), mat);
            }
            Self::AssignSharedMaterial { name } => {
                let mat = *scene
                    .shared_materials
                    .get(name.trim())
                    .with_context(|| format!("共享材质不存在：{name}"))?;
                selected(scene)?;
                let targets = scene.selected_subtrees();
                let key = name.trim().to_owned();
                for n in &mut scene.nodes {
                    if targets.contains(&n.id) && !n.is_group {
                        n.material = mat;
                        n.material_slot = Some(key.clone());
                    }
                }
            }
            Self::SyncSharedMaterial { name } => {
                let key = name.trim().to_owned();
                let mat = {
                    let node = selected(scene)?;
                    ensure!(!node.is_group, "请选择具体网格同步共享材质");
                    node.material_slot = Some(key.clone());
                    node.material
                };
                scene.shared_materials.insert(key.clone(), mat);
                for n in &mut scene.nodes {
                    if !n.is_group && n.material_slot.as_deref() == Some(key.as_str()) {
                        n.material = mat;
                    }
                }
            }
            Self::SetCameraLens {
                focal_length_mm,
                focus_distance,
                f_stop,
            } => {
                if let Some(mm) = focal_length_mm {
                    ensure!((12.0..=200.0).contains(&finite(mm)?), "焦距需在 12–200 mm");
                    scene.camera.set_focal_length_mm(mm);
                }
                if let Some(dist) = focus_distance {
                    ensure!((0.05..=200.0).contains(&finite(dist)?), "对焦距离需在 0.05–200 m");
                    scene.camera.focus_distance = dist;
                }
                if let Some(f) = f_stop {
                    let f = finite(f)?;
                    ensure!(f == 0.0 || (1.4..=22.0).contains(&f), "光圈 f 值需为 0（关闭）或 1.4–22");
                    scene.camera.f_stop = f;
                }
            }
            Self::SetCameraPose {
                target,
                yaw_deg,
                pitch_deg,
                distance,
                orthographic,
            } => {
                if let Some(t) = target {
                    ensure!(t.into_iter().all(|x| x.is_finite() && x.abs() <= 1e5), "相机目标点无效");
                    scene.camera.target = t;
                }
                if let Some(y) = yaw_deg {
                    scene.camera.yaw_deg = finite(y)?;
                }
                if let Some(p) = pitch_deg {
                    scene.camera.pitch_deg = finite(p)?.clamp(-90.0, 90.0);
                }
                if let Some(d) = distance {
                    ensure!((0.15..=200.0).contains(&finite(d)?), "相机距离需在 0.15–200 m");
                    scene.camera.distance = d;
                }
                if let Some(o) = orthographic {
                    scene.camera.orthographic = o;
                }
            }
            Self::SetExposure { ev } => {
                scene.exposure_ev = finite(ev)?.clamp(-6.0, 6.0);
            }
            Self::SetToneMapping { mode } => {
                scene.tone_mapping = mode;
            }
            Self::SetLightingPreset { preset } => {
                scene.apply_lighting_preset(preset);
            }
            Self::SetSunIntensity { value } => {
                scene.lights.first_mut().context("no sun")?.intensity =
                    finite(value)?.clamp(0.0, 5.0);
            }
            Self::SetSunDiameter { value } => {
                scene.sun_diameter_deg = finite(value)?.clamp(0.0, 12.0)
            }
            Self::RotateSun { value } => {
                let dir = &mut scene.lights.first_mut().context("no sun")?.position_or_dir;
                let (s, c) = finite(value)?.to_radians().sin_cos();
                let [x, _, z] = *dir;
                dir[0] = x * c - z * s;
                dir[2] = x * s + z * c;
            }
            Self::SetAmbientIntensity { value } => {
                scene.ambient_intensity = finite(value)?.clamp(0.0, 1.5)
            }
            Self::SetBounce { value } => scene.bounce_strength = finite(value)?.clamp(0.0, 2.0),
            Self::SetReflection { value } => {
                scene.reflection_strength = finite(value)?.clamp(0.0, 1.0)
            }
            Self::RotateEnvironment { value } => {
                scene.environment_yaw = finite(scene.environment_yaw + value)?.rem_euclid(360.0);
            }
            Self::SetRectLight { light } => {
                ensure!(
                    light
                        .position
                        .into_iter()
                        .chain(light.target)
                        .all(|v| v.abs() <= 1e6)
                        && light.color.iter().all(|v| (0.0..=1.0).contains(v))
                        && light.size.iter().all(|v| (0.05..=10.0).contains(v))
                        && (0.0..=50.0).contains(&light.radiance),
                    "invalid rectangular light"
                );
                scene.rect_light = Some(light);
            }
            Self::RemoveRectLight {} => scene.rect_light = None,
            Self::RepairMesh { repair } => {
                let node = selected(scene)?;
                crate::diagnostics::apply_repair(node, repair)?;
                let node_id = node.id;
                let cage = node.model.cage.clone();
                let base = node.base_mesh().clone();
                if let Some(m) = scene.mesh_edit.as_mut()
                    && m.object == node_id
                {
                    let next = if let Some(c) = cage.as_ref() {
                        std::sync::Arc::new(crate::Topology::from_cage(c)?)
                    } else {
                        std::sync::Arc::new(crate::Topology::build(&base)?)
                    };
                    m.remap_to_topology(next, repair.label());
                }
                scene.bump_revision();
            }
            Self::Undo {} | Self::Redo {} => {
                anyhow::bail!("undo and redo must be standalone commands")
            }
        }
        Ok(())
    }
}
