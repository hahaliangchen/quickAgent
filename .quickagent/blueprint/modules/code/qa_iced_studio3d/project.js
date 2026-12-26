export class Q3DProjectStorage {
  static tags = ["studio3d","q3d","project-format","persistence","atomic-save","autosave","crash-recovery","validation","gzip","serde","qa-iced-state","undo-history","environment","draft-recovery"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::MAGIC",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::Manifest::validate",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::encode",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::save",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::load",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::Document",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::Project",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::Studio3DState::dirty",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::Studio3DState::needs_backup",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::Studio3DState::replace_document",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::recovery_files",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::backup",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d.rs::Studio3DMessage",
    "desktop-iced/crates/qa-iced-office/src/office/studio3d/mod.rs::view_studio3d",
    "desktop-iced/src/main.rs::QuickAgentApp::boot_inner",
    "desktop-iced/src/main.rs::QuickAgentApp::subscription",
    "desktop-iced/src/app/update_studio3d.rs::QuickAgentApp::update_studio3d", "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::STACK_MAGIC", "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::account_evaluated_mesh", "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::tests::modifiers_round_trip_from_source_and_legacy_files_still_open", "desktop-iced/crates/qa-iced-state/src/state/studio3d/project.rs::tests::edited_region_round_trip", "desktop-iced/crates/qa-iced-state/src/state/studio3d/project/format.rs::MODEL_MAGIC", "desktop-iced/crates/qa-iced-state/src/state/studio3d.rs::Studio3DState::bump_document_generation"
  ];
  static rules = [
    
    "清单只保存可继续编辑的文档：Document 含 scene、preset、initial_camera 与 quality（PreviewQuality 支持 serde 序列化）；清单中节点网格必须为空，网格数据只出现在二进制块里。会话计数器、GPU 句柄、拖动预览与撤销重做历史不是文件数据。",
    "Manifest::validate 在保存与加载两端都会执行：节点数不超过 50_000 且与网格表等长；next_id 落在 1..2^53；snap_step 为 0 或 0.001..=100；scene.camera 与 initial_camera 都要求 distance>0 且 1.0<=fov_y_deg<179；节点 id 唯一且在 next_id 范围内；组合节点网格必须为空、普通节点网格必须非空；索引数为 3 的倍数；材质每个贴图槽都落在 textures 范围内；transform 矩阵可逆；父链深度不超过 256、父级存在且无环；选中对象必须存在；贴图宽高在 1..=2048。网格、贴图与环境数据共享 512 MiB 预算（MAX_DATA），超限报「工程数据超过 512 MiB」。",
    "环境块以 Sky{name,width,diffuse} JSON 加 RGBA16F 像素保存：宽度需为 4..=1024 的 2 的幂，levels = width.ilog2().min(6)+1，按级计算的 word 数必须与 Environment.levels 和 rgba16 长度一致；加载时逐像素检查半精度值（指数位全 1 报「环境光像素无效」），重建的 Environment 用 Environment::next_id() 取全新 id。",
    "保存（format::save）先写同目录临时文件并 sync_all：overwrite 为真时用 persist 原子替换，否则用 persist_noclobber 拒绝覆盖已有文件。encode 先从文档取出各节点网格与 environment 再校验，写盘前把清单 JSON 反序列化回来再跑一次 validate，避免 serde 把非有限浮点编码成 null 后覆盖有效工程；写入失败不会破坏原有工程文件。",
    "加载（format::load）核对魔数、清单长度与 validate 后才读网格，读取顶点与索引并重算 AABB（组合节点的 AABB 重置为含原点的空盒），随后读贴图像素与环境块，最后读到 gzip 校验尾并确认没有多余尾部数据才返回文档；损坏、截断、错误版本与带尾随数据的文件都会被拒绝。",
    "工程改动状态用 Stamp = (edit_revision, visual_signature, preview_quality) 表达：dirty() 比较 project.clean 与当前 stamp；needs_backup() 要求非 busy、preview 为空（未在拖动临时变换）、dirty 且 backed_up 不等于当前 stamp。",
    
    "崩溃草稿使用 studio3d-recovery 目录下 draft-{uuid}.q3d 文件：recovery_files 只接受 UUID 命名的 .q3d 普通文件并按修改时间倒序；每个文档独立槽位，新文档不会覆盖上一轮草稿；backup 写入后只保留最近 5 份。",
    "桌面端启动时把恢复目录里的草稿路径载入 project.previous，存在历史草稿时工具栏提供「恢复上次草稿」与「草稿目录」；订阅只在 persist_ui_prefs 为真且 needs_backup() 为真时每 30 秒发出 ProjectAction::Autosave；工具栏有「打开工程」「保存工程」「另存为」按钮与状态提示（未保存更改、读写中、已保存、草稿已自动保存、自动保存失败）。",
    "验证方法：往返测试把带内嵌贴图与环境光的工位场景保存后重新加载，逐字段比较 Document 并确认贴图像素、环境 diffuse 与 rgba16 一致而环境 id 改变，替换文档后撤销栈为空且 edit_revision 前进；损坏、截断、错误版本、循环父级与索引越界文件必须在写盘或加载时被拒且原有效文件字节不变；模拟重启读取草稿槽位，并验证读取期间发生的新编辑不会被旧草稿覆盖。", "Manifest::validate 另外拒绝带修改器的组合节点（报「组合不能有修改器」），清单中的网格条目对应节点的原始网格；重新打开工程后由修改器栈从原始网格重建求值网格，因此还能继续改参数。", "验证方法（修改器持久化）：保存带修改器栈与停用项的工程后读回，断言版本字节从 1 变为 2、modifiers 与求值网格顶点索引一致、base_mesh 面数是原始网格面数；移除全部修改器再保存后版本字节回到 1，重新加载后栈为空；旧版本只有 v1 的工程仍能正常打开。", "Scene3D::mesh_edit 标了 serde(skip)，顶点/边/面选区与编辑模式不写入工程文件；编辑后的基础网格按普通节点网格保存，重新打开后几何结果保留而处于退出网格编辑的状态（验证方法：修改器移除后挤出立方体顶面并保存、加载，比较顶点数组一致、面数保持挤出结果、mesh_edit 为空）。", "原生工程格式有 Q3D v1 / v2 / v3 三个版本魔数：v1 为 b\"Q3D\\0\\x01\\0\\0\\0\"（MAGIC），v2 为 b\"Q3D\\0\\x02\\0\\0\\0\"（STACK_MAGIC），v3 为 b\"Q3D\\0\\x03\\0\\0\\0\"（MODEL_MAGIC）；三者都后接 gzip 流（带 CRC32 校验），gzip 内先写 u32 小端长度的 JSON 清单（上限 16 MiB），再写各节点顶点（pos/normal/uv 共 8 个 f32 小端）、三角形索引（u32 小端）、贴图原始 RGBA8 像素与烘焙环境光 RGBA16F 预过滤数据；工程文件不内嵌路径、外部引用或可执行数据。load 接受三个魔数。", "带修改器的文档保存为 v2：encode 遇到 modifiers 非空的节点就切到 v2，校验求值网格后把节点网格换成 base_mesh() 只写原始网格，清单里保留每个节点的修改器类型、参数、顺序与启用状态；求值后的网格同样计入 512 MiB 预算（account_evaluated_mesh，超限报「工程修改器结果超过 512 MiB」）；没有任何修改器的文档仍写 v1。", "load 在 Manifest::validate 之后核对文件头版本与节点内容是否相符，且先于二进制网格与贴图分配：魔数为 v3（MODEL_MAGIC）时要求场景中至少有一个 needs_v3() 节点，否则报「Q3D v3 文件头与工程内容不符」；魔数为 v1/v2 时任何 needs_v3() 节点报「多边形、曲线和布尔关联需要 Q3D v3」；魔数为 v1 时任何带 modifiers 的节点报「修改器需要 Q3D v2 或 v3」。原因是 8 字节版本头位于 gzip 校验和之外，翻转一个比特就能把 v2 头变成 v3，必须用内容反向校验挡住版本头损坏的文件。", "replace_document 在读取期间场景或输入变化（stamp 不再相等、仍有拖动预览、或存在未提交的 numeric、rename 或修改器数值输入（modifier_input）草稿）时整次拒绝并保留当前工程，报「读取期间场景或输入已变化，已保留当前工程，请重试」；成功时递增 scene.revision 与 edit_revision，调用 bump_document_generation 递增 document_generation 与全部异步请求计数器（kernel_sync_request、env_request、image_texture_request、import_asset_request、asset_browser_request），清空撤销与重做栈及瞬态草稿，只有路径非空才把 project.clean 设为新 stamp，恢复出来的草稿作为未另存工程保持 dirty。"
  ];
  static summary = "建模工厂桌面端的原生 .q3d 工程持久化：Q3D v1/v2/v3 以魔数加 gzip(CRC32) 包裹 JSON 清单与二进制网格/贴图/环境块，保存用同目录临时文件原子替换并在写盘与加载两端校验结构、版本头与 512 MiB 容量预算，工程状态按 (edit_revision, visual_signature, preview_quality) 判脏并管理自动保存草稿槽位与重启草稿恢复，读取结果不会覆盖并发修改。";
  static provenance = [{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":9,"seq":9834,"note":"archivist update","updated_at":"2026-12-24T13:30:03.861610100+00:00"},{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":10,"seq":11009,"note":"archivist update","updated_at":"2026-12-24T13:43:12.131442500+00:00"},{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":14,"seq":15341,"note":"archivist update","updated_at":"2026-12-24T15:05:32.407179800+00:00"},{"task_id":"task_2c0bfe6923c8392734ca45a801521931","turn":7,"seq":892,"note":"archivist update","updated_at":"2026-12-26T05:02:17.324522300+00:00"}];
}
