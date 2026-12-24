export class ModifierStack {
  static tags = ["qa-3d-core","modifier-stack","non-destructive","geometry","serde","validation","mesh-budget","qa-3d-scene"];
  static kind = "code-component";
  static anchors = ["crates/qa-3d-core/src/modifier.rs","crates/qa-3d-core/src/modifier.rs::Modifier","crates/qa-3d-core/src/modifier.rs::StackItem","crates/qa-3d-core/src/modifier.rs::Modifier::validate","crates/qa-3d-core/src/modifier.rs::Modifier::evaluate","crates/qa-3d-core/src/modifier.rs::copies","crates/qa-3d-core/src/modifier.rs::budget","crates/qa-3d-core/src/modifier.rs::SceneNode::base_mesh","crates/qa-3d-core/src/modifier.rs::SceneNode::set_modifiers","crates/qa-3d-core/src/modifier.rs::SceneNode::change_stack","crates/qa-3d-core/src/modifier/surface.rs","crates/qa-3d-core/src/modifier/surface.rs::Weld","crates/qa-3d-core/src/modifier/surface.rs::normals","crates/qa-3d-core/src/modifier/surface.rs::Topology","crates/qa-3d-core/src/modifier/surface.rs::subdivide","crates/qa-3d-core/src/modifier/surface.rs::solidify","crates/qa-3d-core/src/modifier/tests.rs","crates/qa-3d-core/src/scene.rs::SceneNode","crates/qa-3d-core/src/lib.rs::modifier", "crates/qa-3d-core/src/topology.rs"];
  static rules = [
    "修改器是对象本地的有序栈：SceneNode 用 serde(skip) 的 source_mesh 保存原始网格、modifiers 保存 StackItem（enabled 加 modifier），每次求值都从 base_mesh() 重新计算并整体替换 mesh，渲染、拾取、测量与 GLB/OBJ 导出只读求值后的 mesh；组合节点添加修改器报「请选择具体网格，组合不能添加修改器」。",
    "Modifier 用 serde(tag=\"kind\", snake_case, deny_unknown_fields) 表达六种修改器（bevel/weighted_normal/subdivision/solidify/mirror/array），label() 给出中文名；参数在 Modifier::validate 统一校验：Bevel 宽度 1e-5..=100 且分段 2..=12，WeightedNormal 权重 0..=100，Subdivision 级别 1..=3，Solidify 厚度 1e-5..=100，Mirror 偏移绝对值不超过 10000，Array 数量 2..=64 且间距绝对值在 1e-5..=10000。",
    "预算保护写在求值路径上：每个物体最多 16 个修改器（MAX_STACK），单次结果不超过 50 万顶点与 50 万三角面（MAX_VERTICES/MAX_FACES，budget() 与 copies() 检查）；SceneNode::set_modifiers 先在局部 MeshData 上跑完整栈并校验网格有效性（索引是 3 的倍数、索引在顶点范围内、所有分量有限），全部成功才替换 mesh、source_mesh 与 modifiers，失败时节点、revision 与撤销栈保持不变。",
    "移除整个栈时把 source_mesh 取回 mesh 并清空 modifiers，原始顶点与 UV 逐字节恢复；停用某条修改器同样从原始网格重新求值，不会在上一次结果上叠加误差。",
    "Bevel 只接受原始长方体拓扑：要求顶点数为 24、索引序列与 box_mesh(尺寸) 相同且 UV 一致，用 beveled_box_mesh 按包围盒尺寸重建并保持原中心；宽度不能超过短边 49%，其他形状报「倒角仅支持原始长方体，请将倒角移到栈首或选择未倒角的立方体」，不把任意网格按包围盒近似倒角。",
    "WeightedNormal 只调整法线不改顶点位置：Weld 按包围盒最大边 ×1e-6 把重合位置视作同一几何顶点，按面积加权求和并按角落夹角分摊，避免三角剖分对角线与接缝处的偏差，最后归一化。",
    "Subdivision 在焊接后的三角拓扑上做 Loop 细分：边界顶点用 0.75×自身 + 0.125×两个边界邻居，内部点用 Loop beta 权重，边界出现非 0/2 条边的分叉时报「边界存在分叉，无法细分」；UV 在每个 UV 图表自己的拓扑里线性细分，每级结束用 normals 重算法线。",
    "Solidify 保留原外表面并生成反转的内壳（按位置焊接的法线偏移 thickness），只对没有对面三角形的真实边界边生成独立顶点的侧壁四边形与 0..1 UV；边界退化到无法求法线时报「边界无法生成侧壁」，不处理曲面自相交。",
    "Mirror 与 Array 共用 copies() 生成真实几何副本：Mirror 沿指定轴按 2×offset − pos 反射并把法线对应分量取反，同时交换三角形后两个顶点保持绕序；Array 按 k×offset 沿轴平移复制；两者只重算 AABB，不做接缝焊接或布尔合并。",
    "栈编辑命令由 SceneNode::change_stack 处理：AddModifier 追加启用项，UpdateModifier 与 SetModifierEnabled 按 index 改项（越界报「修改器不存在」），MoveModifier 要求两个下标都在栈内（否则「修改器位置无效」）后 remove + insert，RemoveModifier 按下标删除，ApplyModifiers 把当前求值结果烘焙成新原始网格并清空 modifiers，且要求栈非空且没有停用项（否则报「请先启用或移除停用的修改器」）。",
    "验证方法：修改器单测用默认立方体验证关闭或移除最后一条修改器后顶点与索引回到基准，验证加权法线保持顶点坐标并让共面法线朝上，验证 Loop 细分焊接接缝且边界不塌陷，验证平面实体化得到闭合壳且三角形绕序朝外法线，并验证不兼容或超限的栈失败后 revision 与网格输出不变。", "Weld 被网格拓扑编辑复用：Topology::build 用同一容差（包围盒最大边 × 1e-6）把渲染顶点归并成几何位置表与渲染 ID 映射，因此加权法线的焊接与顶点/边/面编辑对「同一几何顶点」的判定一致。",
  ];
  static summary = "qa-3d-core 的非破坏性修改器栈：SceneNode 分离原始网格（source_mesh）与求值网格（mesh），按有序 StackItem 从原始网格重算，首批提供 Bevel、WeightedNormal、Subdivision、Solidify、Mirror、Array 六种修改器，带参数校验、16 条栈上限与 50 万顶点/面预算，失败时整体不落地。";
  static provenance = [{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":10,"seq":11009,"note":"archivist update","updated_at":"2026-12-24T13:43:04.454657500+00:00"}];
}
