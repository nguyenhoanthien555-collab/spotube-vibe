"""Lightweight GitHub self-updater for Spotube (updates app code while preserving data/ & runtime/)."""
from __future__ import annotations

import json
import os
import shutil
import time
import zipfile
from pathlib import Path
from typing import Any

import requests

ROOT_DIR = Path(__file__).resolve().parent.parent
VERSION_FILE = ROOT_DIR / "version.json"
DATA_DIR = ROOT_DIR / "data"

# Only these paths are overwritten during an update; data/, runtime/, .venv/, .git/ are NEVER touched.
UPDATABLE_FILES = ("main.py", "version.json", "README.txt", "SpotubeLauncher.cs", "PROGRESS.md")
UPDATABLE_DIRS = ("backend", "frontend", "assets")


def _parse_ver(v: str) -> tuple[int, ...]:
    nums = []
    for part in str(v or "0").strip().lstrip("vV").split("."):
        digits = "".join(ch for ch in part if ch.isdigit())
        nums.append(int(digits) if digits else 0)
    while len(nums) < 3:
        nums.append(0)
    return tuple(nums)


def get_local_info() -> dict[str, Any]:
    default = {
        "version": "1.3.0",
        "repo": "nguyenhoanthien555-collab/spotube-vibe",
        "releaseRepo": "nguyenhoanthien555-collab/Spotube_released",
        "branch": "main",
        "changelog": "",
    }
    if VERSION_FILE.exists():
        try:
            data = json.loads(VERSION_FILE.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                default.update(data)
        except Exception:
            pass
    return default


def _resolve_update_repo(local: dict[str, Any]) -> str:
    return str(local.get("releaseRepo") or local.get("repo") or "nguyenhoanthien555-collab/Spotube_released").strip()


def check_for_updates() -> dict[str, Any]:
    local = get_local_info()
    repo = _resolve_update_repo(local)
    branch = local.get("branch", "main").strip() or "main"
    if not repo or "/" not in repo:
        return {
            "ok": False,
            "localVersion": local["version"],
            "hasUpdate": False,
            "error": "Chưa cấu hình repo GitHub trong version.json",
        }

    url = f"https://raw.githubusercontent.com/{repo}/{branch}/version.json?t={int(time.time())}"
    try:
        r = requests.get(url, timeout=6, headers={"Cache-Control": "no-cache"})
        if r.status_code == 404:
            return {
                "ok": False,
                "localVersion": local["version"],
                "repo": repo,
                "hasUpdate": False,
                "error": "Chưa tìm thấy repo/version.json trên GitHub (có thể repo chưa được push hoặc đang ở chế độ Private).",
            }
        r.raise_for_status()
        remote = r.json()
        remote_ver = str(remote.get("version") or "0.0.0")
        has_update = _parse_ver(remote_ver) > _parse_ver(local["version"])
        return {
            "ok": True,
            "localVersion": local["version"],
            "remoteVersion": remote_ver,
            "hasUpdate": has_update,
            "changelog": remote.get("changelog") or "",
            "repo": repo,
            "branch": branch,
        }
    except Exception as exc:
        return {
            "ok": False,
            "localVersion": local["version"],
            "repo": repo,
            "hasUpdate": False,
            "error": str(exc),
        }


def apply_update() -> dict[str, Any]:
    local = get_local_info()
    repo = _resolve_update_repo(local)
    branch = local.get("branch", "main").strip() or "main"
    if not repo:
        return {"ok": False, "error": "Missing GitHub repo in version.json"}

    DATA_DIR.mkdir(parents=True, exist_ok=True)
    # 1. Prefer silent Spotube_Setup.exe upgrade when distributed via Spotube_released
    if os.name == "nt":
        setup_url = f"https://raw.githubusercontent.com/{repo}/{branch}/Spotube_Setup.exe"
        setup_dir = DATA_DIR / "update_download"
        setup_dir.mkdir(parents=True, exist_ok=True)
        setup_exe = setup_dir / "Spotube_Setup.exe"
        try:
            with requests.get(setup_url, stream=True, timeout=(8, 90)) as r:
                if r.status_code == 200:
                    with open(setup_exe, "wb") as f:
                        for chunk in r.iter_content(chunk_size=131072):
                            if chunk:
                                f.write(chunk)
                    if setup_exe.exists() and setup_exe.stat().st_size > 1_000_000 and setup_exe.read_bytes()[:2] == b"MZ":
                        import subprocess

                        remote_ver = check_for_updates().get("remoteVersion") or ""
                        flags = 0x00000008 | 0x00000200 | 0x08000000  # DETACHED_PROCESS | NEW_PROCESS_GROUP | CREATE_NO_WINDOW
                        subprocess.Popen(
                            [
                                str(setup_exe),
                                "--silent",
                                f"--wait-pid={os.getpid()}",
                                f"--dir={ROOT_DIR}",
                                "--relaunch",
                            ],
                            cwd=str(setup_dir),
                            creationflags=flags,
                            close_fds=True,
                        )
                        return {
                            "ok": True,
                            "updatedTo": remote_ver or local.get("version"),
                            "hotApplied": False,
                            "needsRestart": True,
                            "restarting": True,
                        }
        except Exception as exc:
            # Fall through to source zip check only if exe wasn't applicable
            if "Spotube_released" in repo:
                return {"ok": False, "error": f"Không tải được bộ cập nhật Spotube_Setup.exe: {exc}"}

    zip_url = f"https://github.com/{repo}/archive/refs/heads/{branch}.zip"
    tmp_zip = DATA_DIR / "update_download.zip"
    stage_dir = DATA_DIR / "update_stage"

    try:
        if stage_dir.exists():
            shutil.rmtree(stage_dir, ignore_errors=True)
        with requests.get(zip_url, stream=True, timeout=(8, 45)) as r:
            r.raise_for_status()
            with open(tmp_zip, "wb") as f:
                for chunk in r.iter_content(chunk_size=131072):
                    if chunk:
                        f.write(chunk)

        with zipfile.ZipFile(tmp_zip, "r") as zf:
            zf.extractall(stage_dir)

        subdirs = [p for p in stage_dir.iterdir() if p.is_dir()]
        if not subdirs:
            return {"ok": False, "error": "Gói cập nhật trống hoặc không hợp lệ"}
        src_root = subdirs[0]

        for fname in UPDATABLE_FILES:
            src_file = src_root / fname
            if src_file.exists() and src_file.is_file():
                shutil.copy2(src_file, ROOT_DIR / fname)

        for dname in UPDATABLE_DIRS:
            src_sub = src_root / dname
            dst_sub = ROOT_DIR / dname
            if not src_sub.exists() or not src_sub.is_dir():
                continue
            for root, dirs, files in os.walk(src_sub):
                dirs[:] = [d for d in dirs if d != "__pycache__"]
                rel = Path(root).relative_to(src_sub)
                target_dir = dst_sub / rel
                target_dir.mkdir(parents=True, exist_ok=True)
                for fn in files:
                    shutil.copy2(Path(root) / fn, target_dir / fn)

        new_info = get_local_info()
        return {
            "ok": True,
            "updatedTo": new_info.get("version"),
            "changelog": new_info.get("changelog", ""),
            "hotApplied": True,
            "needsRestart": False,
        }
    except Exception as exc:
        return {"ok": False, "error": str(exc)}
    finally:
        tmp_zip.unlink(missing_ok=True)
        shutil.rmtree(stage_dir, ignore_errors=True)
