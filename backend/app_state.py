"""Persistent application state, local tracks scanner, and Spotube 6.x auto-import."""
from __future__ import annotations

import json
import threading
from pathlib import Path
from typing import Any

from mutagen import File as MutagenFile

from .spotube_sync import extract_spotube_queue

AUDIO_EXTS = {".mp3", ".flac", ".m4a", ".webm", ".opus", ".ogg", ".wav", ".aac"}


class AppState:
    def __init__(self, data_dir: Path) -> None:
        self.data_dir = data_dir
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.state_path = self.data_dir / "state.json"
        self._lock = threading.RLock()
        self.state = self._load()

    def _default_state(self) -> dict[str, Any]:
        queue, active_idx = extract_spotube_queue()
        music_dir = Path.home() / "Music"
        local_folders = [str(music_dir)] if music_dir.exists() else []
        return {
            "queue": queue,
            "currentIndex": active_idx,
            "volume": 0.85,
            "muted": False,
            "shuffle": False,
            "repeat": "off",  # off | all | one
            "endlessPlayback": True,
            "prefetchCount": 2,
            "theme": "obsidian",
            "themeCustom": {
                "blur": 6,
                "dim": 58,
                "customPath": "",
                "accent": "#38bdf8",
                "accent2": "#a78bfa",
                "bgTint": "#0b1120",
                "glow": "56, 189, 248",
            },
            "likedIds": [],
            "localFolders": local_folders,
            "recentTracks": [],
            "window": {"width": 1340, "height": 840},
        }

    def _load(self) -> dict[str, Any]:
        if self.state_path.exists():
            try:
                loaded = json.loads(self.state_path.read_text(encoding="utf-8"))
                base = self._default_state()
                base.update(loaded)
                # If queue is still empty, try importing from Spotube once
                if not base.get("queue"):
                    q, idx = extract_spotube_queue()
                    if q:
                        base["queue"] = q
                        base["currentIndex"] = idx
                return base
            except Exception:
                pass
        st = self._default_state()
        self._save_unlocked(st)
        return st

    def _save_unlocked(self, st: dict[str, Any]) -> None:
        tmp = self.state_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(st, ensure_ascii=False, indent=2), encoding="utf-8")
        tmp.replace(self.state_path)

    def get(self) -> dict[str, Any]:
        with self._lock:
            return dict(self.state)

    def update(self, patch: dict[str, Any]) -> dict[str, Any]:
        with self._lock:
            allowed = {
                "queue",
                "currentIndex",
                "volume",
                "muted",
                "shuffle",
                "repeat",
                "endlessPlayback",
                "prefetchCount",
                "theme",
                "themeCustom",
                "likedIds",
                "localFolders",
                "recentTracks",
                "window",
            }
            for k, v in patch.items():
                if k in allowed:
                    self.state[k] = v
            self._save_unlocked(self.state)
            return dict(self.state)

    def import_spotube_queue(self) -> dict[str, Any]:
        q, idx = extract_spotube_queue()
        if q:
            return self.update({"queue": q, "currentIndex": idx})
        return self.get()

    def scan_local_tracks(self) -> list[dict[str, Any]]:
        folders = self.state.get("localFolders") or []
        tracks: list[dict[str, Any]] = []
        seen: set[str] = set()
        for folder in folders:
            root = Path(folder)
            if not root.exists():
                continue
            for p in root.rglob("*"):
                if not p.is_file() or p.suffix.lower() not in AUDIO_EXTS:
                    continue
                key = str(p.resolve())
                if key in seen:
                    continue
                seen.add(key)
                title = p.stem
                artist = "Local File"
                album = p.parent.name
                duration = 0
                try:
                    mf = MutagenFile(str(p), easy=True)
                    if mf is not None:
                        if mf.info and hasattr(mf.info, "length"):
                            duration = int(mf.info.length)
                        if "title" in mf and mf["title"]:
                            title = str(mf["title"][0])
                        if "artist" in mf and mf["artist"]:
                            artist = str(mf["artist"][0])
                        if "album" in mf and mf["album"]:
                            album = str(mf["album"][0])
                except Exception:
                    pass
                tracks.append(
                    {
                        "id": f"local::{key}",
                        "title": title,
                        "artist": artist,
                        "album": album,
                        "duration": duration,
                        "thumbnail": "",
                        "source": "local",
                        "path": key,
                    }
                )
        tracks.sort(key=lambda t: t["title"].lower())
        return tracks
