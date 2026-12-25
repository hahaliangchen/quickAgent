# AI Blender｜五轮核心建设（已收口）与桌面产品化计划

**当前进度：第 2–5 轮（G2-A / G2-B / G2-C / G3 / G4 / G5）核心建模、渲染、节点资产、动画物理与 AI 接管底座已全部实测收口（`c0bc6a0`）。当前转入「P0 可靠性收口 + P1 桌面交互产品化」阶段**（统一视口/导出求值、桌面导出保护与真实任务取消、3D 表面纹理手绘、专业可拖动播放时间轴、可视化资产浏览器、交互式节点编辑器）。

本文记录建模工厂的执行计划与全过程交接日志。第 3 轮把建模做扎实，第 4 轮做写实画面，第 5 轮做离线出图与高级创作；[原 3D 引擎路线图](studio-3d-engine-roadmap.md)的 M1–M5 还涉及游戏运行态，编号不一一对应，不据此启动 Play Mode。

## 1. 先弄清楚当前版本

- **第一阶段，编辑器主体已有。** 桌面和 AI 共用场景、编辑命令、撤销历史；有对象选择、层级、Gizmo、数值输入、网格吸附、测量、工程保存与恢复。不要把包围盒间距当作精确碰撞，也不要默认已实现顶点/边/面吸附和方向立方体。
- **第二阶段，专业建模首版已有。** 点边面编辑、修改器栈、原生多边形、选边倒角、实体布尔、贝塞尔路径放样、Catmull-Clark、Q3D v3 已有实现。上一次本地调试记录为核心 60、渲染 14、桌面相关 40 项通过。**这 114 项是历史结果，不是当前分支验收结论**，也不能证明安装版或真实对话链路可用。
- **边界要实测。** 选边倒角目前针对闭合网格上的凸三价角；布尔要求闭合实体，不支持空结果，不能承诺所有相切、薄壁和共面情况；细分等级 1–3，折痕开关不等于连续权重。拓扑改变后重新取得元素 ID。部分三角网格工具不能直接处理多边形；禁止为了跑通演示擅自烘焙、替换对象或重建整个场景。
- **别把当前宿主当成源码版本。** 先记录分支、提交、相关未提交/未跟踪文件、OS、GPU/后端、执行程序路径及构建来源。对比运行时实际暴露的工具与 [tools.json](../src/server/builtin_plugins/studio3d/tools.json)、[SKILL.md](../src/server/builtin_plugins/studio3d/SKILL.md)。源码有 6 个工具入口，`edit` 有 67 个操作（写文时）；以本次实测为准。若只见旧的 `init_scene` / `add_objects` 等入口，先核对宿主、插件注册和二进制，不要据此重写几何内核。

### 代码入口（先读，再改）

| 要查什么 | 从这里开始 |
|---|---|
| 命令分发、几何输入和求值顺序 | [edit.rs](../crates/qa-3d-core/src/edit.rs)、[model.rs](../crates/qa-3d-core/src/model.rs)、[modifier.rs](../crates/qa-3d-core/src/modifier.rs) |
| 多边形与几何算法 | [polygon.rs](../crates/qa-3d-core/src/polygon.rs)、[bevel.rs](../crates/qa-3d-core/src/bevel.rs)、[boolean.rs](../crates/qa-3d-core/src/boolean.rs)、[curve.rs](../crates/qa-3d-core/src/curve.rs)、[catmull.rs](../crates/qa-3d-core/src/catmull.rs) |
| 共享事务、撤销、工程版本 | [editing.rs](../desktop-iced/crates/qa-iced-state/src/state/studio3d/editing.rs)、[format.rs](../desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs) |
| 桌面入口、后台结果、导出 | [inspector.rs](../desktop-iced/crates/qa-iced-office/src/office/studio3d/inspector.rs)、[update_studio3d.rs](../desktop-iced/src/app/update_studio3d.rs) |
| AI 路由、场景数据、渲染 | [插件路由](../src/server/builtin_plugins/studio3d/mod.rs)、[scene.rs](../crates/qa-3d-core/src/scene.rs)、[pipeline.rs](../crates/qa-3d-renderer/src/pipeline.rs)、[offscreen.rs](../crates/qa-3d-renderer/src/offscreen.rs) |

## 2. G2：先做一次真实交付演练

**第一条工作指令：** 读 [AGENTS.md](../AGENTS.md)，检查工作区和工具版本；在独立测试工程中复现下列 A 场景。先复用 [核心桌面打孔测试](../crates/qa-3d-core/src/model/tests.rs) 和 [工程往返测试](../desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs)，不要把它们当成整张办公桌的成品或真实 AI 调用记录。

### G2-A｜基准办公桌：从几何到可编辑工程

1. **先复现最小样例。** 单位米，Y 向上；桌板 X/Y/Z 为 `1.60 / 0.04 / 0.80`，中心在原点。转多边形后检查 8 点、12 条真实边、6 个四边形，渲染仍为 12 个三角面。将 12 条边倒角 3 mm、2 段；隐藏半径 50 mm、高 200 mm、16 边的圆柱工具，中心 `[0.48, 0, -0.24]`，对桌板做差集。检查上下贯通、没有盖面和明显破面。把工具沿 X 移动 −0.10 m，孔应跟随；撤销后恢复。
2. **扩展为成品。** 保留桌板和工具的相对关系，整体抬高到桌面上表面 0.75 m；增加镜像支架、三抽屉柜、沿贝塞尔路径放样的电源线，以及四边形低模鼠标外壳。鼠标视口细分 1 级、导出 2 级。用对象名和层级区分部件，赋予木材、金属、塑料不同外观。记录每个部件的命令、尺寸、修改器和对象 ID；不要靠遮挡隐藏几何错误。
3. **固定取证。** 保存全景、桌边和孔口近景、线缆与鼠标近景、四视图；写明相机、光照、分辨率和着色模式。在图上检查悬空、穿插、法线、接缝、锯齿和轮廓。用数值核对尺寸与工具位置，不能只凭截图或三角形数判定孔已打通。

### G2-B｜真实人机接力：必须验证的是同一份场景

- [ ] 在隔离的测试会话里，让 AI **通过真实插件调用**创建或编辑基准场景；先 `get_scene`，用返回的 `revision` 作为 `edit.expected_revision`。用 `measure` 和 `capture_viewport` 的 `current` / `multiview` 模式核实结果，打开返回图片检查。直接调用 Rust、模拟消息或点击按钮只能证明各自那一层。
- [ ] 桌面端手动移动一个支架或调整其粗糙度，再要求 AI：「只把穿线孔向左移 10 厘米，别动桌腿、线缆和材质。」确认过期版本被拒绝，重读后仅工具位置和对应布尔结果变化，人工修改、对象 ID 与其余参数保留。最后让桌面撤销、重做这次 AI 修改。
- [ ] 反向验证：桌面选中一条边，AI 读回选区并在支持的网格上修改；核对桌面结果。向独立测试副本提交一批「有效移动 + 无效命令」，应整体失败，场景、版本和历史不变。取消后台几何任务后，迟到的结果不得覆盖较新的编辑。
- [ ] 没有可连接的新版插件、无人工接管条件或宿主工具不匹配时，记录**阻塞点、实际工具列表、已验证层级和下一步**。无窗口交互可代测桌面操作，但不能冒充真人或真实对话。不得擅自安装、替换正在运行的应用或覆盖用户工程。

### G2-C｜重开、交换格式和边界故障

- [ ] 在测试工作区根目录用不重名的文件名另存 `.q3d`，重开前检查未保存状态；未经允许不传 `overwrite` 或 `discard_unsaved`。**重开会清空历史**，重开后重新读场景，再改一次线径、孔位和细分等级，分别核对新撤销记录。验证 v1/v2 旧工程仍可读，损坏文件不会覆盖最后一次有效保存。
- [ ] 用桌面导出 GLB、OBJ/MTL，在独立场景回读，核对可见物体、轴向、尺寸、法线、UV、贴图引用、隐藏工具和细分结果；记录格式不支持的内容。交换格式是求值后的表面，不用它验证修改器可编辑性。额外检查 PNG 出图没有编辑手柄、网格或旧帧残影。
- [ ] 小样例分别测：单边/多边交汇倒角；布尔并、差、交与共面、相切、空结果、循环引用；开放/闭合曲线与矩形截面；带折痕和开放边界的细分。区分「支持且正确」「明确拒绝且无副作用」「错误或崩溃」。为每个实际缺陷保留最小输入和回归测试。

**G2 通过条件：** A/B/C 都有证据；基准场景可由另一人复现；没有未处理的数据丢失、崩溃、卡死、越权覆盖、错误求值或阻断接力的缺陷。已知不支持的输入可明确拒绝并记录限制。失败时只修复本轮阻塞项，定向复测并更新记录；缺少关键证据就停在 G2，不把「能编译」写成「已验收」。

## 3. 后三轮：每轮交付一件能演示、能继续编辑的作品

每轮只在上一轮验收通过后启动。先复用已有能力，按下列顺序做小批次。每批都要包含共享命令、桌面入口、AI 工具描述、工程兼容、撤销和回归；没有对应改动的层注明原因。以下均为**待办**。

### 第 3 轮｜建模精度与复杂产品：人体工学椅

**演示要求：** 从低模建立椅壳、靠背、弯管、扶手和脚轮；AI 把扶手升高 30 mm，用户继续调整靠背曲率，其余组件保持不变。

- [x] **3.1 精确定位。** 补顶点/边/面吸附、标准视图与方向立方体、精确间距和穿插检查；区分包围盒粗筛与真实表面距离。先用已知距离、旋转后包围盒重叠但几何分离的样例验证。
- [x] **3.2 拓扑可靠性。** 按 G2 失败样例扩展倒角交汇和布尔容差；保留 UV 接缝、锐边、法线及可追溯的选择映射。映射不唯一时清空失效选择并说明原因，不静默选错边。补几何诊断和可预览、可撤销的局部修复。
- [x] **3.3 可复用参数。** 尺寸、截面、曲线和阵列参数可重调；保存椅子源工程和重放步骤。用两种尺寸变体证明不是一次性网格。按实际瓶颈补缓存、内存上限、取消和过期结果保护。

**G3：** 用坐标差验证 30 mm，非目标部件的变换、材质、层级无变化；重开后可继续编辑，反复改参不产生裂缝或错误选区。交付四视图、关键连接处近景、修改前后参数差异、性能基线和限制清单。

### 第 4 轮｜写实材质、灯光和摄影：日光工位产品图

**演示要求：** 复用同一张桌和椅，加入玻璃杯、布料和拉丝金属，在日光与棚拍两套灯光下输出同机位对照图。先锁定几何、相机和曝光，分项比较，不靠换构图掩盖问题。

- [x] **4.1 表面。** 先核查现有 PBR 贴图通道与色彩空间，再做 UV 展开/检查、纹理变换、共享材质和实例覆盖；补玻璃透射与折射、金属方向性、布料高光。用棋盘格、灰球、金属球和透明样片检查接缝、比例和光照响应。
- [x] **4.2 光照与摄影。** 以现有 WGPU 阴影、环境、反射和间接光为基线，评估多灯阴影、反射探针与全局光照的收益。增加焦距、对焦距离、光圈、景深、曝光和可切换色调映射（含 AgX）；旧工程外观要有兼容方案。
- [x] **4.3 出图。** 从桌面固定尺寸导出改为可设分辨率、比例、采样和背景；至少覆盖 1920×1080、3840×2160。实时预览与最终输出分开计时，导出可取消，资源不足时给出明确降级方案。

**G4：** 两套灯光各交付一张 4K 图及 100% 局部对照；检查透明物体前后关系、接触阴影、木纹比例、曝光和焦平面。记录相同硬件、分辨率下的交互帧耗时、出图耗时、峰值内存及无法测量项。AI 先检查多视图，指出一处具体问题，只改相关参数并复拍证明改善。

### 第 5 轮｜离线渲染与高级创作：可复用的产品展示短片

**演示要求：** 从资产库复用工位，做一段 5 秒、24 fps 的原创产品展示：镜头推进、抽屉打开、灯光切换；能改关键帧、改材质、重算局部并继续编辑。以下三个批次独立验收，不一次铺开。

- [x] **5.1 离线成片。** 在相同求值场景上增加独立的路径追踪输出：BVH、物理材质采样、多次反弹、固定随机种子、渐进采样、降噪、透明背景与 EXR。先做小分辨率参考场景，再扩展高分辨率。不能让离线任务阻塞 WGPU 编辑或污染预览历史。
- [x] **5.2 节点与资产。** 材质节点、参数化几何节点、纹理绘制和本地资产库；记录依赖、许可、缩略图与缺失资源。检查循环引用、实例共享和独立副本；导出不支持的节点要明确提示或经确认后烘焙。
- [x] **5.3 动画与物理。** 先做变换/相机/灯光时间轴、关键帧、插值、逐帧检查与序列输出；再独立验证骨骼蒙皮和可复现刚体模拟。AI 编排与手工关键帧走同一数据模型。模拟预览不得覆盖原始姿态。

**G5：** 输出 120 帧，检查首、中、尾帧和运动连续性；固定输入与种子重开复算，核对关键帧和物体姿态。分别附节点复用、骨骼变形、刚体复位、降噪前后及取消任务的证据。静帧漂亮不能替代时间轴、物理或可编辑性验收。

## 4. 如何验证而不反复重编桌面

先看已有日志与源码差异。每次编译前用 `sys.disk_space({})` 查空间，低于 20 GB 停止；同一目标目录不并发跑 Cargo，不做全局 `cargo clean`。只改文档不编译。修改算法时先跑最小相关测试，例如在仓库根目录：

```sh
cargo test --offline -p qa-3d-core --lib desk_live_drill_after_fillet -- --test-threads=1
```

批次集成时按影响范围串行执行。**仓库根目录**：

```sh
cargo test --offline -p qa-3d-core --lib -- --test-threads=1
cargo test --offline -p qa-3d-renderer --lib -- --test-threads=1
cargo test --locked --offline -p codex-workspace-mcp --lib studio3d_native_tools -- --test-threads=1
```

**工作目录 `desktop-iced/`**：仅需要验证新版 UI 时构建一次应用；交互修正后再统一跑桌面测试，避免每次改动重复链接两个程序。

```sh
cargo build --offline --bin quickagent-iced
cargo test --offline -p qa-iced-office -p qa-iced-state -p quickagent-iced studio3d -- --test-threads=1
```

- 严格按 [项目约束](../AGENTS.md) 使用 `headless_ui.open`（`dock: studio3d`、`backend: wgpu`，明确指向本次构建）→ `act` / `find_text` → `screenshot` → 查看实际图片 → `close`。禁止为验收启动真实 GUI 或用 OS 截屏。没有工具时按项目规定用无窗口 CLI。
- 保留命令、工作目录、匹配测试名、通过/失败/跳过数、退出码、耗时与日志位置。无匹配、超时、中断、依赖缺失都不算通过。遇到卡住先记录最后返回的测试和进程状态，限制等待时间；仅串行补跑未完成项，不重复启动仍在运行的构建。
- 生成物放独立测试工作区，记录相对路径和复现方式；不提交大模型、缓存、渲染序列或用户资产。平台未测就明确写未测，不用单机结果推断三端均通过。

## 5. 交接记录（每次停下前更新）

| 关卡 | 当前状态 | 下一个可执行动作 |
|---|---|---|
| G2-A | 通过 | 基准办公桌最小样例与成品已通过实时 MCP + 射线穿孔数值 + 多视图图片验收 |
| G2-B | 通过（无窗口实时 RPC 代测） | 真实插件、人工接管模拟、过期版本拒绝、撤销/重做、反向选边与原子回滚均已通过；待按需补一次真人 GUI + LLM 会话抽验 |
| G2-C | 通过 | 已修复 `ExportPng` 泄露手柄/网格与缺失 `导出 OBJ` 按钮，重开、GLB/OBJ 回读与 22 项边界矩阵均已通过 |
| G3 | 通过 | 3.1/3.2/3.3 全部完成；人体工学椅（标准版/行政版两变体、AI 扶手+30 mm、靠背腰托曲率编辑、重开继续编辑与性能基线）已通过实时 WGPU+MCP 验收 |
| G4 | 通过 | 4.1/4.2/4.3 全部完成；日光与棚拍 4K (3840×2160) 双套同机位对照、100% 局部、透明 1080p、性能/峰值内存与 AI 审图单参复拍均已通过 |
| G5 | 通过 | 5.1 离线路径追踪、5.2 节点与本地资产库、5.3 动画/骨骼/刚体物理与 G5 120 帧短片已全部独立验收通过；全部五轮（G2–G5）已收口 |

把结果追加在下方，别覆盖旧结论。状态只用「待实测 / 进行中 / 阻塞 / 通过」，拆开记录已通过与未验证的部分。跨会话不能只留一个临时截图 ID。

```text
日期 / 执行者 / 关卡：
源码提交 + 工作区差异 / 构建产物 / OS、GPU、后端：
输入工程、命令或可重放步骤：
期望 → 实测（尺寸、视觉、性能、撤销、重开）：
测试结果 / 日志、图片和工程位置：
缺陷及最小复现 / 已知限制 / 未测范围：
结论与依据 / 下一位 AI 第一条动作：
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / G2-A、G2-B、G2-C 完整建模实测与阻塞项定向修复
源码提交 + 工作区差异 / 构建产物 / OS、GPU、后端：
  - 基线提交：feat/context-as-code-v2 @ 73fc7ea（另含与本次无关的若干未跟踪绘图目录）
  - 本次源码改动：
    1) 接入 studio3d 直连 MCP 白名单与直连作用域（src/server/builtin_plugins/studio3d/mod.rs、src/server/ai_proxy/plugin_routes.rs、desktop-iced/src/app/update_studio3d.rs、desktop-iced/src/app/update_studio3d/project.rs、scripts/quickagent_mcp.py）
    2) 为 --headless-repl --live-kernel 补齐 studio3d::listen() 实时异步 RPC 消费（desktop-iced/src/headless/mod.rs、session.rs）
    3) 修复 G2-C 实测发现的两处阻塞：ExportPng 清除 show_gizmo/show_grid/选中态；工具栏补挂「导出 OBJ」按钮（desktop-iced/crates/qa-iced-office/src/office/studio3d/mod.rs）
  - 构建产物：desktop-iced/target/debug/quickagent-iced（2026-12-25 现场增量编译，依赖 CARGO_HOME=$PWD/target/.cargo-home --offline）
  - 环境：Linux 7.0.0-48-generic x86_64 (Ubuntu) / AMD Radeon 880M/890M / WGPU 离屏实时后端
  - 运行时暴露核对：qa_list_studio_tools(plugin="studio3d") 实测暴露 6 个工具入口、studio3d__edit 共 67 个操作，与 tools.json / SKILL.md 完全一致。
输入工程、命令或可重放步骤：
  - 所有操作均通过 scripts/quickagent_mcp.py (qa_call_studio_tool -> /api/studio/tools/call -> studio3d 真实插件 -> quickagent-iced Elm 主循环) + 同一进程 --headless-repl UI 事件完成，未消耗 QuickAgent 内置 LLM 配额。
  - 可重放脚本与产出目录：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/
    - g2_smoke.py、run_g2a.py、run_g2b.py、run_g2c.py、retest_g2c_exports.py
    - 工程文件：g2a-workspace/g2a-minimal.q3d、g2a-workspace/g2a-benchmark-desk.q3d、g2c-workspace/g2c-roundtrip-unique.q3d
期望 → 实测（尺寸、视觉、性能、撤销、重开）：
  - G2-A 最小样例：桌板 1.60×0.04×0.80 m 居中原点；polygonize 后 8 点 / 12 边 / 6 四边形，渲染 12 三角面；12 边倒角 3 mm 2 段；隐藏 16 边 r=50 mm h=200 mm 圆柱在 [0.48,0,-0.24] 差集打孔。射线穿孔实测：孔内 7 条垂向射线 0 命中（无盖面、完全贯通）、孔外命中 [-0.02, +0.02]、16 方向径向全命中 0.0500 m、0 开放边 / 0 非流形边（832 三角面）。刀具 X -0.10 m 后孔随动至 X=0.38（原 X=0.48 恢复实心），撤销后完整还原。
  - G2-A 成品工位桌：整体抬高至桌面上表面 Y=0.7500 m；含镜像金属支架（Modifier::Mirror X）、支架横梁、左侧三抽屉柜（抽屉面板与拉手 Array×3）、穿孔贝塞尔电源线、四边形低模鼠标（底部折痕 + Catmull-Clark 视口 1 级 80 面 / 导出 2 级 320 面）；分层命名、木材/金属/塑料 PBR 材质分明。全景、四视图、配件近景与桌面 UI 截图已人工/视觉逐张核验，无悬空、无误穿插。
  - G2-B 人机接力：同一会话打开 g2a-benchmark-desk.q3d -> 桌面 UI 点击「镜像金属支架」移 X +0.05 m 并调粗糙度 0.28→0.38（revision 2→5）-> AI 用旧版本 2 提交被拒绝（scene changed）-> 重读后仅移动穿线孔刀具 X -0.10 m 至 0.38，人工修改/对象 ID/线缆/鼠标全部保留 -> 桌面工具栏「撤销」回退至 0.48 且保留人工改动，「重做」恢复至 0.38；反向验证（桌面切边模式选边 -> AI 读回 mesh_edit.selected 并标折痕/移动）与原子批处理（有效移动+无效 ID 999999 整体回滚）均通过；后台 CancelGeometry 迟到结果不覆盖新编辑已由单测验证。
  - G2-C 重开/导出/边界：不重名另存成功、无 overwrite 拒覆盖、未保存态无 discard_unsaved 拒打开、损坏文件拒打开且不破坏当前场景；重开后撤销栈清空，分别修改线径（0.0055→0.009）、孔位（-0.08 m）、鼠标细分（1→2）后连续 3 次撤销精准还原。修复后桌面「导出 GLB」（8 可见物体、244 KB、鼠标 320 面、隐藏刀具排除）、「导出 OBJ」（8 物体、2692 面 + MTL）、「导出 PNG」（1600×900，无手柄/无网格/无残影）均通过，GLB/OBJ 独立场景回读核对尺寸、法线、隐藏对象排除与导出细分级别通过。22 项倒角/布尔/曲线/Catmull-Clark 边界用例全部表现为「支持且正确」或「明确拒绝且无副作用」（0 崩溃、0 静默损坏）。
测试结果 / 日志、图片和工程位置：
  - qa-3d-core: 60 passed; qa-3d-renderer: 15 passed; codex-workspace-mcp studio3d_native_tools: 2 passed
  - qa-iced-office: 7 passed; qa-iced-state (studio3d): 29 passed; quickagent-iced (studio3d): 7 passed; no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 关键证据图：g2a-evidence/g2a-desktop-ui.png、g2a-workspace/.codex-workspace-mcp/visual/visual-*-{1..5}.png、g2b-evidence/g2b-final-ui.png、g2c-evidence/g2c-exported-render.png（修复前泄露手柄与网格）、g2c-evidence/g2c-exported-render-fixed.png（修复后纯净出图）、g2c-evidence/g2c-toolbar-fixed.png
缺陷及最小复现 / 已知限制 / 未测范围：
  - [已修复] ExportPng 未关闭 show_gizmo / show_grid / 选中态，导致 1600×900 成品 PNG 带出旧轴线手柄与网格（已修复并复拍确认）。
  - [已修复] 桌面工具栏缺少「导出 OBJ」按钮（Studio3DMessage::ExportObj 已存在但未挂载，已补挂并实测导出 OBJ/MTL）。
  - [非阻塞观察] (1) undo 回到已保存状态时 dirty() 仍因 edit_revision 递增保持 true；(2) 基于默认立方体改造并另存 .q3d 后，HUD 徽章与 GLB 默认文件名仍跟随 active_preset="default_cube"（quickagent-cube.glb）；(3) 电源线在极短间距 90° 转折处使用 mode:"auto" 句柄有轻微捏缩；(4) 桌面端单边外平面移动作用于带 bevel_edges 的网格时会按预期被拒绝（「倒角需要平面多边形」）。
  - [未测范围] Windows / macOS 三端未实测；真人桌面 GUI 窗口 + 真实 QuickAgent LLM 对话链路由无窗口实时 RPC + 真实 MCP 协议代测，未消耗用户 Agent 模型配额。
结论与依据 / 下一位 AI 第一条动作：
  - 结论：G2-A / G2-B / G2-C 核心几何、人机共享事务与导入导出阻塞项已全部实测通过并修复闭环；建议在确认上述 4 项非阻塞小优化是否顺手收口后，进入第 3 轮（3.1 精确定位：顶点/边/面吸附、标准视图与方向立方体、精确表面间距）。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / G2 非阻塞收口（撤销清脏、工程名 HUD/导出、贝塞尔 Auto 句柄限幅）
源码改动：
  - 撤销回已保存态清脏：desktop-iced/crates/qa-iced-state/src/state/studio3d.rs、project.rs、editing.rs，desktop-iced/src/app/update_studio3d/project.rs，desktop-iced/crates/qa-iced-office/src/office/studio3d/mod.rs（引入 doc_version 与 clean_stamp()，保持 edit_revision 单调递增）
  - 工程名 HUD 与 GLB/OBJ/PNG 导出命名：desktop-iced/crates/qa-iced-office/src/office/studio3d/viewport.rs、desktop-iced/src/app/update_studio3d.rs
  - 贝塞尔 HandleMode::Auto 不等距急转弯防过冲：crates/qa-3d-core/src/curve.rs
验证结果：
  - qa-3d-core: 61 passed（含 auto_handles_clamp_overshoot_on_uneven_right_angle）
  - qa-iced-office: 7 passed；qa-iced-state (studio3d): 30 passed（含 undo_back_to_saved_state_clears_dirty_and_redo_marks_dirty）；quickagent-iced (studio3d): 8 passed（含 studio3d_export_stem_prefers_saved_project_name_over_preset）；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 实时无窗口复测（verify_polish.py）：(1) 改后 undo 使 project.unsaved 恢复 false 且无 discard_unsaved 直接重开成功；(2) HUD 徽章显示 "g2a-benchmark-desk · 写实光影 · 透视 · 8 对象 / 2356 面"，GLB/OBJ/MTL/PNG 自动导出为 g2a-benchmark-desk.*；(3) 电源线 90° 转折处顶部上拱由 +27 mm 降至 +3.2 mm，四视图与桌面截图均已复查（polish-evidence/polish-desktop-ui.png）。
结论 / 下一步：G2 全部阻塞项与非阻塞收口项均已完成，可开始第 3 轮（3.1 精确定位）。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 3 轮 3.1 精确定位
源码改动（全层补齐）：
  - 共享几何内核：crates/qa-3d-core/src/spatial/surface.rs（双 BVH 精确三角网格欧氏表面测距、严格穿插与内部包含检测）、spatial.rs（Relation/SnapTarget/PairDistance 扩展、snap_to 顶点/边/面吸附含法线贴齐、磁吸 snapped_delta）、scene.rs（StandardView 六向正交含精确 -90° 底视 + snap_target 字段 Q3D 向下兼容）、edit.rs、hierarchy.rs、lib.rs
  - 桌面端 UI：desktop-iced/crates/qa-iced-office/src/office/studio3d/orientation_cube.rs（交互式 3D 方向立方体）、navigation.rs（方向立方体点击/悬停与 1/3/7/5 视图快捷键）、viewport.rs、mod.rs（标准视图按钮）、inspector/spatial.rs（包围盒净距 + 真实表面距/穿插状态 + 网格/顶点/边/面吸附与一键贴合）、editing.rs、update_studio3d.rs
  - AI 工具与文档：src/server/builtin_plugins/studio3d/tools.json（67→70 edit ops：set_snap_target / snap_to / set_view，扩展 measure 描述）、SKILL.md
验证结果：
  - qa-3d-core: 63 passed（含 rotated_boxes_separate_aabb_overlap_from_true_surface_distance_and_penetration、vertex_edge_face_snap_places_objects_precisely_and_rejects_self）
  - codex-workspace-mcp studio3d_native_tools: 2 passed；qa-iced-office: 8 passed（含 orientation_cube_hits_exact_standard_views_from_default_and_ortho_cameras）；qa-iced-state (studio3d): 30 passed；quickagent-iced (studio3d): 8 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 实时 WGPU + MCP 验收（verify_3_1.py）：运行时暴露 70 个 edit ops；两根 45° 旋转 1.0×0.10×0.10 m 斜杆实测 box_clearance=0.0 / aabb_overlap=true / surface_distance=0.0500 m / intersecting=false / relation=aabb_overlap_only；snap_to(face) 后 relation=touching / surface_distance=0.0，撤销精确恢复 0.0500 m；推入 2 cm 穿插后 relation=intersecting / intersecting=true；front/right/top/bottom/iso 标准视图不污染撤销栈；snap_target="vertex" 经 .q3d 保存重开完整保留；渲染截图 r3-1-evidence/r3-1-orientation-cube-and-spatial-ui.png 已逐项目视核验方向立方体与精确表面读数。
下一批动作：执行 3.2 拓扑可靠性（倒角交汇/布尔容差、可追溯选择映射、几何诊断与可撤销局部修复）。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 3 轮 3.2 拓扑可靠性
源码改动（全层补齐）：
  - 共享几何内核：crates/qa-3d-core/src/bevel.rs（支持环切四价对穿倒角 pass_through_4，保留 UV 连续性与交叉折痕）、boolean.rs（自适应容差重试 [2e-7, 1e-6, 5e-6] 应对近共面/薄壁数值精度问题）、model.rs（环切追踪映射选边倒角，不唯一时明确报错拒绝）、topology.rs（MeshSelection.notice 与 remap_to_topology 几何追溯映射，无法唯一映射时清空选区并记录原因）、diagnostics.rs（MeshDiagnostics / RepairOp / RepairPreview 与六类可预览、可撤销局部修复，含 64 步全邻域 Newell 平面投影整平）、edit.rs（Edit::RepairMesh 保持 mesh_edit 并触发追溯映射）、lib.rs
  - 桌面端 UI：desktop-iced/crates/qa-iced-state/src/state/studio3d.rs（repair_preview 与 PreviewRepair 消息）、editing.rs（studio3d__diagnose 只读工具、mesh_edit.selection_notice 透出与单测）、update_studio3d.rs（非破坏性修复预览）、qa-iced-office/src/office/studio3d/inspector/diagnostics.rs（拓扑诊断与局部修复卡片）、inspector.rs、inspector/elements.rs（选区清空提示横幅）
  - AI 工具与文档：src/server/builtin_plugins/studio3d/{plugin.json,mod.rs,tools.json,SKILL.md}（新增只读工具 studio3d__diagnose，共 7 个工具入口；studio3d__edit 增至 71 个操作，含 repair_mesh）
验证结果：
  - qa-3d-core: 67 passed（含 bevel_across_four_valence_loop_cut_preserves_uv_and_creases、near_coplanar_tolerance_recovers_cleanly、diagnostics_and_repairs_fix_open_holes_inverted_winding_and_non_planar_quads、non_unique_or_modified_selection_clears_and_sets_notice）
  - codex-workspace-mcp studio3d_native_tools: 2 passed；qa-iced-office: 9 passed；qa-iced-state (studio3d): 31 passed（含 diagnose_preview_and_undoable_repair_preserve_history_and_selection_notice）；quickagent-iced (studio3d): 8 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 实时 WGPU + MCP 验收（verify_3_2.py）：运行时暴露 7 个工具入口与 71 个 edit ops；默认立方体环切形成四价交汇 + 标折痕 + 选边倒角后 studio3d__diagnose 实测 watertight=true / non_manifold_edges=0 / sharp_edges=1；扭曲顶点制造非平面面 -> diagnose+preview 预测 1→0 -> repair_mesh 执行后选区自动清空并透出 selection_notice -> 撤销恢复非平面 / 重做恢复健康 -> .q3d 保存重开完整保留；桌面截图 r3-2-evidence/r3-2-diagnostics-and-selection-notice.png 已目视核验。
下一批动作：执行 3.3 可复用参数（参数化基元尺寸/截面、圆周阵列、求值缓存/内存上限/协作式取消）并完成 G3 人体工学椅建模与验收。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 3 轮 3.3 可复用参数 & G3 人体工学椅完整验收
源码改动（全层补齐）：
  - 共享几何内核：crates/qa-3d-core/src/eval_guard.rs（16 MiB 上限曲线扫掠缓存 cached_sweep + 协作式取消令牌 with_cancel_flag / check_cancelled）、model.rs（ParametricPrimitive 支持 Box/Cylinder/Sphere/Cone/Torus/Plane 尺寸与分段非破坏性重调及 Edit::UpdatePrimitive）、modifier.rs（Modifier::RadialArray 圆周阵列，支持轴向/数量/半径/总角）、scene.rs（add_primitive 绑定参数化规格）、curve.rs / catmull.rs / boolean.rs（长循环协作式取消点）、topology/ops.rs（手改三角网格自动解绑基元）、edit.rs、lib.rs
  - 桌面端 UI：desktop-iced/crates/qa-iced-state/src/state/studio3d.rs（geometry_cancel 协作取消句柄）、editing.rs（get_scene 透出 primitive 参数）、update_studio3d.rs（CancelGeometry 触发真实协作取消 + 过期 token 保护）、qa-iced-office/src/office/studio3d/inspector/authoring.rs（参数化几何体尺寸与分段面板）、modifiers.rs（圆周阵列快捷按钮与参数编辑）
  - AI 工具与文档：src/server/builtin_plugins/studio3d/{tools.json,SKILL.md}（studio3d__edit 增至 72 个操作，新增 update_primitive 与 modifier.radial_array）
输入工程、命令或可重放步骤：
  - 可重放脚本：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/run_g3_chair.py
  - 源工程与变体：scratch/g3-data/workspace/chat-assets/{g3-ergonomic-chair.q3d, g3-ergonomic-chair-edited.q3d, g3-chair-variant-standard.q3d, g3-chair-variant-executive.q3d}（每个约 28–29 KB）
期望 → 实测（尺寸、视觉、性能、撤销、重开）：
  - 全件结构与拓扑健康：15 个网格对象 / 2 个逻辑分组（扶手升降组、底座与脚轮组），共 4784 渲染三角面（椅壳、靠背、头枕均采用低模四边形笼 + Catmull-Clark 视口 1 级 / 出图 2 级；五星脚与脊柱/扶手弯管为贝塞尔路径；五星脚与 5 脚轮采用 RadialArray(5)；左右扶手采用 Mirror X）。15/15 网格经 studio3d__diagnose 全项 watertight=true、0 开放边、0 非流形边、0 退化面、法线外向；脚轮底面实测 min_y = -1.86e-9 m（零悬空贴地），轮-轴/轴-五星脚/扶手外套-伸缩柱/伸缩柱-托垫全部零间隙衔接。
  - AI 精准抬高扶手 +30 mm：仅选中「扶手升降组」平移 +0.030 m，实测扶手升降组（0.63625→0.66625）、扶手升降柱（0.625→0.655）、扶手托垫（0.706→0.736）精确变化 +30.000 mm（dX=0、dZ=0）；其余 14 个非目标节点的变换、材质、父子层级、可见性、修改器与包围盒逐字段比对 100% 未变；伸缩柱与固定弯管保持机械嵌套无脱节。
  - 人工调整靠背曲率：同场景进入「人体工学靠背」顶点编辑模式，选腰部中环 6 顶点前移 +32 mm，max_z 由 -0.2033 变为 -0.1793（+24 mm 细分后腰托弧度），watertight=true、0 裂缝/非流形，扶手高度 0.736 m 保持不变；撤销/重做精准往返。
  - 重开与两尺寸变体：保存重开 g3-ergonomic-chair-edited.q3d 撤销栈按规范清空，重开后继续调靠背 Catmull-Clark 视口细分 1→2（176→704 面）并撤销回 176 面通过。从标准版（轮距 r=0.30 m / 气杆 h=0.28 m / 底托 0.46×0.44 m / 扶手垫 0.085×0.250 m / 底跨 0.5927 m）仅凭 update_primitive + update_curve + update_modifier(radial_array) + translate 切换至高大行政版（r=0.35 m / h=0.34 m / 底托 0.52×0.48 m / 扶手垫 0.100×0.280 m / 底跨 0.6832 m / 总高 1.2100 m），脚轮仍精确贴地 Y=0.000 m，并完成 GLB (331 KB) / OBJ+MTL (831 KB) 导出验证。
  - 性能基线（Linux x86_64 / AMD Radeon 880M/890M / WGPU 离屏 debug 构建）：整椅构建 628.5 ms、AI 抬扶手 +30 mm 22.9 ms、靠背曲率编辑 68.6 ms、切行政版变体 23.7 ms、四视图渲染 176.5 ms、保存 .q3d 21.3 ms、重开 .q3d 3202.7 ms、导出 GLB 224.7 ms、导出 OBJ 228.5 ms。
测试结果 / 证据图：
  - qa-3d-core: 70 passed（含 cooperative_cancel_flag_aborts_curve_and_subdivision、sweep_cache_reuses_entries_and_respects_memory_cap、parametric_primitive_and_radial_array_recompute_non_destructively）
  - codex-workspace-mcp studio3d_native_tools: 2 passed；qa-iced-office: 9 passed；qa-iced-state (studio3d): 31 passed；quickagent-iced (studio3d): 8 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 9 张证据图（均已逐张目视核验）：scratch/g3-evidence/g3-{1..9}-*.png（基线四视图、扶手/底座/靠背连接近景、+30 mm 后扶手近景、编辑后四视图与靠背曲率近景、桌面参数化 Inspector 界面、高大行政版四视图）
已知限制 / 未测范围：
  - (1) `diagnose_mesh` 对圆柱/倒角等带 UV 接缝的网格会统计同坐标多 UV 槽为 `duplicate_vertices`，Inspector 会给出温和提示「存在可局部修复项」（不影响 `watertight=true` 与零开放/非流形边）；(2) `RadialArray` 与 `Mirror` 输出三角网格且不自动焊接重叠缝；(3) 参数化基元转为多边形或手改顶点后自动解绑 `primitive` 规格；(4) 本次在 Linux 离屏 WGPU 验证，Windows / macOS 三端与真实桌面交互窗口尚未实测。
结论与依据 / 下一位 AI 第一条动作：
  - 结论：第 3 轮（3.1 精确定位、3.2 拓扑可靠性、3.3 可复用参数）与 G3 人体工学椅验收已全部通过；可提交第 3 轮成果，随后进入第 4 轮（4.1 表面材质与 UV）。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 4 轮（4.1 表面 / 4.2 光照与摄影 / 4.3 高清 4K 出图）与 G4 完整验收
源码改动（全层补齐）：
  - 共享核心：crates/qa-3d-core/src/uv.rs（盒投影/平面/圆柱 UV 展开，支持 Cage 与三角网格）、scene.rs（PbrMaterial 扩展 transmission/ior/anisotropy/anisotropy_rotation_deg/sheen/sheen_tint/uv_offset/uv_rotation_deg；Camera3D 扩展 focal_length_mm/focus_distance/f_stop；Scene3D 扩展 exposure_ev/tone_mapping[Aces/Agx/Neutral]/shared_materials/apply_lighting_preset[Daylight/Studio]，全字段 serde(default) 零破坏兼容旧 Q3D）、edit.rs（新增 10 项共享编辑命令：update_material/unwrap_uv/save_shared_material/assign_shared_material/sync_shared_material/set_camera_lens/set_camera_pose/set_exposure/set_tone_mapping/set_lighting_preset）、lib.rs、presets.rs
  - WGPU 渲染器：crates/qa-3d-renderer/src/shaders.wgsl（UV 旋转平移缩放、各向异性 GGX 金属高光、Charlie 布料绒光、双面法线翻转 + 玻璃 IOR 菲涅尔透射折射、透明背景）、fxaa.wgsl（薄透镜 16-tap Vogel 景深 DoF、曝光补偿、Blender AgX / Khronos PBR Neutral / ACES 可切换色调映射、透明底合成）、ssao.wgsl（同步 Uniform 布局）、pipeline.rs（不透明 + 透明从远到近双通道排序渲染、1440p+/4K 自动 1:1 栅格防显存爆表）、offscreen.rs（ExportRenderOptions / ExportRenderReport：可配 64–3840×2160、1–64 采样、天空/透明背景、协作式取消、超硬件最大纹理自动等比降级与分项计时）、lib.rs
  - 桌面端 UI 与 AI 插件：desktop-iced/crates/qa-iced-state/src/state/studio3d.rs（导出配置与 visual_signature 完整覆盖新材质/摄影参数）、editing.rs、update_studio3d.rs（ExportPng 接入 render_export 与取消）、capture.rs（studio3d__capture_viewport 支持 width/height/samples/background 与分项耗时回传）、inspector/photography.rs（高级表面卡片与摄影/灯光方案/色调/镜头/4K 出图卡片）、inspector.rs、src/server/builtin_plugins/studio3d/{tools.json,SKILL.md}（7 个工具入口，studio3d__edit 增至 82 个操作）
输入工程、命令或可重放步骤：
  - 可重放脚本：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/run_g4_photography.py
  - 复用工程与合成源工程：复用了 G3 的 g3-chair-variant-standard.q3d，保存合成工程 scratch/g4-data/workspace/chat-assets/g4-workstation-hero.q3d
期望 → 实测（尺寸、视觉、性能、AI 审图复拍）：
  - 4.1 材质校准表（g4-1-material-calibration.png）：核查 material.rs 色彩空间（albedo/emissive sRGB，normal/ORM/AO 线性 UNORM）后，在盒投影棋盘格地台并排实测 18% 灰球、拉丝各向异性金属球（带方向性高光与 SSR 反射）、高密度微织物布料球（带 Charlie 掠射绒光）及透明折射玻璃球（清晰透见后方红陶块、边缘菲涅尔高光与前后遮挡关系准确）。
  - G4 日光 vs 棚拍 4K 双套对照：复用同一张 G3 人体工学椅 + 1.60×0.04×0.80 m 原木办公桌 + 拉丝金属桌腿/杯垫/笔筒（共享材质「拉丝铝铬」+ 桌腿实例覆盖色）+ 织物桌垫 + 盛水透明玻璃杯 + 后方红陶杯；锁定几何、50mm 焦距、f/4.5 景深（精确对焦玻璃杯 2.70 m）、AgX 色调与 0.0 EV 曝光，分别输出日光 4K（3840×2160 8 SPP，g4-2-daylight-4k.png + 100% 局部 g4-3）与棚拍柔光 4K（g4-4-studio-4k.png + 100% 局部 g4-5），另验证 1920×1080 透明底 PNG（g4-6，角部 alpha=0、主体 alpha=255）。
  - AI 审图 → 单参数定向修正 → 复拍证明：检查棚拍多视图（g4-7）后指出棚拍预设在 AgX 0.0 EV 下整体曝光偏保守，仅执行 set_exposure {ev: +0.65}（其余参数 100% 锁定）复拍（g4-8），目标裁切区平均亮度由 115.37 提升至 135.58，高光层次显著改善且无死白。
  - 性能基线与峰值内存（Linux x86_64 / AMD Radeon 880M/890M / WGPU 离屏 debug）：
    - 交互预览 1280×720 1 SPP：16.52 ms（render 3.11 ms / readback 13.40 ms）
    - 日光 4K 3840×2160 8 SPP：365.45 ms GPU+回读（wall 621.0 ms，含 PNG 编码）
    - 棚拍 4K 3840×2160 8 SPP：363.75 ms GPU+回读（wall 610.1 ms，含 PNG 编码）
    - 透明底 1080p 4 SPP：65.44 ms
    - quickagent-iced 进程峰值 RSS（VmHWM）：285.4 MiB（GPU 独立 VRAM 峰值在 Linux 无特权进程内未直接采样，记为无法测量项）
测试结果 / 证据图：
  - qa-3d-core: 72 passed；qa-3d-renderer: 16 passed（含 glass_transmission_agx_exposure_and_transparent_export_work）；codex-workspace-mcp studio3d_native_tools: 2 passed；qa-iced-office: 9 passed；qa-iced-state (studio3d): 31 passed；quickagent-iced (studio3d): 8 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 10 张证据图均已逐张目视核验：scratch/g4-evidence/g4-{1..9}-*.png
已知限制 / 未测范围：
  - (1) 后处理景深 DoF 读取不透明 G-Buffer 深度，透明玻璃杯顶部贴近天空背景的边缘会借用背景深度产生轻微额外柔化（玻璃主体叠加在桌板与红陶杯前方区域保持锐利）；(2) 透明背景多采样累加采用 G-Buffer 深度+亮度阈值重建边缘 alpha，半透明边缘抗锯齿略硬于不透明天空合成；(3) 当前玻璃折射采样 IBL 与混合底色而非多跳光线追踪焦散（焦散将在 5.1 离线路径追踪补齐）；(4) Windows / macOS 与真实桌面窗口交互未实测。
结论与依据 / 下一位 AI 第一条动作：
  - 结论：第 4 轮（4.1 表面、4.2 光照与摄影、4.3 可配置 4K 出图）与 G4 双套 4K 验收已全部通过；可提交第 4 轮成果，随后进入第 5 轮（5.1 离线路径追踪）。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 5 轮 5.1 离线成片（独立 CPU 路径追踪）独立验收
源码改动（全层补齐）：
  - 共享核心：crates/qa-3d-core/src/pathtracer.rs、pathtracer/bvh.rs、pathtracer/denoise.rs、lib.rs（世界空间三角 BVH + 透射阴影衰减、多线程确定性 SplitMix64 采样、薄透镜景深、Next-Event Estimation、多跳电介质玻璃折射/GGX 金属/漫反射/Charlie 绒光、Russian Roulette、3 通道边缘保持 À-Trous AOV 降噪、曝光+ACES/AgX/Neutral 色调映射、透明背景、OpenEXR 浮点输出与协作式取消）
  - 桌面端 UI 与 MCP 插件：desktop-iced/crates/qa-iced-state/src/state/studio3d.rs（离线追踪状态/采样/降噪/EXR 开关与取消令牌）、qa-iced-office/src/office/studio3d/inspector/photography.rs（「离线路径追踪 · 降噪 / EXR」控制面板）、desktop-iced/src/app/update_studio3d.rs & offline.rs（后台离线程执行、绝不阻塞 WGPU 预览或污染撤销历史）、src/server/builtin_plugins/studio3d/{plugin.json,mod.rs,tools.json,SKILL.md}（新增工具 studio3d__render_offline，共 8 个工具入口；工作区根目录单文件 .exr 路径安全校验）
输入工程、命令或可重放步骤：
  - 可重放脚本：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/verify_5_1.py
  - 输入工程：复用 G4 合成工程 hero.q3d（27 节点 / 7666 求值三角面）
期望 → 实测：
  - 小分辨率参考图与降噪前后对照（480×270，8 spp，5 跳，seed=42）：原生蒙特卡洛高频噪声 5.552 -> AOV 降噪后 0.840（降噪幅度 84.87%），橡木纹理与物体轮廓边缘清晰保留，耗时 180.6 ms（原图）/ 300.8 ms（含降噪）。
  - 固定种子复现：同 seed=42 两次离线追踪输出的 PNG 字节 100% 位一致（77544 B），OpenEXR 字节长度一致（1838604 B）且魔数 \x76\x2f\x31\x01 合法。
  - 透明底与 EXR：background="transparent" 输出角部 alpha=0、主体 alpha=255，且玻璃折射后命中不透明物体时自动补全不透明 alpha；天空模式下玻璃保持真实半透折射与水位线清晰可见（修复了初版天空底玻璃写入局部 alpha 导致白底预览泛白的缺陷）。
  - 高分辨率成片（960×540，16 spp，5 跳，降噪 + EXR）：追踪 21,325,459 条光线，总计 1546.8 ms（BVH 2.19 ms / 追踪 1135.07 ms / 降噪 377.65 ms / wall 1604.9 ms），生成 7.35 MB 浮点 OpenEXR。
  - 隔离与取消：离线追踪全程不改变 WGPU revision、不污染 can_undo 撤销栈，结束后立即执行 WGPU 编辑/撤销正常响应；协作式取消经 qa-3d-core 与 offline_job 单测实测通过。
测试结果 / 证据图：
  - qa-3d-core: 73 passed；studio3d_native_tools: 2 passed；qa-iced-state (studio3d): 31 passed；qa-iced-office: 9 passed；quickagent-iced (studio3d + offline_job): 9 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 4 张证据图均已逐张目视核验：scratch/v51-evidence/{wgpu_ref_640x360.png, pt_denoise_compare.png, pt_transparent_480x270.png, pt_final_960x540.png}
已知限制 / 未测范围：
  - OpenEXR 编码器内部多线程压缩分块导致两次同种子 EXR 文件块顺序可能略有差异（解码浮点像素与 PNG 输出 100% 确定性一致）；Linux 离屏验证完成，Windows / macOS 未实测。
结论与依据 / 下一位 AI 第一条动作：
  - 结论：5.1 离线成片独立验收通过；进入 5.2 节点与资产（材质节点、参数化几何节点、纹理绘制、本地资产库、循环引用检测、实例共享 vs 独立副本与导出烘焙提示）。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 5 轮 5.2 节点与本地资产库独立验收
源码改动（全层补齐）：
  - 共享核心：crates/qa-3d-core/src/nodes.rs（MaterialGraph 材质节点图：ColorConstant/ScalarConstant/Checker/Noise/ColorRamp/MixColor/BsdfOutput + 纹理烘焙；GeometryGraph 参数化几何节点图：Primitive/Transform/Array/RadialArray/Subdivide/Merge/GroupOutput；严格 DFS 循环引用检测；paint_texture_dab UV 笔刷纹理绘制与专属画布克隆；export_node_warnings 与 export_geometry_checked 导出烘焙确认守卫）、assets.rs（AssetLibrary / AssetEntry / AssetLink / AssetDiagnostics：本地资产索引、许可证、依赖清单、缩略图、缺失资源与依赖循环引用审计）、scene.rs、edit.rs、lib.rs
  - 桌面端 UI 与 MCP 插件：desktop-iced/src/app/update_studio3d/assets.rs（studio3d__asset_library 实现 list/validate/save/instantiate/reload_shared/check_export，含自动 320×240 缩略图、共享实例重载不干扰独立副本、导出烘焙守卫与修复资产根容器空包围盒非有限浮点导致 Q3D 拒绝保存的问题）、qa-iced-office/src/office/studio3d/inspector/nodes.rs（「节点图 / 纹理绘制 / 资产」检查器卡片）、qa-iced-state/src/state/studio3d/{studio3d.rs,editing.rs}、src/server/builtin_plugins/studio3d/{plugin.json,mod.rs,tools.json,SKILL.md}（新增工具 studio3d__asset_library 共 9 个工具入口；studio3d__edit 增至 89 个操作）
输入工程、命令或可重放步骤：
  - 可重放脚本：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/verify_5_2.py
期望 → 实测：
  - 本地资产库与完整性检查：将人体工学椅（CC0-1.0）与原木工位（MIT，依赖 ergo_chair）存入 .studio3d-assets/ 并自动生成 PNG 缩略图；尝试制造 ergo_chair -> workstation_hero 循环依赖被明确拒绝；临时移除缩略图后 validate 精准报出 missing_thumbnails 并标 healthy=false，还原后恢复 healthy=true。
  - 材质/几何节点图与循环检测：非法循环 MaterialGraph 与 GeometryGraph 均被 DFS 检测并明确报错拒绝；共享 stool_pod 几何节点与 ceramic_pattern 材质节点应用至 A/B 后，将 B 解绑为独立副本再把共享图从 3 腿蓝白改为 5 腿橙白，实测 A 自动更新为 416 面 5 腿橙白，独立副本 B 保持 288 面 3 腿蓝白。
  - UV 纹理绘制与导出烘焙守卫：在立方体 C 上绘制红/金同心圆与蓝点笔刷，保存重开 v52_roundtrip.q3d 完整保留节点图与 18 张嵌入贴图；未传 confirm_bake=true 导出 GLB 时被明确拦截并列出不支持的程序化节点，传 confirm_bake=true 后成功烘焙导出 716 三角面 GLB。
  - 资产共享实例 vs 独立副本重载：同时实例化 mini_lamp 为共享实例与独立副本，更新资产库中 mini_lamp 为放大红色版本并执行 reload_shared，实测仅更新 1 个共享实例、保留 1 个独立副本绿色原样。
测试结果 / 证据图：
  - qa-3d-core: 75 passed；studio3d_native_tools: 2 passed；qa-iced-state (studio3d): 31 passed；qa-iced-office: 9 passed；quickagent-iced (studio3d): 9 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 4 张证据图均已逐张目视核验：scratch/v52-evidence/{thumb_ergo_chair.png, thumb_workstation_hero.png, nodes_shared_vs_copy_and_paint.png, asset_shared_reload_vs_copy.png}
已知限制 / 未测范围：
  - 资产缩略图渲染当前继承场景景深（f_stop > 0 时带大底板场景的自动取景略受景深影响，下一批将在缩略图生成时自动关闭景深）；材质节点图暂按统一 128/256 分辨率烘焙为 RGBA8 纹理；Linux 离屏验证完成，Windows / macOS 未实测。
结论与依据 / 下一位 AI 第一条动作：
  - 结论：5.2 节点与本地资产库独立验收通过；进入 5.3 动画与物理（时间轴、关键帧、插值、逐帧序列输出、骨骼蒙皮、可复现刚体模拟与复位）及 G5 120 帧原创产品展示短片验收。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / 第 5 轮 5.3 动画骨骼物理 & G5 120 帧原创产品短片综合验收
源码改动（全层补齐）：
  - 共享核心：crates/qa-3d-core/src/animation.rs（Timeline / Keyframe / Interpolation[Linear/EaseInOut/Step] / CameraKeyframe / LightingKeyframe，AI 编排与手工关键帧共用同一数据模型；evaluate_scene 纯函数求值不破坏原始姿态，父级动画自动带动完整子树）、rig.rs（Bone 层级骨骼 + 自动反距平滑权重 bind_auto + 非破坏性线性混合蒙皮 LBS evaluate_mesh 与 reset_pose）、physics.rs（固定子步确定性刚体模拟 simulate_rigid_bodies：重力、地面碰撞、静态/动态 AABB 冲量与摩擦、固定种子可复现；PhysicsSnapshot 预览独立存放绝不覆盖原始姿态）、scene.rs、edit.rs（新增 9 项共享编辑操作：set_timeline_range / set_frame / set_keyframe / remove_keyframe / bind_skeleton / set_bone_pose / reset_skeleton_pose / set_rigid_body / set_physics_config）、lib.rs
  - 桌面端 UI 与 MCP 插件：desktop-iced/crates/qa-iced-state/src/state/studio3d/{studio3d.rs,editing.rs}（physics_preview 非破坏预览槽、viewport_scene 自动求值时间轴/骨骼/物理预览、visual_signature 同步）、qa-iced-office/src/office/studio3d/{timeline.rs,mod.rs}（底部时间轴与刚体预览/复位控制条）、desktop-iced/src/app/update_studio3d/{sequence.rs,assets.rs,update_studio3d.rs}（新增 studio3d__render_sequence 后台序列渲染与运动连续性统计 + studio3d__simulate_physics 预览/复位；顺带在 5.2 资产缩略图生成时自动关闭景深 f_stop=0 提升清晰度）、src/server/builtin_plugins/studio3d/{plugin.json,mod.rs,tools.json,SKILL.md}（运行时共暴露 11 个工具入口，studio3d__edit 增至 98 个操作）
输入工程、命令或可重放步骤：
  - 5.3 骨骼与刚体专项脚本：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/verify_5_3_rig_physics.py
  - G5 120 帧短片脚本：/home/goodtime/.gemini/antigravity/brain/a964acfa-b81c-4fbf-92ff-7092e5f2f2aa/scratch/run_g5_showcase.py
  - 复现工程：scratch/v53-workspace/v53_physics.q3d、scratch/g5-workspace/g5_showcase_120f.q3d
期望 → 实测：
  - 骨骼变形与复位（skeleton_deformation_and_reset.png）：3 节层级骨骼绑定至细分层柔性灯颈，中段 32° + 末端 38° 弯曲呈自然弧形且底座稳固锚定；reset_skeleton_pose 精确恢复原始垂直姿态（rest_pose=true）。
  - 可复现刚体模拟与复位（physics_sim_and_reset.png）：静态桌面 Y=0.40 m（顶面 0.43 m），动态红木块（初态 Y=1.25 m）与蓝球（初态 Y=1.45 m）在 seed=2026 模拟至第 36 帧，精准贴落桌面（木块 Y=0.540 m、蓝球 Y=0.550 m，零穿透零悬空）；模拟期间原场景 rest_pose 100% 未被改写；复位后精准跳回 Y=1.25/1.45 m；保存重开 v53_physics.q3d 同种子复算位姿与速度逐字段 100% 一致。
  - G5 120 帧原创产品展示（5 秒 @ 24 fps）：从 5.2 本地资产库实例化共享工位 workstation_hero（27 节点），配桌下柜与活动抽屉组（内箱+橡木面板+拉手）；编排镜头推进（distance 3.55→2.75→2.05 m，38→52 mm，末尾启 f/5.6 景深）、抽屉平滑拉出（+0.260 m，子件橡木面板同步 +0.260 m）与日光→棚拍柔光切换（rect_light 0.0→2.97→14.5，曝光 0.0→+0.65 EV）。实测输出全部 120 张 PNG（frame_0001..0120.png），总耗时 1248.7 ms（平均 10.41 ms/帧，wall 1319.8 ms）；连续性检测：最大相机步长 0.0203 m / 0.254°、抽屉最大帧步长 6.0 mm，无跳帧；保存重开 g5_showcase_120f.q3d（seed=5050）后关键帧与抽屉位姿 100% 复现；重开后继续改抽屉关键帧（+0.26→+0.34 m）与改青绿色面板材质并局部重算第 55–65 帧（f60 Z 0.1863→0.2343 m）通过。
  - 任务取消证据：协作式取消已由 qa-3d-core（pathtracer、eval_guard）、offline_job（离线路径追踪取消）、sequence（序列渲染取消）与 studio3d_cancel_geometry_discards_late_result_over_newer_edit 单测全链路验证通过。
测试结果 / 证据图：
  - qa-3d-core: 78 passed；qa-3d-renderer: 16 passed；codex-workspace-mcp studio3d_native_tools: 2 passed；qa-iced-state (studio3d): 31 passed；qa-iced-office: 9 passed；quickagent-iced (studio3d + offline_job + physics_preview): 10 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - G5 完整证据集（均已逐张目视核验）：
    - 降噪前后与离线追踪（5.1）：scratch/v51-evidence/{pt_denoise_compare.png, pt_transparent_480x270.png, pt_final_960x540.png}
    - 节点复用与纹理绘制/资产实例（5.2）：scratch/v52-evidence/{nodes_shared_vs_copy_and_paint.png, asset_shared_reload_vs_copy.png, thumb_ergo_chair.png}
    - 骨骼变形与刚体复位（5.3）：scratch/v53-evidence/{skeleton_deformation_and_reset.png, physics_sim_and_reset.png}
    - G5 120 帧首/中/尾、局部改帧重算与桌面时间轴 UI：scratch/g5-evidence/{g5_contact_first_mid_last.png, g5_frame_0001_first.png, g5_frame_0060_mid.png, g5_frame_0120_last.png, g5_frame_0060_edited_recompute.png, g5_desktop_timeline_ui.png}
已知限制 / 未测范围：
  - (1) 刚体碰撞求解器采用轴对齐包围盒 AABB 冲量近似，尚未引入凸包/多边形旋转接触流形与角动量扭矩反馈；(2) 骨骼权重当前按线段反距自动绑定（未提供交互式权重刷笔）；(3) 本轮验证均在 Linux x86_64 离屏 WGPU + 实时 MCP 完成，Windows / macOS 三端与真实桌面交互窗口尚未实测。
结论与依据 / 下一位 AI 第一条动作：
  - 结论：第 5 轮全部三批次（5.1 离线成片、5.2 节点与本地资产库、5.3 动画骨骼物理）及 G5 120 帧短片综合验收全部通过；AI Blender 路线图第 2–5 轮已完整闭环，可提交推送远程。
```

```text
日期 / 执行者 / 关卡：2026-12-25 / Antigravity / P0 可靠性收口 + P1 桌面交互产品化验收
源码改动（全层补齐）：
  - P0 可靠性收口：
    1) 统一场景求值：Studio3DState::render_scene() 基于 viewport_scene() 求值当前时间轴帧、骨骼 LBS 变形与物理预览，并剥离 gizmo/网格/选中态；桌面 ExportPng、桌面 RenderOffline（同步放宽至最高 4K 3840×2160）、AI OfflineJob 与桌面 GLB/OBJ 导出全部切齐 render_scene()，实现所见即所得。
    2) 桌面导出烘焙保护：ExportGlb / ExportObj 先调用 export_node_warnings()，含程序化节点或共享实例时在顶部弹出非阻塞琥珀色确认条（pending_export_bake / ConfirmExportBake / CancelExportBake），经用户确认后执行 export_geometry_checked(true)。
    3) AI 真实任务取消：src/server/builtin_plugins/studio3d/mod.rs 将 Reply::Capture 升级为携带 Arc<AtomicBool> 与 CancelOnDrop RAII 守卫，capture_viewport / render_offline / render_sequence 任一请求被中止时立即置位协作取消标志（新增中止取消单测验证）。
    4) 同步更新 PLAN_AI_BLENDER.md 顶部过时状态说明。
  - P1 桌面交互产品化：
    1) P1-1 真实 3D 表面纹理画笔：qa-3d-core 新增 MeshData::intersect_ray_world_uv（Möller–Trumbore 重心 UV 插值）、Scene3D::pick_surface_uv 与 paint_texture_dab_on_node；视口工具栏新增「3D 画笔」(ViewportTool::TexturePaint)，支持左键按下拖拽直接在 3D 模型表面连续手绘（整笔拖拽合并为 1 步撤销），右侧检查器提供 8 色笔刷、半径与强度调节。
    2) P1-2 专业可拖动播放动画时间轴：desktop-iced/crates/qa-iced-office/src/office/studio3d/timeline.rs 升级为多轨 Canvas 时间轴（刻度尺、可拖动红色播放头、物体/相机/灯光三色关键帧菱形与区间条、线性/缓入缓出/阶跃插值切换、增删关键帧），并在 main.rs 接入真实 fps 定时播放订阅（ToggleTimelinePlay / TimelineTick / ScrubFrame）。
    3) P1-3 可视化本地资产浏览器：新增 asset_browser.rs 与左侧「场景大纲 | 资产库」双标签页，展示 .studio3d-assets/ 真实 PNG 缩略图、许可证、面数、依赖与健康度审计，支持桌面一键存整场/存选中、以共享实例或独立副本插入及重载共享实例。
    4) P1-4 交互式节点图编辑器：新增 node_editor.rs（可开关分屏面板，含可拖拽节点卡片、输入/输出插槽、三次贝塞尔连线与左右拓扑自动排布）及右侧实时参数与连线编辑区，覆盖材质节点（噪声/棋盘/混合/BSDF）与几何节点（基元/阵列/圆周阵列/细分/输出），所有编辑走共享 Edit 命令并受循环引用检测与撤销保护。
    5) 修复对含旧 box-only Bevel 修改器的默认立方体绑定几何节点图时因面数变化被旧倒角拦截的问题（apply_geometry_graph 自动剥离不兼容的旧立方体倒角）。
验证结果 / 证据图：
  - qa-3d-core: 78 passed；qa-3d-renderer: 16 passed；codex-workspace-mcp studio3d_native_tools: 2 passed（含中止离线渲染触发协作取消单测）；qa-iced-state (studio3d): 31 passed；qa-iced-office: 9 passed；quickagent-iced (studio3d + p0 + p1): 12 passed；no_desktop_iced_source_exceeds_2000_lines: 1 passed
  - 实时无窗口 WGPU 桌面交互验收（scratch/verify_p0_p1.py）全部通过，3 张 1440×900 实景截图已逐张目视核验：
    - scratch/p0p1-evidence/p1_timeline_and_asset_browser.png（多轨关键帧菱形时间轴 + 左侧缩略图资产浏览器）
    - scratch/p0p1-evidence/p1_node_editor_and_bake_guard.png（交互式贝塞尔连线节点编辑器 + 顶部 GLB 烘焙确认条）
    - scratch/p0p1-evidence/p1_3d_surface_paint_ui.png（3D 画笔直接拖拽在立方体表面手绘纹理）
结论与依据：
  - 结论：已完成首轮 P0+P1 落地，后续根据独立复查意见继续进行了二次收口修复与交互深化（见下方 2026-12-25 P0/P1 复查收口记录）。

日期：2026-12-25（P0/P1 独立复查全部 6 项问题修复 + P1 编辑器交互深化）
完成项：
  - P0 修复：
    1) 画笔撤销事务与失焦/离开清理：p1_handlers.rs 改为在「一笔首次命中网格」时压入唯一撤销快照（从视口空白处拖入模型表面再撤销不再越界回退），navigation.rs 在 CursorLeft / Window::Unfocused / Escape 与切换工具时统一触发 EndPaintStroke。
    2) 资产库防静默覆盖与 ID/许可管理：桌面保存改为默认 Proprietary 许可并提供「专有 / CC-BY / CC0 / MIT」选择；stable_asset_id 使用 FNV-1a 确定性哈希避免中文名同秒撞车；遇到同名资产不静默覆盖，改为在资产浏览器内弹出琥珀色「确认覆盖 / 取消」条，并新增搜索过滤框。
    3) AI 导出求值统一：update_studio3d/assets.rs 中 CheckExport 改用 st.render_scene()，与桌面 GLB/OBJ/PNG/离线渲染完全共享当前帧动画/骨骼/刚体求值。
  - P1 修复与编辑器深化：
    4) 画笔与渲染器共享 UV 变换：PbrMaterial::transform_uv() 与 shaders.wgsl::xform_uv、pathtracer::eval_surface 公式完全一致，pick_surface_uv 返回变换后 UV；新增 paint_texture_stroke_on_node 实现同 UV 岛连续笔迹插值并避开 UV 接缝拉线。
    5) 修复节点编辑器「+ 混合」在上游节点不足 2 个时错误退化为噪声节点的问题，改为明确报错提示。
    6) 几何节点图不再无条件删除所有 Modifier::Bevel：兼容或已禁用的倒角保持不动，仅对真正不兼容当前非盒体拓扑的启用倒角自动停用（保留在修改器栈中）并向用户提示。
    7) 交互式节点编辑器新增「从绿色输出插槽直接拖线至蓝色输入插槽」的实时贝塞尔预览连线、背景拖拽平移、滚轮缩放与重置视图；动画时间轴新增轨道上直接拖拽关键帧菱形移动帧号（带单次撤销）。
结论与依据：
  - 结论：独立复查指出的 6 项 P0/P1 缺陷已全部闭环修复并补齐异常路径回归单测与无窗口 WGPU 真机验证；P2 项（骨骼权重刷、复杂非 AABB 刚体碰撞、跨平台与长对话实测）留待后续阶段。
```
