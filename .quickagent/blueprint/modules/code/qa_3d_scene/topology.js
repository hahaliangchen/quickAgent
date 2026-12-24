export class HalfEdgeMeshEditing {
  static kind = "code-component";
  static domain = "code";
  static tags = ["rust","qa-3d-core","half-edge","topology","mesh-editing","weld","extrude","studio3d"];
  static anchors = [
    "crates/qa-3d-core/src/topology.rs",
    "crates/qa-3d-core/src/topology.rs::Element",
    "crates/qa-3d-core/src/topology.rs::Topology",
    "crates/qa-3d-core/src/topology.rs::HalfEdge",
    "crates/qa-3d-core/src/topology.rs::Topology::build",
    "crates/qa-3d-core/src/topology.rs::Topology::count",
    "crates/qa-3d-core/src/topology.rs::Topology::normal",
    "crates/qa-3d-core/src/topology.rs::MeshSelection",
    "crates/qa-3d-core/src/topology.rs::MeshSelection::vertices",
    "crates/qa-3d-core/src/topology.rs::MeshSelection::center",
    "crates/qa-3d-core/src/topology.rs::MeshSelection::world_center",
    "crates/qa-3d-core/src/topology.rs::MeshSelection::select",
    "crates/qa-3d-core/src/topology.rs::MeshSelection::expand",
    "crates/qa-3d-core/src/topology.rs::Scene3D::set_mesh_mode",
    "crates/qa-3d-core/src/topology.rs::Scene3D::elements_mut",
    "crates/qa-3d-core/src/topology/ops.rs",
    "crates/qa-3d-core/src/topology/ops.rs::Scene3D::deform",
    "crates/qa-3d-core/src/topology/ops.rs::Topology::extrude",
    "crates/qa-3d-core/src/topology/tests.rs",
    "crates/qa-3d-core/src/topology/tests.rs::manifold_cube_and_open_plane",
    "crates/qa-3d-core/src/topology/tests.rs::pot_ring_scales_at_seam",
    "crates/qa-3d-core/src/topology/tests.rs::extrude_cap_only_builds_perimeter_walls",
    "crates/qa-3d-core/src/topology/tests.rs::world_motion_respects_object_transform_and_rejects_collapsed_faces",
    "crates/qa-3d-core/src/topology/tests.rs::primitives_and_bad_indices",
    "crates/qa-3d-core/src/lib.rs::topology", "crates/qa-3d-core/src/topology/patch.rs", "crates/qa-3d-core/src/topology/patch.rs::MeshSelection::inset", "crates/qa-3d-core/src/topology/patch.rs::MeshSelection::fill", "crates/qa-3d-core/src/topology/patch.rs::MeshSelection::merge", "crates/qa-3d-core/src/topology/patch.rs::MeshSelection::remove_faces", "crates/qa-3d-core/src/topology/cut.rs", "crates/qa-3d-core/src/topology/cut.rs::MeshSelection::split", "crates/qa-3d-core/src/topology/reshape.rs", "crates/qa-3d-core/src/topology/reshape.rs::Scene3D::reshape", "crates/qa-3d-core/src/topology/reshape.rs::Topology::validate_fans", "crates/qa-3d-core/src/topology/reshape.rs::compact", "crates/qa-3d-core/src/topology/reshape_tests.rs", "crates/qa-3d-core/src/topology/ops.rs::Scene3D::publish_mesh"
  ];
  static rules = [
    "可编辑网格以几何顶点、三角面与半边三层表达：半边编号是 face * 3 + corner，Topology::build 先用 Weld 把渲染顶点按几何位置归并成 positions，再用 render_ids 把每个渲染顶点映射回几何顶点，因此 UV 或硬法线分裂出的多个渲染顶点共享同一个几何顶点 ID。",
    "程序化几何偶发的零面积三角面保留渲染数据但不作为可编辑面暴露（render_faces 只暴露有效面），可编辑元素数量由 Topology::count(Element) 给出；面法线 normal(id) 是三角面边向量的叉积归一化。",
    "Topology::build 拒绝超过 10 万顶点或 5 万三角面的基础网格，并校验索引非空、长度为 3 的倍数且都落在顶点范围内（报「无效网格索引」）；归并后没有任何三角面时报「没有可编辑的三角面」。",
    "MeshSelection 是会话级元素选区，记录 object、mode(Vertex/Edge/Face)、ids 与 Arc<Topology>；vertices() 把顶点、边或面编号展开成几何顶点集合，center() 取这些顶点坐标的算术平均，world_center(transform) 把中心经对象矩阵变换到世界空间。",
    "MeshSelection::select(ids, extend) 先校验所有编号小于当前模式的元素总数，越界报「元素编号越界，请刷新网格」；extend 为真时对每个编号反转选中状态（已选即取消），为假时整体替换选区。",
    "MeshSelection::expand 只接受恰好一个起始元素：面模式按相邻面法线点积 > 0.999999 沿孪生半边做区域生长；边模式沿指定局部轴（缺省 Y）收集同一坐标层上两端都在层内的边，要求每个顶点价数恰为 2 才能连成闭合截面，分叉或未闭合报「截面不闭合或有分叉，请改用多选」，选中的边不在该截面上时报「请选择与指定轴垂直的边」；顶点模式直接报「请选择边或面」。",
    "Scene3D::set_mesh_mode(Some(mode)) 要求已选中单个可见的非组合网格（否则报「请先选中一个网格」或「请选择单个可见网格」），同一对象重复切换模式复用缓存的 Arc<Topology>，换对象才重建拓扑；set_mesh_mode(None) 退出网格编辑模式，elements_mut() 在未进入模式时报「请先进入点、边或面编辑模式」。",
    "元素变形作用在节点的基础网格（source_mesh）副本上并随后重算修改器栈：Scene3D::deform 先用对象模型矩阵的逆把世界移动量换成局部向量，缩放要求至少两个几何顶点且倍率在 0.001..=1000，挤出要求面模式且距离绝对值在 1e-6..=10000，结果顶点坐标须在 ±1e6 内；写回前重建拓扑，变形使面塌陷或拓扑非法时报错且原网格保持不变。",
    "挤出只移动选区封盖并只为真正的边界半边生成侧壁：选区必须是同向共面且连续的面区（法线点积 > 0.999999），边界自接触报「选区边界自接触」，未覆盖全部选中面或没有边界报「请选择连续且有边界的面区」，挤出后总面数超过 5 万报「挤出后超过 5 万面」；封盖复用原面编号并保留原始 UV，侧壁四边形写 0..1 UV，最后删除未被索引引用的顶点并重排索引。",
    "移动与缩放元素按几何顶点 ID 匹配渲染顶点（positions 与 render_ids 配对），同一几何顶点分裂出的多个渲染顶点一起移动而各自 UV 与法线保留，因此模型接缝不会拉裂。",
    "验证方法：拓扑单测从默认立方体断言几何顶点 8、边 18（含三角化对角线）、三角面 12，并检查半边满足 twin 互反、next 起点等于对侧半边起点、沿 next 三次回到自身；开放平面恰有 4 条无孪生半边的边界；工位预设红陶花盆口沿（局部 y = 0.458）扩选得到整圈闭合边环，放大后首尾接缝位置重合而 UV 保持独立；共面双三角面挤出只在外周生成侧壁且法线朝外；对象带旋转与非等比缩放时世界位移与局部移动一致，塌陷或非有限参数的变形被拒绝且原网格不变。", "改变邻接关系的几何命令（InsetFaces/SubdivideEdges/LoopCut/MergeVertices/FillHole/DeleteFaces）统一经 Scene3D::reshape 执行：在节点基础网格副本上改写，先校验所有顶点有限且坐标在 ±1e6，重建 Topology::build，要求重建面数等于网格三角面数（否则「编辑会产生退化面，请调整选区或参数」），再跑 validate_fans()，把目标解析成 Element 与编号集合并经 publish_mesh 重算修改器栈后发布；修改器或拓扑任何一步失败都保留原网格与原选区。", "validate_fans() 补足 twin 检查：除重复三角面外，沿每个面扇遍历半边并标记被访问顶点，若同一几何顶点出现在互不相连的面扇上（pinch、非流形顶点）就报错，挡住合并与删面产生的自接触拓扑。", "内插 InsetFaces 要求面模式、同向共面连续选区（法线点积 > 0.999999）、边界是单一闭环（不支持带孔区域）且区域为凸（边界相邻边满足 a×b·n >= -1e-6 且 a·b > -0.999999），宽度须在 1e-6..=10000；内环顶点取相邻两条向内偏移直线的交点 p + n×(a+b) × distance/(1+a·b)，因此不同长度的边得到相同内插宽度而不是径向缩放；随后检查内边是否相交与内部面是否翻转，新增面数上限为既有面数加 2×环长不超过 5 万；封盖复用原面编号并按重心坐标把原面 UV 插值到新内环顶点，完成后仍选中原内面以便继续挤出。", "边细分与环切共用 cut.rs 的一致性切分：焊接后的 positions 决定连通关系、渲染顶点端点决定插值，因此跨 UV 缝或硬边的边在两侧各生成一个渲染顶点并分别插值法线与 UV；按三角面内被切边数（1/2/3）把它重划为 2/3/4 个子面，切分后总面数超过 5 万报错；普通细分把每条选中边按中点切分并选中全部子边，环切只切截面上的边并只选中新截面边。", "环切 LoopCut 的 section 只接受恰好一条种子边（否则报「请选择一条跨越切面的边」），ratio 须在 0.001..=0.999；缺省轴取种子边两端坐标差最大的局部轴，切面位置 level = min + |Δ| × ratio，从种子边相邻面出发沿 twin 传播收集与切面相交的边，因此会一并切断三角化对角线并且只处理种子所在连通分量；要求每个被访问面恰有两条跨越边，遇到开放边界（无孪生半边）报「截面遇到开放边界，不能形成闭环」，切面正好穿过现有顶点报「切面正好经过现有顶点，请调整比例」。", "顶点合并 MergeVertices 要求顶点模式且至少两个顶点，被选顶点还必须由边连成单一连通集合（否则「仅能合并由边相连的顶点」）；顶点统一移到 center() 的算术平均位置，移除含两个及以上被合并顶点的退化面，其余含被合并顶点的面要求叉积法线仍与原法线同向（否则「合并会导致面翻转或退化」），若整个连通区域都被移除报「合并会移除整个连通区域」；受影响渲染顶点按相邻面法线重算并保持与原法线同向，compact() 只删除未被索引引用的渲染顶点、不焊接 UV 缝与硬法线，合并后选区指向合并顶点。", "删除面 DeleteFaces 要求面模式且不能移除整个网格（报「不能移除整个网格」）；删除后经 compact() 重排索引，并把新暴露的边界边收集成新选区，选区模式自动切换到边，可直接接着补面或环选。", "补面 FillHole 要求边模式，把全部无孪生半边反向建成边界图，只接受单条孔边或一个完整孔环（否则报「请选择单条孔边或一个完整孔环」），孔边数超过 512 报错；要求边界共面（相对中心平面的偏差不超过 extent×1e-5，否则「仅能补平面孔」），用多边形面积向量求法线，使新面绕序与旧边界相反，并拒绝在已填充平面片的外轮廓上重复封盖（「边界内已有面，不能重复封盖」）；新面按耳切法三角化（跳过非凸或内含其他环顶点的耳，失败报「无法三角化，请检查孔的边界」），新顶点以法线 n 与首边方向建立平面 0..1 UV 并以 n 为法线，完成后选中新生成的面。", "验证方法：reshape 回归从默认立方体的面/边/顶点选区出发，断言内插后外壳仍闭合、内环顶点坐标符合预期并保留原面选区，随后负向挤出仍闭合；单边细分在 UV 缝两侧产生位置相同但法线或 UV 不同的两个渲染顶点，全部边细分后选中全部子边；合并两个相邻顶点后几何顶点减一且外壳仍闭合；环切只跟种子所在分量并选中闭合截面；删除整个面后只选一条新边界边即可补回闭合外壳；非有限宽度、过宽内插、与切面平行的种子边、非连通顶点合并都会被拒绝且原网格与原选区不变。"
  ];
  static summary = "qa-3d-core 的半边网格拓扑与元素编辑引擎：Topology 把渲染顶点经 Weld 归并为几何顶点后建立三角面与半边（编号 face*3+corner），MeshSelection 按顶点、边、面模式维护会话级选区，支持共面区域生长、轴向闭合截面扩选，以及改变邻接关系的 reshape 编辑（面内插、边细分、闭合截面环切、顶点合并、删除面、平面孔补面）；所有几何改写都在基础网格副本上完成后重建拓扑、检查流形与退化面再经 publish_mesh 发布，失败时保留原网格与原选区。";
  static provenance = [{"task_id":"task_555ac2d41b13705a7d085ac86bac3aee","turn":11,"seq":12018,"note":"archivist update","updated_at":"2026-12-24T13:58:08.130760900+00:00"}];
}