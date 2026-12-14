"""Pure-Python Discord Rich Presence over Windows Named Pipe IPC (zero pip dependencies)."""
from __future__ import annotations

import ctypes
from ctypes import wintypes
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

_DEFAULT_PIPE_TIMEOUT_MS = 2000
_INITIAL_BACKOFF_SEC = 15.0
_MAX_BACKOFF_SEC = 60.0


def _pack_frame(opcode: int, payload: dict[str, Any]) -> bytes:
    body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    return struct.pack("<II", opcode, len(body)) + body


if sys.platform == "win32":
    _k32 = ctypes.WinDLL("kernel32", use_last_error=True)

    _GENERIC_READ = 0x80000000
    _GENERIC_WRITE = 0x40000000
    _OPEN_EXISTING = 3
    _FILE_FLAG_OVERLAPPED = 0x40000000
    _INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value
    _ERROR_IO_PENDING = 997
    _ERROR_MORE_DATA = 234
    _ERROR_BROKEN_PIPE = 109
    _WAIT_OBJECT_0 = 0x00000000
    _WAIT_TIMEOUT = 0x00000102

    class _OVERLAPPED_OFFSET(ctypes.Structure):
        _fields_ = [("Offset", wintypes.DWORD), ("OffsetHigh", wintypes.DWORD)]

    class _OVERLAPPED_UNION(ctypes.Union):
        _fields_ = [("_off", _OVERLAPPED_OFFSET), ("Pointer", ctypes.c_void_p)]

    class _OVERLAPPED(ctypes.Structure):
        _fields_ = [
            ("Internal", ctypes.c_void_p),
            ("InternalHigh", ctypes.c_void_p),
            ("_u", _OVERLAPPED_UNION),
            ("hEvent", ctypes.c_void_p),
        ]

    _k32.CreateFileW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.DWORD,
        wintypes.DWORD,
        ctypes.c_void_p,
        wintypes.DWORD,
        wintypes.DWORD,
        ctypes.c_void_p,
    ]
    _k32.CreateFileW.restype = ctypes.c_void_p
    _k32.CreateEventW.argtypes = [ctypes.c_void_p, wintypes.BOOL, wintypes.BOOL, wintypes.LPCWSTR]
    _k32.CreateEventW.restype = ctypes.c_void_p
    _k32.ReadFile.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.POINTER(_OVERLAPPED),
    ]
    _k32.ReadFile.restype = wintypes.BOOL
    _k32.WriteFile.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.POINTER(_OVERLAPPED),
    ]
    _k32.WriteFile.restype = wintypes.BOOL
    _k32.WaitForSingleObject.argtypes = [ctypes.c_void_p, wintypes.DWORD]
    _k32.WaitForSingleObject.restype = wintypes.DWORD
    _k32.GetOverlappedResult.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(_OVERLAPPED),
        ctypes.POINTER(wintypes.DWORD),
        wintypes.BOOL,
    ]
    _k32.GetOverlappedResult.restype = wintypes.BOOL
    _k32.CancelIoEx.argtypes = [ctypes.c_void_p, ctypes.POINTER(_OVERLAPPED)]
    _k32.CancelIoEx.restype = wintypes.BOOL
    _k32.CloseHandle.argtypes = [ctypes.c_void_p]
    _k32.CloseHandle.restype = wintypes.BOOL


class _WinNamedPipe:
    """Overlapped Windows named pipe client with bounded write/read timeouts."""

    def __init__(self, path: str, timeout_ms: int = _DEFAULT_PIPE_TIMEOUT_MS) -> None:
        if sys.platform != "win32":
            raise OSError("Windows named pipes require win32")
        self.timeout_ms = max(50, int(timeout_ms))
        handle = _k32.CreateFileW(
            path,
            _GENERIC_READ | _GENERIC_WRITE,
            0,
            None,
            _OPEN_EXISTING,
            _FILE_FLAG_OVERLAPPED,
            None,
        )
        if not handle or handle == _INVALID_HANDLE_VALUE:
            err = ctypes.get_last_error()
            raise OSError(err, f"CreateFileW failed ({err})")
        self._handle: int | None = handle

    def write(self, data: bytes) -> int:
        if not data:
            return 0
        if not self._handle:
            raise OSError("Discord IPC pipe closed")
        ev = _k32.CreateEventW(None, True, False, None)
        if not ev:
            raise OSError(ctypes.get_last_error(), "CreateEventW failed")
        try:
            ov = _OVERLAPPED()
            ov.hEvent = ev
            buf = (ctypes.c_ubyte * len(data)).from_buffer_copy(data)
            written = wintypes.DWORD(0)
            ok = _k32.WriteFile(self._handle, buf, len(data), ctypes.byref(written), ctypes.byref(ov))
            if not ok:
                err = ctypes.get_last_error()
                if err != _ERROR_IO_PENDING:
                    raise OSError(err, f"WriteFile failed ({err})")
                wait_res = _k32.WaitForSingleObject(ev, self.timeout_ms)
                if wait_res == _WAIT_OBJECT_0:
                    if not _k32.GetOverlappedResult(self._handle, ctypes.byref(ov), ctypes.byref(written), False):
                        raise OSError(ctypes.get_last_error(), "GetOverlappedResult write failed")
                else:
                    _k32.CancelIoEx(self._handle, ctypes.byref(ov))
                    _k32.GetOverlappedResult(self._handle, ctypes.byref(ov), ctypes.byref(written), True)
                    if wait_res == _WAIT_TIMEOUT:
                        raise TimeoutError("Discord IPC write timeout")
                    raise OSError(f"WaitForSingleObject write failed ({wait_res})")
            return int(written.value)
        finally:
            _k32.CloseHandle(ev)

    def read(self, n: int) -> bytes:
        if n <= 0:
            return b""
        if not self._handle:
            raise OSError("Discord IPC pipe closed")
        ev = _k32.CreateEventW(None, True, False, None)
        if not ev:
            raise OSError(ctypes.get_last_error(), "CreateEventW failed")
        try:
            ov = _OVERLAPPED()
            ov.hEvent = ev
            buf = ctypes.create_string_buffer(n)
            read_n = wintypes.DWORD(0)
            ok = _k32.ReadFile(self._handle, buf, n, ctypes.byref(read_n), ctypes.byref(ov))
            if not ok:
                err = ctypes.get_last_error()
                if err == _ERROR_BROKEN_PIPE:
                    return b""
                if err == _ERROR_MORE_DATA:
                    return buf.raw[: int(read_n.value)]
                if err != _ERROR_IO_PENDING:
                    raise OSError(err, f"ReadFile failed ({err})")
                wait_res = _k32.WaitForSingleObject(ev, self.timeout_ms)
                if wait_res == _WAIT_OBJECT_0:
                    if not _k32.GetOverlappedResult(self._handle, ctypes.byref(ov), ctypes.byref(read_n), False):
                        err2 = ctypes.get_last_error()
                        if err2 == _ERROR_MORE_DATA:
                            return buf.raw[: int(read_n.value)]
                        if err2 == _ERROR_BROKEN_PIPE:
                            return b""
                        raise OSError(err2, f"GetOverlappedResult read failed ({err2})")
                else:
                    _k32.CancelIoEx(self._handle, ctypes.byref(ov))
                    _k32.GetOverlappedResult(self._handle, ctypes.byref(ov), ctypes.byref(read_n), True)
                    if wait_res == _WAIT_TIMEOUT:
                        raise TimeoutError("Discord IPC read timeout")
                    raise OSError(f"WaitForSingleObject read failed ({wait_res})")
            return buf.raw[: int(read_n.value)]
        finally:
            _k32.CloseHandle(ev)

    def close(self) -> None:
        h = self._handle
        if h and h != _INVALID_HANDLE_VALUE:
            self._handle = None
            try:
                _k32.CloseHandle(h)
            except Exception:
                pass


def _open_pipe(pipe_path: str, timeout_ms: int = _DEFAULT_PIPE_TIMEOUT_MS) -> Any:
    """Open a Discord IPC named pipe with bounded I/O timeouts."""
    if sys.platform != "win32":
        raise OSError("Chỉ hỗ trợ Windows IPC")
    return _WinNamedPipe(pipe_path, timeout_ms=timeout_ms)


def _read_exact(fh: Any, n: int) -> bytes:
    buf = bytearray()
    deadline = time.monotonic() + (_DEFAULT_PIPE_TIMEOUT_MS / 1000.0) + 0.5
    while len(buf) < n:
        if time.monotonic() > deadline:
            raise TimeoutError("Discord IPC read timeout")
        chunk = fh.read(n - len(buf))
        if not chunk:
            raise EOFError("Discord IPC pipe closed")
        buf.extend(chunk)
    return bytes(buf)


def _close_pipe(fh: Any) -> None:
    if fh is not None:
        try:
            fh.close()
        except Exception:
            pass


def _send_activity(fh: Any, activity: dict[str, Any] | None) -> None:
    if not fh:
        return
    payload = {
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": os.getpid(),
            "activity": activity,
        },
        "nonce": str(uuid.uuid4()),
    }
    fh.write(_pack_frame(OP_FRAME, payload))
    # Read Discord reply frame cleanly with bounded timeout so the pipe buffer never fills up
    hdr = _read_exact(fh, 8)
    op, length = struct.unpack("<II", hdr)
    if length > 0:
        _read_exact(fh, min(length, 65536))
    if op == OP_CLOSE:
        raise ConnectionResetError("Discord IPC closed")


class DiscordRPCService:
    """Non-blocking Discord Desktop IPC client using overlapped Windows named pipes."""

    def __init__(self, enabled: bool = True, client_id: str = "") -> None:
        self._lock = threading.RLock()
        self._enabled = bool(enabled)
        self._client_id = (client_id or "").strip() or DEFAULT_CLIENT_ID
        self._pipe: Any = None  # Owned exclusively by _worker_loop; never accessed under _lock
        self._pipe_name: str = ""
        self._connected = False
        self._last_error: str = ""
        self._pending_activity: dict[str, Any] | None = None
        self._activity_seq: int = 0
        self._sent_seq: int = -1
        self._dirty = False
        self._reconnect_requested = False
        self._config_generation: int = 0
        self._stop_ev = threading.Event()
        self._wake_ev = threading.Event()
        self._thread = threading.Thread(target=self._worker_loop, daemon=True, name="discord-rpc")
        self._thread.start()

    def configure(self, enabled: bool | None = None, client_id: str | None = None) -> dict[str, Any]:
        with self._lock:
            changed = False
            need_reconnect = False
            if enabled is not None:
                new_enabled = bool(enabled)
                if new_enabled != self._enabled:
                    self._enabled = new_enabled
                    changed = True
                    if not self._enabled:
                        self._pending_activity = None
                        self._activity_seq += 1
            if client_id is not None:
                new_id = client_id.strip() or DEFAULT_CLIENT_ID
                if new_id != self._client_id:
                    self._client_id = new_id
                    changed = True
                    need_reconnect = True
            if changed:
                if need_reconnect:
                    self._reconnect_requested = True
                self._dirty = True
                self._config_generation += 1
                self._wake_ev.set()
            return {
                "enabled": self._enabled,
                "connected": self._connected,
                "pipe": self._pipe_name,
                "clientId": self._client_id,
                "error": self._last_error,
            }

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
        artist_s = (artist or "Sora").strip()[:128]
        if not title_s:
            self.clear_presence()
            return

        now = int(time.time())
        activity: dict[str, Any] = {
            "type": 2,  # Listening
            "details": title_s if len(title_s) >= 2 else f"{title_s} ",
            "state": f"by {artist_s}"[:128],
            "assets": {
                "large_text": (album or "Sora")[:128],
                "small_text": "Đang phát • Sora" if playing else "Tạm dừng • Sora",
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
            self._activity_seq += 1
            self._dirty = True
            self._wake_ev.set()

    def clear_presence(self) -> None:
        with self._lock:
            self._pending_activity = None
            self._activity_seq += 1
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

    def test_connection(self, timeout_sec: float = 1.5) -> dict[str, Any]:
        """Reset backoff, attempt an immediate handshake on the worker thread, and return status."""
        with self._lock:
            self._reconnect_requested = True
            self._config_generation += 1
            self._dirty = True
            self._wake_ev.set()
        deadline = time.monotonic() + max(0.2, min(4.0, float(timeout_sec)))
        while time.monotonic() < deadline:
            st = self.status()
            if st["connected"]:
                return st
            if st["error"] and st["error"] != "":
                # Wait a brief slice once in case it's from the previous attempt
                time.sleep(0.15)
                break
            time.sleep(0.1)
        return self.status()

    def shutdown(self) -> None:
        self._stop_ev.set()
        self._wake_ev.set()
        if self._thread.is_alive():
            self._thread.join(timeout=0.05)

    def _connect_pipe(self, client_id: str) -> tuple[Any, str, str]:
        """Connect & handshake with Discord IPC outside _lock; returns (pipe, pipe_name, err)."""
        if sys.platform != "win32":
            return None, "", "Chỉ hỗ trợ Windows IPC"
        last_error = "Discord chưa mở trên máy"
        for idx in range(10):
            if self._stop_ev.is_set():
                return None, "", last_error
            pipe_path = rf"\\.\pipe\discord-ipc-{idx}"
            try:
                fh = _open_pipe(pipe_path, timeout_ms=_DEFAULT_PIPE_TIMEOUT_MS)
            except OSError:
                continue
            try:
                fh.write(_pack_frame(OP_HANDSHAKE, {"v": 1, "client_id": client_id}))
                hdr = _read_exact(fh, 8)
                op, length = struct.unpack("<II", hdr)
                raw = _read_exact(fh, min(length, 65536))
                if op == OP_CLOSE:
                    _close_pipe(fh)
                    last_error = "Discord từ chối Client ID"
                    continue
                resp = json.loads(raw.decode("utf-8", errors="ignore"))
                if resp.get("evt") == "READY" or op == OP_FRAME:
                    return fh, pipe_path, ""
                _close_pipe(fh)
            except Exception as exc:
                _close_pipe(fh)
                last_error = str(exc) or type(exc).__name__
        return None, "", last_error

    def _worker_loop(self) -> None:
        backoff = _INITIAL_BACKOFF_SEC
        next_retry = 0.0
        seen_cfg_gen = 0

        try:
            while not self._stop_ev.is_set():
                self._wake_ev.wait(timeout=4.0)
                self._wake_ev.clear()
                if self._stop_ev.is_set():
                    break

                with self._lock:
                    enabled = self._enabled
                    client_id = self._client_id
                    dirty = self._dirty
                    reconnect_req = self._reconnect_requested
                    seq = self._activity_seq
                    activity = self._pending_activity
                    cfg_gen = self._config_generation
                    if reconnect_req:
                        self._reconnect_requested = False

                if cfg_gen != seen_cfg_gen:
                    seen_cfg_gen = cfg_gen
                    next_retry = 0.0
                    backoff = _INITIAL_BACKOFF_SEC

                if not enabled:
                    if self._pipe is not None:
                        try:
                            _send_activity(self._pipe, None)
                        except Exception:
                            pass
                        _close_pipe(self._pipe)
                        self._pipe = None
                    with self._lock:
                        self._connected = False
                        self._pipe_name = ""
                        if self._activity_seq == seq:
                            self._dirty = False
                        self._sent_seq = seq
                    continue

                if reconnect_req and self._pipe is not None:
                    _close_pipe(self._pipe)
                    self._pipe = None
                    with self._lock:
                        self._connected = False
                        self._pipe_name = ""

                now = time.time()
                if self._pipe is None:
                    if now < next_retry:
                        continue
                    fh, pipe_name, err_msg = self._connect_pipe(client_id)
                    if fh is None:
                        next_retry = time.time() + backoff
                        backoff = min(_MAX_BACKOFF_SEC, backoff * 2.0)
                        with self._lock:
                            self._connected = False
                            self._pipe_name = ""
                            self._last_error = err_msg
                        continue
                    self._pipe = fh
                    backoff = _INITIAL_BACKOFF_SEC
                    next_retry = 0.0
                    with self._lock:
                        self._connected = True
                        self._pipe_name = pipe_name
                        self._last_error = ""
                        seq = self._activity_seq
                        activity = self._pending_activity
                        dirty = True

                if dirty or self._sent_seq != seq:
                    with self._lock:
                        seq = self._activity_seq
                        activity = self._pending_activity
                    try:
                        _send_activity(self._pipe, activity)
                        self._sent_seq = seq
                        with self._lock:
                            if self._activity_seq == seq:
                                self._dirty = False
                            self._last_error = ""
                    except Exception as exc:
                        _close_pipe(self._pipe)
                        self._pipe = None
                        next_retry = time.time() + backoff
                        backoff = min(_MAX_BACKOFF_SEC, backoff * 2.0)
                        with self._lock:
                            self._connected = False
                            self._pipe_name = ""
                            self._last_error = str(exc) or type(exc).__name__
        finally:
            if self._pipe is not None:
                try:
                    if hasattr(self._pipe, "timeout_ms"):
                        self._pipe.timeout_ms = 250
                    _send_activity(self._pipe, None)
                except Exception:
                    pass
                _close_pipe(self._pipe)
                self._pipe = None
            with self._lock:
                self._connected = False
                self._pipe_name = ""
