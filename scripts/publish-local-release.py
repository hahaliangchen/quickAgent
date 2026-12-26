#!/usr/bin/env python3
"""Publish local QuickAgent release packages directly to GitHub Releases.

Supports both:
  1. Initial release creation (e.g. Linux + Windows built locally)
  2. Incremental multi-machine / multi-person append to the SAME version
     (e.g. a colleague builds macOS on their Mac later and runs this script
      with the same `--version`; existing Linux/Windows assets and checksums
      in SHA256SUMS.txt & latest.json are automatically preserved and merged).

Zero third-party dependencies (pure Python 3 standard library). Works on Linux,
Windows, and macOS.

Examples:
    # 1) Publish Linux (+ Windows if already built) for v0.2.4:
    python3 scripts/publish-local-release.py \\
        --version 0.2.4 \\
        --assets dist/QuickAgent-0.2.4-Linux-x86_64-portable.tar.gz \\
                 dist/quickagent_0.2.4_amd64.deb \\
                 /home/goodtime/win11_data/shared/quickagent-win-out/QuickAgent-0.2.4-Windows-x64-portable.zip \\
                 /home/goodtime/win11_data/shared/quickagent-win-out/QuickAgent-Setup-0.2.4-x64.exe

    # 2) Later on macOS, append Apple Silicon packages to the SAME v0.2.4 release:
    python3 scripts/publish-local-release.py \\
        --version 0.2.4 \\
        --assets dist/QuickAgent-0.2.4-macOS-arm64-portable.tar.gz \\
                 dist/QuickAgent-0.2.4-macOS-arm64.dmg
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import http.client
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any, Optional

DEFAULT_REPO = "quickagent-lab/quickagent"
USER_AGENT = "QuickAgent-Local-Release-Publisher/1.0"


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
    if ("windows" in low or "win" in low) and ("arm64" in low or "aarch64" in low) and low.endswith(".zip"):
        return ("windows-aarch64", 100 if "portable" in low else 90)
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


def parse_sha256sums(text: str) -> dict[str, str]:
    sums: dict[str, str] = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split(None, 1)
        if len(parts) == 2:
            digest = parts[0].strip().lower()
            name = parts[1].strip().lstrip("*")
            if re.fullmatch(r"[0-9a-f]{64}", digest) and name:
                sums[name] = digest
    return sums


def merge_manifest_and_sums(
    version: str,
    repo: str,
    new_files: list[tuple[str, str, int]],
    existing_sums_text: str = "",
    existing_manifest: Optional[dict[str, Any]] = None,
    notes: str = "",
) -> tuple[str, dict[str, Any]]:
    """Merge newly uploaded release files with any existing release checksums & latest.json."""
    tag = f"v{version}"
    base_url = f"https://github.com/{repo}/releases/download/{tag}"
    release_url = f"https://github.com/{repo}/releases/tag/{tag}"

    merged_sums = parse_sha256sums(existing_sums_text)
    merged_platforms: dict[str, tuple[int, dict[str, Any]]] = {}

    if existing_manifest and isinstance(existing_manifest.get("platforms"), dict):
        for plat_key, entry in existing_manifest["platforms"].items():
            if not isinstance(entry, dict):
                continue
            name = str(entry.get("name") or "")
            det = detect_platform_key(name)
            score = det[1] if det else 80
            merged_platforms[plat_key] = (score, dict(entry))
            sha = str(entry.get("sha256") or "").lower()
            if name and re.fullmatch(r"[0-9a-f]{64}", sha) and name not in merged_sums:
                merged_sums[name] = sha

    for name, digest, size in new_files:
        merged_sums[name] = digest
        det = detect_platform_key(name)
        if det:
            plat_key, score = det
            prev = merged_platforms.get(plat_key)
            if prev is None or score >= prev[0]:
                merged_platforms[plat_key] = (
                    score,
                    {
                        "name": name,
                        "url": f"{base_url}/{name}",
                        "sha256": digest,
                        "size": size,
                    },
                )

    sums_lines = [f"{merged_sums[name]}  {name}" for name in sorted(merged_sums.keys())]
    sums_text = "\n".join(sums_lines) + "\n"

    final_notes = notes.strip()
    if not final_notes and existing_manifest:
        final_notes = str(existing_manifest.get("notes") or "").strip()
    if not final_notes:
        final_notes = f"QuickAgent {tag} 正式发布（支持应用内圆环进度自动下载、校验 SHA-256 并重启更新）。"

    manifest = {
        "version": version,
        "published_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "notes": final_notes,
        "release_url": release_url,
        "platforms": {k: v[1] for k, v in sorted(merged_platforms.items())},
    }
    return sums_text, manifest


def detect_repo_from_git() -> str:
    try:
        out = subprocess.check_output(
            ["git", "remote", "get-url", "origin"],
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=5,
        ).strip()
        m = re.search(r"github\.com[:/]([^/]+/[^/.]+?)(?:\.git)?$", out)
        if m:
            return m.group(1)
    except Exception:
        pass
    return DEFAULT_REPO


def resolve_github_token(explicit: str) -> str:
    if explicit.strip():
        return explicit.strip()
    for env_key in ("GITHUB_TOKEN", "GH_TOKEN"):
        val = os.environ.get(env_key, "").strip()
        if val:
            return val
    # Fall back to the user's configured git credential helper for github.com
    try:
        proc = subprocess.run(
            ["git", "credential", "fill"],
            input="protocol=https\nhost=github.com\n\n",
            capture_output=True,
            text=True,
            timeout=10,
        )
        if proc.returncode == 0:
            for line in proc.stdout.splitlines():
                if line.startswith("password="):
                    tok = line.split("=", 1)[1].strip()
                    if tok:
                        return tok
    except Exception:
        pass
    raise SystemExit(
        "ERROR: 未找到 GitHub Token。\n"
        "请传入 --token <PAT>、设置环境变量 GITHUB_TOKEN / GH_TOKEN，或先配置 git credential。"
    )


def gh_api(
    method: str,
    url: str,
    token: str,
    payload: Optional[dict[str, Any]] = None,
    accept: str = "application/vnd.github+json",
) -> tuple[int, bytes]:
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": accept,
        "User-Agent": USER_AGENT,
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def download_release_asset_text(asset: dict[str, Any], token: str) -> str:
    api_url = asset.get("url")
    if api_url:
        status, body = gh_api("GET", api_url, token, accept="application/octet-stream")
        if status == 200:
            return body.decode("utf-8", errors="replace")
    dl_url = asset.get("browser_download_url")
    if dl_url:
        req = urllib.request.Request(dl_url, headers={"User-Agent": USER_AGENT})
        with urllib.request.urlopen(req, timeout=30) as resp:
            return resp.read().decode("utf-8", errors="replace")
    return ""


def upload_asset_streaming(
    upload_url_template: str,
    token: str,
    name: str,
    content_type: str,
    file_path: Optional[Path] = None,
    raw_bytes: Optional[bytes] = None,
) -> None:
    base_upload = upload_url_template.split("{", 1)[0]
    query = urllib.parse.urlencode({"name": name})
    full_url = f"{base_upload}?{query}"
    parsed = urllib.parse.urlparse(full_url)

    size = file_path.stat().st_size if file_path is not None else len(raw_bytes or b"")
    conn = http.client.HTTPSConnection(parsed.hostname, parsed.port or 443, timeout=600)
    path_with_query = f"{parsed.path}?{parsed.query}"
    conn.putrequest("POST", path_with_query)
    conn.putheader("Authorization", f"Bearer {token}")
    conn.putheader("Accept", "application/vnd.github+json")
    conn.putheader("User-Agent", USER_AGENT)
    conn.putheader("Content-Type", content_type)
    conn.putheader("Content-Length", str(size))
    conn.endheaders()

    if file_path is not None:
        sent = 0
        last_pct = -1
        with file_path.open("rb") as f:
            while True:
                chunk = f.read(1024 * 1024)
                if not chunk:
                    break
                conn.send(chunk)
                sent += len(chunk)
                pct = int(sent * 100 / max(size, 1))
                if pct >= last_pct + 10 or sent == size:
                    last_pct = pct
                    print(
                        f"  uploading {name}: {sent / (1024 * 1024):.1f} / {size / (1024 * 1024):.1f} MB ({pct}%)",
                        flush=True,
                    )
    else:
        conn.send(raw_bytes or b"")

    resp = conn.getresponse()
    body = resp.read()
    conn.close()
    if resp.status not in (200, 201):
        raise SystemExit(
            f"ERROR: 上传 {name} 失败 (HTTP {resp.status}): {body.decode('utf-8', errors='replace')[:400]}"
        )


def collect_asset_files(inputs: list[str], version: str) -> list[Path]:
    found: dict[str, Path] = {}
    for raw in inputs:
        p = Path(raw)
        if p.is_file():
            if p.name in ("SHA256SUMS.txt", "latest.json") or p.name.endswith(".sha256"):
                continue
            found[p.name] = p
        elif p.is_dir():
            for child in sorted(p.iterdir(), key=lambda x: x.name):
                if not child.is_file():
                    continue
                if child.name in ("SHA256SUMS.txt", "latest.json") or child.name.endswith(".sha256"):
                    continue
                if version in child.name:
                    found[child.name] = child
        else:
            raise SystemExit(f"ERROR: 找不到待发布文件或目录：{raw}")
    if not found:
        raise SystemExit(f"ERROR: 未在指定路径中找到包含版本号 {version} 的安装包文件")
    return [found[k] for k in sorted(found.keys())]


def run_self_test() -> int:
    # Step 1: initial Linux + Windows publish
    sums1, man1 = merge_manifest_and_sums(
        version="0.2.4",
        repo=DEFAULT_REPO,
        new_files=[
            ("QuickAgent-0.2.4-Linux-x86_64-portable.tar.gz", "1" * 64, 117_000_000),
            ("quickagent_0.2.4_amd64.deb", "2" * 64, 87_000_000),
            ("QuickAgent-0.2.4-Windows-x64-portable.zip", "3" * 64, 128_000_000),
        ],
        notes="Initial Linux + Windows release",
    )
    assert sorted(man1["platforms"].keys()) == ["linux-x86_64", "windows-x86_64"]
    assert "quickagent_0.2.4_amd64.deb" in sums1

    # Step 2: colleague later appends macOS arm64 to SAME v0.2.4 release
    sums2, man2 = merge_manifest_and_sums(
        version="0.2.4",
        repo=DEFAULT_REPO,
        new_files=[
            ("QuickAgent-0.2.4-macOS-arm64-portable.tar.gz", "4" * 64, 120_000_000),
            ("QuickAgent-0.2.4-macOS-arm64.dmg", "5" * 64, 125_000_000),
        ],
        existing_sums_text=sums1,
        existing_manifest=man1,
    )
    assert sorted(man2["platforms"].keys()) == [
        "linux-x86_64",
        "macos-aarch64",
        "windows-x86_64",
    ], man2["platforms"]
    assert man2["platforms"]["macos-aarch64"]["name"] == "QuickAgent-0.2.4-macOS-arm64-portable.tar.gz"
    assert man2["notes"] == "Initial Linux + Windows release"
    parsed_sums = parse_sha256sums(sums2)
    assert len(parsed_sums) == 5
    print("publish-local-release.py self-test OK")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Publish or incrementally append local QuickAgent artifacts to GitHub Releases"
    )
    parser.add_argument("--version", help="Release version without leading v (e.g. 0.2.4)")
    parser.add_argument(
        "--assets",
        nargs="+",
        default=[],
        help="Release files or directories containing version-tagged archives",
    )
    parser.add_argument("--repo", default="", help=f"GitHub owner/repo (default: auto or {DEFAULT_REPO})")
    parser.add_argument("--target", default="feat/context-as-code-v2", help="Target branch/SHA if creating tag")
    parser.add_argument("--notes", default="", help="Optional release notes markdown")
    parser.add_argument("--notes-file", default="", help="Read release notes from file")
    parser.add_argument("--prerelease", action="store_true", help="Mark as pre-release")
    parser.add_argument("--token", default="", help="GitHub PAT (defaults to $GITHUB_TOKEN / $GH_TOKEN / git credential)")
    parser.add_argument("--dry-run", action="store_true", help="Compute hashes and print merged manifest without uploading")
    parser.add_argument("--self-test", action="store_true", help="Run built-in unit test and exit")
    args = parser.parse_args()

    if args.self_test:
        return run_self_test()

    if not args.version:
        raise SystemExit("ERROR: --version is required (e.g. --version 0.2.4)")

    version = args.version.strip().lstrip("vV")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:[.-][0-9A-Za-z.-]+)?", version):
        raise SystemExit(f"ERROR: 非法版本号：{version!r}")

    tag = f"v{version}"
    repo = args.repo.strip() or detect_repo_from_git()
    files = collect_asset_files(args.assets, version)
    notes = args.notes
    if args.notes_file:
        notes = Path(args.notes_file).read_text(encoding="utf-8").strip()

    print(f"==> Preparing {repo} {tag} ({len(files)} local files):")
    new_entries: list[tuple[str, str, int]] = []
    for f in files:
        digest = sha256_file(f)
        size = f.stat().st_size
        new_entries.append((f.name, digest, size))
        print(f"  - {f.name} ({size / (1024 * 1024):.1f} MB) sha256={digest[:16]}...")

    if args.dry_run:
        sums_text, manifest = merge_manifest_and_sums(version, repo, new_entries, notes=notes)
        print("\n--- SHA256SUMS.txt ---")
        print(sums_text)
        print("--- latest.json ---")
        print(json.dumps(manifest, indent=2, ensure_ascii=False))
        return 0

    token = resolve_github_token(args.token)
    api_base = f"https://api.github.com/repos/{repo}"

    status, body = gh_api("GET", f"{api_base}/releases/tags/{tag}", token)
    existing_sums_text = ""
    existing_manifest: Optional[dict[str, Any]] = None
    if status == 200:
        release = json.loads(body.decode("utf-8"))
        print(f"==> Found existing release {tag}; merging & appending new platform assets...")
        for asset in release.get("assets", []):
            if asset.get("name") == "SHA256SUMS.txt":
                existing_sums_text = download_release_asset_text(asset, token)
            elif asset.get("name") == "latest.json":
                try:
                    existing_manifest = json.loads(download_release_asset_text(asset, token))
                except Exception:
                    existing_manifest = None
    elif status == 404:
        print(f"==> Creating new GitHub Release {tag}...")
        create_body = notes.strip() or (
            f"QuickAgent {tag} 正式发布（支持应用内圆环进度自动下载、校验 SHA-256 并重启更新）。"
        )
        c_status, c_body = gh_api(
            "POST",
            f"{api_base}/releases",
            token,
            payload={
                "tag_name": tag,
                "target_commitish": args.target,
                "name": f"QuickAgent {tag}",
                "body": create_body,
                "draft": False,
                "prerelease": bool(args.prerelease),
            },
        )
        if c_status not in (200, 201):
            raise SystemExit(
                f"ERROR: 创建 Release {tag} 失败 (HTTP {c_status}): "
                f"{c_body.decode('utf-8', errors='replace')[:400]}"
            )
        release = json.loads(c_body.decode("utf-8"))
    else:
        raise SystemExit(
            f"ERROR: 查询 Release {tag} 失败 (HTTP {status}): {body.decode('utf-8', errors='replace')[:400]}"
        )

    existing_assets_by_name = {
        a["name"]: a["id"] for a in release.get("assets", []) if "name" in a and "id" in a
    }
    upload_url = release["upload_url"]

    def delete_if_exists(asset_name: str) -> None:
        aid = existing_assets_by_name.get(asset_name)
        if aid is not None:
            d_status, d_body = gh_api("DELETE", f"{api_base}/releases/assets/{aid}", token)
            if d_status not in (200, 204, 404):
                raise SystemExit(
                    f"ERROR: 删除旧附件 {asset_name} 失败 (HTTP {d_status}): "
                    f"{d_body.decode('utf-8', errors='replace')[:300]}"
                )

    for f in files:
        delete_if_exists(f.name)
        upload_asset_streaming(upload_url, token, f.name, "application/octet-stream", file_path=f)

    sums_text, manifest = merge_manifest_and_sums(
        version=version,
        repo=repo,
        new_files=new_entries,
        existing_sums_text=existing_sums_text,
        existing_manifest=existing_manifest,
        notes=notes,
    )
    delete_if_exists("SHA256SUMS.txt")
    upload_asset_streaming(
        upload_url,
        token,
        "SHA256SUMS.txt",
        "text/plain; charset=utf-8",
        raw_bytes=sums_text.encode("utf-8"),
    )
    delete_if_exists("latest.json")
    upload_asset_streaming(
        upload_url,
        token,
        "latest.json",
        "application/json; charset=utf-8",
        raw_bytes=(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n").encode("utf-8"),
    )

    print(f"\n==> Published {release.get('html_url', f'https://github.com/{repo}/releases/tag/{tag}')}")
    print(f"    Platforms in latest.json: {', '.join(sorted(manifest['platforms'].keys()))}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
