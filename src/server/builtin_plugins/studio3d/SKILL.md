---
name: studio3d
description: Control QuickAgent's Pure-Rust WGPU 3D Modeling Factory (建模工厂 / 3D Studio) for interactive 3D modeling, photo-to-3D scene reconstruction, PBR materials, lighting, camera framing, and GLB/OBJ export.
---

# 建模工厂（`studio3d__*` · Pure-Rust WGPU 3D Studio）

> **工具路由铁律**：
> - 凡是用户要求 **3D 建模、生成三维模型、根据照片重建桌面/房间/物体 3D 模型、搭建三维场景、导出 `.glb`/`.obj` 资产**，或者明确提到 **「建模工厂」「3D 工作台」「3D 建模」** 时，**必须直接使用本插件的 `studio3d__*` 工具**，系统会自动打开并实时同步桌面端的 **「建模工厂」** 实时 WGPU 3D 视口！
> - **不要**把通用 3D 建模任务路由到 2D 设计软件（`design__model3d_*` 仅用于 2D 动态美术书的素描/水彩辅助起稿）。

## 推荐三维建模流程

1. **初始化并打开建模工厂**：
   - 调用 `studio3d__init_scene({ title: "桌面工位重建", preset: "empty", show_grid: true, shading: "rendered" })`（或 `preset: "workstation"` / `"default_cube"`），桌面端会自动切换到 **建模工厂** 视口。
2. **分模块批量搭建 3D 实体（`studio3d__add_objects`）**：
   - 一次调用可传入 `objects` 数组批量添加一整组部件（如桌面、支架、显示器、键盘、鼠标、水杯、台灯、绿植、置物架等），实时在 3D 视口生长；
   - 善用高表现力程序化几何体：
     - `beveled_box`（倒角方体：桌面、显示器边框、笔记本机身、键盘底座、机箱、书本、收纳盒）；
     - `cylinder`（圆柱/圆台：桌腿、支架柱、水杯、笔筒、耳机支架）；
     - `lathe`（旋转体：花盆、马克杯、台灯罩、瓶身）；
     - `tube`（样条管：电源线、台灯鹅颈臂、杯柄、植物茎干）；
     - `sphere` / `cone` / `torus` / `plane` / `leaf` / `chair_back` / `chair_seat` / `custom_mesh`。
   - 善用 PBR 材质与内置程序化 WGSL 纹理：`wood_oak`（原木纹）、`brushed_metal`（拉丝金属）、`office_carpet`（颗粒地毯）、`mesh_fabric`（透气网布）、`terracotta`（红陶土）、`leaf_vein`（植物叶脉）、`frosted_window`（磨砂窗）、`checkerboard`，屏幕/指示灯可设 `emissive` 自发光。
3. **精修与构图打光**：
   - 用 `studio3d__get_scene` 查节点坐标、包围盒与三角面统计；
   - 用 `studio3d__update_objects` 精准微调位置、旋转、缩放、材质或删除多余部件；
   - 用 `studio3d__set_scene` 调整相机（`target`、`yaw_deg`、`pitch_deg`、`distance` 或 `preset`）、着色模式（`rendered`/`material`/`clay`/`wireframe`）与灯光。
4. **导入与导出资产**：
   - 已有外部 `.glb`/`.obj` 模型可用 `studio3d__import_asset` 直接载入场景；
   - 完成后可用 `studio3d__export({ format: "glb", path: "models/desk_scene.glb" })` 或 `format: "obj"` 导出标准三维文件。
