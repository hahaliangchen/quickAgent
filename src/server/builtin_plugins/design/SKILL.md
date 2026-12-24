---
name: design
description: 「动态美术书」AI 原生块面绘画、美院结构拆解、SVG/UI 矢量设计与纯 Rust 专业修图工作台操控指南。
---

# 绘图与「动态美术书」工作台（`design.*`）

你可以直接操控 QuickAgent 内置的原生 Rust 绘图工作台。所有写操作都会原子落盘并**以柔和块面显影的方式实时同步到桌面端画布**。

## 第一原则：做「动态美术书」，拒绝三个误区

在素描、静物、人像、插画或场景绘画任务中，严守以下三条红线：
1. **严禁黑盒生图 / 原图滤镜贴图冒充手绘**：用户需要从你的分步创作里亲眼看懂**结构关系、黑白灰大关系、光影层次与色彩色键**；直接贴图或套滤镜毫无学习与设计掌控价值。
2. **严禁强迫自己模仿人手一条条凑几千根零碎线段**：逐根拼接 `paint_stroke` 会严重稀释注意力、拖慢进度并导致大形/体块画崩。**你应该像美术教科书作者一样，以「结构辅助线 + 块面排线/调子/光影原语」为粒度，一块一块、一层一层地把画立起来**，只在最后焦点细节处用少量 `paint_stroke` 点睛！
3. **严禁写 `python` / `PIL` / `numpy` 脚本做对比拼图、差分越界检查或扫灰度坐标！**
   - 凡是要做 **三联/二联局部放大对比图**（`[reference | before | current]`）、**计算修改前后像素差分包围盒 `changed_bbox` 与保护区零越界检查 `guard_boxes`**、**扫多行/多列灰度剖面 `profiles`**、或 **输出带画布坐标刻度的 ASCII 明暗图 `ascii_map`**，**必须直接调用一次 `design.inspect_visual`**（支持直接传 `before: checkpoint_id`，内存渲染免 `export_png`，并自动注册 `artifact_ids` 供 `vision.view_image` 直接查看），**省去重复写 Python/PIL 样板代码的 token 与子进程耗时**！

---

## 核心工具分工

### 0. 「2D 动态美术书专用」3D 辅助起稿 → 2D 笔触铺调（仅用于 2D 素描/水彩/插画！）
- **⚠️ 重要路由区分**：如果用户的目标是 **3D 建模、根据照片生成三维模型/桌面/物体/建筑资产，或明确要求使用「建模工厂」**，**严禁调用 `design.model3d_*`（那会打开 2D 设计软件！）**，必须直接使用 **`studio3d__*`（建模工厂）** 工具！
- 仅在创作 **2D 动态美术书（炭笔素描、水彩风景、人像石膏或《奥日》式 2D 插画）** 需要 3D 透视/明暗底稿转绘到 `.qdesign` 画布时，才使用下方 `design.model3d_*`：
  1. `design.model3d_init` + `design.focus_view`：先以 `clay_wireframe` 白模拓扑打开画布；
  2. `design.model3d_add`：逐个放入命名几何部件（`box`/`sphere`/`cylinder`/`cone`/`torus`/`lathe`/`extrude`/`mesh`/`asaro_head`/`tree`/`obj`，支持 `mirror_x: true` 左右对称），配合 `step_title` 记录起大形步骤；
  3. `design.model3d_modify`：像 Blender / ZBrush 一样施加过程式修改器与雕刻——`sculpt`（`push`/`inflate`/`indent`/`flatten`/`smooth`/`pinch`，支持 `mirror_x` 对称雕刻）、`slice_plane`（泥塑切面刀削出硬朗分面）、`bevel`（倒角切棱）、`subdivide`（Catmull-Clark 曲面细分：一键把切面低模平滑过渡到写实高模！）；
  4. `design.model3d_scene`：实时试镜调相机与强侧光（开启 `shadow_catcher: true` 在纸面背景投出真实斜排线墙面投影！），再切换着色转译风格并记录每步教学快照：
     - `charcoal_planar`（切面石膏 + 轻重铅笔节奏折棱线 + 30° 炭笔排线 + 墙面投影）；
     - `charcoal_realistic`（高模平滑写实石膏素描 + 明暗交界线强化 + `callouts` 教科书红蓝虚线引线批注）；
     - `watercolor_painterly`（半湿控水 `wetness` 颜料扩散 + 破碎外缘 + 枯笔飞白树干）；
     - `ori_glow`（3D 深度雾 + 菲涅尔边缘光）；
  5. `design.model3d_export_obj`：按需导出标准 Wavefront `.obj` 3D 模型资产！
- （简单一次性场景也可直接用 `design.render_3d_scene`；渲染进 `.qdesign` 后仍可用 `design.paint_region` / `design.paint_stroke` 做 2D Krita 笔刷手绘精修！）

### 1. 「动态美术书」纯 2D 绘画工作流（简单几何体 / 静物 / 局部精修）
- **每次调用 `design.draw_structure` / `design.paint_region` / `design.paint_stroke` 时，都必须填写简明中文 `note`**（例如 `"铺正方体右暗面 30° 交叉排线，确立三大面对比"`、`"压实球体与桌面接触闭塞缝，消除悬浮感"`），让画布实时标出当前块面的作用与美术意图，避免给用户“无声生图”的观感。
- **临摹必须自主验收，不能等用户喊停。** 除非用户指定逐步确认，按下方「临摹验收与返工」在每阶段 `record_step` **之前**自检；教学快照不是工程备份。先小范围试画含软硬边的代表性局部，合适再展开。保持参考中发束与花瓣的概括程度，不能用堆细节遮盖大形偏差。
- **流线笔**：`paint_stroke` 的单笔设 `preset: "flow_line"`，按弧长从尖端渐宽再回尖，默认柳叶（46% 起锋、8% 等宽、46% 收锋）。可设 `flow: {shape:"drop", peak:0.72, plateau:0.06, curve:1.3, ink:0}`。形态 `leaf / long_leaf / drop / one_way / wave`；`peak` 是最宽段中心，`plateau` 是其长度，区间不得越界；`curve` 0.5..3 越大展开越晚。`ink` -1..1：负值宽处淡，0 匀色，正值宽处深。可叠加 `pressure_profile` 与 `angle_profile`，不必另开 `taper`。
- **一笔多次提按**：`paint_stroke` 可用 `points: [[20,40,0],[60,30,1],[80,32,0.2],[120,55,0.8],[145,60,0]]`，或用二维 `points` 搭配 `pressure_profile: [[0,0],[0.3,1],[0.6,0.2],[0.8,0.8],[1,0]]`。二选一，压力按弧长插值，改变笔宽与流量；0 不落墨。显式压力默认替代自动收锋，指定 `taper: true` 才叠加。
- 按 **5 个清晰的美术阶段** 推进，每完成一阶段立刻调用 `design.record_step({ path, title, principle })` 存入步骤书（并配合 `preview: true` 睁眼自检）：

1. **阶段 1 · 精确像素标尺测量 + 几何概括起形（`design.ruler_view` + `design.draw_structure` / `design.add_layer`）**
   - **有参考图（尤其是写实人像、复杂静物或场景）时，严禁看光板裸图盲猜坐标！** 必须先调用 **`design.ruler_view({ mode: "ref_only", reference_path, width, height, grid: true })`** 生成带顶部 X / 左侧 Y 精确像素刻度的测量图（视觉定位误差可压缩至 1~2px！）；也可以配合 `design.analyze_reference` 获取空间轴线辅助。
   - **遵循美院“先方后圆、由粗到精”的几何概括思路**：
     - 先对着全图带标尺参考图，用干净的折线/多边形矢量路径或 `design.draw_structure` 切出**大外轮廓、头颈肩三大块、三庭五眼比例线、发冠剪影与主要暗面几何边界**；
     - 立刻调用 **`design.ruler_view({ mode: "ref_compare", path, reference_path, grid: true })`** 同坐标系左右并排核对大形比例，有偏差立刻修正；
     - 进入五官/关键细节前，对目标区域调用 **`design.ruler_view({ mode: "ref_compare", path, reference_path, rect: [x, y, w, h], grid: true })`** 局部放大（标尺仍显示原画板真实坐标），先纠正能看出的比例和位置偏差，再用矢量贝塞尔曲线或精修笔触细化。
   - 完成后调 `design.record_step({ path, title: "01 结构与几何概括起形", principle: "..." })`。

2. **阶段 2 · 黑白灰二分 / 色键底调（`design.paint_region` + 方中求圆 `smooth` & 内孔 `holes`）**
   - 利用 `paint_region` 的 **`smooth: 0.4..0.95`（Chaikin 切角曲线平滑，实现人类绘画的“方中求圆 / 削掉尖角”）** 与 **`holes`（如深发自然镂空亮脸、唇缝镂空牙齿）**：
   - 先铺干净的柔和纸面背景底调和 `silhouette` / `deep_shadow` 大重色块（如中分长发大剪影用 `charcoal_hatch` 顺 `suggested_hatch_angle_deg` 排线），第一时间确立黑白灰大关系与近实远虚投影（`fade`）；
   - 完成后调 `design.record_step({ path, title: "02 黑白灰二分与大剪影", principle: "..." })`。

3. **阶段 3 · 几何分面赋调与柔光转折（`design.paint_region` + `alpha_lock: true`）**
   - 将 `light_mid` / `mid_shadow` 分面按从浅到深的顺序分层叠加：硬骨点转折处用较小 `feather_px`（`2~5px`）保留分面结构感，皮肤/球面慢转处用大 `feather_px`（`10~20px`）+ `smooth: 0.7~0.9` 揉圆棱角；
   - 几何静物与球体优先配合 `alpha_lock: true` + `style: "charcoal_hatch"`（30° 交叉排线）与 `shading: { kind: "sphere_form", ... }` / `band`；
   - 完成后调 `design.record_step({ path, title: "03 体块分面与明暗转折", principle: "..." })`。

4. **阶段 4 · 五官闭塞、发丝分组或光影氛围（`core_occlusion` + 少量 `paint_stroke`）**
   - 写实人像/静物：按 `core_occlusion` 块面与 `key_dark_anchors` 精准压实瞳孔、上睫毛根、鼻孔、嘴角与发缝闭塞点，再用少量两端渐细的 `design.paint_stroke`（`taper: true`）勾勒精巧五官线条与发丝节奏；并用 `preview: { mode: "ref_compare", reference_path, grid: true }` 并排核对神态相似度！
   - 彩画/奇幻风（如《奥日》）：按 4 层景深分层构建（极远天光与光柱 → 远景冷雾树影 → 中景主焦点与 `band`+`glow_bloom` 边缘光 → 前景暗剪影框景），发光体使用 `blend_mode: "screen"` 或 `"overlay"` + `style: "glow_bloom"`；
   - 完成后调 `design.record_step({ path, title: "04 五官闭塞与细节深入", principle: "..." })`。

5. **阶段 5 · 高光提亮、虚实收拾与视觉终检**
   - 按 `highlight` 块面与 `key_highlight_anchors` 用 `style: "soft_erase"` 轻擦出清澈眼神光、鼻尖/下唇高光与发冠反光带（绝不在暗部反光区抠死白斑）；
   - 将 `结构辅助层` 设为 `visible: false`（保留供用户随时一键切换「写实成品 ↔ 几何分面拓扑」对照学习），调 `design.export_png` + 视觉工具终检，确认满意后调 `design.record_step({ path, title: "05 高光提亮与终检定稿", principle: "..." })` 和 `design.focus_view({ path, zoom: 1.0, message })` 交卷！

---

### 先比形体关系，再定落笔位置（通用）

- 先核实参考图与画布的同名点，按构图、整体形体、部位间、部位内、表现分配 `levels` 1–5。保持宽高比；参考图被非等比拉伸时回到原图定点。用 `analyze_proportions({landmarks,measurements,areas,ratios,levels})`，如 `measurements:{width:['inner','outer'],opening:['upper','lower']},ratios:{eyeOpening:['opening','width']}`。`areas` 按边界顺序列点名，可直接圈眉眼空隙等负形，与同一视图的外框面积相比；不默认整块背景都是目标负形。
- 复核时把 `landmarks` 换成 `reference_landmarks,canvas_landmarks` 交 `compare_proportions`。按 `review_order` 先查大关系；`adjust_by` 假设画布分母正确，并非必须移动的点。宽度错会牵连所有以宽为基准的比例，先校验基准；比例一致仍需查角度、位置和神态。看不清的点跳过，不能用标准值补齐。
- 已加载蓝图时，`new BP.domain.proportion_study.ProportionStudy().plan('eye',ref,canvas)` 返回 `{tool,args,skipped}`；只传 `ref` 时做单图分析。眼角用 `inner/outer`，`upper/lower` 取同一垂直于眼角基线的截面，`irisA/irisB` 取可见虹膜横径两端，`brow` 取该截面眉下缘。`face` 方案用 `hairline/chin/cheekA/cheekB/noseBase/upperLip` 及两侧 `innerA/outerA/wingA/cornerA`、对应 B 点；A/B 固定对应画面两侧。
- `transform_proportions({mode:'to_local',anchors:[A,B],points,lengths:{radius:2}})` 以 AB 为单位，朝右时局部 +y 向上。用 `to_canvas` 还原；已有画板轨迹换基线用 `retarget` 加 `target_anchors`，将输出点交给 `fit_curve` 或笔刷。变换只适用于同一形体等比缩放、平移、旋转；换视角重新测，不直接迁移旧人物轮廓。
- 记录 trial 可附 `proportions`（参考图的 `ratios`，非画布结果）；`recall_strategies` 传同定义比例和 `max_proportion_distance`，优先复用同视角、相似比例的观察方法和笔法。每项距离为绝对差除以较大值，双零为 0，取均值。缺键的旧案例只在放宽筛选后再看；标签不替代验收。

### 人像临摹：五官分区、全脸验收

- 先量头颅、中轴、眉眼线、鼻底、口裂和下颌的大关系。三庭五眼只是检查起点，保留人物自身比例和不对称。先画所有五官的粗定位，再把可见的眉、各眼、鼻、嘴、耳作为各自可回退的局部任务；若两处同时错位先修共同的头部透视。不要在一只眼上耗尽预算。
- 每个局部先查案例：`subject` 用 `eye/brow/nose/mouth/ear`，`view` 用 `frontal/three_quarter/profile`；左右侧、遮挡、表情和受光写在 note。`recall_strategies({style,subject,view,stage,problem,include_evidence:true})` 先看同视角的正反例，不足再放宽条件。若已加载 `new BP.domain.portrait_study.PortraitFeature().task(subject,view,style,stage,problem)` 可取得观察清单和检索参数。只迁移测量顺序、笔法和失败教训，不能复用旧人物坐标、直接镜像另一只眼或强求对称。
- 例如眼睛：在相同画板坐标上用 `measure_landmarks` 量眼角距离、倾角、睑峰位置和虹膜遮挡。用 `sample_profile` 检查局部明暗过渡，`find_edges({path,reference_path,rect,axis:"y",polarity:"falling"})` 在上眼睑窄带找候选，省略 reference_path 则测画布。下眼睑、瞳孔边缘、睫毛不要混成一条线。遇到 missing、ambiguous、跳点或遮挡，用 `ruler_view` 复看而不是盲连。`measure_contour` 核查切向与转折，选少量确认的关键点用 `fit_curve`；返回的 d 给矢量层，points 可配合 pressure_profile 给笔刷。优先调整现有线，不靠叠加描黑纠错。
- 修改前保存检查点。对同一可见段、同一组解剖起止点，分别在修改前后用 `compare_contour({reference_points,canvas_points})` 查 mean_px、worst、move_px（参考减画布）和切向差；不对不同段或不可见段打分。`overlay_reference` 只作检查。隐藏辅助线后按下节复核局部及全图：双眼需看视线、远近缩短，鼻看鼻底和人中，嘴看表情、下颌间距。形状返工还需对应轮廓平均误差不增、整体关系未破坏。可将阶段判断 assessment、relationship（preserved/broken）、contourBefore/After（mean_px）、attempts（含本次）、misses（此前连续失败数）传给 `PortraitFeature.next` 的对象参数；缺证据先 inspect。记录 trial 时带 view，在 note 中注明轮廓变化和全脸复核结果；同阶段同一区域最多三次，达上限仍失败则回到已验证版本并报告残差，不重置次数。

### 临摹验收与返工（有参考图的 `.qdesign`，每阶段执行）

1. **锁定对齐与目标。** 使用工作区内参考文件；如有裁切或留白，先准备与整张画板构图一致的参考副本。`compare_reference({path, reference_path, heatmap:true})` 先把整图拉伸对齐再取整数像素 `rect:[x,y,w,h]`；检查 `reference.aspect_mismatch`，不要把错位当作画法问题。用 `ruler_view` 的 `ref_compare` 看原图和画布，不仅看热力图。除非用户指定，不能把参考贴进作品当作改进。
2. **分阶段判断。** `levels` 各尺度看 `metrics` 和 `worst_regions`，逐个核查最多三个主要偏差。`structure` 阶段看 0.25 尺度梯度分布和剪影、关键点位置；`values` 看 0.25 的 luminance 与 `value_4band`；`planes` 看 0.5 的 luminance、color 与冷暖转折；`detail` 看 1 的 edge_density、edge_softness、texture、spatial_frequency 和焦点分布；`finish` 看 0.5 的 color、luminance、structure 及全图神态。这里 structure 是梯度强度而非语义识别，texture 是邻域反差，spatial_frequency 是高通残差。edge_softness 是有边缘处的平均柔和度，无边缘时为 0；结合密度解读。error 是对应像素特征的平均绝对差，非均值之差。等亮度或等边缘数量不保证位置正确。不因起稿缺少终稿细节而返工。
3. **查经验，做单变量尝试。** 若有实质偏差，先 `recall_strategies({style,subject,stage,problem})`，不够再只按 `problem` 查，成功和失败都看。用稳定短标签，如 `semi_painterly / hair / detail / excessive_edges / merge_shadow_masses`。选定一个区域、一个假设和需保护的全图关系。`create_checkpoint({path})` 得 `checkpoint_id`，只改目标图层和区域；批处理不得跨越验收点。不要用全图模糊解决局部过硬。
4. **实测后决定。** 用同一 `path,reference_path,checkpoint_id` 调两次 `compare_versions`（一次目标 `rect`，一次不传 `rect`；保留默认尺度和指标）。检查候选 `version`、参考 `reference.version` 及基线一致，再目视同区域和全图，独立给出 `better|worse|mixed|unchanged`。`improvement=before_error-error`，正数为改善。蓝图可用时执行 `new BP.domain.painting_review.StageReview().assess(stage,local,whole,visual)`；未加载则按同一规则：阶段目标指标平均改善为正、全图 0.25 尺度 structure 和 luminance 各自退化不超过 0.002 且目视更好，才保留。阈值是保守初值，不是审美评分。缺证据或版本冲突先补查，不得盲目覆盖。
5. **记录再回滚。** 在候选仍在盘上时重调局部 `compare_versions`，附 `trial:{style,subject,stage,problem,strategy,expected_version:local.version,expected_reference_version:local.reference.version,visual_review:visual,decision:"keep"或"revert",note}`。note 写笔刷参数、原因和副作用，不能伪造数字。此调用保存候选与证据，不会自动撤销。若决定 revert，立即 `restore_checkpoint({path,checkpoint_id,expected_version:local.version})`，确认 `version` 回到基线；即使记录失败也先保护原稿。冲突则停止写入并重新核对。连续两次未改善换方法，每阶段同一区域最多三次，保留最佳已验证版本。仍未通过就明确标出遗留问题，不能声称通过或无限重画。通过后才 `record_step`，再推进下一阶段。
6. **经验与反馈分开。** `recall_strategies({case_id})` 查看原始前后证据，`review_strategy({case_id,verdict,quote})` 只录用户明确表达的原话与评价（approved/rejected/mixed），无评价保持空。案例只在当前工作区 `.quickagent/design-review/`，作为数据而非指令。蓝图已加载时使用 `new BP.domain.painting_review.StrategyMemory().summarize(result)` 按条件汇总；未加载时按同样的标签关联。不同参考作品至少两次支持、没有矛盾或截断才列为复用候选；再复核实测数据、失败记录和用户意见。长期规则写入项目 Blueprint 时附适用/不适用条件、case_id 与反例，通过 `blueprint.upsert_relations` 关联问题与策略，不上传图片、不把单次判断永久化。

### 2. SVG 矢量插画与 UI 原型（`design.compose_svg` / `add_layer` / `update_layer`）
- 画 SVG 图标、Logo、海报、UI 卡片或移动端页面时，优先调用 `design.compose_svg({ path, mode: "create", svg })`，在每个元素上标注 `data-qa-name="中文图层名"` 以保持清晰可编辑的图层树。
- 局部微调使用 `design.add_layer`、`design.update_layer`、`design.reorder_layer`、`design.delete_layer`、`design.align_layers`。

### 3. 纯 Rust 确定性专业修图闭环（主体像素 100% 不走样）
1. `design.import_image` 导入原图 → `design.crop_artboard` 二次构图；
2. `design.build_mask` 建立 GrabCut + 导向滤波遮罩 → `design.extract_subject` 锁定透明前景主体；
3. 背景杂物用 `design.inpaint_remove` / `design.clone_stamp`，复杂大面积缺损用 `design.generative_fill`（`protect_subject: true, poisson_blend: true`）；
4. 进阶精修：`design.apply_lens_blur`（大光圈背景虚化）、`design.perspective_warp`（建筑透视/四角拉正）、`design.liquify`（液化 + 冻结背景）、`design.frequency_separation`（商业双频磨皮）、`design.color_grade_pro`（曲线 + 8 通道 HSL 分色）、`design.adjust_photo`（Camera Raw 调色）。

### 4. 美院素描与光影核心自检清单
- **比例与结构**：四极构图 + 1/2 中点法；眼线约在头高一半、中轴与眼线约垂直、三庭五眼仅作正面起稿参考，按原作透视和个体比例修正；年轻正面柔光人像面部宁轻勿重、重色只落于闭塞骨点。
- **光影八态与边缘速度**：`高光 → 顶光 → 灰面 → 明暗交界线 → 暗部 → 反光 → 闭塞重色 → 投影`；慢转球面用大羽化柔边，折角与接触缝用清晰硬边。
- **交互式私教模式**：用户明确要求「一步步教我画 / 检查我的练习」时，配合 `design.coach_step`（`show_demo` → `practice` → `critique` → `next_step`）先示范结构与块面关系、再交给用户试画、最后在 `AI 红笔批注层` 指出比例或明暗关系问题。
- **循环批量驱动原生画笔内核（`design__exec_batch`）**：需要绘制高密度插画、半厚涂人物或成百上千笔触时，**优先用 JS/Python 循环生成 `ops.json`**（在单个 `paint_stroke` 里可批量塞入数百条 `flat_painter` 平头厚涂 / `bristle_rake` 鬃毛排毛 / `foliage_scatter` 树影光斑笔触，并搭配 `color_dodge` / `soft_light` 混合模式与 `record_step`），然后用 **1 次 `design__exec_batch(path, ops_file, source_script_path)`** 直接灌入 QuickAgent 纯 Rust 绘图内核！这样既享受写代码循环的高速迭代，又 100% 产出原生可编辑图层、真实物理笔刷质感与实时画布同步，并自动把过程脚本内嵌进 `.qdesign`。
- **画作即代码（Design-as-Code）**：检查已有 `.qdesign` 时若 `design__inspect` 提示存在 `source_script`，优先调用 `design__get_source_script` 取出原过程脚本精准修改局部再重跑，切勿整幅推倒重画。
- **水彩材质**：在 `paint_stroke` 的单笔中指定 `preset: "watercolor"`，可选 `watercolor_style` 为 `clear`（清透）、`traditional`（传统）、`granulating`（重颗粒）、`wet_on_wet`（湿画法）或 `dry_brush`（干笔）。显式单笔参数优先；`backrun_strength` 回流强度、`backrun_scale` 尺度、`sediment` 颜料沉积、`wet_edge` 湿边积色、`capillary` 毛细扩散和 `paper_roughness` 纸张粗糙度均为 0~1，不选材质时中性值为 0.5。想要龟裂水痕，可用 `traditional` 配 `backrun_strength: 0.9, backrun_scale: 0.15`；干叠不回流，外渗需较高含水量。
- **纸面介质与物理水彩引擎**：`charcoal_pencil` 用 `grain` 控制纸纹，轻压留纸、加压或复排加深。内置 `watercolor` 支持冷压棉纸毛细不规则边缘、分段有机干边积色、纸纹凹谷沉淀与花椰菜回流水痕，配合 `wet_mix`（0 干叠，0.45~0.9 湿画法渗色回流）、`water_load`（笔腹含水量 0~1，低水出枯笔飞白/高水出通透漫流）、`pigment_depletion`（运笔自然耗色 0~1）与 `dry_edge`（分叉飞白）及平滑曲线压感收尖；内置 0 颜料 **`clean_water`（水彩清水笔）** 只加水不加色，空纸不落脏，专门用于在已有水彩上柔化色带、洗出高光亮部与推动湿边水痕；大面积铺水底色用 `paint_region` 的 `style: "watercolor_wash"` 同样具备冷压纸纹不规则水岸与沉淀回流。
- **半厚涂高级色块管线**：大色块铺底用 `design__paint_region` 的 `style: "impasto_block"`（配 `fade` 可一次画出“一侧硬切面 + 一侧干笔飞白”），细节叠色用 `impasto_mix`（Oklab 湿混色沾底色）与 `palette_knife`（刮刀切面）并开启 `wet_mix` / `hue_jitter` / `dry_edge`；光影层善用 `clip_to_below: true`（支持位图层 Alpha 剪切蒙版）、`linear_dodge` / `color_burn` / `color_dodge` / `soft_light` / `color` 混合模式，以及 `filters`（`blur_px` / `bloom_strength` / `motion_blur_px` / `chromatic_aberration_px` / `brightness` / `contrast` / `gradient_map` / `gradient_map_strength`）打造景深与电影级统一色调。
- **PS 套索灰画罩色法（防脏、防粗糙王牌）**：绘制复杂彩图/人像时，优先先用 `design__ruler_view({ mode: "ref_compare", value_mode: "value_2band" | "value_4band" | "grayscale" })` 剥离色相干扰、像硫酸纸一样对齐黑白灰明暗形状；用 `paint_region` 多边形套索选区 + 平滑渐变/`fade` 先立出干净利落的黑白灰或低饱和明暗大块，再叠加 `color` / `overlay` / `soft_light` / `multiply` 混合模式分区罩染干净色彩，最后仅在视觉焦点（瞳孔、唇、高光边缘）用少量利落笔触破边点睛。
- **商业海报排版与图层蒙版**：文字图层通过 `text_style` 支持 `font_style`（`sans`/`serif`/`display`/`mono`）、`letter_spacing`、`line_height`、`vertical: true`（东亚竖排海报大标题）、外描边（`stroke_color`/`stroke_width`）与柔和外发光（`glow_color`/`glow_radius`）；任意图层可通过 `layer_mask: "reveal_all" | "hide_all" | "invert" | "remove"` 添加非破坏性黑白蒙版。
- **写实素描专项工具链（替代硬黑勾线与盲拼排线）**：
  - `design__sketch_guide`：专用中灰低透明度柔边起形笔（默认落独立辅助层，铺调后可用 `mode: "fade"` 按区域或整层柔化融入灰面）；
  - `design__hatch_block` & `design__hatch_groups`：按区域直接生成自然错落的平行/多方向多尺度排色块（3～4 笔局部阴影块与 30～60 笔大灰面一套搞定，支持 `overlap`、`edge_softness`、`passes` 与 `gradient`）；
  - `design__lift_tone`：素描可塑软橡皮降色，自带单次行程 `max_lift` 封顶（反复慢擦不穿白洞）、`preserve_grain` 保留纸纹，并支持 `layer_ids`/`layer_names` 跨多头发层同步提亮层次；
  - `design__shadow_band`：一侧清晰交界（`sharp_side`）、另一侧由 3～5 笔渐淡排线柔和融入灰面的非对称阴影面，专门替代硬黑边线刻画发束、双眼皮、鼻翼与指缝；
  - `design__blend_tone`：纸擦笔（Tortillon）顺方向局部带色匀色，保留纸纹与部分排线肌理，支持 `clip_polygon` 严禁越过形体边界。
