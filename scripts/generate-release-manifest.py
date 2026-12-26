#!/usr/bin/env python3
"""Generate SHA256SUMS.txt and latest.json for QuickAgent GitHub / intranet releases.

Usage:
    python3 scripts/generate-release-manifest.py \\
        --version 0.2.2 \\
        --dir dist \\
        --base-url https://github.com/quickagent-lab/quickagent/releases/download/v0.2.2 \\
        --notes "- 新功能 1\\n- 修复 2"
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
from pathlib import Path
from typing import Optional


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(1024 * 1024)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def detect_platform_key(filename: str) -> Optional[tuple[str, int]]:
    low = filename.lower()
    if low.endswith((".sha256", ".txt", ".json", ".sig")):
        return None
    if "linux" in low and ("x86_64" in low or "amd64" in low) and low.endswith((".tar.gz", ".tgz")):
        return ("linux-x86_64", 100 if "portable" in low else 90)
    if "linux" in low and ("aarch64" in low or "arm64" in low) and low.endswith((".tar.gz", ".tgz")):
        return ("linux-aarch64", 100 if "portable" in low else 90)
    if ("windows" in low or "win" in low) and ("x64" in low or "x86_64" in low) and low.endswith(".zip"):
        return ("windows-x86_64", 100 if "portable" in low else 90)
    if ("macos" in low or "darwin" in low) and ("arm64" in low or "aarch64" in low):
        if low.endswith((".tar.gz", ".tgz", ".zip")):
            return ("macos-aarch64", 100)
        if low.endswith(".dmg"):
            return ("macos-aarch64", 50)
    if ("macos" in low or "darwin" in low) and ("x86_64" in low or "amd64" in low):
        if low.endswith((".tar.gz", ".tgz", ".zip")):
            return ("macos-x86_64", 100)
        if low.endswith(".dmg"):
            return ("macos-x86_64", 50)
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate QuickAgent SHA256SUMS.txt and latest.json")
    parser.add_argument("--version", required=True, help="Release version (e.g. 0.2.2)")
    parser.add_argument("--dir", default="dist", help="Directory containing built release archives")
    parser.add_argument(
        "--base-url",
        default="",
        help="Base download URL (leave empty to emit relative filenames for intranet hosting)",
    )
    parser.add_argument("--release-url", default="", help="Optional release notes web page URL")
    parser.add_argument("--notes", default="", help="Release notes markdown text")
    parser.add_argument("--notes-file", default="", help="Read release notes from a text/markdown file")
    args = parser.parse_args()

    out_dir = Path(args.dir)
    if not out_dir.is_dir():
        raise SystemExit(f"Release directory does not exist: {out_dir}")

    version = args.version.strip().lstrip("vV")
    notes = args.notes
    if args.notes_file:
        notes = Path(args.notes_file).read_text(encoding="utf-8").strip()
    base_url = args.base_url.rstrip("/")

    sum_lines: list[str] = []
    chosen: dict[str, tuple[int, dict]] = {}

    for entry in sorted(out_dir.iterdir(), key=lambda p: p.name):
        if not entry.is_file():
            continue
        if entry.name in ("SHA256SUMS.txt", "latest.json") or entry.name.endswith(".sha256"):
            continue
        if version not in entry.name:
            continue
        digest = sha256_file(entry)
        size = entry.stat().st_size
        sum_lines.append(f"{digest}  {entry.name}")
        detected = detect_platform_key(entry.name)
        if detected:
            plat_key, score = detected
            prev = chosen.get(plat_key)
            if prev is None or score > prev[0]:
                url = f"{base_url}/{entry.name}" if base_url else entry.name
                chosen[plat_key] = (
                    score,
                    {
                        "name": entry.name,
                        "url": url,
                        "sha256": digest,
                        "size": size,
                    },
                )

    if not sum_lines:
        raise SystemExit(f"No release files containing version '{version}' found in {out_dir}")

    sums_path = out_dir / "SHA256SUMS.txt"
    sums_path.write_text("\n".join(sum_lines) + "\n", encoding="utf-8")

    manifest = {
        "version": version,
        "published_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "notes": notes,
        "release_url": args.release_url
        or f"https://github.com/quickagent-lab/quickagent/releases/tag/v{version}",
        "platforms": {k: v[1] for k, v in sorted(chosen.items())},
    }
    manifest_path = out_dir / "latest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Wrote {sums_path} ({len(sum_lines)} files)")
    print(f"Wrote {manifest_path} (platforms: {', '.join(sorted(chosen.keys()))})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
