export class LocalUiMetadataPersistence {
  static tags = ["desktop-iced","persistence","sidebar-cache","state-refresh","iced"];
  static kind = "code-component";
  static domain = "code";
  static anchors = [
    "desktop-iced/src/main.rs",
    "desktop-iced/src/app/sidebar_cache.rs",
    "desktop-iced/src/app/update_shell.rs",
    "desktop-iced/src/app/update_chat.rs", "desktop-iced/src/app/sidebar_cache.rs::SidebarCache::save", "desktop-iced/src/main.rs::QuickAgentApp::restore_sidebar_cache"
  ];
  static rules = [
    "桌面端界面由 desktop-iced（Rust/iced）实现，frontend/ 下的 React 代码属于 Web 前端；桌面端交互与持久化只在 desktop-iced 里做，不要按 React 前端推断。",
    "桌面端本地文件统一落在 desktop_data_dir() 下（如 iced-crash.log、SidebarCache 的缓存文件）；QuickAgentApp 持有 sidebar_cache: Option<SidebarCache>，启动后由 restore_sidebar_cache 恢复。",
    "SidebarCache 在远程内核模式（QUICKAGENT_KERNEL_URL）下整体不读不写；纯本地 UI 元数据不要照抄这个跳过条件，否则连远程内核时重启即失。",
    "TasksRefreshed 会用 client.list_tasks(120) 的结果整批替换 state.tasks（desktop-iced/src/app/update_shell.rs、desktop-iced/src/app/update_chat.rs），挂在 TaskItem 上的字段每次刷新都会丢；跨刷新要保留的按 task 元数据存在 AppRuntime 的旁路 map 里，刷新时剪掉已不存在的 task_id。", "SidebarCache::save 不是整对象序列化，而是逐字段重建 TaskItem（task_id/title/prompt/model/workspace/status/kind/parent_task_id 等），其余字段靠 ..TaskItem::default() 填默认；给 TaskItem 新增字段时必须在这个白名单里同步克隆，否则缓存 JSON 里会被静默写成空值。", "冷启动会先用本地快照渲染侧栏：restore_sidebar_cache 在连内核前把 iced-sidebar-v1.json 里的 projects/tasks 直接塞进 state，直到第一批 TasksRefreshed（client.list_tasks(120)）回来才被内核数据替换；内核连不上时快照就是侧栏唯一数据源。", "TaskItem 字段带 #[serde(default)]，旧版本缓存 JSON 缺少新增键时反序列化为空值而不是报错，所以白名单漏字段表现为冷启动静默丢数据而非启动崩溃；缓存读取上限 512KB，保存时最多 TASK_LIMIT=120 条并把 title/prompt 截断到 160 字符。", "侧栏快照存在的根本原因是 iced 的启动顺序：boot() 同步返回 (app, Task) 会立刻渲染第一帧，而内核连接在 Task::perform 的异步流程里（KernelClient::connect → 内嵌模式下 EmbeddedKernel::start(options).await 起 SQLite/插件/路由 → http_addr().await 取地址）；在 Message::KernelConnected 之前 state.client 一直是 None、list_tasks 等接口无处可调，所以快照在 boot() 里同步读盘、赶在第一帧前渲染侧栏，并在 KernelConnected(Err) 时充当侧栏唯一数据源。不要把它当成可随手删掉的重复缓存：删掉后须接受首帧侧栏骨架屏、内核连不上时侧栏永远为空。", "侧栏快照只是冷启动画布，不是第二个数据源：StartupSidebar / TasksRefreshed 每次都整批覆盖 state.tasks，没有任何合并逻辑。", "SidebarCache::save 超出 MAX_BYTES 直接放弃写入、load 解析失败退回空快照，两条路径都是静默的；尚未实施的提案是至少各留一条日志，并把 save() 的逐字段重建改为对不持久化字段标注 serde skip、其余字段自动序列化，从根上避免新增 TaskItem 字段静默丢失。"
  ];
  static summary = "desktop-iced 的本地 UI 元数据落盘与状态保持约定：桌面端是 iced 而非 React，文件放 desktop_data_dir()，SidebarCache 的远程内核跳过条件不可照搬，TaskItem 上的字段会被 TasksRefreshed 整批替换冲掉，且 SidebarCache::save 逐字段白名单重建 TaskItem，新字段不加入白名单会在冷启动快照里静默丢失。冷启动快照的存在是因为 iced boot() 同步渲染第一帧而内核连接是异步 Task，快照赶在第一帧之前提供侧栏内容并在内核连不上时充当唯一数据源，且每次刷新整批覆盖、不做合并；快照读写失败目前是静默的。";
  static provenance = [{"task_id":"task_bca592dd96e4a9cbb05092e9d996d257","turn":7,"seq":5367,"note":"archivist update","updated_at":"2026-12-25T05:58:10.656879443+00:00"},{"task_id":"task_bca592dd96e4a9cbb05092e9d996d257","turn":10,"seq":6296,"note":"archivist update","updated_at":"2026-12-25T06:03:25.730283746+00:00"}];
}
