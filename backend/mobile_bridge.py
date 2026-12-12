"""Opt-in playback access from the Sora app on a trusted local network."""

from __future__ import annotations

import hmac
import ipaddress
import re
import secrets
import socket
import threading

import uvicorn
from starlette.responses import Response

_LAN_RANGES = tuple(map(ipaddress.ip_network, ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")))
_READ = {
    "/api/home",
    "/api/search",
    "/api/auth/status",
    "/api/lyrics",
    "/api/library/playlists",
    "/api/library/liked",
    "/api/library/albums",
    "/api/library/artists",
}
_TRACK = re.compile(r"/api/(?:stream|radio)/[A-Za-z0-9_-]{11}")
_COLLECTION = re.compile(r"/api/(?:playlist|album|artist)/(?!localpl_)[A-Za-z0-9_-]{1,160}")
_LOCAL_PLAYLIST = re.compile(r"/api/playlist/(localpl_[A-Za-z0-9_-]{1,150})")


def _is_lan(value: str) -> bool:
    try:
        address = ipaddress.IPv4Address(value)
    except ipaddress.AddressValueError:
        return False
    return any(address in network for network in _LAN_RANGES)


class PlaybackBridge:
    def __init__(self, app, token: str) -> None:
        self.app = app
        self.token = token
        self.enabled = True

    async def __call__(self, scope, receive, send) -> None:
        if scope["type"] != "http":
            return
        path = scope.get("path", "")
        prefix, separator, remainder = path.removeprefix("/m/").partition("/")
        resource = "/" + remainder
        local_playlist = _LOCAL_PLAYLIST.fullmatch(resource)
        if not (
            self.enabled
            and scope.get("method") in ("GET", "HEAD")
            and _is_lan((scope.get("client") or ("",))[0])
            and path.startswith("/m/")
            and separator
            and prefix.isascii()
            and hmac.compare_digest(self.token, prefix)
            and (resource in _READ or _TRACK.fullmatch(resource) or _COLLECTION.fullmatch(resource) or local_playlist)
        ):
            await Response(status_code=404)(scope, receive, send)
            return

        async def send_private(message):
            if message["type"] == "http.response.start":
                headers = [
                    (name, value) for name, value in message.get("headers", ())
                    if name.lower() not in (b"cache-control", b"access-control-allow-origin")
                ]
                headers.append((b"cache-control", b"private, no-store"))
                message = {**message, "headers": headers}
            await send(message)

        if local_playlist:
            resource = f"/api/mobile/playlist/{local_playlist[1]}"
        request = {**scope, "path": resource, "raw_path": resource.encode("ascii")}
        await self.app(request, receive, send_private)


class MobileBridge:
    def __init__(self, app) -> None:
        self.app = app
        self._lock = threading.Lock()
        self._server: uvicorn.Server | None = None
        self._bridge: PlaybackBridge | None = None
        self._url = ""

    def address(self) -> str:
        with self._lock:
            return self._url

    def start(self) -> str:
        with self._lock:
            if self._url:
                return self._url
            address = self._address_for_network()
            token = secrets.token_hex(20)
            listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            try:
                listener.bind((address, 0))
                listener.listen()
                port = listener.getsockname()[1]
                bridge = PlaybackBridge(self.app, token)
                server = uvicorn.Server(uvicorn.Config(
                    bridge, lifespan="off", access_log=False, log_level="warning",
                    proxy_headers=False, ws="none", timeout_graceful_shutdown=3,
                ))
                threading.Thread(target=server.run, kwargs={"sockets": [listener]}, daemon=True).start()
            except Exception:
                listener.close()
                raise
            self._bridge, self._server = bridge, server
            self._url = f"http://{address}:{port}/m/{token}/"
            return self._url

    def stop(self) -> None:
        with self._lock:
            if self._bridge:
                self._bridge.enabled = False
            if self._server:
                self._server.should_exit = True
            self._url = ""
            self._bridge = self._server = None

    @staticmethod
    def _address_for_network() -> str:
        try:
            interfaces = socket.getaddrinfo(socket.gethostname(), 0, socket.AF_INET)
        except socket.gaierror:
            interfaces = []
        candidates = [
            entry[4][0] for entry in interfaces if _is_lan(entry[4][0])
        ]
        # Typical home Wi-Fi is preferred over a tunnel's default route.
        home = next((value for value in candidates if value.startswith("192.168.")), None)
        if home:
            return home
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as route:
            try:
                route.connect(("192.0.2.1", 80))
                address = route.getsockname()[0]
                if _is_lan(address):
                    return address
            except OSError:
                pass
        if candidates:
            return candidates[0]
        raise OSError("Kết nối máy tính vào Wi‑Fi hoặc mạng nội bộ để bật phát trên điện thoại.")
