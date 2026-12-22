import { writeFileSync } from 'node:fs';
const str = description => ({ type: 'string', description });
const integer = (minimum, maximum) => ({ type: 'integer', minimum, ...(maximum === undefined ? {} : { maximum }) });
const array = (items, minItems, maxItems) => ({ type: 'array', items, minItems, maxItems });
const tuple = count => array({ type: 'number' }, count, count);
const obj = (properties, required) => ({ type: 'object', properties, required, additionalProperties: false });
const page = integer(1);
const path = str('工作区内的 .pdf 文件，建议使用相对路径。');
const output = { output_path: str('工作区内已有目录下的新 .pdf 文件。'), overwrite: { type: 'boolean', default: false } };
const start_page = { ...page, default: 1 };
const char_offset = { ...integer(0), default: 0, description: '续读时使用上次返回的 next_char_offset。' };
const choose = (kind, fields, required = Object.keys(fields)) => obj({ page, kind: { const: kind }, ...fields }, ['page', 'kind', ...required]);
const annotations = array({ oneOf: [
  choose('highlight', { rect: tuple(4) }), choose('box', { rect: tuple(4) }),
  choose('arrow', { from: tuple(2), to: tuple(2) }), choose('pen', { points: array(tuple(2), 2, 20000) }),
  choose('text', { at: tuple(2), text: str('支持 ASCII 及中文/Unicode 文本（非 ASCII 自动用系统 CJK 字体抗锯齿光栅化嵌入）。'), size: { type: 'number', minimum: 4, maximum: 144 } }, ['at', 'text']),
  choose('png', { pngBase64: str('透明 PNG 的 Base64 内容，不含 data: 前缀。'), matrix: tuple(6) }),
] }, 1, 1000);
const tool = (name, description, fields, required) => ({ name: 'pdf__' + name, description, program: 'bin/pdf-server', args: ['--tool'], input_schema: obj(fields, required) });
const command_tools = [
  tool('inspect', '检查 PDF 页数、尺寸、旋转、标题、作者和目录；大型 PDF 使用 next_page / next_outline_offset。', { path, start_page, outline_offset: integer(0) }, ['path']),
  tool('read_pages', '分页提取 PDF 文本；按 next_page 和 next_char_offset 继续同一批页的读取。', { path, start_page, end_page: page, char_offset, max_chars: { ...integer(1, 30000), default: 12000 } }, ['path']),
  tool('search', '全文关键词搜索，返回页码和附近上下文；可指定大小写与分页起点。', { path, query: { ...str('要搜索的文字。'), minLength: 1, maxLength: 256 }, case_sensitive: { type: 'boolean', default: false }, start_page, char_offset, limit: { ...integer(1, 100), default: 50 } }, ['path', 'query']),
  tool('merge', '按输入顺序合并 PDF，保留原始页面内容。', { paths: array(path, 2, 20), ...output }, ['paths', 'output_path']),
  tool('split', '按表达式提取指定页，例如 1-3,5；不会修改原文件。', { path, ranges: str('使用 1-based 页码，顺序即输出页序。'), ...output }, ['path', 'ranges', 'output_path']),
  tool('modify_pages', '按保留页列表重排、旋转、删页；省略的原页不导出。', { path, page_ops: array(obj({ page, rotation: { type: 'integer', enum: [0, 90, 180, 270, -90, -180, -270], default: 0 } }, ['page']), 1), ...output }, ['path', 'page_ops', 'output_path']),
  tool('add_annotations', '按 PDF 左下坐标固化矢量批注、文字印章（支持中英文）或透明 PNG 外观。', { path, annotations, ...output }, ['path', 'annotations', 'output_path']),
  tool('render_pages', '调用本机 pdftoppm 按页渲染 PNG；将返回的工作区路径交给 view_image。', { path, pages: { ...array(page, 1, 6), uniqueItems: true }, output_dir: str('保存 PNG 的工作区目录，可以新建。'), dpi: { ...integer(36, 300), default: 150 }, overwrite: output.overwrite }, ['path', 'pages', 'output_dir']),
];
const title = 'PDF 阅读与批注';
const manifest = { version: 1, id: 'pdf', library: 'pdf', title, enabled_by_default: true, skill: 'SKILL.md', pages: [{ id: 'studio', title, entry: 'page/index.html', renderer: 'html' }, { id: 'studio-iced', title: 'PDF 阅读与批注（原生）', entry: 'bin/pdf-iced', renderer: 'iced' }], local_service: { program: 'bin/pdf-server' }, tools: command_tools.map(tool => tool.name), command_tools };
if (process.argv[2]) writeFileSync(process.argv[2], JSON.stringify(manifest, null, 2) + '\n');
else process.stdout.write(JSON.stringify(manifest, null, 2) + '\n');

