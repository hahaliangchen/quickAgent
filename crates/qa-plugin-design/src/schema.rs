//! JSON tool schemas for the built-in `design` (Vector / SVG / UI / Tiled Raster) plugin.

use serde_json::{Value, json};

fn paint_stroke_item() -> Value {
    json!({
        "type": "object",
        "properties": {
            "points": {
                "type": "array",
                "description": "同一笔全部用 [x,y] 或全部用 [x,y,pressure]。压力 0..1 沿弧长线性插值，同时控制半径和流量，0 提笔；有压力时默认关闭预设 taper，可显式开启。",
                "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 },
                "minItems": 1
            },
            "flow": {
                "type": "object", "additionalProperties": false,
                "description": "流线笔专用。先选形态再覆盖参数；起锋长度=peak-plateau/2，收锋长度=1-peak-plateau/2，均须非负。可独立叠加提按、转锋。",
                "properties": {
                    "shape": { "type": "string", "enum": ["leaf", "long_leaf", "drop", "one_way", "wave"], "description": "柳叶（默认）、长柳叶、水滴、单向、波动" },
                    "peak": { "type": "number", "minimum": 0, "maximum": 1, "description": "最宽段中心的弧长位置" },
                    "plateau": { "type": "number", "minimum": 0, "maximum": 1, "description": "等宽段长度比例" },
                    "curve": { "type": "number", "minimum": 0.5, "maximum": 3, "description": "渐宽指数，越大展开越晚" },
                    "ink": { "type": "number", "minimum": -1, "maximum": 1, "description": "0 匀色，负值宽处淡，正值宽处深" }
                }
            },
            "pressure_profile": {
                "type": "array",
                "description": "仅搭配二维 points：[弧长比例,压力] 数组，两者均为 0..1，位置严格递增，区间外保持端点值。如 [[0,0],[0.35,1],[0.6,0.2],[0.8,0.9],[1,0]]。",
                "items": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 1 }, "minItems": 2, "maxItems": 2 },
                "minItems": 1
            },
            "preset": {
                "type": "string",
                "description": "画笔预设名（可选，默认 ink_pen）。支持内置预设（ink_pen / flow_line / soft_airbrush / charcoal_pencil / pencil_hatch / cross_hatch / smudge_blender / impasto_mix / palette_knife / flat_painter / bristle_rake / foliage_scatter / marker_chisel / watercolor / clean_water / calligraphy / sparkle_scatter / soft_eraser）以及已安装的 Krita/PS 扩展笔刷名"
            },
            "turn_deg": { "type": "number", "minimum": -180, "maximum": 180, "description": "单笔往返转锋：从 angle_deg 平滑转到中段 angle_deg + turn_deg，再回正。与 angle_profile 二选一。" },
            "angle_profile": {
                "type": "array", "minItems": 1,
                "description": "按弧长的绝对笔尖角度 [[位置0..1,角度-360..360],...]，位置递增，线性插值，区间外保持端值。例 [[0,0],[0.5,90],[1,0]]。转锋支持 flow_line、charcoal_pencil、ink_pen、soft_airbrush、marker_chisel、calligraphy、flat_painter。建议 roundness=0.22、taper=false，可独立叠加压感。",
                "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }
            },
            "angle_deg": { "type": "number", "description": "笔尖/排线角度（-90..90）" },
            "spacing": { "type": "number", "description": "排线疏密 / 笔触间距（0.08..2.0）" },
            "roundness": { "type": "number", "description": "笔尖扁圆度 0.15..1.0" },
            "grain": { "type": "number", "description": "画布肌理强度 0.0..1.0" },
            "scatter": { "type": "number", "description": "散布抖动 0.0..2.5" },
            "wet_mix": { "type": "number", "description": "湿混 0..1：内置 watercolor 为笔内湿纸渗色与花椰菜回流（0 保持干叠）；clean_water 为清水润化推色强度；油画笔为 Oklab 沾色比例" },
            "water_load": { "type": "number", "description": "水彩笔腹含水量 0.0..1.0（watercolor / clean_water 专用：低值出枯笔飞白颗粒，高值出通透扩散与回流水痕）" },
            "watercolor_style": {
                "type": "string", "enum": ["clear", "traditional", "granulating", "wet_on_wet", "dry_brush"],
                "description": "内置 watercolor 材质：清透、传统、重颗粒、湿画法、干笔。先应用材质，再覆盖单笔参数。"
            },
            "backrun_strength": { "type": "number", "minimum": 0, "maximum": 1, "description": "回流强度，0 关闭水痕" },
            "backrun_scale": { "type": "number", "minimum": 0, "maximum": 1, "description": "回流尺度，小值为细密龟裂，大值为大块水花" },
            "sediment": { "type": "number", "minimum": 0, "maximum": 1, "description": "颜料沉积强度" },
            "wet_edge": { "type": "number", "minimum": 0, "maximum": 1, "description": "湿边积色强度" },
            "capillary": { "type": "number", "minimum": 0, "maximum": 1, "description": "毛细扩散，湿画时向笔尖外渗，0 关闭外渗" },
            "paper_roughness": { "type": "number", "minimum": 0, "maximum": 1, "description": "局部纸张粗糙度，影响颗粒和飞白" },
            "pigment_depletion": { "type": "number", "description": "水彩单笔颜料消耗 0.0..1.0（watercolor 专用：越大则一笔从笔腹浓润自然渐淡至笔尾枯笔飞白）" },
            "hue_jitter": { "type": "number", "description": "色彩动态：每印章色相微抖动度数 0.0..30.0（推荐 3..7 去塑料感）" },
            "value_jitter": { "type": "number", "description": "色彩动态：明度微抖动 0.0..0.35（推荐 0.04..0.09）" },
            "dry_edge": { "type": "number", "description": "干笔飞白破碎边缘强度 0.0..1.0（推荐 0.3..0.65）" },
            "color": { "type": "string", "description": "画笔颜色 Hex（默认 #1D9E75）" },
            "radius": { "type": "number", "description": "画笔半径 px（可选，覆盖预设默认）" },
            "hardness": { "type": "number", "description": "笔刷硬度 0.0..1.0（可选）" },
            "opacity": { "type": "number", "description": "笔刷流量/不透明度 0.05..1.0（可选）" },
            "taper": { "type": "boolean", "description": "是否启用「两头轻起轻收」压感与不透明度渐隐（炭笔/擦笔默认 true，可彻底避免排线梳齿与方头切口）" },
            "alpha_lock": { "type": "boolean", "description": "单笔覆盖图层级 alpha_lock 开关（可选）" },
            "erase": { "type": "boolean", "description": "是否为橡皮擦（默认 false）" }
        },
        "required": ["points"]
    })
}

pub(super) fn tool_definitions() -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "design__inspect",
            "description": "查看工作区内 .svg 或 .qdesign 设计稿的画板尺寸、背景色、完整图层树（id/名称/类型/位置尺寸/可见性/混合模式/文本或路径点数）及可选 SVG 源码。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "工作区相对路径或绝对路径（.svg / .qdesign）" },
                    "include_svg": { "type": "boolean", "description": "是否附带导出后的标准 SVG 源码（默认 false）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__create_document",
            "description": "新建 .svg 或 .qdesign 设计稿，可选内置模板（vector_leaf_icon / ui_dashboard_card / mobile_app_screen / blank_svg_512）或自定义画板尺寸与底色，并立即同步打开到绘图工作台。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标路径（以 .svg 或 .qdesign 结尾）" },
                    "template": {
                        "type": "string",
                        "enum": ["vector_leaf_icon", "ui_dashboard_card", "mobile_app_screen", "mobile_prototype_flow", "blank_svg_512"],
                        "description": "内置起步模板（默认 blank_svg_512）"
                    },
                    "name": { "type": "string", "description": "可选画板名称" },
                    "width": { "type": "number", "description": "可选画板宽度（像素）" },
                    "height": { "type": "number", "description": "可选画板高度（像素）" },
                    "background": { "type": "string", "description": "可选画板底色 Hex（如 #FFFFFF / #0F172A）" },
                    "paper_grain": { "type": "number", "description": "可选印刷级 3 尺度纸纹颗粒质感强度（0.0..1.0，默认 0.0；插画/画册风推荐 0.45~0.85）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__compose_svg",
            "description": "以标准 SVG（含 viewBox、线性渐变、圆角矩形、三次贝塞尔路径、文本与 data-qa-name 图层名）直接生成、覆盖或追加原生可编辑设计稿，落盘后实时刷新绘图工作台画布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .svg 或 .qdesign 文件路径" },
                    "svg": { "type": "string", "description": "完整 <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 W H\">...</svg> 源码" },
                    "mode": {
                        "type": "string",
                        "enum": ["create", "append"],
                        "description": "create=新建或整幅替换（默认）；append=把 SVG 解析出的图层追加到现有画稿顶层"
                    },
                    "name": { "type": "string", "description": "可选画板名称" },
                    "paper_grain": { "type": "number", "description": "可选 3 尺度印刷纸纹颗粒强度（0.0..1.0，插画/水彩风推荐 0.6~1.0）" }
                },
                "required": ["path", "svg"]
            }
        }),
        json!({
            "name": "design__add_layer",
            "description": "向设计稿新增单个原生可编辑图层（矩形/圆角卡片、椭圆、直线、三次贝塞尔路径、文本或 Krita 风格 64x64 分块位图图层），实时同步至绘图画布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .svg 或 .qdesign 文件路径" },
                    "kind": {
                        "type": "string",
                        "enum": ["rect", "ellipse", "line", "path", "text", "raster"],
                        "description": "图层类型"
                    },
                    "name": { "type": "string", "description": "图层名称（如 主按钮、图标曲线）" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "number" },
                    "height": { "type": "number" },
                    "radius": { "type": "number", "description": "rect 圆角半径（px）" },
                    "x1": { "type": "number", "description": "line 起点 X" },
                    "y1": { "type": "number", "description": "line 起点 Y" },
                    "x2": { "type": "number", "description": "line 终点 X" },
                    "y2": { "type": "number", "description": "line 终点 Y" },
                    "d": { "type": "string", "description": "path 的 SVG d 路径指令（如 M 40 40 C ... Z）" },
                    "closed": { "type": "boolean", "description": "path 是否闭合" },
                    "content": { "type": "string", "description": "text 文本内容" },
                    "font_size": { "type": "number", "description": "text 字号（默认 20）" },
                    "bold": { "type": "boolean", "description": "text 是否粗体" },
                    "align": { "type": "string", "enum": ["left", "center", "right"] },
                    "fill": { "type": "string", "description": "填充色 Hex（或 \"none\"）" },
                    "gradient": {
                        "type": "object",
                        "description": "线性渐变填充（优先于 fill）",
                        "properties": {
                            "from": { "type": "string" },
                            "to": { "type": "string" },
                            "start": { "type": "array", "items": { "type": "number" } },
                            "end": { "type": "array", "items": { "type": "number" } }
                        },
                        "required": ["from", "to"]
                    },
                    "stroke": { "type": "string", "description": "描边色 Hex（或 \"none\"）" },
                    "stroke_width": { "type": "number", "description": "描边线宽（px）" },
                    "dashed": { "type": "boolean", "description": "是否虚线描边" },
                    "opacity": { "type": "number", "description": "不透明度 0.0..1.0" },
                    "blend_mode": { "type": "string", "enum": ["normal", "multiply", "screen", "overlay", "color_dodge", "linear_dodge", "soft_light", "hard_light", "color_burn", "darken", "color", "luminosity"] },
                    "clip_to_below": { "type": "boolean", "description": "剪切蒙版：按下方基底图层（支持位图 Alpha 通道与矢量路径）裁剪本层" },
                    "filters": {
                        "type": "object",
                        "description": "非破坏性图层滤镜：{ blur_px, motion_blur_px, motion_blur_angle_deg, bloom_strength, bloom_radius, chromatic_aberration_px, hue_shift_deg, saturation, lightness, brightness, contrast, gradient_map (teal_orange|warm_sunset|cyber_neon|ink_monochrome|sakura_pastel|emerald_noir), gradient_map_strength }"
                    },
                    "text_style": {
                        "type": "object",
                        "description": "商业海报文字排版：{ font_style (sans|serif|display|mono), letter_spacing, line_height, vertical, stroke_color, stroke_width, glow_color, glow_radius }"
                    },
                    "layer_mask": { "type": "string", "enum": ["reveal_all", "hide_all", "invert", "remove"], "description": "图层黑白蒙版操作" },
                    "insert_index": { "type": "integer", "minimum": 0, "description": "可选插入层级索引（默认追加到最顶层）" }
                },
                "required": ["path", "kind"]
            }
        }),
        json!({
            "name": "design__update_layer",
            "description": "按 layer_id 或 layer_name 精确修改指定图层的位置、尺寸、填充/渐变、描边、圆角、文本、贝塞尔路径、透明度、混合模式、可见性或锁定状态。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string", "description": "目标图层 ID（优先匹配）" },
                    "layer_name": { "type": "string", "description": "目标图层名称（当未提供 layer_id 时按名称匹配）" },
                    "name": { "type": "string", "description": "重命名图层" },
                    "dx": { "type": "number", "description": "水平位移增量" },
                    "dy": { "type": "number", "description": "垂直位移增量" },
                    "x": { "type": "number", "description": "设置左上角 X" },
                    "y": { "type": "number", "description": "设置左上角 Y" },
                    "width": { "type": "number", "description": "设置宽度" },
                    "height": { "type": "number", "description": "设置高度" },
                    "radius": { "type": "number", "description": "设置矩形圆角" },
                    "d": { "type": "string", "description": "替换贝塞尔路径 d 字符串" },
                    "content": { "type": "string", "description": "修改文本内容" },
                    "font_size": { "type": "number", "description": "修改字号" },
                    "bold": { "type": "boolean", "description": "修改粗体" },
                    "align": { "type": "string", "enum": ["left", "center", "right"] },
                    "fill": { "type": "string", "description": "填充色 Hex 或 \"none\"" },
                    "gradient": {
                        "type": "object",
                        "properties": {
                            "from": { "type": "string" },
                            "to": { "type": "string" },
                            "start": { "type": "array", "items": { "type": "number" } },
                            "end": { "type": "array", "items": { "type": "number" } }
                        },
                        "required": ["from", "to"]
                    },
                    "stroke": { "type": "string", "description": "描边色 Hex 或 \"none\"" },
                    "stroke_width": { "type": "number" },
                    "dashed": { "type": "boolean" },
                    "opacity": { "type": "number" },
                    "blend_mode": { "type": "string", "enum": ["normal", "multiply", "screen", "overlay", "color_dodge", "linear_dodge", "soft_light", "hard_light", "color_burn", "darken", "color", "luminosity"] },
                    "clip_to_below": { "type": "boolean", "description": "剪切蒙版（支持位图 Alpha 通道与矢量路径基底）" },
                    "filters": {
                        "type": "object",
                        "description": "非破坏性图层滤镜：{ reset?: true, blur_px?: 0..64, motion_blur_px?: 0..64, motion_blur_angle_deg?: -180..180, bloom_strength?: 0..2, bloom_radius?: 2..64, chromatic_aberration_px?: 0..12, hue_shift_deg?: -180..180, saturation?: -1..1, lightness?: -1..1, brightness?: -0.5..0.5, contrast?: -0.5..0.5, gradient_map?: teal_orange|warm_sunset|cyber_neon|ink_monochrome|sakura_pastel|emerald_noir|none, gradient_map_strength?: 0..1 }"
                    },
                    "text_style": {
                        "type": "object",
                        "description": "商业海报文字排版：{ font_style?: sans|serif|display|mono, letter_spacing?: -6..48, line_height?: 0.8..3, vertical?: true|false, stroke_color?: Hex|none, stroke_width?: 0..24, glow_color?: Hex|none, glow_radius?: 0..48 }"
                    },
                    "layer_mask": { "type": "string", "enum": ["reveal_all", "hide_all", "invert", "remove"], "description": "添加/反相/移除图层黑白蒙版" },
                    "visible": { "type": "boolean" },
                    "locked": { "type": "boolean" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__delete_layer",
            "description": "按 layer_id 或 layer_name 删除设计稿中的一个或多个图层。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "layer_name": { "type": "string" },
                    "layer_ids": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__reorder_layer",
            "description": "调整图层前后叠放顺序（置顶/置底/上移/下移或指定索引）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "layer_name": { "type": "string" },
                    "position": { "type": "string", "enum": ["top", "bottom", "up", "down"] },
                    "index": { "type": "integer", "minimum": 0, "description": "直接移动到指定 0-based 索引（0=最底层）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__align_layers",
            "description": "将指定图层相对画板一键对齐（left/center_h/right/top/center_v/bottom/center）或将多个图层水平/垂直等距分布（distribute_h/distribute_v）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_ids": { "type": "array", "items": { "type": "string" }, "description": "目标图层 ID 列表（省略时作用于最后一个图层）" },
                    "align": {
                        "type": "string",
                        "enum": ["left", "center_h", "right", "top", "center_v", "bottom", "center", "distribute_h", "distribute_v"]
                    }
                },
                "required": ["path", "align"]
            }
        }),
        json!({
            "name": "design__paint_stroke",
            "description": "在 Krita 风格 64x64 稀疏分块位图图层上执行多段画笔/橡皮笔触绘制（若未指定位图图层则自动复用或新建一个位图图层），并实时刷新绘图画布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string", "description": "可选目标位图图层 ID" },
                    "layer_name": { "type": "string", "description": "可选新建/匹配位图图层名" },
                    "note": { "type": "string", "description": "强烈推荐：1 句简短中文过程解说（直接显示在画布实时标注上，告诉用户这一批笔触在刻画什么美术关系，如「卡实正方体前棱与球底接触缝」）" },
                    "alpha_lock": { "type": "boolean", "description": "是否开启「锁定透明像素」（默认 false）。开启后所有笔触只在当前图层已有不透明底形内部上色，绝不溢出外轮廓，适合给石膏几何体、脸部或服装底形做大面积排线铺调而不产生毛边。" },
                    "strokes": {
                        "type": "array",
                        "description": "笔触数组",
                        "items": paint_stroke_item(),
                        "minItems": 1
                    },
                    "preview": {
                        "oneOf": [
                            { "type": "boolean" },
                            {
                                "type": "object",
                                "properties": {
                                    "mode": {
                                        "type": "string",
                                        "enum": ["compare", "before_after", "ref_compare", "local", "full"],
                                        "description": "预览模式：compare（默认：传 reference_path 时输出「参考图局部 | 当前局部」并排对比，否则输出「落笔前 | 落笔后」局部并排对比）；before_after（强制前后对比）；ref_compare（参考图对比）；local（当前局部特写）；full（全画板缩略图）"
                                    },
                                    "rect": {
                                        "type": "array",
                                        "items": { "type": "number" },
                                        "minItems": 4,
                                        "maxItems": 4,
                                        "description": "可选画板裁剪区域 [x, y, w, h]；省略时自动围绕本次笔触外接框加 padding 裁剪"
                                    },
                                    "padding": {
                                        "type": "number",
                                        "description": "自动裁剪四周留白 px（默认 48，范围 8..256）"
                                    },
                                    "max_size": {
                                        "type": "integer",
                                        "description": "单面板最大边长 px（默认 384，范围 128..640）"
                                    },
                                    "reference_path": {
                                        "type": "string",
                                        "description": "可选工作区内参考图路径；compare / ref_compare 模式下将同比例参考区域与当前画布局部左右并排对比"
                                    },
                                    "save_path": {
                                        "type": "string",
                                        "description": "可选将本次局部预览 PNG 额外保存到工作区相对路径"
                                    },
                                    "grid": {
                                        "type": "boolean",
                                        "description": "是否叠加轻量 4x4 比例辅助线（默认 false）"
                                    }
                                }
                            }
                        ],
                        "description": "轻量自动局部视觉回传（推荐每落 10~30 笔关键结构或明暗笔触时开启 preview: true）。会在本次调用中渲染低分辨率局部对比图并自动注入下一步视觉上下文，无需额外调 export_png + register_image + analyze_images，同时返回 artifact_id。"
                    }
                },
                "required": ["path", "strokes"]
            }
        }),
        json!({
            "name": "design__export_png",
            "description": "使用纯 Rust tiny-skia 将 .svg 或 .qdesign 设计稿高清渲染导出为 PNG 图片，便于交付或交给视觉工具核验构图。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "源 .svg 或 .qdesign 路径" },
                    "output_path": { "type": "string", "description": "可选输出 .png 路径（默认同目录同名 .png）" },
                    "scale": { "type": "number", "description": "缩放倍率 0.5..4.0（默认 2.0，即 @2x 高清）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__focus_view",
            "description": "像人操作一样实时操控桌面端「矢量绘图与 UI 设计」工作台界面：自动切换至绘图页、打开指定画稿、选中某图层、切换工具（select/direct_select/pen/pencil/rect/ellipse/line/text/brush/eraser/hand）、缩放或切换属性/SVG 源码栏。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "要打开/聚焦的 .svg 或 .qdesign 文件路径" },
                    "layer_id": { "type": "string", "description": "可选要选中的图层 ID" },
                    "layer_name": { "type": "string", "description": "可选要选中的图层名称" },
                    "tool": {
                        "type": "string",
                        "enum": ["select", "direct_select", "pen", "pencil", "rect", "ellipse", "line", "text", "brush", "eraser", "hand"]
                    },
                    "zoom": { "type": "number", "description": "画布缩放倍率 0.25..4.0" },
                    "center": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 2,
                        "maxItems": 2,
                        "description": "可选画板坐标聚焦中心 [x, y]（放大局部如脸部/五官时自动把该点居中显示，防止放大后移出视野）"
                    },
                    "focus_rect": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 4,
                        "maxItems": 4,
                        "description": "可选画板坐标聚焦区域 [x, y, w, h]（自动居中并按区域大小计算合适缩放倍率；若同时提供 zoom 则优先使用 zoom）"
                    },
                    "inspector_tab": { "type": "string", "enum": ["properties", "brushes", "svg"] },
                    "show_left_panel": { "type": "boolean" },
                    "show_inspector": { "type": "boolean" },
                    "message": { "type": "string", "description": "可选在界面右下角弹出的状态提示文案" }
                }
            }
        }),
        json!({
            "name": "design__coach_step",
            "description": "交互式绘画私教控制台：自动管理「AI 示范层 / 学员练习层 / AI 红笔批注层」三层结构，驱动桌面端显示当前教学步骤提示条，实现「现场示范（播放动画）→ 收起示范/切淡淡描红交由学员自己画 → 红笔批注点评」手把手教学闭环。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "教学画稿路径（素描/笔刷教学推荐 .qdesign，纯矢量曲线教学可用 .svg）" },
                    "action": {
                        "type": "string",
                        "enum": ["start_lesson", "show_demo", "practice", "critique", "next_step"],
                        "description": "教学阶段：start_lesson/show_demo 显示示范层；practice 收起示范(或按 demo_opacity 留淡影)并选中练习层让学员画；critique 显示红笔批注层；next_step 进入下一步"
                    },
                    "step_title": { "type": "string", "description": "当前微步骤标题（如：第 2 步：铺球体明暗交界线）" },
                    "instruction": { "type": "string", "description": "给学员的精简操作要领（显示在画布顶部私教提示条）" },
                    "demo_layer_name": { "type": "string", "description": "示范层名称（默认 AI 示范层）" },
                    "practice_layer_name": { "type": "string", "description": "练习层名称（默认 学员练习层）" },
                    "critique_layer_name": { "type": "string", "description": "红笔批注层名称（默认 AI 红笔批注层）" },
                    "demo_opacity": { "type": "number", "description": "practice 阶段示范层不透明度：0.0=完全撤回隐藏（默认），0.15~0.25=淡影描红参考" },
                    "recommended_tool": {
                        "type": "string",
                        "enum": ["select", "direct_select", "pen", "pencil", "brush", "eraser"]
                    },
                    "recommended_preset": {
                        "type": "string",
                        "enum": ["ink_pen", "soft_airbrush", "charcoal_pencil", "smudge_blender", "marker_chisel", "watercolor", "clean_water", "calligraphy", "soft_eraser"]
                    },
                    "recommended_color": { "type": "string", "description": "推荐给学员的画笔/描边 Hex 色值（如 #2B2F36）" },
                    "recommended_radius": { "type": "number", "description": "推荐给学员的画笔半径 px" }
                },
                "required": ["path", "action"]
            }
        }),
        json!({
            "name": "design__import_image",
            "description": "将本地/工作区照片（JPG/PNG/WebP）作为原生照片图层导入 .qdesign / .svg 文档，默认按照片尺寸适配画板，实时显示在绘图工作台画布中。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 或 .svg 工程路径" },
                    "image_path": { "type": "string", "description": "源照片文件路径" },
                    "name": { "type": "string", "description": "图层名（默认 原始照片）" },
                    "fit_artboard": { "type": "boolean", "description": "是否按照片尺寸重置画板（默认 true）" },
                    "overwrite": { "type": "boolean", "description": "若工程已存在是否覆盖新建（默认 false）" },
                    "max_edge": { "type": "integer", "description": "可选最大边长缩放上限（如 1024）以加速多轮精修" }
                },
                "required": ["path", "image_path"]
            }
        }),
        json!({
            "name": "design__crop_artboard",
            "description": "无损二次构图裁切：按自定义框 (x,y,width,height) 或目标比例 (1:1 / 4:3 / 3:4 / 16:9) + 中心点裁切画板及所有照片/矢量图层。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "number" },
                    "height": { "type": "number" },
                    "aspect": { "type": "string", "enum": ["1:1", "4:3", "3:4", "16:9", "9:16"] },
                    "scale": { "type": "number", "description": "按比例裁切时的画幅缩放系数 0.15..1.0（默认 1.0）" },
                    "center_x": { "type": "number", "description": "构图焦点 X（像素）" },
                    "center_y": { "type": "number", "description": "构图焦点 Y（像素）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__build_mask",
            "description": "纯 Rust GrabCut + 导向滤波（Guided Filter）主体毛发抠图：根据主体框 fg_rect 与可选前景/背景修正笔触生成连续软边 Alpha 遮罩，可输出红底快速蒙版预览图供 Agent 视觉自检循环精修。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "fg_rect": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "[x, y, w, h] 主体大致外框" },
                    "fg_polygons": { "type": "array", "items": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } }, "description": "可选精确前景多边形" },
                    "fg_strokes": { "type": "array", "items": { "type": "object", "properties": { "points": { "type": "array" }, "radius": { "type": "number" } } }, "description": "前景补笔（强制保留毛发/耳朵/爪子）" },
                    "bg_strokes": { "type": "array", "items": { "type": "object", "properties": { "points": { "type": "array" }, "radius": { "type": "number" } } }, "description": "背景补笔（强制剔除背景杂物）" },
                    "refine_radius": { "type": "integer", "description": "导向滤波毛发羽化半径（默认 10）" },
                    "iterations": { "type": "integer", "description": "GrabCut 迭代轮数（默认 4）" },
                    "preview_path": { "type": "string", "description": "可选输出红底快速蒙版叠加预览 PNG 路径，供视觉检查" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__inpaint_remove",
            "description": "纯 Rust 确定性内容识别填充（Criminisi 优先级结构延续 + 泊松边缘融合）：无损消除照片中指定多边形/笔触/矩形区域的杂物（如逗猫棒、绳子、墙贴、桌腿），支持 search_region 精确限定纹理采样来源。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "rect": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 },
                    "polygons": { "type": "array", "items": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } } },
                    "strokes": { "type": "array", "items": { "type": "object", "properties": { "points": { "type": "array" }, "radius": { "type": "number" } } } },
                    "patch_radius": { "type": "integer", "description": "纹理块半径 3..14（默认 6）" },
                    "search_region": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "可选 [x, y, w, h] 限制只从干净区域取样纹理" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__clone_stamp",
            "description": "Photoshop 仿制图章 + 泊松无缝修复画笔（Healing Brush）：从干净坐标 source [sx,sy] 精确拷贝纹理到目标区域 dest [dx,dy] 并自动匹配光影渐变。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "source": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "dest": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "rect": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 },
                    "polygons": { "type": "array", "items": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } } },
                    "strokes": { "type": "array", "items": { "type": "object", "properties": { "points": { "type": "array" }, "radius": { "type": "number" } } } },
                    "seamless": { "type": "boolean", "description": "是否启用泊松梯度无缝光影融合（默认 true）" }
                },
                "required": ["path", "source", "dest"]
            }
        }),
        json!({
            "name": "design__apply_lens_blur",
            "description": "纯 Rust 防前景溢色大光圈镜头虚化（Bokeh Lens Blur）：基于主体遮罩保护锐利主体，仅对背景按纵深梯度（focal_y 焦平面到 far_y 远景）施加自然圆盘散景模糊。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "radius": { "type": "number", "description": "最大虚化半径 px（默认 14，建议 8..24）" },
                    "focal_y": { "type": "number", "description": "清晰焦平面纵向比例 0..1（默认 0.88，脚底地砖保持清晰）" },
                    "far_y": { "type": "number", "description": "最远景纵向比例 0..1（默认 0.16，顶部远景虚化最强）" },
                    "min_bg_fraction": { "type": "number", "description": "焦平面附近最小背景虚化比例 0..1（默认 0.12）" },
                    "highlight_boost": { "type": "number", "description": "散景高光柔和增强 0..0.8（默认 0.18）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__adjust_photo",
            "description": "纯 Rust Camera Raw 级专业调色与细节增强：调节曝光、对比度、高光/阴影、色温、色调、饱和度、清晰度、毛发微锐化与暗角，支持作用于整图（all）、仅主体（subject）或仅背景（background）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "exposure": { "type": "number", "description": "曝光 EV (-2.0..2.0)" },
                    "contrast": { "type": "number", "description": "对比度 (-1.0..1.0)" },
                    "highlights": { "type": "number", "description": "高光 (-1.0..1.0)" },
                    "shadows": { "type": "number", "description": "阴影提亮/压暗 (-1.0..1.0)" },
                    "temperature": { "type": "number", "description": "色温：正值暖金、负值冷蓝 (-1.0..1.0)" },
                    "tint": { "type": "number", "description": "色调 (-1.0..1.0)" },
                    "saturation": { "type": "number", "description": "饱和度 (-1.0..1.0)" },
                    "clarity": { "type": "number", "description": "局部清晰度 (0.0..1.0)" },
                    "sharpen": { "type": "number", "description": "微锐化/毛发细节 (0.0..1.5)" },
                    "vignette": { "type": "number", "description": "四周暗角 (0.0..1.0)" },
                    "scope": { "type": "string", "enum": ["all", "subject", "background"], "description": "作用范围（默认 all；subject/background 基于已建主体遮罩）" },
                    "bake": { "type": "boolean", "description": "是否直接烘焙进像素（默认 scope!=all 时为 true，否则保存非破坏性参数）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__extract_subject",
            "description": "将带主体遮罩的照片层拆分为独立的透明前景主体层（100% 保留原始主体像素 + 边缘去溢色）并保留底层背景层，相当于 Photoshop 的选区复制图层（Ctrl+J）。拆分后可在底层背景上自由进行 AI 创成式填充、换背景或大光圈虚化，而主体始终清晰锁死在最上层。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": ".qdesign 文件路径" },
                    "layer_id": { "type": "string", "description": "带 subject mask 的照片图层 ID（省略则选首个照片层）" },
                    "subject_name": { "type": "string", "description": "新生成的前景主体图层名称（可选）" },
                    "decontaminate_fringe": { "type": "boolean", "description": "是否对毛发/半透明边缘做背景色溢色净化（默认 true）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__generative_fill",
            "description": "Photoshop 创成式填充（Generative Fill）：对照片上任意选区调用宿主配置的 AI 生图编辑模型（/images/edits）进行语义级结构补全（如无缝延续墙面、踢脚线、缺失家具或复杂背景），但由纯 Rust 内核强制锁死像素边界：只将选区内补全像素经羽化与泊松梯度融合无缝贴回原图，选区外及主体遮罩内 100% 零改动。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": ".qdesign 文件路径" },
                    "layer_id": { "type": "string", "description": "目标照片/背景图层 ID（省略则选首个照片层）" },
                    "prompt": { "type": "string", "description": "描述选区内应如何无缝补全（例如：无缝延续右侧米色墙面、深棕色木质踢脚线与自然室内柔光）" },
                    "rect": { "type": "array", "items": { "type": "number" }, "description": "单个矩形选区 [x, y, w, h]" },
                    "rects": { "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": "多个矩形选区 [[x, y, w, h], ...]" },
                    "polygons": { "type": "array", "items": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } }, "description": "多边形选区列表" },
                    "strokes": { "type": "array", "items": { "type": "object", "properties": { "points": { "type": "array" }, "radius": { "type": "number" } } }, "description": "画笔涂抹选区列表" },
                    "selection_mode": { "type": "string", "enum": ["subject_footprint", "background"], "description": "快捷选区：subject_footprint=补全背景层上被主体遮住的缺失区域（需先提取主体层）；background=补全主体外全部背景" },
                    "protect_subject": { "type": "boolean", "description": "自动扣除主体遮罩并在回贴时强制锁死原始主体像素（默认 true；selection_mode=subject_footprint 时默认 false）" },
                    "crop_roi": { "type": "boolean", "description": "仅裁取选区及周边上下文送入 AI 以保留最高清晰度（默认 true）" },
                    "roi_padding": { "type": "integer", "description": "ROI 上下文留白像素（默认 96，范围 16..512）" },
                    "feather_px": { "type": "integer", "description": "选区内边缘羽化像素（默认 6，范围 0..24）" },
                    "poisson_blend": { "type": "boolean", "description": "是否使用泊松梯度域无缝融合消除光照/色温接缝（默认 true）" },
                    "model": { "type": "string", "description": "可选覆盖默认生图模型名" },
                    "quality": { "type": "string", "enum": ["low", "medium", "high", "auto"], "description": "生图质量（默认 auto）" },
                    "patch_image_path": { "type": "string", "description": "可选：若已在本地准备好补全图，则直接跳过远程生图并执行纯 Rust 选区泊松回贴" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__liquify",
            "description": "纯 Rust Photoshop 液化引擎（Liquify）：支持向前变形（push 瘦脸/收轮廓）、褶皱收缩（pucker）、膨胀放大（bloat 大眼/蓬松）、旋转扭曲（twirl），并支持冻结蒙版（freeze_background / freeze_rect / freeze_polygons）防止拉歪背景墙面或五官，自动同步变形主体遮罩。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": ".qdesign 文件路径" },
                    "layer_id": { "type": "string" },
                    "ops": {
                        "type": "array",
                        "description": "按顺序执行的液化操作列表：push({mode:'push', points:[[x0,y0],[x1,y1]], radius, strength}) / pucker({mode:'pucker', center:[x,y], radius, strength}) / bloat({mode:'bloat', center:[x,y], radius, strength}) / twirl({mode:'twirl', center:[x,y], radius, angle_deg})",
                        "items": { "type": "object" }
                    },
                    "freeze_background": { "type": "boolean", "description": "利用已有 subject mask 自动冻结背景，防止瘦脸/塑形时拉歪背景门框与线条（默认 false）" },
                    "freeze_rect": { "type": "array", "items": { "type": "number" }, "description": "冻结保护矩形 [x, y, w, h]" },
                    "freeze_rects": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } },
                    "freeze_polygons": { "type": "array" },
                    "freeze_strokes": { "type": "array" }
                },
                "required": ["path", "ops"]
            }
        }),
        json!({
            "name": "design__color_grade_pro",
            "description": "纯 Rust Photoshop 专业曲线与 8 通道 HSL 分色调色：支持 RGB/R/G/B 单调三次样条曲线（零反相过冲）、红/橙/黄/绿/青/蓝/紫/洋红 8 通道独立色相/饱和度/明度调节，内置摄影预设（film_warm / teal_orange / japanese_fresh / portrait_skin），支持按主体/背景分区调色。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "preset": { "type": "string", "enum": ["film_warm", "teal_orange", "japanese_fresh", "portrait_skin"], "description": "可选摄影风格预设，可与自定义 curves/hsl 叠加覆盖" },
                    "curves": {
                        "type": "object",
                        "description": "样条控制点（0..255 或 0..1 均自动识别）：{ rgb?: [[x,y]...], red?: [...], green?: [...], blue?: [...] }"
                    },
                    "hsl": {
                        "type": "object",
                        "description": "8 通道 HSL 分色：{ red|orange|yellow|green|aqua|blue|purple|magenta: { hue?: -60..60, saturation?: -1..1, luminance?: -1..1 } }"
                    },
                    "scope": { "type": "string", "enum": ["all", "subject", "background"], "description": "作用范围（默认 all）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__frequency_separation",
            "description": "纯 Rust 商业人像磨皮频率分离（Frequency Separation）：基于边缘保持导向滤波将照片拆分为低频光影色块与高频毛孔纹理，平滑斑驳肤色暗沉与痘印尖峰的同时 100% 保留真实毛孔、睫毛与发丝质感，避免假面塑料感；支持 YCbCr 自动肤色限定或指定选区。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "radius": { "type": "integer", "description": "频率分离半径 px（默认 9，范围 2..28）" },
                    "smooth_strength": { "type": "number", "description": "低频肤色均匀化强度 0..1（默认 0.65）" },
                    "texture_preserve": { "type": "number", "description": "高频真实毛孔质感保留比例 0..1.25（默认 0.85）" },
                    "blemish_soften": { "type": "number", "description": "高频痘印/瑕疵尖峰柔和抑制 0..1（默认 0.35）" },
                    "auto_skin_mask": { "type": "boolean", "description": "自动识别肤色区域以避开眼睛/眉毛/头发/背景（默认 true）" },
                    "scope": { "type": "string", "enum": ["all", "subject"], "description": "可选限定在主体遮罩内" },
                    "rect": { "type": "array", "items": { "type": "number" } },
                    "polygons": { "type": "array" },
                    "strokes": { "type": "array" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__perspective_warp",
            "description": "纯 Rust 精确 3×3 单应性透视变形与建筑矫正（Perspective Warp）：支持 keystone 模式（垂直/水平梯形矫正 + 水平线微调 + 自动内接去黑边）与 quad 模式（任意四角 src_quad -> dst_quad 精准拉正文档/墙面或将画面贴进透视屏幕），Catmull-Rom 双三次重采样并同步变换主体遮罩。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_id": { "type": "string" },
                    "mode": { "type": "string", "enum": ["keystone", "quad"], "description": "keystone=建筑/梯形一键矫正；quad=四角自由单应性透视" },
                    "vertical": { "type": "number", "description": "keystone 垂直透视矫正 -0.45..0.45（正值拉直仰拍向内倾倒的建筑）" },
                    "horizontal": { "type": "number", "description": "keystone 水平透视矫正 -0.45..0.45" },
                    "rotate_deg": { "type": "number", "description": "keystone 水平线旋转角度 -30..30" },
                    "auto_crop": { "type": "boolean", "description": "keystone 自动放大裁切透明边角（默认 true）" },
                    "src_quad": { "type": "array", "description": "quad 源四角 [[tl],[tr],[br],[bl]]（省略则默认整图四角）" },
                    "dst_quad": { "type": "array", "description": "quad 目标四角 [[tl],[tr],[br],[bl]]" },
                    "output_size": { "type": "array", "description": "quad 可选输出尺寸 [w, h]" },
                    "transparent_outside": { "type": "boolean", "description": "quad 外部是否透明（默认 true）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__paint_region",
            "description": "AI 原生美术块面/排线/水彩晕染/自发光光晕渲染工具（动态美术书核心原语）：一次把整块多边形、椭圆、矩形或弯曲色带用真实的炭笔30°交叉排线（charcoal_hatch）、炭粉调子（charcoal_tone）、湿边水彩晕染（watercolor_wash）、三层自发光光晕（glow_bloom）或柔橡皮提亮（soft_erase）铺到位图图层上，支持 3D 球面五大调（sphere_form）、线性/径向梯度、近实远虚方向衰减（fade）与 alpha_lock 锁透明，彻底替代低效逐笔拼坐标。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 或 .svg 路径" },
                    "layer_id": { "type": "string" },
                    "layer_name": { "type": "string", "description": "目标位图图层名（不存在时自动新建）" },
                    "note": { "type": "string", "description": "强烈推荐：1 句简短中文过程解说（实时浮现在画布新块面上，告诉用户这块在干什么，如「铺正方体右暗面 30° 交叉炭笔排线，拉开三大面对比」）" },
                    "blend_mode": { "type": "string", "enum": ["normal", "multiply", "screen", "overlay", "color_dodge", "soft_light"] },
                    "layer_opacity": { "type": "number", "description": "图层不透明度 0..1" },
                    "alpha_lock": { "type": "boolean", "description": "锁透明像素：只在已有底形内部上色，边缘刀切干净不溢出" },
                    "brush": { "type": "string", "description": "可选已安装 Krita 笔刷名（用于采样真实纸纹肌理）" },
                    "regions": {
                        "type": "array",
                        "description": "块面数组（支持一次按顺序叠加多个块面，例如先铺干净底形再开 alpha_lock 铺排线/明暗块）",
                        "items": {
                            "type": "object",
                            "properties": {
                                "shape": {
                                    "type": "object",
                                    "description": "区域几何：{ kind: \"polygon\", points: [[x,y],...], holes?: [[[x,y],...]], smooth?: 0..1(方中求圆曲线削角平滑，0=硬几何分面，0.6~1.0=有机顺滑曲线) } | { kind: \"ellipse\", cx, cy, rx, ry, rotation_deg? } | { kind: \"rect\", x, y, width, height, radius? } | { kind: \"band\", points: [[x,y],...], width, taper_ends?, smooth?: 0..1 }"
                                },
                                "style": {
                                    "type": "string",
                                    "enum": ["charcoal_hatch", "charcoal_tone", "watercolor_wash", "impasto_block", "glow_bloom", "soft_erase"],
                                    "description": "物理介质：charcoal_hatch=交叉炭笔排线块；charcoal_tone=纸纹炭粉调子块；watercolor_wash=湿边水彩晕染块；impasto_block=方向性厚涂油画色块（带鬃毛纹理、冷暖色相抖动与干笔飞白边缘，可选 bristle_scale/hue_jitter/dry_edge/angle_deg）；glow_bloom=三层自发光光晕；soft_erase=柔橡皮提亮块"
                                },
                                "shading": {
                                    "type": "object",
                                    "description": "明暗/色彩场：{ kind: \"flat\", color, opacity } | { kind: \"linear\", from, to, color_from, color_to, opacity_from, opacity_to } | { kind: \"radial\", center, radius, color_inner, color_outer, opacity_inner, opacity_outer, falloff? } | { kind: \"sphere_form\", center, rx, ry, light_dir: [lx,ly,lz], midtone_color, core_shadow_color, reflected_color?, opacity, terminator_pos?, reflected_strength? }"
                                },
                                "feather_px": { "type": "number", "description": "边界羽化像素（0=清晰硬边，8..48=柔和过渡）" },
                                "fade": {
                                    "type": "object",
                                    "description": "方向渐隐（如近实远虚投影）：{ from: [x0,y0], to: [x1,y1], start_opacity, end_opacity }"
                                },
                                "hatch_angle_deg": { "type": "number", "description": "主排线角度（默认 -45°）" },
                                "cross_angle_deg": { "type": "number", "description": "暗部交叉排线角度（默认 主角度 + 30°）" },
                                "spacing": { "type": "number", "description": "排线间距 px（默认 5.0）" },
                                "stroke_width": { "type": "number", "description": "单根排线粗细 px（默认 2.2）" },
                                "cross_threshold": { "type": "number", "description": "触发第二层交叉排线的暗度阈值 0..1（默认 0.42）" },
                                "grain": { "type": "number", "description": "纸纹颗粒感 0..1（默认 0.45）" },
                                "wet_edge": { "type": "number", "description": "水彩湿边积色强度 0..1（默认 0.55）" },
                                "core_boost": { "type": "number", "description": "自发光中心白芯提亮强度 0..1（默认 0.65）" },
                                "alpha_lock": { "type": "boolean" },
                                "seed": { "type": "integer" }
                            }
                        }
                    },
                    "preview": {
                        "oneOf": [
                            { "type": "boolean" },
                            { "type": "object" }
                        ],
                        "description": "是否自动回传前后对比/参考图对比预览以供视觉核验"
                    }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__draw_structure",
            "description": "在独立可一键开关的「结构辅助层」绘制美术教科书式结构分析线（构图外框、1/2 中点刻度、三庭五眼比例尺、颅球与倾斜中轴、几何体块切面、透视线与主光源方向箭头），方便用户直观学习形体与比例关系。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "layer_name": { "type": "string", "description": "默认「结构辅助层」" },
                    "note": { "type": "string", "description": "强烈推荐：1 句简短中文过程解说（实时显示在画布上，如「建立成角透视消失线、1/2中线与左上45°主光源方向」）" },
                    "clear_existing": { "type": "boolean", "description": "是否清空旧结构线重绘（错型重圈时设 true）" },
                    "color": { "type": "string", "description": "默认教科书蓝 #2563EB（光源/纠偏可用 #DC2626）" },
                    "stroke_width": { "type": "number", "description": "默认 1.4" },
                    "layer_opacity": { "type": "number", "description": "默认 0.75" },
                    "visible": { "type": "boolean", "description": "默认 true" },
                    "guides": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "kind": { "type": "string", "enum": ["line", "arrow", "rect", "ellipse", "polygon", "polyline", "ticks"] },
                                "from": { "type": "array", "items": { "type": "number" } },
                                "to": { "type": "array", "items": { "type": "number" } },
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "width": { "type": "number" },
                                "height": { "type": "number" },
                                "cx": { "type": "number" },
                                "cy": { "type": "number" },
                                "rx": { "type": "number" },
                                "ry": { "type": "number" },
                                "rotation_deg": { "type": "number" },
                                "points": { "type": "array" },
                                "closed": { "type": "boolean" },
                                "divisions": { "type": "integer", "description": "ticks 等分数（2=二分中点，3=三庭）" },
                                "tick_len": { "type": "number" },
                                "dashed": { "type": "boolean" },
                                "color": { "type": "string" }
                            },
                            "required": ["kind"]
                        },
                        "minItems": 1
                    },
                    "preview": {
                        "oneOf": [
                            { "type": "boolean" },
                            { "type": "object" }
                        ]
                    }
                },
                "required": ["path", "guides"]
            }
        }),
        json!({
            "name": "design__record_step",
            "description": "为「动态美术书」记录当前阶段的可翻阅步骤快照与美术原理解说（如「01 结构起形」「02 黑白灰二分」「03 明暗交界与体块」「04 冷暖光影与边缘光」「05 焦点精修」），用户可在桌面端像翻美术书一样随时点击各步骤前后对比学习。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "title": { "type": "string", "description": "步骤短标题（如「01 结构起形」「02 黑白灰二分」）" },
                    "principle": { "type": "string", "description": "1~2 句精炼的美术原理解说（解释这一步建立了什么结构/明暗/色彩关系，为什么这样画）" },
                    "step_index": { "type": "integer", "minimum": 0, "description": "可选覆盖指定 0-based 步骤索引" }
                },
                "required": ["path", "title"]
            }
        }),
        json!({
            "name": "design__analyze_reference",
            "description": "纯 Rust 跨平台参考图「空间坐标体系与几何明暗块面」解构工具（零原图像素复制）：自动把参考照（人像、静物、建筑、场景）映射到目标画布坐标系，提取主体外接框、主轴倾角（tilt_deg）、等分刻度线、核心重暗/高光锚点，以及 3～7 层平滑简化的几何多边形块面（含内孔 cutouts、实测明度/色温 hex、建议炭笔排线角度、边缘软硬 suggested_feather_px 与方中求圆 suggested_smooth）。供 AI 彻底摆脱肉眼盲猜坐标漂移，用真实炭笔/水彩块面精准分步作画与教学。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "image_path": { "type": "string", "description": "参考图片路径（工作区相对路径或绝对路径）" },
                    "path": { "type": "string", "description": "可选目标 .qdesign 路径（提供后自动读取其画板宽高作为目标坐标系）" },
                    "target_width": { "type": "number", "description": "目标画布宽 px（省略且未传 path 时默认 640）" },
                    "target_height": { "type": "number", "description": "目标画布高 px（省略且未传 path 时默认 760）" },
                    "crop": { "type": "array", "items": { "type": "number" }, "description": "可选裁剪框 [x, y, w, h]：若数值均 <= 1.0 则按原图归一化比例裁剪（如只裁头像 [0.28, 0.06, 0.42, 0.34]），否则按原图像素裁剪" },
                    "padding": { "type": "number", "description": "映射到画布后的四周留白比例 0..0.25（默认 0）" },
                    "levels": { "type": "integer", "minimum": 3, "maximum": 7, "description": "明暗块面层级数（默认 5：silhouette / light_mid / mid_shadow / deep_shadow / core_occlusion）" },
                    "detail": { "type": "string", "enum": ["coarse", "medium", "fine"], "description": "几何块面粒度（coarse=大块分面，medium=标准素描分面，fine=含精细五官）" },
                    "max_planes": { "type": "integer", "minimum": 12, "maximum": 140, "description": "返回块面总数上限（默认 56）" },
                    "include_highlights": { "type": "boolean", "description": "是否提取高光提亮块（默认 true）" },
                    "focus_box": { "type": "array", "items": { "type": "number" }, "description": "可选归一化重点精细区 [x, y, w, h]（如面部五官区 [0.2, 0.18, 0.6, 0.55]），该区域保留更细腻的轮廓与小闭塞点" }
                },
                "required": ["image_path"]
            }
        }),
        json!({
            "name": "design__render_3d_scene",
            "description": "【仅用于 2D 动态美术书（.qdesign）画布的 3D 辅助转绘；纯 3D 建模、根据照片生成三维模型或使用「建模工厂」请改用 studio3d__init_scene + studio3d__add_objects！】将 3D 辅助起稿转译成 2D 炭笔素描/水彩/发光插画图层。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 路径（不存在时自动新建）" },
                    "width": { "type": "number", "description": "新建画布宽 px（默认 640）" },
                    "height": { "type": "number", "description": "新建画布高 px（默认 760）" },
                    "title": { "type": "string", "description": "画布标题" },
                    "background": { "type": "string", "description": "纸面/画布底色 hex（可选）" },
                    "style": {
                        "type": "string",
                        "enum": ["charcoal_planar", "charcoal_realistic", "watercolor_painterly", "ori_glow", "clay_wireframe"],
                        "description": "绘画转译风格：charcoal_planar=3D炭笔硬切面素描(带铅笔折棱线)；charcoal_realistic=高模光滑写实石膏素描；watercolor_painterly=3D半湿水彩叶群与枯笔飞白；ori_glow=景深雾与菲涅尔边缘光；clay_wireframe=3D白模与拓扑线稿"
                    },
                    "shadow_catcher": { "type": "boolean", "description": "是否在雕塑后方启用隐形接影白墙投出真实斜排线投影（炭笔/白模默认 true）" },
                    "crease_lines": { "type": "boolean", "description": "是否在炭笔模式下叠加轻重有节奏的手绘铅笔折棱线（默认 true）" },
                    "callouts": {
                        "type": "array",
                        "description": "教科书红/蓝虚线引线批注：[{ from_3d: [x,y,z], to_2d: [x,y](0..1归一化或像素), label: \"明暗交界线\", color?: \"#D23838\" }]",
                        "items": { "type": "object" }
                    },
                    "note": { "type": "string", "description": "强烈推荐：1 句简短中文过程解说（实时显示在顶层卡片与画布标注）" },
                    "clear_existing": { "type": "boolean", "description": "是否清空旧图层再渲染（默认 true）" },
                    "show_wireframe": { "type": "boolean", "description": "是否默认点亮顶层 3D 结构透视层（默认 false，保留供用户一键开关对照）" },
                    "record_steps": { "type": "boolean", "description": "是否自动写入动态美术书分步快照（默认 true）" },
                    "wetness": { "type": "number", "description": "水彩控水湿润度 0..1（默认 0.42 适中半湿画法，越小笔触越干脆，越大湿画晕染越强）" },
                    "seed": { "type": "integer" },
                    "camera": {
                        "type": "object",
                        "description": "3D 相机（省略时自动居中取景）：{ eye: [x,y,z], target: [x,y,z], up?: [x,y,z], fov_y_deg?: number }"
                    },
                    "light": {
                        "type": "object",
                        "description": "3D 布光：{ key_dir: [x,y,z], key_intensity?, fill_intensity?, rim_dir?, rim_intensity?, rim_color?, shadow_strength? }"
                    },
                    "materials": {
                        "type": "array",
                        "description": "可选材质表：[{ name?, preset?: \"plaster\"|\"bark\"|\"autumn_foliage\", color?, palette?: [lit,mid,shadow,deep], emissive?, dry_brush? }]",
                        "items": { "type": "object" }
                    },
                    "objects": {
                        "type": "array",
                        "description": "3D 物体数组：每项含 kind (asaro_head|tree|box|sphere|cylinder|cone|torus|lathe|extrude|mesh|obj)、position?: [x,y,z]、rotation_deg?: [rx,ry,rz]、scale?: [sx,sy,sz]|number、material?: idx、flat_shade?: bool 及专属参数（如 tree 的 height/crown_spread/trunk_radius/lean_x/foliage_density/seed；lathe 的 profile；extrude 的 points/depth；obj 的 obj_path/obj_text）",
                        "items": { "type": "object" },
                        "minItems": 1
                    },
                    "preview": {
                        "oneOf": [
                            { "type": "boolean" },
                            { "type": "object" }
                        ],
                        "description": "是否回传渲染预览以供视觉核验"
                    }
                },
                "required": ["path", "objects"]
            }
        }),
        json!({
            "name": "design__model3d_init",
            "description": "【仅用于 2D 设计画布的 3D 辅助转绘；纯 3D 建模/生成三维模型/使用「建模工厂」请改用 studio3d__init_scene + studio3d__add_objects！】在 2D 设计软件（.qdesign）内初始化 3D 辅助起稿场景，供后续转绘为炭笔素描/水彩/发光 2D 插画。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 文件路径" },
                    "width": { "type": "number", "description": "画布宽 px（默认 640）" },
                    "height": { "type": "number", "description": "画布高 px（默认 760）" },
                    "title": { "type": "string", "description": "画布标题" },
                    "background": { "type": "string" },
                    "style": { "type": "string", "enum": ["clay_wireframe", "charcoal_planar", "charcoal_realistic", "watercolor_painterly", "ori_glow"] },
                    "camera": { "type": "object" },
                    "light": { "type": "object" },
                    "materials": { "type": "array", "items": { "type": "object" } },
                    "shadow_catcher": { "type": "boolean" },
                    "crease_lines": { "type": "boolean" },
                    "wetness": { "type": "number" },
                    "note": { "type": "string", "description": "简短中文过程解说" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__model3d_add",
            "description": "【仅用于 2D 设计画布（.qdesign）的 3D 辅助起稿；在「建模工厂」做 3D 建模请用 studio3d__add_objects】向 .qdesign 关联的 3D 辅助起稿场景添加一个或多个命名几何部件。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "name": { "type": "string", "description": "部件中文名（如「颅骨主块」「右眉弓」「古树主干」）" },
                    "kind": { "type": "string", "enum": ["box", "sphere", "cylinder", "cone", "torus", "lathe", "extrude", "mesh", "asaro_head", "tree", "obj"] },
                    "position": { "type": "array", "items": { "type": "number" } },
                    "rotation_deg": { "type": "array", "items": { "type": "number" } },
                    "scale": { "oneOf": [{ "type": "number" }, { "type": "array", "items": { "type": "number" } }] },
                    "mirror_x": { "type": "boolean", "description": "启用左右对称镜像修改器（自动镜像生成对称一侧）" },
                    "flat_shade": { "type": "boolean" },
                    "material": { "type": "integer" },
                    "objects": { "type": "array", "items": { "type": "object" }, "description": "可选：一次批量添加多个命名部件" },
                    "auto_frame": { "type": "boolean", "description": "添加后是否自动调整 3D 相机居中取景" },
                    "step_title": { "type": "string", "description": "可选：将本步记录到动态美术书步骤条的标题" },
                    "step_principle": { "type": "string" },
                    "note": { "type": "string" },
                    "preview": { "oneOf": [{ "type": "boolean" }, { "type": "object" }] }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__model3d_modify",
            "description": "Blender / ZBrush 式过程式 3D 修改器与雕刻工具：对指定命名部件（或 `*` 全部部件）按顺序施加非破坏过程操作——sculpt 雕刻笔刷（push/inflate/indent/flatten/smooth/pinch，支持 mirror_x 对称雕刻）、slice_plane 泥塑切面刀、subdivide（Catmull-Clark 曲面细分：把切面低模变成圆润高模）、bevel 倒角切棱、mirror_x 镜像、transform 变换、set_shading 切换平/滑法线或 delete，实时更新画布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "target": { "type": "string", "description": "目标部件名/id，或 `*` 表示全部部件" },
                    "op": { "type": "string", "enum": ["sculpt", "slice_plane", "subdivide", "bevel", "mirror_x", "transform", "set_shading", "set_visible", "delete"] },
                    "ops": {
                        "type": "array",
                        "description": "按顺序执行的修改器/雕刻操作数组：例如 [{ op: \"sculpt\", brush: \"indent\", center: [0.22,0.12,0.45], radius: 0.18, strength: 0.06, mirror_x: true }, { op: \"slice_plane\", origin: [0.46,0,0], normal: [1,0,0], mirror_x: true }, { op: \"subdivide\", levels: 1 }]",
                        "items": { "type": "object" }
                    },
                    "step_title": { "type": "string" },
                    "step_principle": { "type": "string" },
                    "note": { "type": "string" },
                    "preview": { "oneOf": [{ "type": "boolean" }, { "type": "object" }] }
                },
                "required": ["path", "target"]
            }
        }),
        json!({
            "name": "design__model3d_scene",
            "description": "调整持久化 3D 场景的相机机位、主光/轮廓光方向、绘画着色模式（clay_wireframe 白模 → charcoal_planar 切面铅笔素描 → charcoal_realistic 高模写实素描 → watercolor_painterly 半湿水彩 → ori_glow 发光氛围）、接影白墙 shadow_catcher、铅笔折棱线 crease_lines、水彩湿润度 wetness 与教科书红蓝虚线批注 callouts，实时同步到桌面画布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "style": { "type": "string", "enum": ["clay_wireframe", "charcoal_planar", "charcoal_realistic", "watercolor_painterly", "ori_glow"] },
                    "camera": { "type": "object" },
                    "light": { "type": "object" },
                    "materials": { "type": "array", "items": { "type": "object" } },
                    "show_wireframe": { "type": "boolean" },
                    "shadow_catcher": { "type": "boolean" },
                    "crease_lines": { "type": "boolean" },
                    "wetness": { "type": "number" },
                    "callouts": { "type": "array", "items": { "type": "object" } },
                    "auto_frame": { "type": "boolean" },
                    "step_title": { "type": "string" },
                    "step_principle": { "type": "string" },
                    "note": { "type": "string" },
                    "preview": { "oneOf": [{ "type": "boolean" }, { "type": "object" }] }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__model3d_export_obj",
            "description": "将当前过程式 3D 建模工程导出为标准 Wavefront .obj 游戏/3D 资产文件（可直接导入 Blender、Godot、Unity 或 Unreal Engine）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "关联的 .qdesign 路径" },
                    "output_path": { "type": "string", "description": "可选导出 .obj 路径（默认同目录同名 .obj）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__ruler_view",
            "description": "生成带精确像素标尺刻度（顶部 X + 左侧 Y，自动适配 50/20/10px 刻度与对齐参考网格）的视觉测量图，支持单看参考图（ref_only）、单看当前画布（canvas_only）或同坐标系左右并排对照（ref_compare），并支持按 rect=[x,y,w,h] 局部放大聚焦五官/细节同时保留原画板真实坐标刻度，让视觉定位误差从 ~20px 降至 1~2px。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {
                        "type": "string",
                        "enum": ["ref_only", "canvas_only", "ref_compare"],
                        "description": "视图模式：ref_only（仅带标尺参考图，起形前测坐标首选）、canvas_only（带标尺当前画布）、ref_compare（参考图|画布同坐标系左右并排对比）"
                    },
                    "path": { "type": "string", "description": "目标 .qdesign 或 .svg 画布路径（canvas_only / ref_compare 必填）" },
                    "reference_path": { "type": "string", "description": "参考图路径（ref_only / ref_compare 必填）" },
                    "width": { "type": "number", "description": "仅 ref_only 未传 path 时的目标画板宽 px（默认 640）" },
                    "height": { "type": "number", "description": "仅 ref_only 未传 path 时的目标画板高 px（默认 760）" },
                    "rect": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 4,
                        "maxItems": 4,
                        "description": "可选局部放大区域 [x, y, w, h]（原画板坐标）；标尺刻度依然显示原画板真实坐标数字，用于五官/细节亚像素精修"
                    },
                    "grid": { "type": "boolean", "description": "是否叠加与标尺主刻度严格对齐的极淡网格线（默认 true）" },
                    "value_mode": {
                        "type": "string",
                        "enum": ["color", "grayscale", "value_2band", "value_4band"],
                        "description": "可选明度观察模式（与桌面端顶栏「原彩/黑白/二分/四阶」一致，不修改画稿本身）：color（默认原彩）、grayscale（黑白灰素描关系检查）、value_2band（黑白二分 Notan 亮暗形状检查）、value_4band（四阶明暗分组检查）"
                    },
                    "max_size": { "type": "integer", "description": "单面板最大边长 px（256..1024，默认 560）" },
                    "output_path": { "type": "string", "description": "可选保存 PNG 路径（默认 <stem>_ruler.png）" }
                }
            }
        }),
        json!({
            "name": "design__proto_add_screen",
            "description": "蓝湖/Google Stitch 式多屏 UI 原型画板工具：向 .qdesign 添加或更新页面画板（如「01 登录页」「02 首页」「03 详情页」），不传 x 时自动按间距横向排开。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "id": { "type": "string", "description": "可选页面 ID（传入已有 ID 则更新该页）" },
                    "name": { "type": "string", "description": "页面名称（如 02 今日工作台）" },
                    "x": { "type": "number", "description": "可选世界坐标 X（省略则自动排在最右侧页面之后）" },
                    "y": { "type": "number", "description": "可选世界坐标 Y（默认 0）" },
                    "width": { "type": "number", "description": "页面宽度 px（默认沿用主画板宽，如 390 / 1440）" },
                    "height": { "type": "number", "description": "页面高度 px（默认沿用主画板高，如 844 / 900）" },
                    "background": { "type": "string", "description": "页面背景色 Hex（如 #F8FAFC）" },
                    "description": { "type": "string", "description": "页面职责/交互说明" },
                    "gap": { "type": "number", "description": "自动排布时与上一页的水平间距 px（默认 80）" }
                },
                "required": ["path", "name"]
            }
        }),
        json!({
            "name": "design__proto_link",
            "description": "绑定或删除蓝湖式原型跳转连线：将指定按钮/卡片图层链接到目标页面画板，支持在演示模式和导出的 HTML 原型中真实点击跳转。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "source_layer_id": { "type": "string", "description": "触发跳转的源图层 ID" },
                    "source_layer_name": { "type": "string", "description": "触发跳转的源图层名称（当未提供 ID 时匹配）" },
                    "target_screen_id": { "type": "string", "description": "目标页面 ID" },
                    "target_screen_name": { "type": "string", "description": "目标页面名称" },
                    "label": { "type": "string", "description": "连线上的交互标签（如「点击登录」「查看详情」）" },
                    "transition": { "type": "string", "enum": ["push", "modal", "fade", "back"] },
                    "delete": { "type": "boolean", "description": "设为 true 时按 link_id 或 source_layer_id 删除连线" },
                    "link_id": { "type": "string" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__proto_annotate",
            "description": "添加或删除蓝湖式编号 PRD 需求批注红点（自动编号 1/2/3，可自动吸附到目标图层右上角），用于产品评审与研发交付。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "title": { "type": "string", "description": "批注标题" },
                    "body": { "type": "string", "description": "详细 PRD 交互/校验/边界说明" },
                    "target_layer_id": { "type": "string", "description": "可选吸附的目标图层 ID" },
                    "target_layer_name": { "type": "string" },
                    "screen_id": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "delete": { "type": "boolean" },
                    "annotation_id": { "type": "string" },
                    "number": { "type": "integer" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__proto_export_html",
            "description": "将当前多屏 UI 原型导出为单文件离线可点击交互的 HTML 原型包（内置页面切换、可点热点、返回栈与蓝湖 PRD 侧栏，可直接发给同事/客户浏览器打开评审）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "output_path": { "type": "string", "description": "可选输出 .html 路径（默认同目录 <stem>_prototype.html）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__proto_design_system",
            "description": "Google Stitch 风格设计系统锁：从当前设计稿提取全局色板、字阶与圆角规范，生成可读可复用的 `DESIGN.md`（供后续多屏生成严格保持风格一致）以及可选 `design-tokens.css` CSS 变量表（支持 px/rem/rpx/dp）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "unit": { "type": "string", "enum": ["px", "rem", "rpx", "dp"] },
                    "write_design_md": { "type": "boolean", "description": "是否落盘 DESIGN.md（默认 true）" },
                    "write_css_tokens": { "type": "boolean", "description": "是否同时落盘 design-tokens.css（默认 false）" },
                    "output_path": { "type": "string" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__proto_export_code",
            "description": "原型直出语义化工程代码：自动推导页面画板的 Flexbox/容器层级结构（识别 button/input/card/row/col），导出可直接放进项目的 React+Tailwind (.tsx)、HTML+Tailwind (.html) 或 Rust Iced (.rs) 组件代码。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "screen_id": { "type": "string", "description": "可选目标页面 ID 或名称（省略默认首页）" },
                    "target": { "type": "string", "enum": ["react_tailwind", "html_tailwind", "rust_iced"] },
                    "output_path": { "type": "string" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__proto_theme_variant",
            "description": "Google Stitch 式一键深/浅主题变体转换：保留品牌主色与渐变高光，自动翻转画板底色、卡片表面、边框与正文字色，生成暗黑/浅色主题对照版。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "theme": { "type": "string", "enum": ["dark", "light"] },
                    "output_path": { "type": "string", "description": "可选另存路径（省略则原地切换）" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__attach_source_script",
            "description": "画作即代码（Design-as-Code）：将生成此画稿/原型/3D 场景的过程源码脚本（如 draw.mjs / scene.py）内嵌并绑定进 .qdesign 文件中。之后在任何新会话或目录打开该 .qdesign 时，都能直接调出当年源码做局部精准修改而非重画。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 文件路径" },
                    "script_path": { "type": "string", "description": "工作区内的过程脚本文件路径（如 iris-sunshower/draw.mjs）；若未传 code 则自动读取该文件内容" },
                    "code": { "type": "string", "description": "可选直接传入的脚本完整源码文本" },
                    "language": { "type": "string", "description": "可选语言标识（js/ts/py/rs/svg，默认按扩展名推断）" },
                    "run_command": { "type": "string", "description": "可选重跑命令提示（如 node iris-sunshower/draw.mjs）" },
                    "note": { "type": "string", "description": "可选版本/局部修改备注" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__get_source_script",
            "description": "读取 .qdesign 中绑定的过程生成源码脚本（Design-as-Code）。当用户要求修改已有画作的某一局部（如眼睛、花朵、配色、光影或布局）时，优先调用此工具取出原脚本，精准改动对应几行后重跑，确保其余部位零跑偏；也可通过 extract_to 将内嵌源码一键还原到磁盘编辑。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 文件路径" },
                    "extract_to": { "type": "string", "description": "可选：将内嵌脚本还原写入工作区路径（例如 draw.mjs）以便直接编辑运行" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "design__exec_batch",
            "description": "批量绘画剧本引擎（强烈推荐用于复杂插画、半厚涂肖像与多屏原型）：允许你先用 Python/JS 循环生成包含数百/上千条原生绘图指令的 `ops.json`（或直接传 `ops` 数组），一次调用直接驱动 QuickAgent 纯 Rust 绘图内核（支持 flat_painter 平头厚涂、bristle_rake 鬃毛排毛、foliage_scatter 树影光斑、color_dodge / soft_light 混合模式、原生可编辑图层与步骤书签），并可一步绑定 `source_script_path` 过程源码与自动打开设计工作台实时展示！",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "目标 .qdesign 或 .svg 路径（ops 中未单写 path 的项自动继承）" },
                    "ops": {
                        "type": "array",
                        "description": "内联批量操作数组，每项为 `{ \"tool\": \"paint_stroke\" | \"paint_region\" | \"add_layer\" | \"draw_structure\" | \"record_step\" | ..., ...参数 }`",
                        "items": { "type": "object" }
                    },
                    "ops_file": { "type": "string", "description": "工作区内由 JS/Python 循环生成的 JSON 操作剧本文件路径（内容为数组或 `{ \"ops\": [...] }`）" },
                    "source_script_path": { "type": "string", "description": "可选：生成该剧本的 .mjs/.py 源码路径，执行完自动内嵌进 .qdesign（Design-as-Code）" },
                    "auto_focus": { "type": "boolean", "description": "执行完成后是否自动通知设计工作台展示（默认 true，每任务仅首次自动切入）" },
                    "stop_on_error": { "type": "boolean", "description": "遇错是否立即中止（默认 true）" },
                    "note": { "type": "string", "description": "本批绘画过程的中文说明（会展示在工具摘要顶层）" }
                },
                "required": ["path"]
            }
        }),
    ];
    tools.extend(super::review::definitions());
    tools.extend(super::sketch_tools::definitions());
    tools.push(super::inspect_visual::definition());
    tools
}
