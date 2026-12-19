"""Lightweight local listening log & Mini Wrapped analytics (zero external dependencies)."""
from __future__ import annotations

import json
import threading
import time
from collections import defaultdict
from datetime import datetime, timedelta
from pathlib import Path
from typing import Any

MAX_EVENTS = 8000


class StatsService:
    def __init__(self, data_dir: Path) -> None:
        self.data_dir = data_dir
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.path = self.data_dir / "listening_stats.json"
        self._lock = threading.RLock()
        self._events: list[dict[str, Any]] = []
        self._load()

    def _load(self) -> None:
        if not self.path.exists():
            return
        try:
            raw = json.loads(self.path.read_text(encoding="utf-8"))
            if isinstance(raw, dict) and isinstance(raw.get("events"), list):
                self._events = raw["events"][-MAX_EVENTS:]
        except Exception:
            self._events = []

    def _save_unlocked(self) -> None:
        try:
            tmp = self.path.with_suffix(".tmp")
            tmp.write_text(
                json.dumps({"v": 1, "events": self._events[-MAX_EVENTS:]}, ensure_ascii=False),
                encoding="utf-8",
            )
            tmp.replace(self.path)
        except Exception:
            pass

    def record(self, track: dict[str, Any], listened_sec: float, completed: bool = False) -> dict[str, Any]:
        sec = max(0.0, min(7200.0, float(listened_sec or 0.0)))
        tid = str(track.get("id") or "").strip()
        title = str(track.get("title") or "").strip()
        if not tid or not title or sec < 8.0:
            return {"ok": False, "ignored": True}

        now = int(time.time())
        artist = str(track.get("artist") or "Unknown Artist").strip()
        album = str(track.get("album") or "").strip()
        thumb = str(track.get("thumbnail") or "").strip()
        dur = int(track.get("duration") or 0)
        source = str(track.get("source") or "ytm")

        with self._lock:
            # Coalesce rapid updates for the exact same play session (< 45s apart)
            if self._events:
                last = self._events[-1]
                if last.get("id") == tid and (now - int(last.get("ts") or 0)) < 45:
                    last["sec"] = round(max(float(last.get("sec") or 0), sec), 1)
                    last["ts"] = now
                    if completed:
                        last["completed"] = True
                    self._save_unlocked()
                    return {"ok": True, "merged": True}

            ev = {
                "ts": now,
                "id": tid,
                "title": title,
                "artist": artist,
                "album": album,
                "thumbnail": thumb,
                "duration": dur,
                "source": source,
                "sec": round(sec, 1),
                "completed": bool(completed),
            }
            if track.get("path"):
                ev["path"] = str(track["path"])
            self._events.append(ev)
            if len(self._events) > MAX_EVENTS:
                self._events = self._events[-MAX_EVENTS:]
            self._save_unlocked()
            return {"ok": True, "count": len(self._events)}

    def clear(self) -> None:
        with self._lock:
            self._events = []
            self._save_unlocked()

    def list_events(self, limit: int = 2000) -> list[dict[str, Any]]:
        """Return a thread-safe shallow copy of the most recent listening events."""
        cap = max(1, int(limit))
        with self._lock:
            return list(self._events[-cap:])

    def export_sessions(self, limit: int = 1200) -> list[dict[str, Any]]:
        """Export listening events in exact Sora Mobile CloudHistoryDoc Session format."""
        with self._lock:
            events = self._events[-max(1, int(limit)):]
        out: list[dict[str, Any]] = []
        for e in events:
            tid = str(e.get("id") or "").strip()
            title = str(e.get("title") or "").strip()
            ts = int(e.get("ts") or 0)
            sec = float(e.get("sec") or 0.0)
            if not tid or not title or ts <= 0 or sec < 8.0:
                continue
            sid = str(e.get("sessionId") or f"{tid}:{ts}")
            out.append(
                {
                    "id": sid,
                    "track": {
                        "id": tid,
                        "title": title,
                        "artist": str(e.get("artist") or "Unknown Artist"),
                        "album": str(e.get("album") or ""),
                        "duration": int(e.get("duration") or 0),
                        "thumbnail": str(e.get("thumbnail") or ""),
                        "source": str(e.get("source") or "ytm"),
                    },
                    "timestamp": ts,
                    "milliseconds": int(round(max(0.0, min(7200.0, sec)) * 1000)),
                }
            )
        return out

    def merge_cloud_sessions(self, sessions: list[dict[str, Any]]) -> int:
        """Merge remote Mobile/Cloud sessions into local listening log without duplicates."""
        if not sessions:
            return 0
        added_or_updated = 0
        with self._lock:
            index_by_key: dict[str, int] = {}
            for idx, ev in enumerate(self._events):
                tid = str(ev.get("id") or "")
                ts = int(ev.get("ts") or 0)
                sid = str(ev.get("sessionId") or f"{tid}:{ts}")
                index_by_key[sid] = idx
                if tid and ts > 0:
                    index_by_key[f"{tid}:{ts}"] = idx

            for s in sessions:
                if not isinstance(s, dict):
                    continue
                tr = s.get("track") or {}
                if not isinstance(tr, dict):
                    continue
                tid = str(tr.get("id") or "").strip()
                title = str(tr.get("title") or "").strip()
                ts = int(s.get("timestamp") or 0)
                ms = int(s.get("milliseconds") or 0)
                sec = round(max(0.0, min(7200.0, ms / 1000.0)), 1)
                if not tid or not title or ts <= 0 or sec < 8.0:
                    continue
                sid = str(s.get("id") or f"{tid}:{ts}").strip() or f"{tid}:{ts}"
                existing_idx = index_by_key.get(sid)
                if existing_idx is None:
                    existing_idx = index_by_key.get(f"{tid}:{ts}")
                if existing_idx is not None:
                    cur = self._events[existing_idx]
                    if sec > float(cur.get("sec") or 0.0):
                        cur["sec"] = sec
                        added_or_updated += 1
                    continue
                new_ev = {
                    "ts": ts,
                    "id": tid,
                    "sessionId": sid,
                    "title": title,
                    "artist": str(tr.get("artist") or "Unknown Artist"),
                    "album": str(tr.get("album") or ""),
                    "thumbnail": str(tr.get("thumbnail") or ""),
                    "duration": int(tr.get("duration") or 0),
                    "source": str(tr.get("source") or "ytm"),
                    "sec": sec,
                    "completed": bool(tr.get("duration") and sec >= int(tr["duration"]) * 0.85),
                }
                index_by_key[sid] = len(self._events)
                index_by_key[f"{tid}:{ts}"] = len(self._events)
                self._events.append(new_ev)
                added_or_updated += 1

            if added_or_updated:
                self._events.sort(key=lambda e: int(e.get("ts") or 0))
                if len(self._events) > MAX_EVENTS:
                    self._events = self._events[-MAX_EVENTS:]
                self._save_unlocked()
        return added_or_updated

    def get_summary(self, period: str = "week") -> dict[str, Any]:
        now_dt = datetime.now()
        if period == "week":
            days = 7
            cutoff = int((now_dt - timedelta(days=7)).timestamp())
        elif period == "month":
            days = 30
            cutoff = int((now_dt - timedelta(days=30)).timestamp())
        else:
            days = 30
            cutoff = 0

        with self._lock:
            filtered = [e for e in self._events if int(e.get("ts") or 0) >= cutoff]

        total_sec = 0.0
        track_agg: dict[str, dict[str, Any]] = {}
        artist_agg: dict[str, dict[str, Any]] = {}
        hour_sec: dict[int, float] = defaultdict(float)
        day_sec: dict[str, float] = defaultdict(float)
        active_days: set[str] = set()

        for e in filtered:
            sec = float(e.get("sec") or 0.0)
            ts = int(e.get("ts") or 0)
            total_sec += sec
            dt = datetime.fromtimestamp(ts) if ts > 0 else now_dt
            day_key = dt.strftime("%Y-%m-%d")
            day_sec[day_key] += sec
            active_days.add(day_key)
            hour_sec[dt.hour] += sec

            tid = str(e.get("id") or "")
            if tid:
                ta = track_agg.get(tid)
                if ta is None:
                    ta = {
                        "id": tid,
                        "title": e.get("title") or "Unknown",
                        "artist": e.get("artist") or "Unknown",
                        "album": e.get("album") or "",
                        "thumbnail": e.get("thumbnail") or "",
                        "duration": int(e.get("duration") or 0),
                        "source": e.get("source") or "ytm",
                        "plays": 0,
                        "seconds": 0.0,
                    }
                    if e.get("path"):
                        ta["path"] = e["path"]
                    track_agg[tid] = ta
                ta["plays"] += 1
                ta["seconds"] += sec
                if not ta["thumbnail"] and e.get("thumbnail"):
                    ta["thumbnail"] = e["thumbnail"]

            raw_artist = str(e.get("artist") or "Unknown Artist")
            primary_art = raw_artist.split(",")[0].strip() or "Unknown Artist"
            ak = primary_art.lower()
            aa = artist_agg.get(ak)
            if aa is None:
                aa = {
                    "name": primary_art,
                    "plays": 0,
                    "seconds": 0.0,
                    "thumbnail": e.get("thumbnail") or "",
                }
                artist_agg[ak] = aa
            aa["plays"] += 1
            aa["seconds"] += sec
            if not aa["thumbnail"] and e.get("thumbnail"):
                aa["thumbnail"] = e["thumbnail"]

        top_tracks = sorted(track_agg.values(), key=lambda x: (x["plays"], x["seconds"]), reverse=True)[:10]
        for t in top_tracks:
            t["seconds"] = round(t["seconds"], 1)

        top_artists = sorted(artist_agg.values(), key=lambda x: (x["seconds"], x["plays"]), reverse=True)[:8]
        for a in top_artists:
            a["seconds"] = round(a["seconds"], 1)

        # Build daily bar chart series
        daily: list[dict[str, Any]] = []
        chart_days = 7 if period == "week" else 14
        for offset in range(chart_days - 1, -1, -1):
            d = now_dt - timedelta(days=offset)
            k = d.strftime("%Y-%m-%d")
            lbl = d.strftime("%d/%m")
            daily.append({"date": k, "label": lbl, "minutes": round(day_sec.get(k, 0.0) / 60.0, 1)})

        # Current listening streak (consecutive days ending today or yesterday)
        streak = 0
        probe = now_dt.date()
        if probe.strftime("%Y-%m-%d") not in active_days:
            probe = probe - timedelta(days=1)
        while probe.strftime("%Y-%m-%d") in active_days:
            streak += 1
            probe = probe - timedelta(days=1)

        peak_hour = max(hour_sec.items(), key=lambda kv: kv[1])[0] if hour_sec else None

        return {
            "period": period,
            "totalSeconds": round(total_sec, 1),
            "totalMinutes": round(total_sec / 60.0, 1),
            "totalHours": round(total_sec / 3600.0, 2),
            "totalPlays": len(filtered),
            "uniqueTracks": len(track_agg),
            "uniqueArtists": len(artist_agg),
            "streakDays": streak,
            "peakHour": peak_hour,
            "topTracks": top_tracks,
            "topArtists": top_artists,
            "dailyActivity": daily,
        }
