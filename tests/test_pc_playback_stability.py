"""Regression tests for Sora PC playback stability, Discord IPC timeouts, ASGI middleware, and lyrics speedups."""
from __future__ import annotations

import json
import os
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from fastapi.testclient import TestClient

from backend import discord_rpc as drpc
from backend import server as srv
from backend.app_state import AppState
from backend.audio_engine import AudioEngine, StreamInfo


class _BlockingPipe:
    """Fake Discord IPC pipe whose read blocks for several seconds."""

    def __init__(self, delay: float = 5.0) -> None:
        self.delay = delay
        self.closed = False

    def write(self, data: bytes) -> int:
        return len(data)

    def read(self, n: int) -> bytes:
        time.sleep(self.delay)
        return b""

    def close(self) -> None:
        self.closed = True


class PCPlaybackStabilityTests(unittest.TestCase):
    def test_discord_rpc_never_blocks_callers_or_bypasses_backoff(self) -> None:
        connect_calls: list[float] = []

        def fake_open_pipe(pipe_path: str, timeout_ms: int = 2000):
            if pipe_path.endswith("discord-ipc-0"):
                connect_calls.append(time.monotonic())
                return _BlockingPipe(delay=5.0)
            raise OSError("not present")

        with patch.object(drpc, "_open_pipe", side_effect=fake_open_pipe), patch.object(
            drpc.sys, "platform", "win32"
        ):
            svc = drpc.DiscordRPCService(enabled=True, client_id="1289460951548657724")
            try:
                # Trigger worker immediately and wait briefly for it to enter the blocking pipe read
                svc.update_presence(title="Track A", artist="Artist A", playing=True)
                deadline = time.monotonic() + 1.0
                while not connect_calls and time.monotonic() < deadline:
                    time.sleep(0.01)
                self.assertEqual(len(connect_calls), 1)

                # All public API methods MUST return in < 0.1s while pipe I/O is blocked
                t0 = time.perf_counter()
                svc.update_presence(title="Track B", artist="Artist B", playing=True)
                svc.configure(enabled=True, client_id="1289460951548657724")  # unchanged -> no-op
                st = svc.status()
                elapsed = time.perf_counter() - t0
                self.assertLess(elapsed, 0.1)
                self.assertFalse(st["connected"])

                # Even with dirty=True, backoff prevents immediate reconnect storm after failure
                svc._pipe = None
                svc.update_presence(title="Track C", artist="Artist C", playing=True)
                time.sleep(0.15)
                self.assertEqual(len(connect_calls), 1)
            finally:
                t_shut = time.perf_counter()
                svc.shutdown()
                self.assertLess(time.perf_counter() - t_shut, 0.1)

    def test_server_middleware_sync_update_state_and_stream_failure(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            test_state = AppState(tmp_path / "data")
            test_engine = AudioEngine(tmp_path / "cache", tmp_path / "downloads")
            with patch.object(
                srv, "state_store", test_state
            ), patch.object(srv, "audio_engine", test_engine):
                client = TestClient(srv.app)

                # Pure ASGI Cache-Control middleware sets no-cache on /static/
                static_resp = client.get("/static/styles.css")
                self.assertEqual(static_resp.status_code, 200)
                self.assertEqual(static_resp.headers.get("cache-control"), "no-cache, must-revalidate")

                # Sync POST /api/state updates state without blocking concurrent /api/health
                orig_update = test_state.update
                entered = threading.Event()

                def slow_update(patch_data):
                    entered.set()
                    time.sleep(0.25)
                    return orig_update(patch_data)

                health_times: list[float] = []

                def poll_health():
                    entered.wait(timeout=1.0)
                    t0 = time.perf_counter()
                    r = client.get("/api/health")
                    self.assertEqual(r.status_code, 200)
                    health_times.append(time.perf_counter() - t0)

                with patch.object(test_state, "update", side_effect=slow_update):
                    ht = threading.Thread(target=poll_health)
                    ht.start()
                    post_resp = client.post("/api/state", json={"volume": 0.72, "desktop": {"discordRpc": True}})
                    ht.join(timeout=2.0)

                self.assertEqual(post_resp.status_code, 200)
                self.assertAlmostEqual(post_resp.json()["volume"], 0.72, places=2)
                self.assertTrue(health_times)
                self.assertLess(health_times[0], 0.15)

                # /api/stream/{id} must return 502 if open_range fails before first byte
                bad_si = StreamInfo(
                    video_id="dQw4w9WgXcQ",
                    url="https://example.invalid/audio",
                    ext="webm",
                    mime="audio/webm",
                    abr=128.0,
                    duration=180,
                    content_length=0,
                    http_headers={},
                    resolved_at=time.time(),
                    client_used="test",
                )
                with patch.object(test_engine, "resolve_stream", return_value=bad_si), patch.object(
                    test_engine, "open_range", side_effect=OSError("empty upstream")
                ):
                    bad_resp = client.get("/api/stream/dQw4w9WgXcQ", headers={"Range": "bytes=0-"})
                    self.assertEqual(bad_resp.status_code, 502)

                # When open_range populates exact content_length from upstream Content-Range,
                # headers match the discovered total length.
                class _RespStub:
                    status_code = 206
                    headers = {"Content-Range": "bytes 0-5/1024"}

                    def iter_content(self, chunk_size=65536):
                        yield b"abcdef"

                    def close(self):
                        pass

                ok_si = StreamInfo(
                    video_id="MdzF0rFOC9Y",
                    url="https://example.org/audio",
                    ext="webm",
                    mime="audio/webm",
                    abr=128.0,
                    duration=120,
                    content_length=0,
                    http_headers={},
                    resolved_at=time.time(),
                    client_used="test",
                )
                class _HttpStub:
                    def get(self, *args, **kwargs):
                        return _RespStub()

                with patch.object(test_engine, "resolve_stream", return_value=ok_si), patch.object(
                    test_engine, "_get_http", return_value=_HttpStub()
                ), patch.object(test_engine, "prefetch_tracks", return_value={}):
                    ok_resp = client.get("/api/stream/MdzF0rFOC9Y", headers={"Range": "bytes=0-5"})
                    self.assertEqual(ok_resp.status_code, 206)
                    self.assertEqual(ok_resp.content, b"abcdef")
                    self.assertEqual(ok_resp.headers.get("content-length"), "6")
                    self.assertEqual(ok_resp.headers.get("content-range"), "bytes 0-5/1024")

    def test_audio_engine_filesize_approx_and_cache_stats_caching(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            engine = AudioEngine(Path(tmp) / "cache", Path(tmp) / "downloads")

            class _FakeYdl:
                def extract_info(self, url, download=False):
                    return {
                        "url": "https://cdn.example/audio",
                        "ext": "webm",
                        "abr": 132.0,
                        "duration": 200,
                        "filesize_approx": 4567890,
                        "http_headers": {},
                    }

            with (
                patch.object(engine, "_get_ydl", return_value=_FakeYdl()),
                patch.object(engine, "_probe_stream_url", return_value=True),
            ):
                si = engine.resolve_stream("abcDEF12345", force_refresh=True)
                self.assertEqual(si.content_length, 0)

            cached_file = engine.cache_dir / "abcDEF12345.webm"
            cached_file.write_bytes(b"x" * 32768)
            st1 = engine.cache_stats()
            self.assertEqual(st1["count"], 1)

            # Write a second file within TTL: cached stats still return 1 until invalidated/cleared
            (engine.cache_dir / "xyzDEF12345.webm").write_bytes(b"y" * 32768)
            st2 = engine.cache_stats()
            self.assertEqual(st2["count"], 1)

            engine.clear_cache()
            st3 = engine.cache_stats()
            self.assertEqual(st3["count"], 0)

    def test_lyrics_service_rust_and_python_fallback(self) -> None:
        code = (
            "from backend.lyrics_service import score_candidate, parse_lrc\n"
            "parsed = parse_lrc('[00:05.50]Hello world\\n[00:10.00]Second line')\n"
            "assert len(parsed) == 2 and abs(parsed[0]['time'] - 5.5) < 0.01\n"
            "sc = score_candidate({'title': 'Harvey', 'artist': 'Hers', 'duration': 211, 'hasSynced': True, 'lineCount': 20}, 'Harvey', 'Harvey', 'Hers', 211)\n"
            "assert sc >= 70.0\n"
            "print('OK', len(parsed), sc)\n"
        )
        root = str(Path(__file__).resolve().parent.parent)
        for disable in ("0", "1"):
            env = dict(os.environ)
            if disable == "1":
                env["FAST_ANYTHING_DISABLE"] = "1"
            else:
                env.pop("FAST_ANYTHING_DISABLE", None)
            proc = subprocess.run(
                [sys.executable, "-c", code],
                cwd=root,
                env=env,
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertIn("OK 2", proc.stdout)

    def test_server_route_error_guards_and_fast_anything_parity(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            test_state = AppState(tmp_path / "data")
            test_engine = AudioEngine(tmp_path / "cache", tmp_path / "downloads")
            si = StreamInfo(
                video_id="MdzF0rFOC9Y",
                url="https://example.org/audio",
                ext="webm",
                mime="audio/webm",
                abr=128.0,
                duration=120,
                content_length=100,
                http_headers={},
                resolved_at=time.time(),
                client_used="test",
            )
            with patch.object(srv, "state_store", test_state), patch.object(srv, "audio_engine", test_engine):
                client = TestClient(srv.app)
                with patch.object(test_engine, "resolve_stream", return_value=si):
                    self.assertEqual(client.get("/api/stream/MdzF0rFOC9Y", headers={"Range": "bytes=abc"}).status_code, 400)
                    self.assertEqual(client.get("/api/stream/MdzF0rFOC9Y", headers={"Range": "bytes=50-10"}).status_code, 416)
                    self.assertEqual(client.get("/api/stream/MdzF0rFOC9Y", headers={"Range": "bytes=-0"}).status_code, 416)

                non_audio = tmp_path / "secret.txt"
                non_audio.write_text("nope", encoding="utf-8")
                self.assertEqual(client.get("/api/local-stream", params={"path": str(non_audio)}).status_code, 403)

                with patch.object(srv.ytm_service, "get_playlist", side_effect=RuntimeError("network down")):
                    self.assertEqual(client.get("/api/playlist/PLtest").status_code, 502)

        # Verify all 6 fast-anything Rust ports match Python fallback identically (and FAST_ANYTHING_DISABLE='0' enables Rust)
        parity_code = """
import json
from backend import lyrics_service as ls, mood_flow as mf
events = [{'tStartMs': 1200 + i*1000, 'segs': [{'utf8': 'Line '}, {'utf8': f'{i}\\nhere'}]} for i in range(8)]
events.append({'tStartMs': 500, 'segs': [{'utf8': 'Lyricist: Test'}]})
res = {
    'variants': ls.build_query_variants('Vietsub | Lạc Trôi – Sơn Tùng M-TP | Lyrics', 'Nhạc Mới Mỗi Ngày'),
    'clean': ls.clean_track_title('01. Phép Màu (Đàn Cá Gỗ OST) [4K] | Lyrics'),
    'lrc': ls.parse_lrc('[00:10.50][01:05.25]Chorus line\\n[00:12.00]Lyricist: X'),
    'score': ls.score_candidate({'title': 'Lạc Trôi', 'artist': 'Sơn Tùng M-TP', 'duration': 230, 'hasSynced': True, 'lineCount': 30}, 'Lạc Trôi (MV)', 'Lạc Trôi', 'Sơn Tùng M-TP', 230),
    'json3': ls.parse_json3_events(events),
    'artist': [mf.primary_artist('Sơn Tùng M-TP, SlimV'), mf.primary_artist(''), mf.primary_artist('Đen ft. JustaTee')],
}
print(json.dumps(res, ensure_ascii=False))
"""
        root = str(Path(__file__).resolve().parent.parent)
        outputs: dict[str, str] = {}
        for mode in ("0", "1"):
            env = dict(os.environ)
            env["FAST_ANYTHING_DISABLE"] = mode
            proc = subprocess.run([sys.executable, "-c", parity_code], cwd=root, env=env, capture_output=True, text=True, check=True)
            outputs[mode] = proc.stdout.strip()
        self.assertEqual(outputs["0"], outputs["1"])
        parsed = json.loads(outputs["0"])
        self.assertGreaterEqual(len(parsed["variants"]), 5)
        self.assertEqual(parsed["artist"][0], "son tung m-tp")


if __name__ == "__main__":
    unittest.main()
