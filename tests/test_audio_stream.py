import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from backend.audio_engine import AudioEngine, StreamInfo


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


if __name__ == "__main__":
    unittest.main()
