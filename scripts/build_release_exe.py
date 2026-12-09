"""Build standalone Spotube_Setup.exe (~24MB) and update E:\\Spotube_released cleanly."""
from __future__ import annotations

import json
import shutil
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(r"E:\Spotube")
RELEASE_DIR = Path(r"E:\Spotube_released")
CSC = Path(r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe")
DOTNET_DIR = CSC.parent

RUNTIME_CACHE_CANDIDATES = [
    Path(r"C:\Users\Hoan Thien\.gemini\antigravity\brain\7c43c4a0-337f-4360-9f13-060285f212b2\scratch\stage_public\_runtime_cache"),
    Path(r"C:\Users\Hoan Thien\.gemini\antigravity\brain\7c43c4a0-337f-4360-9f13-060285f212b2\scratch\stage_portable\_runtime_cache"),
]


def _find_runtime_cache() -> Path:
    for p in RUNTIME_CACHE_CANDIDATES:
        if (p / "pythonw.exe").exists():
            return p
    local_rt = ROOT / "runtime"
    if (local_rt / "pythonw.exe").exists():
        return local_rt
    raise FileNotFoundError("Could not locate clean bundled Python runtime/")


def _should_skip(rel: Path) -> bool:
    s = rel.as_posix()
    for part in rel.parts:
        if part in ("__pycache__", ".pytest_cache", ".git"):
            return True
    if s.endswith((".pyc", ".pyo", ".log", ".tmp")):
        return True
    return False


def build_payload_zip(out_zip: Path, runtime_dir: Path) -> None:
    if out_zip.exists():
        out_zip.unlink()

    with zipfile.ZipFile(out_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        # 1. Bundled runtime/
        for fp in runtime_dir.rglob("*"):
            if fp.is_dir():
                continue
            rel = Path("runtime") / fp.relative_to(runtime_dir)
            if _should_skip(rel):
                continue
            zf.write(fp, rel.as_posix())

        # 2. Source & assets (NO data/, NO PROGRESS.md personal logs, NO .git)
        for d in ("assets", "backend", "frontend"):
            src_d = ROOT / d
            for fp in src_d.rglob("*"):
                if fp.is_dir():
                    continue
                rel = Path(d) / fp.relative_to(src_d)
                if _should_skip(rel):
                    continue
                zf.write(fp, rel.as_posix())

        for fname in ("main.py", "Sora.exe", "SoraLauncher.c", "SoraLauncher.rc", "Spotube.exe", "SpotubeLauncher.cs", "version.json"):
            fp = ROOT / fname
            if fp.exists():
                zf.write(fp, fname)

        # 3. Rust .pyd accelerators
        fast_lib = ROOT / ".fast" / "lib"
        if fast_lib.exists():
            for p in fast_lib.glob("*.pyd"):
                zf.write(p, f".fast/lib/{p.name}")

        # 4. Empty data/ marker folder
        zf.writestr("data/", "")


def compile_setup_exe(payload_zip: Path, out_exe: Path) -> None:
    if not CSC.exists():
        raise FileNotFoundError(f"Missing C# compiler at {CSC}")
    ico = ROOT / "assets" / "sora.ico"
    if not ico.exists():
        ico = ROOT / "assets" / "spotube_vibe.ico"
    logo_png = ROOT / "assets" / "sora.png"
    if not logo_png.exists():
        logo_png = ROOT / "assets" / "spotube.png"
    ver_json = ROOT / "version.json"

    cmd = [
        str(CSC),
        "/nologo",
        "/utf8output",
        "/codepage:65001",
        "/target:winexe",
        "/platform:x64",
        "/optimize+",
        f"/win32icon:{ico}",
        f"/out:{out_exe}",
        f"/resource:{payload_zip},Spotube_Payload.zip",
        f"/resource:{logo_png},spotube_logo.png",
        f"/resource:{ver_json},version.json",
        "/reference:System.Windows.Forms.dll",
        "/reference:System.Drawing.dll",
        f"/reference:{DOTNET_DIR / 'System.IO.Compression.dll'}",
        f"/reference:{DOTNET_DIR / 'System.IO.Compression.FileSystem.dll'}",
        str(ROOT / "SpotubeSetup.cs"),
    ]
    res = subprocess.run(cmd, cwd=str(ROOT), capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"csc.exe failed:\n{res.stdout}\n{res.stderr}")


def write_release_docs(version: str, changelog: str) -> None:
    shutil.copy2(ROOT / "version.json", RELEASE_DIR / "version.json")
    readme = f"""# Sora — Cài đặt nhanh 1-Click (v{version})

Trình phát nhạc YouTube Music desktop siêu nhẹ, lời bài hát đồng bộ đa nguồn (LRCLib / Musixmatch / NetEase), Audio Pro DSP, phát nối tiếp không khựng và **Multi-Theme Studio (22 chủ đề + 805+ giao diện Anime/Japanese tự phối màu theo ảnh nền)**.

## Cách cài đặt
1. Tải về duy nhất tệp **[`Spotube_Setup.exe`](./Spotube_Setup.exe?raw=true)** (~24 MB).
2. Mở tệp vừa tải và bấm **Cài đặt Sora** (mặc định cài vào `%LocalAppData%\\Sora`, **không cần quyền Administrator**).
3. Mở **Sora** từ màn hình Desktop hoặc Start Menu — có sẵn nút tự cập nhật trong app cho các phiên bản mới!

## Cập nhật mới nhất (`v{version}`)
- {changelog}
"""
    (RELEASE_DIR / "README.md").write_text(readme, encoding="utf-8")


def main() -> None:
    runtime_dir = _find_runtime_cache()
    RELEASE_DIR.mkdir(parents=True, exist_ok=True)
    tmp_payload = Path(r"C:\Users\Hoan Thien\.gemini\antigravity\brain\7c43c4a0-337f-4360-9f13-060285f212b2\scratch\Spotube_Payload.zip")
    out_exe = RELEASE_DIR / "Spotube_Setup.exe"

    build_payload_zip(tmp_payload, runtime_dir)
    compile_setup_exe(tmp_payload, out_exe)
    ver_data = json.loads((ROOT / "version.json").read_text(encoding="utf-8"))
    write_release_docs(ver_data.get("version", "1.6.1"), ver_data.get("changelog", ""))

    size_mb = out_exe.stat().st_size / (1024 * 1024)
    print(f"BUILT_SETUP_EXE: {out_exe} ({size_mb:.2f} MB)")


if __name__ == "__main__":
    main()
