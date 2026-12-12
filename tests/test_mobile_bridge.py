import unittest

from fastapi import FastAPI, Request
from fastapi.responses import Response
from fastapi.testclient import TestClient

from backend.mobile_bridge import PlaybackBridge


class PlaybackBridgeTests(unittest.TestCase):
    def setUp(self):
        app = FastAPI()

        @app.get("/api/stream/abcdefghijk")
        def audio(request: Request):
            self.assertEqual(request.headers["Range"], "bytes=1-2")
            return Response(b"ab", status_code=206, headers={"Content-Range": "bytes 1-2/3"})

        @app.get("/api/radio/abcdefghijk")
        def radio(mode: str):
            self.assertEqual(mode, "hybrid")
            return {"tracks": [{"id": "lmnopqrstuv"}]}

        @app.get("/api/local-stream")
        def forbidden():
            self.fail("The mobile bridge reached the local-file endpoint")

        @app.get("/api/playlist/localpl_mix")
        def raw_playlist():
            self.fail("The mobile bridge reached the playlist with local paths")

        @app.get("/api/mobile/playlist/localpl_mix")
        def mobile_playlist():
            return {"title": "Mix", "tracks": [{"id": "abcdefghijk"}]}

        @app.post("/api/auth/logout")
        def logout():
            self.fail("The mobile bridge reached the PC account mutation")

        self.bridge = PlaybackBridge(app, "test-key")
        self.client = TestClient(self.bridge, client=("192.168.0.8", 54230))

    def test_accepts_paired_audio_ranges_but_not_unauthorized_or_private_endpoints(self):
        route = "/m/test-key/api/stream/abcdefghijk"
        response = self.client.get(route, headers={"Range": "bytes=1-2"})
        self.assertEqual(response.status_code, 206)
        self.assertEqual(response.headers["Content-Range"], "bytes 1-2/3")
        self.assertEqual(response.headers["Cache-Control"], "private, no-store")
        self.assertEqual(self.client.get("/api/stream/abcdefghijk").status_code, 404)
        self.assertEqual(self.client.get("/m/wrong/api/stream/abcdefghijk").status_code, 404)
        self.assertEqual(self.client.get("/m/test-key/api/local-stream").status_code, 404)
        self.assertEqual(self.client.post("/m/test-key/api/auth/logout").status_code, 404)
        self.assertEqual(TestClient(self.bridge, client=("8.8.8.8", 54320)).get(route).status_code, 404)
        self.bridge.enabled = False
        self.assertEqual(self.client.get(route).status_code, 404)

    def test_uses_the_mobile_playlist_view_for_a_paired_phone(self):
        response = self.client.get("/m/test-key/api/playlist/localpl_mix")
        self.assertEqual(response.json()["tracks"], [{"id": "abcdefghijk"}])
        self.assertEqual(self.client.get("/m/test-key/api/mobile/playlist/localpl_mix").status_code, 404)
        self.assertEqual(self.client.post("/m/test-key/api/playlist/localpl_mix").status_code, 404)

    def test_delivers_music_radio_to_a_paired_phone(self):
        route = "/m/test-key/api/radio/abcdefghijk"
        self.assertEqual(self.client.get(route, params={"mode": "hybrid"}).json(), {
            "tracks": [{"id": "lmnopqrstuv"}],
        })
        self.assertEqual(self.client.get("/m/wrong/api/radio/abcdefghijk").status_code, 404)
        self.assertEqual(self.client.post(route).status_code, 404)
