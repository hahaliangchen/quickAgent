# QuickAgent 3D 工作室与轻量游戏引擎底座设计方案（“零插件 80% Blender”路线）

> **接手 AI Blender 建模工厂时，先读 [第二阶段验收与后三轮开发计划](PLAN_AI_BLENDER.md)。** 先完成真实场景验收；下文 M1–M5 是含游戏运行态的早期底座规划，不代表当前开发进度。

本文档规划将 3D 建模能力从 2D Design Studio（PS 工作台）中正式独立，打造 QuickAgent 内置的 **「3D 工作室（Mini-Blender + 轻量 3D 游戏引擎底座）」**。

设计哲学对标我们在 QuickAgent 中构建内置代码编辑器的原则——**“做一个零插件、开箱即用、覆盖日常 80% 高频能力的原生 Blender”**，并让同一套 WGPU 3D 底座向下统一服务于 **3D 建模、场景布光、开源资产拼装、AI 实时协同建景、医疗 3D 扩展** 与 **一键试玩小游戏运行态**。

---

## 一、为什么独立，以及如何定界（80% 必做 vs 20% 刻意不做）

### 1. 现状痛点
- 当前 [office/crates/design-server/src/scene3d](../office/crates/design-server/src/scene3d) 寄生在 2D PS 引擎里，每次改动都只能 CPU 软光栅成静态 2D 栅格图贴入 `.qdesign`，无法提供真正的 **60 FPS 鼠标三维拖拽、射线点选、三轴 Gizmo、实时 PBR 材质与多光源软阴影**。
- 医疗影像 [crates/qa-plugin-medical](../crates/qa-plugin-medical) 已经跑通了 3D 轨道交互与独立工作台壳层，但其核心 `volume3d.rs` 是面向 CT/MRI 体素场的 CPU 光线投射，而建模与小游戏引擎需要 **原生 GPU（WGPU）多边形网格 + UV + PBR 管线**。
- `desktop-iced` 本身运行在 **`iced 0.14` + `wgpu`（Windows DX12 / Linux Vulkan / macOS Metal）** 之上，天然具备零拷贝嵌入原生 GPU 3D 视口的能力。

### 2. 边界定义：核心 80% 必做（高频刚需）

| 能力域 | 目标对标（日常 80% Blender + 轻量引擎） | 优先级 |
| --- | --- | --- |
| **实时 3D 视口** | 60 FPS GPU 渲染；中键/右键 Orbit、Pan、Zoom；透视/正交切换；小键盘 `1/3/7/0` 视图；线框 / 白模 / 材质预览 / 完整光影四模式；无限参考网格与右上角迷你坐标轴 | M1 |
| **对象级编辑（Object Mode）** | 场景树大纲（Outliner 父子层级、分组、显示/锁定）；射线点选/框选；三轴移动/旋转/缩放 Gizmo；Blender 肌肉记忆快捷键（`G/R/S` + `X/Y/Z` 锁轴 + 数值输入 + 网格吸附 + `Shift+D` 复制 + `Ctrl+Z/Y` 撤销重做） | M2 |
| **多边形建模（Edit Mode）** | 点 / 边 / 面三模式（`1/2/3`）；挤出 `E`、内插面 `I`、倒角 `Ctrl+B`、环切 `Ctrl+R`、连点/补面 `F`、合并顶点、法线重算与翻转 | M3 |
| **非破坏修改器栈（Modifiers）** | Mirror（镜像）、Subdivision Surface（Catmull-Clark 细分）、Bevel（倒角）、Solidify（实体化厚度）、Array（线性/环形阵列）、Boolean（交/并/差） | M3 |
| **基础雕刻（Sculpt Lite）** | Draw / Inflate / Smooth / Flatten / Grab / Pinch 实时视口笔刷 + X 对称（复用并升级现有 `sculpt_mesh`） | M3 |
| **UV 与 PBR 材质（Principled 精简版）** | BaseColor（纯色 / 图片贴图 / 程序化纹理：原木纹、颗粒地毯、拉丝金属、砖石、棋盘格）、Metallic、Roughness、Normal Map、Emission、Alpha/磨砂玻璃；自动 Box / Smart UV 投影 | M1~M2 |
| **实时光影（EEVEE 级）** | 平行日光（Sun + PCF 软阴影）、点光源（Point）、聚光灯（Spot）、面光（Area）；天空盒/室内环境光（IBL）+ SSAO 环境光遮蔽 + ACES 色调映射 + Bloom | M1~M2 |
| **开放资产与格式互通** | 原生导入导出 **glTF 2.0 / GLB**（网格 + UV + PBR 材质 + 贴图 + 层级 + 动画）、**Wavefront OBJ + MTL**、**STL**；拖拽即导入 Poly Haven / Kenney / Sketchfab CC0 开源资产 | M1 |
| **关键帧动画（Timeline）** | 位置 / 旋转 / 缩放关键帧、线性与贝塞尔缓动曲线、时间轴播放与循环预览 | M4 |
| **一体化游戏运行态（Play Mode）** | 同一场景一键点 **「▶ 试玩」**：挂接 `Collider`（Box/Sphere/Capsule/Mesh）、`RigidBody`、`PlayerController`（第一/第三人称 WASD + 鼠标视角 + 手柄）、`Trigger` 触发器与轻量事件脚本；点 **「■ 停止」** 完整回滚到编辑态 | M5 |
| **AI 原生协作（`studio3d__*`）** | 全套建模/修改器/材质/灯光/资产导入/镜头操作暴露给 QuickAgent AI；AI 照参考图搭建场景并视觉自检，用户在旁边直接鼠标旋转微调，人机共享同一份场景树 | M1~M2 |

### 3. 刻意不做的重度 20%（保持轻快与零包袱）
- 离线物理路径追踪（Cycles CPU/GPU Ray Tracing）
- 重型流体、烟雾、布料、毛发、刚体破碎物理仿真
- 节点式视频剪辑（VSE）、合成器（Compositor）、复杂几何节点编程图
- Grease Pencil 2D 帧动画（2D 绘画由已有 Design Studio 负责）

---

## 二、统一 3D 底座架构

```mermaid
flowchart TD
    subgraph UI["desktop-iced 表现层（单文件 < 2000 行）"]
        S3D["3D 工作室\noffice/studio3d/\n视口 · 大纲树 · Gizmo · 材质/灯光 · 时间轴"]
        DES["2D Design Studio\n(PS / 素描 / 水彩转绘)"]
        MED["医疗影像工作台\noffice/medical/\n(CT/MRI 体渲染 + 未来网格叠加)"]
    end

    subgraph HOST["插件与运行时服务层"]
        P3D["crates/qa-plugin-3d\n场景会话 · Undo/Redo · 游戏运行态\nAI 工具集 studio3d__*"]
        PDES["crates/qa-plugin-design\n2D 图层/笔刷/滤镜"]
        PMED["crates/qa-plugin-medical\nDICOM / MPR / 3D 体渲染"]
    end

    subgraph CORE["共享 3D 核心与渲染底座（纯 Rust · 跨三端）"]
        REN["crates/qa-3d-renderer\nWGPU 原生 PBR 管线（DX12/Vulkan/Metal）\n阴影 · SSAO · IBL · Gizmo\n+ Headless 离屏渲染"]
        GEO["crates/qa-3d-core\n场景图 · 半边/多边形编辑内核\n非破坏修改器 · UV · 程序化纹理\nglTF/GLB & OBJ/MTL · BVH 射线拾取\n轻量物理碰撞 & 关键帧动画"]
    end

    S3D --> P3D
    S3D --> REN
    DES --> PDES
    MED --> PMED
    P3D --> GEO
    P3D --> REN
    PDES --> GEO
    PMED -.->|"共享相机/交互协议\n未来体素+网格混合"| GEO
```

### 关键模块职责划分

1. **`crates/qa-3d-core`**（零 UI、零 GPU 依赖，可独立单测与离线批处理）
   - **数学与场景图**：基于 `glam`（SIMD 加速），树状节点结构 `SceneNode { id, name, parent, transform, mesh_ref, modifiers, material_id, light, camera, game_components, visible, locked }`。
   - **可编辑网格内核**：在现有 [scene3d/mesh.rs](../office/crates/design-server/src/scene3d/mesh.rs) 和 [scene3d/ops.rs](../office/crates/design-server/src/scene3d/ops.rs) 基础上升级为支持 **UV、切线空间（Tangent）、多边形 Ngon/Quad、点/边/面拓扑索引** 的编辑数据结构，完整保留并增强 `lathe / extrude / bevel / subdivide / sculpt / mirror / boolean`。
   - **程序化纹理生成器**：内置跨平台 CPU/GPU 通用程序化材质（原木年轮与木纹、颗粒织物地毯、细粒陶土、叶脉、磨砂噪声、拉丝金属），让 AI 即使不依赖外部贴图也能一键出写实质感。
   - **开放资产 I/O**：集成 `gltf`（读写 `.glb/.gltf`）与增强版 `.obj/.mtl`（含 UV 与贴图路径解析）、`.stl`；项目文件采用 `.qscene.json` + 外部相对路径资产（POSIX `/` 归一化，跨 Windows/Linux/macOS 无缝迁移）。
   - **空间查询与轻量游戏核**：BVH 加速射线拾取（点击/框选物体与点边面）、AABB/胶囊/球体碰撞检测、角色控制器与关键帧动画求值器。

2. **`crates/qa-3d-renderer`**（WGPU 原生 PBR 渲染器）
   - **无缝嵌入 `desktop-iced`**：通过 `iced::widget::shader`（`wgpu` 原生渲染通道）直接绘制到主窗口视口纹理，**零 CPU 像素回读、零条带拆分**，100 万三角面以内保持 60 FPS 丝滑拖拽。
   - **渲染管线 Passes**：
     1. **Shadow Pass**：主平行光（Sun）+ 聚光灯深度阴影贴图，支持 PCF 软阴影过滤（还原窗外日光斜影）。
     2. **Main PBR Pass**：Cook-Torrance Metallic-Roughness BRDF（支持 BaseColor / MetallicRoughness / Normal / Emissive 贴图与透明/磨砂玻璃半透明排序）+ 多光源 Uniform Buffer（最多 16 盏动态光）+ 天空/室内渐变 IBL 环境光。
     3. **Post Pass**：SSAO 接触阴影（让桌脚、椅轮、花盆、杯子牢牢“落地”不飘）+ ACES Filmic 色调映射 + 轻度 Bloom。
     4. **Overlay Pass**：无限抗锯齿参考网格、物体选中橙色轮廓（Outline）、Edit Mode 点/边/面高亮、三轴交互 Gizmo（X红/Y绿/Z蓝）、灯光/相机线框图标。
   - **Headless 离屏支持**：同一 `wgpu` 管线可创建离屏 `Texture` 导出 PNG（无 GPU 环境自动回退 `wgpu` 软件适配器 / CPU 渲染器），确保 `--headless` 自动化回归与 AI 视觉自检 **绝不弹出真实桌面窗口**。

3. **`crates/qa-plugin-3d`**（状态、撤销栈与 AI 工具）
   - **命令模式 Undo/Redo**：每次 Transform、Edit Mode 拓扑修改、修改器增删、材质与灯光调整均为可逆命令，支持至少 100 步 `Ctrl+Z` / `Ctrl+Shift+Z`。
   - **AI 工具面（`studio3d__*`）**：
     - `studio3d__project_init / open / save / export`（`.qscene` / `.glb` / `.obj`）
     - `studio3d__node_add / import_asset / duplicate / delete / reparent`
     - `studio3d__transform / modifier_add / mesh_edit / sculpt`
     - `studio3d__material_set / texture_generate / light_set / camera_set / env_set`
     - `studio3d__play_mode`（切换编辑态/试玩态、配置碰撞体与玩家出生点）
     - `studio3d__capture_view`（多机位离屏截图供 AI 视觉自检）

4. **与 2D PS / 医疗影像的共生关系**
   - **2D Design Studio（PS）**：保留并复用 `qa-3d-core` 的程序化几何体做素描/水彩/发光 2D 艺术底稿；同时支持在 3D 工作室一键 **「发送到 PS 精绘」**（导出当前视角带深度/法线/线框分层的 `.qdesign`）。
   - **医疗影像工作台**：复用同一套相机坐标系与视口手势规范；远期可在医疗视图中叠加 `qa-3d-core` 网格（如 3D 标注、假体/手术导板 STL 叠合）。

---

## 三、桌面端 UI 布局设计（Pure-Paper 极简专业风）

严格遵循 `desktop-iced` 模块化规范（拆分 `mod.rs` / `viewport.rs` / `outliner.rs` / `inspector.rs` / `toolbar.rs` / `timeline.rs`，任意 `.rs` 文件 `< 1500` 行）：

- **顶部工具栏（48px）**：
  - 左侧：返回工作台 + 模式切换胶囊 **`对象 | 编辑 | 雕刻`** + 撤销/重做
  - 中间：变换工具 **`选择 (Q) | 移动 (G) | 旋转 (R) | 缩放 (S)`** + 坐标系（世界/局部）+ 吸附开关 + **绿色 `▶ 试玩` 按钮**
  - 右侧：着色模式切换 **`线框 | 白模 | 材质 | 渲染`** + 导入 `.glb/.obj` + 导出
- **左侧栏（240px，可折叠）**：
  - 上半：场景大纲树（Outliner，支持搜索、层级拖拽、眼睛隐藏、锁图标）
  - 下半：快速创建基础体（Cube / Sphere / Cylinder / Cone / Torus / Plane / Light / Camera）与本地开源资产库（`.glb/.obj` 缩略图一键拖入）
- **中央主视口（占最大面积，原生 WGPU）**：
  - 右上角迷你 3D 导航球（点击 `X/-X/Y/-Y/Z/-Z` 一键切标准正交视图）
  - 左上角极简 HUD（当前模式、选中物体名、顶点数/三角面数、FPS）
  - 鼠标交互兼容 Blender 与主流 3D 软件（默认：中键/右键拖动 Orbit、Shift+中键/右键 Pan、滚轮 Zoom、左键点击拾取物体/Gizmo）
- **右侧属性栏（288px，可折叠）**：
  - 页签切换：**`变换 | 修改器 | 材质 | 灯光与环境 | 游戏组件`**
  - 材质球实时预览 + 金属度/粗糙度/颜色/程序化纹理滑杆，拖动即实时反映在视口中
- **底部时间轴（默认折叠，按需展开）**：关键帧轨道、播放/暂停/帧率控制

---

## 四、分期开发里程碑与验收标准

### 阶段 M1：核心底座 + 原生 WGPU PBR 视口 + 基准场景验证（建议先落地）
- **核心交付**：
  - 新建 `crates/qa-3d-core`（迁移 `scene3d/mesh.rs` + 补 UV/程序化木纹·地毯·陶土纹理 + `.glb/.gltf/.obj/.mtl` 导入导出）。
  - 新建 `crates/qa-3d-renderer`（WGPU PBR Metallic-Roughness + 平行光软阴影 + SSAO + 天空/室内环境光 + 无限网格 + Headless 离屏 PNG）。
  - 在 `desktop-iced` 工作台新增独立入口 **「3D 工作室」**，跑通 60 FPS 鼠标自由 Orbit/Pan/Zoom 与四着色模式切换。
- **硬核验收标准**：
  - 用你提供的 **「工位实验室 · 原木日光」** 作为基准验收场景（支持直接导入开源 `.glb/.obj` 椅子/绿植或程序化搭建）：在 Windows / Linux 上打开即达 **60 FPS** 流畅旋转，呈现出清晰的原木纹、颗粒地毯、显示器画面贴图、落地窗斜影与接触阴影，画质追平甚至超越原参考图。
  - `--headless` 离屏截图与 `qa-3d-core` 单测全部通过，不弹窗、不破坏原有 2D Design Studio 测试。

### 阶段 M2：Object Mode 完整交互 + Gizmo + 场景树 + AI 协同建景
- **核心交付**：
  - BVH 射线点选与框选、三轴交互 Gizmo（移动/旋转/缩放）、`G/R/S` + `X/Y/Z` 锁轴 + 数值键入 + 网格吸附。
  - Outliner 场景树父子层级、多光源（Sun/Point/Spot）与 PBR 材质实时编辑器、Undo/Redo 命令栈。
  - 落地 `crates/qa-plugin-3d` 与 `studio3d__*` AI 工具集。
- **验收标准**：
  - 让 QuickAgent 中的 `gpt-6.3-astra` 仅靠参考图和 `studio3d__*` 工具（或自动拉取/导入本地开源 `.glb` 资产），实时在 3D 工作室里搭建完整工位场景；用户可随时鼠标旋转、点选椅子拖移、调台灯亮度并 `Ctrl+Z` 撤销。

### 阶段 M3：Edit Mode 多边形建模 + 非破坏修改器栈 + 实时雕刻
- **核心交付**：
  - 点/边/面三选择模式（`1/2/3`）及高频网格算子：`E` 挤出、`I` 内插面、`Ctrl+B` 倒角、`Ctrl+R` 环切、`F` 补面、合并与法线修正。
  - 非破坏 Modifier Stack（Mirror / Subdiv / Bevel / Solidify / Array / Boolean）支持上下排序与 Apply 烘培。
  - Sculpt Lite 实时视口拖拽雕刻（Draw / Inflate / Smooth / Flatten / Grab / Pinch + 对称）与自动 Box/Smart UV。
- **验收标准**：
  - 在软件内零外部软件从默认立方体出发，通过「环切 + 挤出 + 镜像 + 细分 + 倒角」独立建出一把人体工学椅或建筑小品，并导出标准 `.glb` / `.obj` 在 Blender 中打开法线与 UV 均无异常。

### 阶段 M4：关键帧动画 + 开源资产库 + 与 PS / 医疗互通
- **核心交付**：
  - Timeline 关键帧动画（Transform 通道 + 贝塞尔插值 + 实时播放 + 导出 glTF 动画）。
  - 内置本地开源资产面板（拖放 `.glb/.obj` 家具/道具/材质预设，支持外部目录挂载，类似复古游戏机卡带库设计，绝不把大资产提交进 Git）。
  - 一键「发送到 PS 精绘」（生成分层 `.qdesign`）与「导入医疗 STL/OBJ 网格」。

### 阶段 M5：一体化轻量 3D 游戏引擎运行态（▶ Play Mode）
- **核心交付**：
  - 节点游戏组件：`Collider`（Box / Sphere / Capsule / TriMesh）、`RigidBody`（静态/动态重力）、`PlayerController`（第一/第三人称漫游，复用键盘与手柄输入）、`Trigger`（进入/交互触发开关灯、开门、播动画或切镜头）。
  - 顶栏「▶ 试玩」一键在当前视口直接开玩，「■ 停止」零残留恢复编辑态。
  - 可选扩展：复用 `qa-plugin-nes` 已验证的独立隔离联机模式，支持多台 QuickAgent 桌面端联机漫游同一 3D 场景。

---

## 五、跨平台与工程约束

1. **三端一致（Windows / Linux / macOS）**：全部着色器采用标准 WGSL，不引入任何平台专属图形 API 绑定；文件路径剥离 `\\?\` 且序列化为 POSIX `/`；后台子进程（如有）统一 `CREATE_NO_WINDOW`。
2. **构建与依赖克制**：新增 crate 均采用成熟轻量的纯 Rust 生态（`glam`、`gltf`、复用 `iced` 已携带的 `wgpu` 版本避免重复编译双份 `wgpu`），保持开发期编译速度可控。
3. **代码模块化与测试守护**：`desktop-iced` 下所有新增 `.rs` 文件严格 `< 1500` 行（受 `no_desktop_iced_source_exceeds_2000_lines` 守护）；关键算法（几何拓扑、BVH 射线拾取、Undo/Redo、glTF 往返、碰撞检测）均配纯 Rust 单测，UI 验证统一走 `--headless` 离屏截图。
