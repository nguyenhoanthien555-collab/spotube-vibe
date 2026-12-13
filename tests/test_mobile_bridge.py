import unittest

from fastapi import FastAPI, Request
from fastapi.responses import Response
from fastapi.testclient import TestClient

from backend.mobile_bridge import (
    PLAYLIST_EDITOR_SCOPE, RATING_ACCESS_SCOPE, RATING_EDITOR_SCOPE, PlaybackBridge,
)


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

        @app.post("/api/mobile/edit-playlist")
        def edit(request: Request):
            self.assertTrue(request.scope.get(PLAYLIST_EDITOR_SCOPE))
            return {"id": "localpl_mock"}

        @app.get("/api/mobile/rating")
        def rating(request: Request, id: str):
            self.assertTrue(request.scope.get(RATING_ACCESS_SCOPE))
            return {"id": id, "editable": request.scope.get(RATING_EDITOR_SCOPE)}

        @app.post("/api/mobile/rating")
        def rate(request: Request):
            self.assertTrue(request.scope.get(RATING_EDITOR_SCOPE))
            self.assertFalse(request.scope.get(PLAYLIST_EDITOR_SCOPE))
            return {"ok": True}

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

    def test_playlist_edits_require_an_editor_link_and_a_small_json_request(self):
        resource = "/api/mobile/edit-playlist"
        route = "/m/test-key" + resource
        body = {"action": "create", "title": "Mobile mix"}
        status = "/m/test-key/api/mobile/playlist-access"
        self.assertFalse(self.client.get(status).json()["editable"])
        self.assertEqual(self.client.post(route, json=body).status_code, 404)
        editor = PlaybackBridge(self.bridge.app, "test-key", playlist_editing=True)
        client = TestClient(editor, client=("192.168.0.8", 54300))
        self.assertTrue(client.get(status).json()["editable"])
        self.assertEqual(client.post(resource, json=body).status_code, 404)
        self.assertEqual(client.post(route.replace("test-key", "bad-key"), json=body).status_code, 404)
        self.assertEqual(client.post(route, content="{}", headers={"Content-Type": "text/plain"}).status_code, 415)
        self.assertEqual(client.post(route, json={"title": "x" * 8192}).status_code, 413)
        self.assertEqual(client.post(route, json=body).json(), {"id": "localpl_mock"})
        editor.enabled = False
        self.assertEqual(client.post(route, json=body).status_code, 404)

    def test_rating_permission_is_independent_from_playlist_editing(self):
        route = "/m/test-key/api/mobile/rating"
        body = {"id": "abcdefghijk", "liked": True}
        playlist_editor = PlaybackBridge(self.bridge.app, "test-key", playlist_editing=True)
        playlist_client = TestClient(playlist_editor, client=("192.168.0.8", 54321))
        self.assertFalse(playlist_client.get(route, params={"id": body["id"]}).json()["editable"])
        self.assertEqual(playlist_client.post(route, json=body).status_code, 404)
        rating_editor = PlaybackBridge(self.bridge.app, "test-key", rating_editing=True)
        rating_client = TestClient(rating_editor, client=("192.168.0.8", 54322))
        self.assertTrue(rating_client.get(route, params={"id": body["id"]}).json()["editable"])
        self.assertEqual(rating_client.post(route, json=body).json(), {"ok": True})
        self.assertEqual(rating_client.post(route.replace("test-key", "bad-key"), json=body).status_code, 404)
        self.assertEqual(rating_client.post("/m/test-key/api/rate", json=body).status_code, 404)
        self.assertEqual(rating_client.post("/m/test-key/api/mobile/edit-playlist", json=body).status_code, 404)
