"""Exercise OAuth handoff using simulated Google and a temporary account store."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

from fastapi import FastAPI
from fastapi.testclient import TestClient

from backend import mobile_google as google


class MobileGoogleTests(unittest.TestCase):
    def setUp(self):
        directory = self.enterContext(TemporaryDirectory())
        self.enterContext(patch.object(google, "_store", Path(directory) / "accounts.sqlite3"))
        self.enterContext(patch.object(google, "_flows", {}))
        self.config = self.enterContext(patch.object(google, "_config", return_value=google.Config(
            "test.apps.googleusercontent.com", "test-secret", "https://sora.example/api/mobile/google/callback",
        )))
        self.token = self.enterContext(patch.object(google, "_post_token", return_value={
            "access_token": "google-access", "refresh_token": "google-refresh",
            "expires_at": 9999999999, "scope": google._SCOPE,
        }))
        self.api = self.enterContext(patch.object(google, "_youtube", side_effect=self.youtube))
        app = FastAPI()
        app.include_router(google.router)
        self.client = self.enterContext(TestClient(app))

    @staticmethod
    def youtube(access_token, resource, params):
        assert access_token == "google-access"
        if resource == "channels":
            return {"items": [{"snippet": {"title": "Sora Test"}}]}
        if resource == "videos" and params.get("myRating") == "like":
            return {"items": [
                {"id": "Ei8UnOPJX7w", "snippet": {"title": "Hello", "categoryId": "10"}},
                {"id": "abcdefghijk", "snippet": {"title": "Lesson", "categoryId": "27"}},
            ]}
        raise AssertionError(resource)

    def request(self, method, path, **kwargs):
        return self.client.request(method, "/api/mobile/google/" + path, **kwargs)

    def begin(self):
        data = self.request("POST", "start").json()
        url = urlsplit(data["authorizationUrl"])
        self.assertEqual(url.netloc, "accounts.google.com")
        return data["flow"], parse_qs(url.query)

    def test_binds_google_consent_and_library_to_the_initiating_phone(self):
        flow, query = self.begin()
        self.assertEqual(query["code_challenge_method"], ["S256"])
        self.assertEqual(query["scope"], [google._SCOPE])
        state = query["state"][0]
        callback = self.request("GET", "callback", params={"state": state, "code": "from-google"})
        self.assertEqual(callback.status_code, 200)
        self.assertIn("no-store", callback.headers["cache-control"])
        self.assertNotIn("google-access", callback.text)
        confirmation = google._flows[flow].confirmed
        self.assertIn(confirmation, callback.text)
        args = self.token.call_args.args[1]
        self.assertEqual(query["code_challenge"][0],
                         google.base64.urlsafe_b64encode(google.hashlib.sha256(args["code_verifier"].encode()).digest()).decode().rstrip("="))
        self.assertEqual(self.request("GET", "callback", params={"state": state, "code": "again"}).status_code, 400)
        other, _ = self.begin()
        self.assertEqual(self.request("POST", "claim", json={"flow": other, "confirmation": confirmation}).status_code, 400)
        claim = {"flow": flow, "confirmation": confirmation}
        result = self.request("POST", "claim", json=claim)
        self.assertEqual(result.status_code, 200)
        self.assertEqual(result.json()["name"], "Sora Test")
        self.assertNotIn("google-refresh", result.text)
        self.assertEqual(self.request("POST", "claim", json=claim).status_code, 400)
        self.assertEqual(self.request("GET", "library/liked").status_code, 401)
        headers = {"Authorization": "Bearer " + result.json()["session"]}
        self.assertEqual(self.request("GET", "account", headers=headers).json(), {"name": "Sora Test"})
        response = self.request("GET", "library/liked", headers=headers)
        self.assertEqual([track["title"] for track in response.json()["tracks"]], ["Hello"])
        self.assertEqual(self.request("POST", "logout", headers=headers).status_code, 200)
        self.assertEqual(self.request("GET", "library/liked", headers=headers).status_code, 401)

    def test_denied_scope_and_invalid_state_never_create_a_session(self):
        flow, query = self.begin()
        self.assertEqual(self.request("GET", "callback", params={"state": "0" * 43, "code": "bad"}).status_code, 400)
        self.token.assert_not_called()
        self.token.return_value["scope"] = "openid"
        response = self.request("GET", "callback", params={"state": query["state"][0], "code": "valid"})
        self.assertEqual(response.status_code, 403)
        self.assertIsNone(google._flows[flow].tokens)
        self.assertEqual(self.request("POST", "claim", json={"flow": flow, "confirmation": "A" * 12}).status_code, 400)

    def test_unconfigured_server_does_not_start_login(self):
        self.config.return_value = None
        self.assertEqual(self.request("GET", "status").json(), {"available": False})
        self.assertEqual(self.request("POST", "start").status_code, 503)
