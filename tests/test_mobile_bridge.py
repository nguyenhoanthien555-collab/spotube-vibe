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

        @app.get("/api/local-stream")
        def forbidden():
            self.fail("The mobile bridge reached the local-file endpoint")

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
