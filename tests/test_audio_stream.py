import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

import requests
from fastapi.testclient import TestClient

from backend import server as srv
from backend.app_state import AppState
from backend.audio_engine import AudioEngine, StreamInfo


class _FakeStreamResp:
    def __init__(self, status_code=206, headers=None, chunks=(), raise_after=False):
        self.status_code = status_code
        self.headers = headers or {}
        self._chunks = list(chunks)
        self._raise_after = raise_after
        self.closed = False

    @property
    def content(self):
        return b"".join(self._chunks)

    def iter_content(self, chunk_size=65536):
        for c in self._chunks:
            yield c
        if self._raise_after:
            raise requests.exceptions.ChunkedEncodingError("reset 10054")

    def close(self):
        self.closed = True


class AudioStreamTests(unittest.TestCase):
    def setUp(self):
        scratch = self.enterContext(tempfile.TemporaryDirectory())
        root = Path(scratch)
        self.engine = AudioEngine(root / "cache", root / "downloads")

    def stream_info(self):
        return StreamInfo(
            video_id="MdzF0rFOC9Y", url="https://example.org/audio",
            ext="webm", mime="audio/webm",
            abr=128, duration=120, content_length=8, http_headers={},
            resolved_at=0, client_used="test",
        )

    def test_open_range_refuses_an_empty_upstream_before_response_headers(self):
        source = self.stream_info()
        with patch.object(self.engine, "iter_range_windows", return_value=iter(())):
            with self.assertRaises(OSError):
                self.engine.open_range(source, 0, 7)

    def test_open_range_keeps_the_first_chunk(self):
        source = self.stream_info()
        with patch.object(self.engine, "iter_range_windows", return_value=iter((b"test", b"data"))):
            self.assertEqual(b"".join(self.engine.open_range(source, 0, 7)), b"testdata")

    def test_m4a_does_not_reuse_webm_from_the_desktop_cache(self):
        source = self.stream_info()
        webm = self.engine.cache_dir / f"{source.video_id}.webm"
        m4a = self.engine.cache_dir / f"{source.video_id}.m4a"
        webm.write_bytes(b"w" * 20000)
        self.assertEqual(self.engine.get_cached_file(source.video_id), webm)
        self.assertIsNone(self.engine.get_cached_file(source.video_id, audio_format="m4a"))
        m4a.write_bytes(b"m" * 20000)
        self.assertEqual(self.engine.get_cached_file(source.video_id, audio_format="m4a"), m4a)

    def test_midstream_resume_refuses_mismatched_format_length_and_hls(self):
        orig = StreamInfo(
            video_id="vid12345678", url="https://cdn.example/orig",
            ext="webm", mime="audio/webm", abr=130, duration=120,
            content_length=100, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        mismatched_ext = StreamInfo(
            video_id="vid12345678", url="https://cdn.example/mp4",
            ext="mp4", mime="audio/mp4", abr=128, duration=120,
            content_length=100, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        mismatched_len = StreamInfo(
            video_id="vid12345678", url="https://cdn.example/webm2",
            ext="webm", mime="audio/webm", abr=130, duration=120,
            content_length=250, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        hls_si = StreamInfo(
            video_id="vid12345678", url="https://cdn.example/index.m3u8",
            ext="m4a", mime="audio/mp4", abr=128, duration=120,
            content_length=0, http_headers={}, resolved_at=1e12, client_used="auth:default", is_hls=True,
        )
        for bad in (mismatched_ext, mismatched_len, hls_si):
            with patch.object(self.engine, "resolve_stream", return_value=bad):
                self.assertIsNone(self.engine._resolve_matching_for_resume(orig, 100))

        matching = StreamInfo(
            video_id="vid12345678", url="https://cdn.example/webm_fresh",
            ext="webm", mime="audio/webm", abr=130, duration=120,
            content_length=100, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        with patch.object(self.engine, "resolve_stream", return_value=matching):
            self.assertIs(self.engine._resolve_matching_for_resume(orig, 100), matching)

    def test_iter_range_windows_caps_broken_retries_and_rejects_200_at_nonzero_offset(self):
        si = StreamInfo(
            video_id="vidRetryCap", url="https://cdn.example/a",
            ext="webm", mime="audio/webm", abr=128, duration=120,
            content_length=1000, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        calls = {"resolve": 0}

        def fake_resolve(*args, **kwargs):
            calls["resolve"] += 1
            return si

        # Every upstream GET sends 10 bytes then raises ChunkedEncodingError -> must stop after 3 retries
        def fake_get(*args, **kwargs):
            return _FakeStreamResp(
                status_code=206,
                headers={"Content-Range": "bytes 0-999/1000"},
                chunks=[b"0123456789"],
                raise_after=True,
            )

        with (
            patch.object(self.engine, "resolve_stream", side_effect=fake_resolve),
            patch.object(self.engine._http, "get", side_effect=fake_get),
            patch("backend.audio_engine.time.sleep", return_value=None),
        ):
            out = b"".join(self.engine.iter_range_windows(si, 0, 999, use_head=False))
        self.assertEqual(len(out), 40)  # initial + 3 retries
        self.assertEqual(calls["resolve"], 3)

        # HTTP 200 at offset > 0 must be refused (never splice from byte 0)
        resp_200 = _FakeStreamResp(status_code=200, headers={}, chunks=[b"FULLFILE"])
        with patch.object(self.engine._http, "get", return_value=resp_200):
            out2 = b"".join(self.engine.iter_range_windows(si, 10, 50, use_head=False))
        self.assertEqual(out2, b"")
        self.assertTrue(resp_200.closed)

    def test_range_retries_same_url_with_connection_close_before_reresolving(self):
        si = StreamInfo(
            video_id="vid403Fresh", url="https://cdn.example/same",
            ext="m4a", mime="audio/mp4", abr=128, duration=120,
            content_length=5, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        seen_headers = []
        resps = iter([
            _FakeStreamResp(status_code=403, headers={}, chunks=[]),
            _FakeStreamResp(status_code=206, headers={"Content-Range": "bytes 0-4/5"}, chunks=[b"hello"]),
        ])

        def fake_get(url, headers=None, **kwargs):
            seen_headers.append(dict(headers or {}))
            return next(resps)

        with (
            patch.object(self.engine._http, "get", side_effect=fake_get),
            patch.object(self.engine, "resolve_stream") as mock_resolve,
            patch("backend.audio_engine.time.sleep", return_value=None),
        ):
            out = b"".join(self.engine.iter_range_windows(si, 0, 4, use_head=False))
        self.assertEqual(out, b"hello")
        self.assertEqual(mock_resolve.call_count, 0)
        self.assertEqual(len(seen_headers), 2)
        self.assertNotIn("Connection", seen_headers[0])
        self.assertEqual(seen_headers[1].get("Connection"), "close")

    def test_download_chunked_range_refuses_http_200_at_nonzero_offset(self):
        si = StreamInfo(
            video_id="vidDl200", url="https://cdn.example/a",
            ext="webm", mime="audio/webm", abr=128, duration=120,
            content_length=100, http_headers={}, resolved_at=1e12, client_used="auth:default",
        )
        resps = iter([
            _FakeStreamResp(status_code=206, headers={"Content-Range": "bytes 0-39/100"}, chunks=[b"a" * 40]),
            _FakeStreamResp(status_code=200, headers={}, chunks=[b"b" * 100]),
        ])
        part = self.engine.cache_dir / "vidDl200.webm.part"
        with patch.object(self.engine._http, "get", side_effect=lambda *a, **kw: next(resps)):
            with self.assertRaises(OSError):
                self.engine._download_chunked_range(si, part, chunk_size=40)

    def test_get_http_isolates_worker_threads(self):
        owner_sess = self.engine._get_http()
        self.assertIs(owner_sess, self.engine._http)
        other = []

        def worker():
            s1 = self.engine._get_http()
            s2 = self.engine._get_http()
            other.append((s1, s2))

        t = threading.Thread(target=worker)
        t.start()
        t.join(timeout=2.0)
        self.assertEqual(len(other), 1)
        self.assertIs(other[0][0], other[0][1])
        self.assertIsNot(other[0][0], self.engine._http)

    def test_api_stream_refreshes_on_open_range_fail_and_prefetches_effective_id(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            test_state = AppState(tmp_path / "data")
            test_engine = AudioEngine(tmp_path / "cache", tmp_path / "downloads")
            stale_si = StreamInfo(
                video_id="vidOrig1234", url="https://cdn.example/stale",
                ext="webm", mime="audio/webm", abr=128, duration=120,
                content_length=10, http_headers={}, resolved_at=1e12, client_used="auth:default",
            )
            fresh_si = StreamInfo(
                video_id="vidOrig1234", url="https://cdn.example/fresh",
                ext="mp4", mime="audio/mp4", abr=128, duration=120,
                content_length=5, http_headers={}, resolved_at=1e12, client_used="auth:default",
            )
            open_calls = []

            def fake_open(si, start, end, *, use_head=True):
                open_calls.append(si.url)
                if si.url.endswith("/stale"):
                    raise OSError("403 on stale url")
                return iter([b"hello"])

            with (
                patch.object(srv, "state_store", test_state),
                patch.object(srv, "audio_engine", test_engine),
                patch.object(test_engine, "resolve_stream", side_effect=[stale_si, fresh_si]),
                patch.object(test_engine, "open_range", side_effect=fake_open),
                patch.object(test_engine, "prefetch_tracks") as mock_prefetch,
            ):
                client = TestClient(srv.app)
                r = client.get("/api/stream/vidOrig1234", headers={"Range": "bytes=0-"})
                self.assertEqual(r.status_code, 206)
                self.assertEqual(r.content, b"hello")
                self.assertEqual(r.headers.get("content-type"), "audio/mp4")
                self.assertEqual(open_calls, ["https://cdn.example/stale", "https://cdn.example/fresh"])
                mock_prefetch.assert_called_once_with(["vidOrig1234"])

            # Suffix range bytes=-50 with unknown total_len must return 200 (not broken 206 without Content-Range)
            unknown_si = StreamInfo(
                video_id="vidUnknown1", url="https://cdn.example/unk",
                ext="webm", mime="audio/webm", abr=128, duration=120,
                content_length=0, http_headers={}, resolved_at=1e12, client_used="auth:default",
            )
            with (
                patch.object(srv, "state_store", test_state),
                patch.object(srv, "audio_engine", test_engine),
                patch.object(test_engine, "resolve_stream", return_value=unknown_si),
                patch.object(test_engine, "open_range", return_value=iter([b"abcde"])),
                patch.object(test_engine, "prefetch_tracks"),
            ):
                client = TestClient(srv.app)
                r2 = client.get("/api/stream/vidUnknown1", headers={"Range": "bytes=-50"})
                self.assertEqual(r2.status_code, 200)
                self.assertNotIn("content-range", r2.headers)

            # Fallback alternate ID must be passed to prefetch_tracks instead of original blocked ID
            alt_si = StreamInfo(
                video_id="vidAlt99999", url="https://cdn.example/alt",
                ext="webm", mime="audio/webm", abr=128, duration=120,
                content_length=4, http_headers={}, resolved_at=1e12, client_used="auth:default",
            )
            with (
                patch.object(srv, "state_store", test_state),
                patch.object(srv, "audio_engine", test_engine),
                patch.object(test_engine, "resolve_stream", side_effect=[RuntimeError("blocked"), alt_si]),
                patch.object(srv.ytm_service, "find_playable_alternates", return_value=[{"id": "vidAlt99999"}]),
                patch.object(test_engine, "open_range", return_value=iter([b"data"])),
                patch.object(test_engine, "prefetch_tracks") as mock_prefetch_alt,
            ):
                client = TestClient(srv.app)
                r3 = client.get("/api/stream/vidDead0000?title=Test+Song")
                self.assertEqual(r3.status_code, 200)
                self.assertEqual(r3.headers.get("x-sora-fallback-id"), "vidAlt99999")
                mock_prefetch_alt.assert_called_once_with(["vidAlt99999"])


if __name__ == "__main__":
    unittest.main()
