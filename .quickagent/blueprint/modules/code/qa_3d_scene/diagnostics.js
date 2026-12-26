export class SceneGeometryLint {
  static kind = "code-component";
  static domain = "code";
  static tags = ["rust","qa-3d-core","diagnostics","lint","watertight","contact-graph","bvh","assembly","studio3d"];
  static anchors = [
    "crates/qa-3d-core/src/diagnostics.rs",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::NodeLintItem",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::ContactEdge",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::SceneLintReport",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::count_connected_shells",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::PreparedNode",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::lint_scene",
    "crates/qa-3d-core/src/diagnostics/scene_lint.rs::tests::lint_scene_detects_stacked_contacts_floating_parts_intersections_and_multi_shells",
    "crates/qa-3d-core/src/spatial/surface.rs::WorldTri",
    "crates/qa-3d-core/src/spatial/surface.rs::TriBvh",
    "crates/qa-3d-core/src/spatial/surface.rs::query_pair_surface",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/editing.rs::Studio3DState::agent_tool",
    "desktop-iced/crates/qa-iced-state/src/state/studio3d/editing.rs::tests::batch2_select_semantic_and_lint_scene_end_to_end_via_agent_tools",
    "src/server/builtin_plugins/studio3d/mod.rs::tests::studio3d_tools_schema_exposes_select_semantic_and_lint_scene"
  ];
  static rules = [
    "整场几何体检由 qa-3d-core 的 diagnostics/scene_lint.rs 提供：lint_scene(scene, contact_tolerance_m, include_hidden) -> SceneLintReport 遍历 scene.tree_rows()，跳过组合节点与（include_hidden 为假时的）隐藏节点，diagnose_node 返回 Err 的节点也直接跳过且不出现在报告里；每节点基础项（watertight、open_edges、non_manifold_edges、degenerate_triangles、non_planar_faces、inverted_winding）来自 diagnose_node，体检只追加 connected_shells、ground_gap_y/grounded/sinking、contact_count 与 issues 文案。",
    "接触容差 contact_tolerance_m 非有限时回退 0.002 m，否则 clamp 到 1e-5..=0.5；ground_gap_y 取节点世界 AABB 的最小 y（世界顶点由节点 transform 变换得到），ground_gap_y < -tol 记为 sinking，<= tol 且不 sinking 记为 grounded；报告里的 ground_gap_y 与 surface_distance 都按 1e-5 四舍五入。",
    "count_connected_shells(mesh) 用 1e-5 m 网格量化位置焊接顶点后以并查集统计连通分量：索引越界或焊接后顶点重复的三角形被跳过，只有通过有效三角的焊接顶点才计入分量数；结果大于 1 时该节点进入 multi_shell_nodes 并在 issues 追加浮壳说明。",
    "两两接触图先按 AABB 粗筛：各轴间隙向量（a.min.max(b.min) − a.max.min(b.max)）的长度超过 tol 即跳过；通过粗筛的对再经 spatial::surface 的 TriBvh 与 query_pair_surface 做精确表面测距，intersecting 记为 Relation::Intersecting 并计入 intersecting_pairs，否则表面距离 <= tol 记为 Relation::Touching；每条 ContactEdge 记录两端 node id 与名称、relation、surface_distance、intersecting 以及最近见证点 closest_a/closest_b，并累加两端节点的 contact_count。",
    "悬空孤件（floating_nodes）是 ground_gap_y > tol 且接触邻接为空的节点；在接触图上做 BFS 得到连通组件，组件内没有任何 ground_gap_y <= tol 的节点时整组进入 ungrounded_components；两类问题都会写入对应节点的 issues 文案。",
    "overall_healthy 要求同时满足：无拓扑问题（非水密、非流形边、退化三角面、反转绕序任一）、无穿模对、无悬空孤件、无未接地组件、无穿地节点；多浮壳只进 multi_shell_nodes 与 issues，不单独否定健康结论；summary 在健康时汇报节点数与接触边数，否则按各类问题逐项汇总。",
    "精确测距引擎复用 spatial::surface：WorldTri、TriBvh、SurfaceQuery 与 query_pair_surface 以 pub(crate) 暴露给 diagnostics，体检模块不自带测距实现。",
    "桌面端 studio3d__lint_scene 工具在 Studio3DState::agent_tool 中执行：参数 contact_tolerance 缺省 0.002 且必须有限并落在 1e-5..=0.5（否则报「contact_tolerance 需在 0.00001..=0.5 米之间」），include_hidden 默认为 false；体检跑在 evaluated_interactive_scene() 上，因此动画帧与物理预览姿态同样受检，结果额外附带 revision、evaluated_frame 与 physics_preview_active。",
    "验证方法：scene_lint::tests::lint_scene_detects_stacked_contacts_floating_parts_intersections_and_multi_shells 覆盖堆叠接触、悬空件、穿模与多浮壳；桌面端 batch2_select_semantic_and_lint_scene_end_to_end_via_agent_tools 经 agent_tool 调用 lint_scene 断言悬空节点、接触边与接地后的健康结论变化。"
  ];
  static summary = "qa-3d-core 的整场确定性几何体检与装配接触图：diagnostics/scene_lint.rs 的 lint_scene 在 diagnose_node 的节点诊断之上补出水密性、连通浮壳计数、贴地间隙 ground_gap_y 与穿地判定，并用 AABB 粗筛加 BVH 精确表面测距构建两两接触/穿模边，识别悬空孤件与未接地连通组件，输出 SceneLintReport；桌面端经 studio3d__lint_scene 工具在求值后的交互场景上执行。";
}