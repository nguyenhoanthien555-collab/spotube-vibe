import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from backend.audio_engine import (
    AudioEngine,
    StreamInfo,
    _hidden_subprocess_kwargs,
    _is_bot_or_auth_error,
    _parse_cookie_header_pairs,
    _parse_m3u8_media_segments,
)
from backend.ytm_service import (
    YTMService,
    _filter_radio_candidates,
    is_junk_radio_track,
)


class StreamAndRadioTests(unittest.TestCase):
    def test_cookie_header_parsing_and_bot_error_detection(self):
        pairs = _parse_cookie_header_pairs("SID=abc; HSID=def=1; BADLINE; SAPISID=xyz\n")
        self.assertEqual(pairs, [("SID", "abc"), ("HSID", "def=1"), ("SAPISID", "xyz")])
        self.assertTrue(_is_bot_or_auth_error("Sign in to confirm you’re not a bot"))
        self.assertTrue(_is_bot_or_auth_error("HTTP Error 403: Forbidden"))
        self.assertFalse(_is_bot_or_auth_error("Video removed by uploader"))

    def test_bad_stream_negative_cache(self):
        with tempfile.TemporaryDirectory() as td:
            ae = AudioEngine(Path(td) / "c", Path(td) / "d")
            self.assertNotIn("dead1234567", ae.get_bad_stream_ids())
            ae.mark_bad_stream("dead1234567")
            self.assertIn("dead1234567", ae.get_bad_stream_ids())
            ae.clear_bad_stream("dead1234567")
            self.assertNotIn("dead1234567", ae.get_bad_stream_ids())

    def test_resolve_stream_falls_back_to_auth_tier_on_bot_check(self):
        with tempfile.TemporaryDirectory() as td:
            ae = AudioEngine(Path(td) / "c", Path(td) / "d")
            fake_si = StreamInfo(
                video_id="Llw9Q6akRo4",
                url="https://rr1.googlevideo.com/videoplayback?itag=251",
                ext="webm",
                mime="audio/webm",
                abr=130.0,
                duration=233,
                content_length=4394355,
                http_headers={"User-Agent": "Test"},
                resolved_at=1e12,
                client_used="auth:default",
            )
            with (
                patch.object(ae, "_try_anon_clients", return_value=(None, True, RuntimeError("not a bot"))),
                patch.object(ae, "_try_auth_clients", return_value=(fake_si, None)) as mock_auth,
            ):
                got = ae.resolve_stream("Llw9Q6akRo4", force_refresh=True)
                self.assertEqual(got.client_used, "auth:default")
                self.assertEqual(mock_auth.call_count, 1)
                self.assertGreater(ae._prefer_auth_until, 0.0)

    def test_junk_radio_filter_keeps_matching_style_when_seed_requests_it(self):
        self.assertTrue(is_junk_radio_track({"title": "Lạc Trôi (Karaoke)", "duration": 230}, "Lạc Trôi", 233))
        self.assertTrue(is_junk_radio_track({"title": "Nonstop Nhạc Trẻ 1 Hour", "duration": 3600}, "Lạc Trôi", 233))
        self.assertTrue(is_junk_radio_track({"title": "Em Của Ngày Hôm Qua (Speed Up)", "duration": 190}, "Lạc Trôi", 233))
        self.assertTrue(is_junk_radio_track({"title": "Intro Teaser", "duration": 30}, "Lạc Trôi", 233))
        self.assertFalse(is_junk_radio_track({"title": "Nơi Này Có Anh", "duration": 260}, "Lạc Trôi", 233))
        self.assertFalse(
            is_junk_radio_track({"title": "Bài Khác (Speed Up)", "duration": 180}, "Lạc Trôi (Speed Up)", 190)
        )

    def test_filter_radio_candidates_dedups_titles_caps_artists_and_deprioritizes_skips(self):
        cands = [
            {"id": "dup1", "title": "Lạc Trôi (Official MV)", "artist": "Sơn Tùng M-TP", "duration": 233, "source": "ytm"},
            {"id": "junk1", "title": "Cơn Mưa Ngang Qua Karaoke", "artist": "Karaoke VN", "duration": 220, "source": "yt"},
            {"id": "bad1", "title": "Valid Track Broken", "artist": "Artist Z", "duration": 210, "source": "ytm"},
            {"id": "skip1", "title": "Skipped Song", "artist": "Artist S", "duration": 200, "source": "ytm"},
            {"id": "a1", "title": "Anh Đã Quen Với Cô Đơn", "artist": "Soobin Hoàng Sơn", "duration": 240, "source": "ytm"},
            {"id": "a1b", "title": "Anh Đã Quen Với Cô Đơn (Lyrics)", "artist": "Soobin Hoàng Sơn", "duration": 241, "source": "yt"},
            {"id": "a2", "title": "Phía Sau Một Cô Gái", "artist": "Soobin Hoàng Sơn", "duration": 250, "source": "ytm"},
            {"id": "a3", "title": "Tháng Năm", "artist": "Soobin Hoàng Sơn", "duration": 230, "source": "ytm"},
            {"id": "b1", "title": "Từng Quen", "artist": "Wren Evans", "duration": 195, "source": "ytm"},
        ]
        out = _filter_radio_candidates(
            cands,
            seed_id="Llw9Q6akRo4",
            seed_title="Lạc Trôi",
            seed_artist="Sơn Tùng M-TP",
            seed_duration=233,
            bad_ids={"bad1"},
            early_skipped_ids={"skip1"},
            max_per_artist=2,
            limit=4,
        )
        ids = [t["id"] for t in out]
        self.assertNotIn("dup1", ids)
        self.assertNotIn("junk1", ids)
        self.assertNotIn("bad1", ids)
        self.assertNotIn("a1b", ids)
        self.assertNotIn("a3", ids)  # artist cap = 2
        self.assertEqual(ids[-1], "skip1")  # deprioritized to the end

    def test_find_playable_alternates_matches_title_artist_and_duration(self):
        ytm = YTMService()
        mock_results = [
            {"id": "Llw9Q6akRo4", "title": "Lạc Trôi", "artist": "Sơn Tùng M-TP", "duration": 233, "source": "ytm"},
            {"id": "alt_bad_dur", "title": "Lạc Trôi (1 Hour)", "artist": "Sơn Tùng M-TP", "duration": 3600, "source": "yt"},
            {"id": "alt_wrong_song", "title": "Bèo Dạt Mây Trôi", "artist": "Anh Khang", "duration": 230, "source": "ytm"},
            {"id": "alt_good", "title": "Lạc Trôi", "artist": "Sơn Tùng M-TP", "duration": 233, "source": "ytm"},
        ]
        with patch.object(ytm, "search", return_value=mock_results):
            alts = ytm.find_playable_alternates("Llw9Q6akRo4", "Lạc Trôi (Official MV)", "Sơn Tùng M-TP", 235)
        self.assertEqual([t["id"] for t in alts], ["alt_good"])

    def test_hidden_subprocess_kwargs_and_m3u8_parser(self):
        import os

        kw = _hidden_subprocess_kwargs()
        if os.name == "nt":
            self.assertEqual(kw.get("creationflags"), 0x08000000)
            self.assertIsNotNone(kw.get("startupinfo"))
            self.assertEqual(kw["startupinfo"].wShowWindow, 0)

        master = (
            "#EXTM3U\n"
            "#EXT-X-STREAM-INF:BANDWIDTH=256000\n"
            "high/index.m3u8\n"
            "#EXT-X-STREAM-INF:BANDWIDTH=96000\n"
            "low/index.m3u8\n"
        )
        segs, nested = _parse_m3u8_media_segments("https://example.com/root/master.m3u8", master)
        self.assertEqual(segs, [])
        self.assertEqual(nested, "https://example.com/root/low/index.m3u8")

        media = "#EXTM3U\n#EXTINF:6.0,\nseg0.ts\n#EXTINF:6.0,\nhttps://cdn.example.com/seg1.ts\n"
        segs2, nested2 = _parse_m3u8_media_segments("https://example.com/root/low/index.m3u8", media)
        self.assertIsNone(nested2)
        self.assertEqual(segs2, ["https://example.com/root/low/seg0.ts", "https://cdn.example.com/seg1.ts"])

    def test_search_uses_public_client_never_auth_history(self):
        from unittest.mock import MagicMock

        ytm = YTMService()
        auth_mock = MagicMock()
        auth_mock.search.side_effect = AssertionError("search must never touch authenticated YouTube client")
        pub_mock = MagicMock()
        pub_mock.search.return_value = [
            {"videoId": "abcDEF12345", "title": "Lối Nhỏ", "artists": [{"name": "Đen"}], "duration_seconds": 252}
        ]
        ytm._ytm_auth = auth_mock
        ytm._authenticated = True
        ytm._ytm_public = pub_mock

        res_songs = ytm.search("lối nh", filter_type="songs", limit=5)
        self.assertEqual(len(res_songs), 1)
        auth_mock.search.assert_not_called()
        pub_mock.search.assert_called_once_with("lối nh", filter="songs", limit=5)

        pub_mock.search.reset_mock()
        with patch.object(ytm._search_http, "post", side_effect=RuntimeError("skip web")):
            res_yt = ytm.search_youtube("lối nhỏ", limit=5)
        self.assertEqual(len(res_yt), 1)
        auth_mock.search.assert_not_called()
        pub_mock.search.assert_called_once_with("lối nhỏ", filter="videos", limit=5)


if __name__ == "__main__":
    unittest.main()
