"""Pure-Python Discord Rich Presence over Windows Named Pipe IPC (zero pip dependencies)."""
from __future__ import annotations

import json
import os
import struct
import sys
import threading
import time
import uuid
from typing import Any

# Default public Discord Rich Presence Application ID (can be overridden by user in Settings)
DEFAULT_CLIENT_ID = "1289460951548657724"

OP_HANDSHAKE = 0
OP_FRAME = 1
OP_CLOSE = 2
OP_PING = 3
OP_PONG = 4


def _pack_frame(opcode: int, payload: dict[str, Any]) -> bytes:
    body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    return struct.pack("<II", opcode, len(body)) + body


def _read_exact(fh: Any, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = fh.read(n - len(buf))
        if not chunk:
            raise EOFError("Discord IPC pipe closed")
        buf.extend(chunk)
    return bytes(buf)


class DiscordRPCService:
    """Non-blocking Discord Desktop IPC client using pure Python Windows named pipes."""

    def __init__(self, enabled: bool = True, client_id: str = "") -> None:
        self._lock = threading.RLock()
        self._enabled = bool(enabled)
        self._client_id = (client_id or "").strip() or DEFAULT_CLIENT_ID
        self._pipe: Any = None
        self._pipe_name: str = ""
        self._connected = False
        self._last_error: str = ""
        self._pending_activity: dict[str, Any] | None = None
        self._dirty = False
        self._stop_ev = threading.Event()
        self._wake_ev = threading.Event()
        self._thread = threading.Thread(target=self._worker_loop, daemon=True, name="discord-rpc")
        self._thread.start()

    def configure(self, enabled: bool | None = None, client_id: str | None = None) -> dict[str, Any]:
        with self._lock:
            need_reconnect = False
            if enabled is not None:
                self._enabled = bool(enabled)
                if not self._enabled:
                    self._pending_activity = None
                    self._dirty = True
            if client_id is not None:
                new_id = client_id.strip() or DEFAULT_CLIENT_ID
                if new_id != self._client_id:
                    self._client_id = new_id
                    need_reconnect = True
            if need_reconnect:
                self._disconnect_locked()
            self._dirty = True
            self._wake_ev.set()
        return self.status()

    def update_presence(
        self,
        title: str,
        artist: str,
        album: str = "",
        thumbnail: str = "",
        track_id: str = "",
        duration: float = 0.0,
        position: float = 0.0,
        playing: bool = False,
    ) -> None:
        title_s = (title or "").strip()[:128]
        artist_s = (artist or "Spotube Vibe").strip()[:128]
        if not title_s:
            self.clear_presence()
            return

        now = int(time.time())
        activity: dict[str, Any] = {
            "type": 2,  # Listening
            "details": title_s if len(title_s) >= 2 else f"{title_s} ",
            "state": f"by {artist_s}"[:128],
            "assets": {
                "large_text": (album or "Spotube Vibe")[:128],
                "small_text": "Đang phát • Spotube" if playing else "Tạm dừng • Spotube",
            },
        }
        if thumbnail and thumbnail.startswith("http"):
            activity["assets"]["large_image"] = thumbnail[:256]

        if playing and duration > 0:
            start_ts = max(0, int(now - max(0.0, position)))
            end_ts = int(start_ts + max(1.0, duration))
            activity["timestamps"] = {"start": start_ts, "end": end_ts}
        elif playing:
            activity["timestamps"] = {"start": now}

        if track_id and not track_id.startswith("local::") and len(track_id) == 11:
            activity["buttons"] = [
                {"label": "Mở trên YouTube Music", "url": f"https://music.youtube.com/watch?v={track_id}"}
            ]

        with self._lock:
            self._pending_activity = activity
            self._dirty = True
            self._wake_ev.set()

    def clear_presence(self) -> None:
        with self._lock:
            self._pending_activity = None
            self._dirty = True
            self._wake_ev.set()

    def status(self) -> dict[str, Any]:
        with self._lock:
            return {
                "enabled": self._enabled,
                "connected": self._connected,
                "pipe": self._pipe_name,
                "clientId": self._client_id,
                "error": self._last_error,
            }

    def shutdown(self) -> None:
        self._stop_ev.set()
        self._wake_ev.set()
        with self._lock:
            try:
                if self._connected and self._pipe:
                    self._send_activity_locked(None)
            except Exception:
                pass
            self._disconnect_locked()

    def _disconnect_locked(self) -> None:
        if self._pipe is not None:
            try:
                self._pipe.close()
            except Exception:
                pass
        self._pipe = None
        self._pipe_name = ""
        self._connected = False

    def _connect_locked(self) -> bool:
        if sys.platform != "win32":
            self._last_error = "Chỉ hỗ trợ Windows IPC"
            return False
        self._disconnect_locked()
        for idx in range(10):
            pipe_path = rf"\\.\pipe\discord-ipc-{idx}"
            try:
                fh = open(pipe_path, "r+b", buffering=0)
            except OSError:
                continue
            try:
                fh.write(_pack_frame(OP_HANDSHAKE, {"v": 1, "client_id": self._client_id}))
                hdr = _read_exact(fh, 8)
                op, length = struct.unpack("<II", hdr)
                raw = _read_exact(fh, min(length, 65536))
                if op == OP_CLOSE:
                    fh.close()
                    self._last_error = "Discord từ chối Client ID"
                    continue
                resp = json.loads(raw.decode("utf-8", errors="ignore"))
                if resp.get("evt") == "READY" or op == OP_FRAME:
                    self._pipe = fh
                    self._pipe_name = pipe_path
                    self._connected = True
                    self._last_error = ""
                    return True
                fh.close()
            except Exception as exc:
                try:
                    fh.close()
                except Exception:
                    pass
                self._last_error = str(exc)
        self._last_error = "Discord chưa mở trên máy"
        return False

    def _send_activity_locked(self, activity: dict[str, Any] | None) -> None:
        if not self._pipe:
            return
        payload = {
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": os.getpid(),
                "activity": activity,
            },
            "nonce": str(uuid.uuid4()),
        }
        self._pipe.write(_pack_frame(OP_FRAME, payload))
        # Read Discord reply frame cleanly so the pipe buffer never fills up
        hdr = _read_exact(self._pipe, 8)
        op, length = struct.unpack("<II", hdr)
        if length > 0:
            _read_exact(self._pipe, min(length, 65536))
        if op == OP_CLOSE:
            raise ConnectionResetError("Discord IPC closed")

    def _worker_loop(self) -> None:
        next_retry = 0.0
        while not self._stop_ev.is_set():
            self._wake_ev.wait(timeout=4.0)
            self._wake_ev.clear()
            if self._stop_ev.is_set():
                break

            with self._lock:
                enabled = self._enabled
                dirty = self._dirty
                connected = self._connected
                activity = self._pending_activity

            if not enabled:
                if connected:
                    with self._lock:
                        try:
                            self._send_activity_locked(None)
                        except Exception:
                            pass
                        self._disconnect_locked()
                        self._dirty = False
                continue

            now = time.time()
            if not connected:
                if now < next_retry and not dirty:
                    continue
                with self._lock:
                    ok = self._connect_locked()
                if not ok:
                    next_retry = now + 12.0
                    continue
                dirty = True

            if dirty:
                with self._lock:
                    try:
                        self._send_activity_locked(self._pending_activity)
                        self._dirty = False
                    except Exception as exc:
                        self._last_error = str(exc)
                        self._disconnect_locked()
                        next_retry = time.time() + 10.0
