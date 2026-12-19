"""Tests for Sora Cloud PC sync, Mobile schema parity, Google bridge validation, Discord test & lyrics offset."""
from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

from fastapi.testclient import TestClient

from backend.app_state import AppState
from backend.sora_cloud import (
    MAX_FIRESTORE_PAYLOAD_BYTES,
    SoraCloudService,
    merge_history_docs,
    merge_library_docs,
    merge_settings_docs,
)
from backend.stats_service import StatsService


class _FakeResponse:
    def __init__(self, status_code: int, body: dict | str) -> None:
        self.status_code = status_code
        self._body = body
        self.text = body if isinstance(body, str) else json.dumps(body)

    def json(self) -> dict:
        return self._body if isinstance(self._body, dict) else json.loads(self._body)


class _FakeYTM:
    is_authenticated = True

    def get_liked_songs(self, limit: int = 200) -> dict:
        return {
            "tracks": [
                {
                    "id": "ytmlike0001",
                    "title": "YTM Liked Song",
                    "artist": "YTM Artist",
                    "album": "YTM Album",
                    "duration": 210,
                    "thumbnail": "https://i.ytimg.com/vi/ytmlike0001/hqdefault.jpg",
                    "source": "ytm",
                }
            ]
        }

    def get_library_playlists(self) -> list[dict]:
        return [
            {"id": "LM", "title": "Liked Music"},
            {"id": "PLdemo12345", "title": "Chill Vibes"},
        ]

    def get_playlist(self, pid: str) -> dict:
        if pid == "PLdemo12345":
            return {
                "tracks": [
                    {
                        "id": "pltrack0001",
                        "title": "Midnight City",
                        "artist": "M83",
                        "duration": 243,
                        "thumbnail": "https://i.ytimg.com/vi/pltrack0001/hqdefault.jpg",
                        "source": "ytm",
                    }
                ]
            }
        return {"tracks": []}

    def get_library_albums(self) -> list[dict]:
        return [{"id": "MPREb_alb01", "title": "Album One", "subtitle": "Artist A", "thumbnail": "https://example.com/a.jpg"}]

    def get_library_artists(self) -> list[dict]:
        return [{"id": "UCartist001", "title": "Artist A", "subtitle": "100k subs", "thumbnail": "https://example.com/b.jpg"}]

    def get_home(self, limit: int = 12, force_refresh: bool = False) -> list[dict]:
        return [
            {
                "title": "Song mixes",
                "items": [
                    {"kind": "track", "id": "UyBrEfSNaik", "title": "Nếu Như Ta Chẳng Còn", "artist": "RPT MCK", "duration": 210, "thumbnail": "https://i.ytimg.com/vi/UyBrEfSNaik/hqdefault.jpg"},
                    {"kind": "playlist", "id": "RDTMAK5uy_mZtXeU08kxXJOUhL0ETdAuZTh1z7aAFAo", "title": "Private Archive Mix", "subtitle": "Private"},
                ],
            },
            {
                "title": "Albums for you",
                "items": [
                    {"kind": "album", "id": "MPREb_60w4tGr3jy0", "title": "Đánh Đổi", "subtitle": "Obito", "thumbnail": "https://example.com/dd.jpg"},
                    {"kind": "playlist", "id": "RDCLAK5uy_m23E_NbqbZSFVGIlXevWRi958ALEkdJKg", "title": "J-Pop Hits 2026", "subtitle": "Playlist", "thumbnail": "https://example.com/jpop.jpg"},
                ],
            },
        ]


class SoraCloudPCTests(unittest.TestCase):
    def _make_service(self, tmp_dir: Path, ytm=None) -> tuple[SoraCloudService, AppState, StatsService]:
        state = AppState(tmp_dir)
        stats = StatsService(tmp_dir)
        svc = SoraCloudService(
            tmp_dir,
            state_store=state,
            stats_service=stats,
            ytm_service=ytm or _FakeYTM(),
            api_key="test-key",
            project_id="sora-vibe-cloud",
        )
        return svc, state, stats

    def test_merge_library_unions_likes_playlists_collections_and_caps_bytes(self) -> None:
        local = {
            "updatedAt": 100,
            "liked": [
                {"id": "trkAAAAAAAA", "title": "Song A", "artist": "Art A", "duration": 180, "thumbnail": "https://x/a.jpg", "source": "ytm"},
                {"id": "local::file.mp3", "title": "Local Only", "artist": "Me", "path": "C:/x.mp3"},
            ],
            "playlists": [
                {
                    "id": "localpl_1",
                    "title": "Night Drive",
                    "tracks": [{"id": "trkAAAAAAAA", "title": "Song A", "artist": "Art A", "duration": 180}],
                }
            ],
            "savedAlbums": [{"id": "alb1", "title": "Alb 1", "subtitle": "", "thumbnail": ""}],
            "savedArtists": [],
        }
        remote = {
            "updatedAt": 200,
            "liked": [
                {"id": "trkBBBBBBBB", "title": "Song B", "artist": "Art B", "duration": 200, "thumbnail": "https://x/b.jpg", "source": "ytm"},
                {"id": "trkAAAAAAAA", "title": "Song A", "artist": "Art A", "duration": 180},
            ],
            "playlists": [
                {
                    "id": "mobpl_abc",
                    "title": "night drive",
                    "tracks": [{"id": "trkBBBBBBBB", "title": "Song B", "artist": "Art B", "duration": 200}],
                },
                {
                    "id": "mobpl_new",
                    "title": "From Mobile",
                    "tracks": [{"id": "trkCCCCCCCC", "title": "Song C", "artist": "Art C", "duration": 190}],
                },
            ],
            "savedAlbums": [{"id": "alb2", "title": "Alb 2", "subtitle": "", "thumbnail": ""}],
            "savedArtists": [{"id": "art1", "title": "Artist 1", "subtitle": "", "thumbnail": ""}],
        }
        merged = merge_library_docs(local, remote, now_ts=300)
        self.assertEqual(merged["schemaVersion"], 1)
        self.assertEqual([t["id"] for t in merged["liked"]], ["trkAAAAAAAA", "trkBBBBBBBB"])
        self.assertEqual(len(merged["playlists"]), 2)
        nd = next(p for p in merged["playlists"] if p["title"].lower() == "night drive")
        self.assertEqual([t["id"] for t in nd["tracks"]], ["trkAAAAAAAA", "trkBBBBBBBB"])
        self.assertEqual(len(merged["savedAlbums"]), 2)
        self.assertEqual(len(merged["savedArtists"]), 1)
        self.assertLessEqual(len(json.dumps(merged, ensure_ascii=False, separators=(",", ":")).encode("utf-8")), MAX_FIRESTORE_PAYLOAD_BYTES)

    def test_merge_history_and_settings_lww(self) -> None:
        h = merge_history_docs(
            {
                "updatedAt": 10,
                "recent": [{"id": "trk11111111", "title": "One", "artist": "A", "duration": 100}],
                "sessions": [{"id": "s1", "track": {"id": "trk11111111", "title": "One", "artist": "A"}, "timestamp": 1000, "milliseconds": 20000}],
            },
            {
                "updatedAt": 20,
                "recent": [{"id": "trk22222222", "title": "Two", "artist": "B", "duration": 120}],
                "sessions": [
                    {"id": "s1", "track": {"id": "trk11111111", "title": "One", "artist": "A"}, "timestamp": 1000, "milliseconds": 45000},
                    {"id": "s2", "track": {"id": "trk22222222", "title": "Two", "artist": "B"}, "timestamp": 2000, "milliseconds": 30000},
                ],
            },
            now_ts=50,
        )
        self.assertEqual([r["id"] for r in h["recent"]], ["trk11111111", "trk22222222"])
        self.assertEqual(len(h["sessions"]), 2)
        self.assertEqual(h["sessions"][0]["milliseconds"], 45000)

        winner, used_remote = merge_settings_docs(
            {"schemaVersion": 1, "updatedAt": 100, "theme": "obsidian"},
            {"schemaVersion": 1, "updatedAt": 200, "theme": "tokyo-night"},
        )
        self.assertTrue(used_remote)
        self.assertEqual(winner["theme"], "tokyo-night")

        winner2, used_remote2 = merge_settings_docs(
            {"schemaVersion": 1, "updatedAt": 300, "theme": "obsidian"},
            {"schemaVersion": 1, "updatedAt": 200, "theme": "tokyo-night"},
        )
        self.assertFalse(used_remote2)
        self.assertEqual(winner2["theme"], "obsidian")

    def test_google_flow_verifies_token_authoritatively_via_accounts_lookup(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            svc, _, _ = self._make_service(Path(td))
            start = svc.start_google_flow(port=17491, open_browser=False)
            self.assertIn("http://localhost:17491/api/cloud/google/page?flow=", start["authUrl"])
            page_html = svc.render_google_auth_page(start["flow"])
            self.assertIn("sora-vibe-cloud.firebaseapp.com", page_html)
            self.assertIn("signInWithPopup", page_html)

            # Reject bad token
            svc._http.post = MagicMock(return_value=_FakeResponse(400, {"error": {"message": "INVALID_ID_TOKEN"}}))
            with self.assertRaises(RuntimeError):
                svc.complete_google_flow(start["flow"], "bad-tok", "ref-tok")

            # Accept valid token and derive authoritative uid/email/displayName from Firebase accounts:lookup
            def fake_post(url: str, **kwargs):
                if "accounts:lookup" in url:
                    return _FakeResponse(200, {"users": [{"localId": "uid-google-123", "email": "thien@example.com", "displayName": "Thien"}]})
                return _FakeResponse(200, {})

            svc._http.post = MagicMock(side_effect=fake_post)
            svc._http.get = MagicMock(return_value=_FakeResponse(404, {}))
            svc._http.patch = MagicMock(return_value=_FakeResponse(200, {}))
            acct = svc.complete_google_flow(start["flow"], "valid-id-tok", "valid-ref-tok")
            self.assertEqual(acct["uid"], "uid-google-123")
            self.assertEqual(acct["provider"], "google")
            self.assertEqual(acct["email"], "thien@example.com")
            polled = svc.poll_google_flow(start["flow"])
            self.assertEqual(polled["status"], "done")
            self.assertEqual(polled["account"]["uid"], "uid-google-123")

    def test_two_way_sync_mirrors_ytm_and_applies_mobile_data_to_pc(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            svc, state, stats = self._make_service(Path(td), ytm=_FakeYTM())
            state.update({
                "theme": "obsidian",
                "localPlaylists": [{"id": "localpl_pc1", "title": "PC Favs", "tracks": [{"id": "pctrack0001", "title": "PC Song", "artist": "PC Art", "duration": 180}]}],
            })
            stats.record({"id": "pctrack0001", "title": "PC Song", "artist": "PC Art", "duration": 180}, 65.0, completed=False)

            firestore_store: dict[str, dict] = {
                "users/u1/sync/library": {
                    "fields": {
                        "schemaVersion": {"integerValue": "1"},
                        "updatedAt": {"integerValue": "500"},
                        "payload": {"stringValue": json.dumps({
                            "schemaVersion": 1,
                            "updatedAt": 500,
                            "liked": [{"id": "moblike0001", "title": "Mobile Liked", "artist": "Mob Art", "duration": 200, "thumbnail": "https://x/m.jpg", "source": "ytm"}],
                            "playlists": [{"id": "mobpl_01", "title": "Mobile PL", "tracks": [{"id": "mobtrk00001", "title": "Mob Song", "artist": "Mob Art", "duration": 190}]}],
                            "savedAlbums": [{"id": "mob_alb1", "title": "Mob Album", "subtitle": "Art", "thumbnail": "https://x/a.jpg"}],
                            "savedArtists": [],
                        })},
                    }
                },
                "users/u1/sync/history": {
                    "fields": {
                        "schemaVersion": {"integerValue": "1"},
                        "updatedAt": {"integerValue": "500"},
                        "payload": {"stringValue": json.dumps({
                            "schemaVersion": 1,
                            "updatedAt": 500,
                            "recent": [{"id": "mobrec00001", "title": "Mob Recent", "artist": "Mob Art", "duration": 150}],
                            "sessions": [{"id": "mobs1", "track": {"id": "mobrec00001", "title": "Mob Recent", "artist": "Mob Art", "duration": 150}, "timestamp": 1700000100, "milliseconds": 90000}],
                        })},
                    }
                },
                "users/u1/sync/settings": {
                    "fields": {
                        "schemaVersion": {"integerValue": "1"},
                        "updatedAt": {"integerValue": "9999999999"},
                        "payload": {"stringValue": json.dumps({
                            "schemaVersion": 1,
                            "updatedAt": 9999999999,
                            "theme": "tokyo-night",
                            "eqPreset": "bass",
                            "eqBands": [7, 6, 5, 2, 0, 0, 1, 1, 2, 2],
                            "bassBoost": 0,
                            "reverb": 20,
                            "crossfadeSec": 4,
                            "normalize": True,
                            "visualizerMode": "bars",
                            "animeWallpaper": "",
                            "speed": 125,
                            "lyricsTranslation": "vi",
                            "searchHistory": [],
                            "endless": False,
                        })},
                    }
                },
            }

            def fake_get(url: str, **kwargs):
                for path, doc in firestore_store.items():
                    if url.endswith(path):
                        return _FakeResponse(200, doc)
                return _FakeResponse(404, {})

            def fake_patch(url: str, **kwargs):
                for sec in ("library", "history", "settings"):
                    key = f"users/u1/sync/{sec}"
                    if key in url:
                        firestore_store[key] = kwargs["json"]
                        return _FakeResponse(200, kwargs["json"])
                return _FakeResponse(200, {})

            svc._session = {
                "uid": "u1",
                "email": "u1@example.com",
                "displayName": "U1",
                "provider": "google",
                "idToken": "tok",
                "refreshToken": "ref",
                "expiresAt": 9999999999,
                "autoMirrorYtm": True,
                "settingsUpdatedAt": 0,
            }
            svc._http.get = MagicMock(side_effect=fake_get)
            svc._http.patch = MagicMock(side_effect=fake_patch)

            res = svc.sync_now(include_ytm=True)
            self.assertTrue(res["ok"])
            self.assertTrue(res["settingsApplied"])

            # Verify cloud library now contains YTM mirrored likes & playlists + PC playlist + Mobile items!
            cloud_lib = json.loads(firestore_store["users/u1/sync/library"]["fields"]["payload"]["stringValue"])
            liked_ids = {t["id"] for t in cloud_lib["liked"]}
            self.assertIn("ytmlike0001", liked_ids)
            self.assertIn("moblike0001", liked_ids)
            pl_ids = {p["id"] for p in cloud_lib["playlists"]}
            self.assertIn("ytmpl_PLdemo12345", pl_ids)
            self.assertIn("localpl_pc1", pl_ids)
            self.assertIn("mobpl_01", pl_ids)

            # Verify PC state received Mobile liked ID, Mobile playlist, Mobile recent, and LWW settings
            st_after = state.get()
            self.assertIn("moblike0001", st_after["likedIds"])
            self.assertEqual(st_after["theme"], "tokyo-night")
            self.assertEqual(st_after["lyricsBilingual"], "vi")
            self.assertEqual(st_after["audioDsp"]["speed"], 1.25)
            self.assertFalse(st_after["endlessPlayback"])
            local_pl_titles = {p["title"] for p in st_after["localPlaylists"]}
            self.assertIn("Mobile PL", local_pl_titles)
            # YTM playlist must NOT duplicate into localPlaylists when YTM is authenticated
            self.assertNotIn("Chill Vibes", local_pl_titles)

            # Verify StatsService merged Mobile session
            summary = stats.get_summary("all")
            self.assertGreaterEqual(summary["totalPlays"], 2)

            # Verify PC personalized YouTube Music Home mirrored into cloud_lib (private RDTMAK filtered out!)
            self.assertEqual([t["id"] for t in cloud_lib["homePicks"]], ["UyBrEfSNaik"])
            self.assertEqual(
                [c["id"] for c in cloud_lib["homeFeatured"]],
                ["MPREb_60w4tGr3jy0", "RDCLAK5uy_m23E_NbqbZSFVGIlXevWRi958ALEkdJKg"],
            )
            self.assertGreater(cloud_lib["homeUpdatedAt"], 0)
            self.assertEqual(res["counts"]["homePicks"], 1)
            self.assertEqual(res["counts"]["homeFeatured"], 2)

    def test_merge_home_preserves_non_empty_and_api_home_uses_cloud_overlay_when_unauthed(self) -> None:
        merged = merge_library_docs(
            {"updatedAt": 500, "homePicks": [], "homeFeatured": [], "homeUpdatedAt": 500},
            {
                "updatedAt": 400,
                "homePicks": [{"id": "UyBrEfSNaik", "title": "Track 1", "artist": "MCK", "duration": 200}],
                "homeFeatured": [{"id": "MPREb_60w4tGr3jy0", "title": "Đánh Đổi", "subtitle": "Obito", "thumbnail": ""}],
                "homeUpdatedAt": 400,
            },
            now_ts=600,
        )
        self.assertEqual([t["id"] for t in merged["homePicks"]], ["UyBrEfSNaik"])
        self.assertEqual([c["id"] for c in merged["homeFeatured"]], ["MPREb_60w4tGr3jy0"])

        from backend import server

        client = TestClient(server.app)
        fake_overlay = {
            "homePicks": [{"id": "UyBrEfSNaik", "title": "Nếu Như Ta Chẳng Còn", "artist": "RPT MCK", "duration": 200}],
            "homeFeatured": [{"id": "MPREb_60w4tGr3jy0", "title": "Đánh Đổi", "subtitle": "Obito", "thumbnail": ""}],
        }
        with patch.object(server.ytm_service, "_authenticated", False), \
             patch.object(server.ytm_service, "get_home", return_value=[{"title": "Public", "items": []}]), \
             patch.object(server.sora_cloud, "get_synced_library_overlay", return_value=fake_overlay):
            resp = client.get("/api/home")
            self.assertEqual(resp.status_code, 200)
            secs = resp.json()["sections"]
            self.assertEqual(secs[0]["title"], "Dành riêng cho bạn • Sora Cloud")
            self.assertEqual(secs[0]["items"][0]["id"], "UyBrEfSNaik")
            self.assertEqual(secs[1]["title"], "Tuyển tập từ YouTube của bạn")
            self.assertEqual(secs[1]["items"][0]["id"], "MPREb_60w4tGr3jy0")

    def test_server_cloud_and_discord_endpoints(self) -> None:
        from backend import server

        client = TestClient(server.app)
        r_status = client.get("/api/cloud/status")
        self.assertEqual(r_status.status_code, 200)
        self.assertIn("no-store", r_status.headers.get("cache-control", ""))

        r_start = client.post("/api/cloud/google/start?open=0")
        self.assertEqual(r_start.status_code, 200)
        flow = r_start.json()["flow"]
        r_page = client.get(f"/api/cloud/google/page?flow={flow}")
        self.assertEqual(r_page.status_code, 200)
        self.assertIn("firebase-auth-compat.js", r_page.text)

        r_poll = client.get(f"/api/cloud/google/poll?flow={flow}")
        self.assertEqual(r_poll.status_code, 200)
        self.assertEqual(r_poll.json()["status"], "pending")

        with patch.object(server.discord_rpc, "test_connection", return_value={"enabled": True, "connected": False, "clientId": "123", "pipe": "", "error": "Discord chưa mở"}):
            r_disc = client.post("/api/discord/test")
            self.assertEqual(r_disc.status_code, 200)
            self.assertFalse(r_disc.json()["ok"])

    def test_profile_avatar_validation_sync_and_cloud_profile_endpoint(self) -> None:
        from backend import server
        from backend.app_state import validate_profile_avatar

        valid_avatar = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/"
        self.assertEqual(validate_profile_avatar(valid_avatar), valid_avatar)
        with self.assertRaises(ValueError):
            validate_profile_avatar("data:image/svg+xml;base64,PHN2Zz4=")
        with self.assertRaises(ValueError):
            validate_profile_avatar("data:image/jpeg;base64," + ("A" * 25000))

        with tempfile.TemporaryDirectory() as td:
            svc, state, _ = self._make_service(Path(td))
            state.update({"profileAvatar": valid_avatar, "themeCustom": {"animeId": "1b1EyjUuzWj2UeFUV2bWddKNByolfvGxe"}})
            local_doc = svc._build_local_settings(state.get(), 500)
            self.assertEqual(local_doc["profileAvatar"], valid_avatar)
            self.assertEqual(local_doc["animeWallpaper"], "1b1EyjUuzWj2UeFUV2bWddKNByolfvGxe")

            new_avatar = "data:image/webp;base64,UklGRh4AAABXRUJQVlA4TBEAAAAvAAAAAAfQ//73v/+BiOh/AAA="
            svc._apply_remote_settings({"updatedAt": 900, "profileAvatar": new_avatar, "animeWallpaper": "1Fdv6BVbBUiOQKFIiKwIIwQpYFIrIM5Uv"}, True)
            self.assertEqual(state.get()["profileAvatar"], new_avatar)
            self.assertEqual(state.get()["themeCustom"]["animeId"], "1Fdv6BVbBUiOQKFIiKwIIwQpYFIrIM5Uv")

            client = TestClient(server.app)
            with patch.object(server, "sora_cloud", svc), patch.object(server.sora_jam, "status", return_value={"inRoom": False}):
                r_ok = client.post("/api/cloud/profile", json={"profileAvatar": valid_avatar})
                self.assertEqual(r_ok.status_code, 200)
                self.assertEqual(r_ok.json()["profileAvatar"], valid_avatar)
                r_bad = client.post("/api/cloud/profile", json={"profileAvatar": "javascript:alert(1)"})
                self.assertEqual(r_bad.status_code, 400)


if __name__ == "__main__":
    unittest.main()
