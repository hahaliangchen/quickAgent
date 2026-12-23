#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${VERSION:-$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$ROOT/Cargo.toml" | head -n 1)}"
OUT_DIR="${OUT_DIR:-$ROOT/dist}"
INTERNAL=0
SMART=0
for arg in "$@"; do
  case "$arg" in
    --internal-daily-report) INTERNAL=1 ;;
    --smart-search) SMART=1 ;;
    *) echo "未知参数：$arg" >&2; exit 2 ;;
  esac
done
[[ "$(uname -s)" == Darwin ]] || { echo "DMG 需要在 macOS 上构建。" >&2; exit 1; }
for cmd in cargo hdiutil iconutil sips rsync; do
  command -v "$cmd" >/dev/null || { echo "缺少依赖：$cmd" >&2; exit 1; }
done
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
arch="$(uname -m)"
stage="$(mktemp -d "${TMPDIR:-/tmp}/quickagent-macos.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
desktop_args=(--release --manifest-path "$ROOT/desktop-iced/Cargo.toml" --bin quickagent-iced)
if [[ "$INTERNAL" == 1 ]]; then desktop_args+=(--features internal-daily-report); fi
echo "构建 QuickAgent（${arch}）"
cargo build "${desktop_args[@]}"
echo "构建 Office 服务"
cargo build --release --manifest-path "$ROOT/office/Cargo.toml" \
  --bin db-server --bin excel-server --bin word-server --bin pdf-server --bin ppt-server --bin ppt-font-server
app="$stage/image/QuickAgent.app"
resources="$app/Contents/Resources"
mkdir -p "$app/Contents/MacOS" "$resources/src/server/builtin_plugins"
install -m 755 "${CARGO_TARGET_DIR:-$ROOT/desktop-iced/target}/release/quickagent-iced" "$app/Contents/MacOS/quickagent-iced"
while IFS= read -r -d '' file; do
  rel="${file#"$ROOT/src/server/builtin_plugins/"}"
  [[ "$INTERNAL" == 1 || "$rel" != daily_report/* ]] || continue
  [[ "$SMART" == 1 || "$rel" != smart_search/* ]] || continue
  mkdir -p "$resources/src/server/builtin_plugins/$(dirname "$rel")"
  cp -p "$file" "$resources/src/server/builtin_plugins/$rel"
done < <(find "$ROOT/src/server/builtin_plugins" -type f \( -name '*.json' -o -name '*.md' -o -name '*.sql' \) -print0)
if [[ -d "$ROOT/bundled_plugins" ]]; then
  mkdir -p "$resources/bundled_plugins"
  rsync -a --exclude='bin/' "$ROOT/bundled_plugins/" "$resources/bundled_plugins/"
  for entry in db:db-server excel:excel-server word:word-server pdf:pdf-server ppt:ppt-server ppt:ppt-font-server; do
    plugin="${entry%%:*}"
    binary="${entry#*:}"
    mkdir -p "$resources/bundled_plugins/$plugin/bin"
    install -m 755 "${CARGO_TARGET_DIR:-$ROOT/office/target}/release/$binary" "$resources/bundled_plugins/$plugin/bin/$binary"
  done
fi
if [[ -f "$ROOT/scripts/quickagent_mcp.py" ]]; then
  mkdir -p "$resources/mcp"
  install -m 755 "$ROOT/scripts/quickagent_mcp.py" "$resources/mcp/quickagent_mcp.py"
  if [[ -f "$ROOT/.agents/skills/quickagent-control/SKILL.md" ]]; then
    install -m 644 "$ROOT/.agents/skills/quickagent-control/SKILL.md" "$resources/mcp/SKILL.md"
  fi
  if [[ -f "$ROOT/scripts/quickagent_mcp_README.md" ]]; then
    install -m 644 "$ROOT/scripts/quickagent_mcp_README.md" "$resources/mcp/README.md"
  fi
fi
if [[ "$SMART" == 1 ]]; then
  engine="${SMART_SEARCH_ENGINE_BIN:-$ROOT/engines/smart_search/bin/smart-search-engine}"
  [[ -f "$engine" ]] || { echo "找不到智能搜索引擎：$engine" >&2; exit 1; }
  mkdir -p "$resources/engines/smart_search/bin"
  install -m 755 "$engine" "$resources/engines/smart_search/bin/smart-search-engine"
  if [[ -d "$ROOT/engines/smart_search/brain" ]]; then
    rsync -a "$ROOT/engines/smart_search/brain/" "$resources/engines/smart_search/brain/"
  fi
fi
# 若仓库 `cores/` 或 ~/.quickagent/cores/ 下有对应架构的 FBNeo 核心，自动打入 App 资源目录（随同 codesign 签名）
fbneo_src=""
for cand in \
  "$ROOT/cores/macos-$arch/fbneo_libretro.dylib" \
  "$ROOT/cores/fbneo_libretro.dylib" \
  "${HOME:-}/.quickagent/cores/fbneo_libretro.dylib"; do
  if [[ -f "$cand" ]]; then
    fbneo_src="$cand"
    break
  fi
done
if [[ -n "$fbneo_src" ]]; then
  echo "打包 FBNeo 街机核心：$fbneo_src"
  mkdir -p "$resources/cores"
  install -m 755 "$fbneo_src" "$resources/cores/fbneo_libretro.dylib"
  install -m 644 "$ROOT"/cores/{FBNeo-LICENSE.txt,MAME-LICENSE.txt,README.md} "$resources/cores/"
fi
iconset="$stage/QuickAgent.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$ROOT/desktop-iced/assets/icons/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$ROOT/desktop-iced/assets/icons/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/QuickAgent.icns"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>QuickAgent</string>
<key>CFBundleDisplayName</key><string>QuickAgent</string>
<key>CFBundleIdentifier</key><string>com.grow.agent</string>
<key>CFBundleExecutable</key><string>quickagent-iced</string>
<key>CFBundleIconFile</key><string>QuickAgent</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>$VERSION</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
ln -s /Applications "$stage/image/Applications"
if [[ -n "${MACOS_CODESIGN_IDENTITY:-}" ]]; then
  codesign --force --deep --options runtime --sign "$MACOS_CODESIGN_IDENTITY" "$app"
else
  # Ad-hoc signing is required on Apple Silicon so bundled Mach-O binaries launch cleanly.
  codesign --force --deep --sign - "$app"
fi
tar_gz="$OUT_DIR/QuickAgent-$VERSION-macOS-$arch-portable.tar.gz"
rm -f "$tar_gz"
tar -C "$stage/image" -czf "$tar_gz" "QuickAgent.app"
echo "Portable tar.gz 已生成：$tar_gz"
dmg="$OUT_DIR/QuickAgent-$VERSION-macOS-$arch.dmg"
for attempt in 1 2 3; do
  if hdiutil create -volname QuickAgent -srcfolder "$stage/image" -format UDZO -ov "$dmg"; then
    break
  fi
  if [[ "$attempt" == 3 ]]; then
    echo "hdiutil 连续 3 次创建 DMG 失败" >&2
    exit 1
  fi
  sleep 3
done
echo "DMG 已生成：$dmg"
