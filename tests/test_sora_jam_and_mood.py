"""Comprehensive offline test suite for Sora Jam, Sora Mood Flow, and Cloud taste sync.

Compatible with both `unittest` (repo venv) and `pytest`.
"""
from __future__ import annotations

import json
import re
import tempfile
import time
import unittest
from datetime import datetime, timezone
from email.utils import format_datetime
from pathlib import Path
from typing import Any
from unittest.mock import patch
from urllib.parse import urlparse

from fastapi.testclient import TestClient

from backend.app_state import AppState
from backend.mood_flow import (
    GENRE_OPTIONS,
    MOOD_PRESETS,
    MoodFlowService,
    TasteProfile,
    build_mood_plan,
    interleave_mood_queue,
    primary_artist,
)
from backend.sora_cloud import SoraCloudService
from backend.sora_jam import (
    ALLOWED_REACTIONS,
    DISCORD_ROLE_COLORS,
    MAX_REACTIONS,
    MAX_ROLES,
    ClockSync,
    SoraJamService,
    append_reaction,
    compute_drift_action,
    compute_target_ms,
    create_role_in_state,
    decode_member_doc,
    decode_room_doc,
    default_jam_state,
    default_roles,
    delete_role_in_state,
    encode_member_fields,
    encode_room_fields,
    evaluate_sync_barrier,
    format_guest_name,
    generate_room_code,
    is_valid_room_code,
    member_has_permission,
    normalize_room_code,
    parse_iso_timestamp_ms,
    resolve_effective_sync_mode,
    update_role_in_state,
    validate_role_color,
)
from backend.stats_service import StatsService


class _FakeResp:
    def __init__(self, status_code: int, payload: Any = None, headers: dict[str, str] | None = None) -> None:
        self.status_code = status_code
        self._payload = payload
        self.text = json.dumps(payload) if payload is not None else ""
        self.headers = headers or {"Date": format_datetime(datetime.now(timezone.utc), usegmt=True)}

    def json(self) -> Any:
        return self._payload


class _FakeFirebaseWorld:
    """In-memory Firebase Auth + Firestore REST simulator matching firestore.rules basics."""

    def __init__(self) -> None:
        self.next_uid = 1
        self.next_seq = 0
        self.tokens: dict[str, str] = {}
        self.docs: dict[str, dict[str, Any]] = {}
        self.version = 1

    def _date_hdr(self) -> dict[str, str]:
        return {"Date": format_datetime(datetime.now(timezone.utc), usegmt=True)}

    def _uid_from_auth(self, headers: dict[str, str] | None) -> str:
        auth = (headers or {}).get("Authorization") or ""
        if auth.startswith("Bearer "):
            return self.tokens.get(auth[7:].strip(), "")
        return ""

    def _rel_path(self, url: str) -> str:
        p = urlparse(url).path
        marker = "/documents/"
        if marker in p:
            return p.split(marker, 1)[1].lstrip("/")
        return p.lstrip("/")

    def _bump(self) -> str:
        self.version += 1
        return f"2026-12-14T16:00:{self.version:02d}.000Z"

    def post(self, url: str, json: Any = None, data: Any = None, headers: dict[str, str] | None = None, timeout: Any = None) -> _FakeResp:
        if "accounts:signUp" in url:
            uid = f"anon_uid_{self.next_uid}"
            self.next_uid += 1
            tok = f"tok_{uid}"
            ref = f"ref_{uid}"
            self.tokens[tok] = uid
            return _FakeResp(200, {"localId": uid, "idToken": tok, "refreshToken": ref, "expiresIn": "3600"}, self._date_hdr())
        if "securetoken.googleapis.com" in url:
            ref = (data or {}).get("refresh_token", "")
            uid = ref.replace("ref_", "")
            if not uid:
                return _FakeResp(400, {"error": {"message": "INVALID_REFRESH_TOKEN"}})
            tok = f"tok_{uid}_r{self.version}"
            self.tokens[tok] = uid
            return _FakeResp(200, {"id_token": tok, "refresh_token": ref, "expires_in": "3600"}, self._date_hdr())
        if ":batchGet" in url:
            uid = self._uid_from_auth(headers)
            if not uid:
                return _FakeResp(403, {"error": {"message": "PERMISSION_DENIED"}})
            now_dt = datetime.now(timezone.utc)
            read_iso = now_dt.strftime("%Y-%m-%dT%H:%M:%S.%fZ")
            out = []
            for doc_name in (json or {}).get("documents") or []:
                rel = self._rel_path(str(doc_name))
                if rel == "jam_meta/guest_counter":
                    out.append({"found": {"name": doc_name, "fields": {"nextSeq": {"integerValue": str(self.next_seq)}}}, "readTime": read_iso})
                elif rel in self.docs:
                    d = self.docs[rel]
                    out.append({"found": {"name": doc_name, "fields": d["fields"], "updateTime": d["updateTime"]}, "readTime": read_iso})
                else:
                    out.append({"missing": doc_name, "readTime": read_iso})
            return _FakeResp(200, out, self._date_hdr())
        if ":commit" in url:
            uid = self._uid_from_auth(headers)
            if not uid:
                return _FakeResp(403, {"error": {"message": "PERMISSION_DENIED"}})
            self.next_seq += 1
            return _FakeResp(
                200,
                {"writeResults": [{"transformResults": [{"integerValue": str(self.next_seq)}]}]},
                self._date_hdr(),
            )
        return _FakeResp(404, {"error": {"message": "NOT_FOUND"}})

    def get(self, url: str, params: Any = None, headers: dict[str, str] | None = None, timeout: Any = None) -> _FakeResp:
        rel = self._rel_path(url)
        if rel == "jam_meta/guest_counter":
            return _FakeResp(200, {"fields": {"nextSeq": {"integerValue": str(self.next_seq)}}}, self._date_hdr())
        if rel.endswith(("/members", "/messages", "/voice_peers", "/voice_signals")):
            prefix = rel + "/"
            docs = [
                {"name": f".../{k}", "fields": v["fields"], "updateTime": v["updateTime"]}
                for k, v in self.docs.items()
                if k.startswith(prefix) and "/" not in k[len(prefix):]
            ]
            return _FakeResp(200, {"documents": docs}, self._date_hdr())
        doc = self.docs.get(rel)
        if doc is None:
            return _FakeResp(404, {"error": {"message": "NOT_FOUND"}}, self._date_hdr())
        return _FakeResp(200, {"name": f".../{rel}", "fields": doc["fields"], "updateTime": doc["updateTime"]}, self._date_hdr())

    def patch(self, url: str, params: Any = None, headers: dict[str, str] | None = None, json: Any = None, timeout: Any = None) -> _FakeResp:
        uid = self._uid_from_auth(headers)
        if not uid:
            return _FakeResp(403, {"error": {"message": "PERMISSION_DENIED"}})
        rel = self._rel_path(url)
        exists_cond = None
        mask_paths: list[str] = []
        for k, v in params or []:
            if k == "currentDocument.exists":
                exists_cond = v == "true"
            elif k == "updateMask.fieldPaths":
                mask_paths.append(v)

        existing = self.docs.get(rel)
        if exists_cond is False and existing is not None:
            return _FakeResp(409, {"error": {"message": "ALREADY_EXISTS"}}, self._date_hdr())

        if "/members/" in rel:
            room_code = rel.split("/")[1]
            target_uid = rel.split("/")[-1]
            room_doc = self.docs.get(f"jam_rooms/{room_code}")
            host_uid = ((room_doc or {}).get("fields") or {}).get("hostUid", {}).get("stringValue", "")
            if existing is not None and uid != host_uid and uid != target_uid:
                return _FakeResp(403, {"error": {"message": "PERMISSION_DENIED"}}, self._date_hdr())

        incoming = (json or {}).get("fields") or {}
        if existing is not None and mask_paths:
            merged = dict(existing["fields"])
            for fp in mask_paths:
                if fp in incoming:
                    merged[fp] = incoming[fp]
        else:
            merged = dict(incoming)
        ut = self._bump()
        self.docs[rel] = {"fields": merged, "updateTime": ut}
        return _FakeResp(200, {"name": f".../{rel}", "fields": merged, "updateTime": ut}, self._date_hdr())

    def delete(self, url: str, headers: dict[str, str] | None = None, timeout: Any = None) -> _FakeResp:
        rel = self._rel_path(url)
        if rel in self.docs:
            del self.docs[rel]
            return _FakeResp(200, {}, self._date_hdr())
        return _FakeResp(404, {"error": {"message": "NOT_FOUND"}}, self._date_hdr())


def _sample_track(tid: str = "dQw4w9WgXcQ", title: str = "Track A", artist: str = "Artist 1", duration: int = 210) -> dict[str, Any]:
    return {
        "id": tid,
        "title": title,
        "artist": artist,
        "album": "Album",
        "thumbnail": f"https://i.ytimg.com/vi/{tid}/hqdefault.jpg",
        "duration": duration,
        "source": "ytm",
    }


class SoraJamAndMoodTests(unittest.TestCase):
    def test_room_code_and_guest_name_helpers(self) -> None:
        for _ in range(100):
            code = generate_room_code()
            self.assertTrue(is_valid_room_code(code))
            self.assertFalse(any(bad in code for bad in "0O1I"))
        self.assertEqual(normalize_room_code("ab-cd ef"), "ABCDEF")
        for bad in ("ABCDE0", "ABCDEO", "ABCDE1", "ABCDEI", "ABCDE", "ABCDEFG"):
            self.assertFalse(is_valid_room_code(bad))

        self.assertEqual(format_guest_name(0), "User-00000")
        self.assertEqual(format_guest_name(7), "User-00007")
        self.assertEqual(format_guest_name(12345), "User-12345")
        self.assertEqual(format_guest_name(-5), "User-00000")

        self.assertEqual(len(DISCORD_ROLE_COLORS), 12)
        self.assertTrue(all(re.fullmatch(r"#[0-9A-F]{6}", c) for c in DISCORD_ROLE_COLORS))
        self.assertEqual(validate_role_color("#38bdf8"), "#38BDF8")
        self.assertEqual(validate_role_color("bad"), "#94A3B8")

    def test_clock_sync_and_three_tier_drift(self) -> None:
        cs = ClockSync()
        server_sec = 1_700_000_100
        date_hdr = format_datetime(datetime.fromtimestamp(server_sec, tz=timezone.utc), usegmt=True)
        local_send = (server_sec - 2) * 1000
        local_recv = local_send + 200
        self.assertTrue(cs.update_from_server_date(local_send, local_recv, date_hdr))
        self.assertFalse(cs.precise)
        self.assertEqual(cs.rtt_ms, 200)
        self.assertEqual(cs.offset_ms, 1900)
        self.assertEqual(cs.server_now_ms(local_recv), server_sec * 1000 + 100)
        self.assertFalse(cs.needs_refresh(local_recv + 60_000))
        self.assertTrue(cs.needs_refresh(local_recv + 5 * 60 * 1000 + 1))

        # Microsecond readTime upgrades clock and prevents HTTP Date regression
        iso_ms = parse_iso_timestamp_ms("2026-12-14T19:05:21.480000Z")
        self.assertIsNotNone(iso_ms)
        micro = ClockSync()
        assert iso_ms is not None
        self.assertTrue(micro.update_from_server_ms(10_000, 10_060, iso_ms, precise=True))
        self.assertTrue(micro.precise)
        saved_offset = micro.offset_ms
        self.assertFalse(micro.update_from_server_date(10_000, 10_100, date_hdr))
        self.assertEqual(micro.offset_ms, saved_offset)

        pb = {"isPlaying": True, "anchorPositionMs": 10_000, "anchorServerMs": 50_000, "playbackRate": 1.0}
        self.assertEqual(compute_target_ms(pb, local_now_ms=52_000, clock_offset_ms=500), 12_500)
        self.assertEqual(compute_target_ms({**pb, "isPlaying": False}, local_now_ms=99_000, clock_offset_ms=500), 10_000)

        self.assertEqual(compute_drift_action(10_000, 9_965)["action"], "none")
        self.assertEqual(compute_drift_action(10_000, 10_040)["rate"], 1.0)
        nudge_fwd = compute_drift_action(10_000, 9_820)
        self.assertEqual((nudge_fwd["action"], nudge_fwd["rate"]), ("nudge", 1.06))
        nudge_bck = compute_drift_action(10_000, 10_054)
        self.assertEqual((nudge_bck["action"], nudge_bck["rate"]), ("nudge", 0.97))
        seek_res = compute_drift_action(20_000, 15_000)
        self.assertEqual((seek_res["action"], seek_res["seekMs"]), ("seek", 20_100))

    def test_role_crud_limits_permissions_and_reactions(self) -> None:
        st = default_jam_state(1000)
        roles = default_roles()
        self.assertEqual((roles[0]["id"], roles[0]["name"], roles[0]["color"]), ("host", "Chủ phòng", "#F59E0B"))
        self.assertEqual((roles[1]["id"], roles[1]["name"], roles[1]["color"]), ("member", "Thành viên", "#94A3B8"))
        self.assertTrue(all(roles[0]["permissions"].values()))
        self.assertEqual(
            roles[1]["permissions"],
            {"canControlPlayback": False, "canAddQueue": True, "canEditQueue": False, "canManageMembers": False},
        )

        dj = create_role_in_state(st, "DJ", "#38bdf8", {"canControlPlayback": True, "canAddQueue": True})
        self.assertEqual(dj["color"], "#38BDF8")
        self.assertTrue(member_has_permission(st, "host_1", "u2", dj["id"], "canControlPlayback"))
        self.assertFalse(member_has_permission(st, "host_1", "u2", dj["id"], "canManageMembers"))

        update_role_in_state(st, dj["id"], name="Super DJ", color="#EC4899", permissions={"canEditQueue": True})
        self.assertTrue(any(r["name"] == "Super DJ" and r["color"] == "#EC4899" and r["permissions"]["canEditQueue"] for r in st["roles"]))

        with self.assertRaises(ValueError):
            delete_role_in_state(st, "host")
        with self.assertRaises(ValueError):
            delete_role_in_state(st, "member")

        while len(st["roles"]) < MAX_ROLES:
            create_role_in_state(st, f"R{len(st['roles'])}", "#22C55E", {})
        with self.assertRaises(ValueError):
            create_role_in_state(st, "Overflow", "#EF4444", {})

        delete_role_in_state(st, dj["id"])
        self.assertTrue(all(r["id"] != dj["id"] for r in st["roles"]))

        rxs: list[dict[str, Any]] = []
        for i in range(18):
            rxs = append_reaction(rxs, ALLOWED_REACTIONS[i % len(ALLOWED_REACTIONS)], f"u{i}", f"User-{i:05d}", "#38BDF8", 1000 + i)
        self.assertEqual(len(rxs), MAX_REACTIONS)
        self.assertEqual(rxs[0]["sentAtMs"], 1006)
        with self.assertRaises(ValueError):
            append_reaction(rxs, "🐸", "u1", "User-00001", "#38BDF8", 2000)

    def test_firestore_schema_exact_keys(self) -> None:
        room_fields = encode_room_fields(
            room_code="ABC234",
            name="Phòng Test",
            host_uid="u_host",
            revision=1,
            created_at_ms=100,
            updated_at_ms=200,
            state=default_jam_state(200),
        )
        self.assertEqual(
            set(room_fields.keys()),
            {"roomCode", "name", "hostUid", "revision", "createdAtMs", "updatedAtMs", "stateJson"},
        )
        decoded_room = decode_room_doc({"fields": room_fields, "updateTime": "t1"})
        self.assertEqual(decoded_room["roomCode"], "ABC234")
        self.assertEqual(
            set(decoded_room["state"].keys()),
            {"playback", "queue", "roles", "reactions", "kickedUids", "memberSessions", "memberAvatars"},
        )

        mem_fields = encode_member_fields(
            uid="u_host",
            display_name="User-00000",
            role_id="host",
            joined_at_ms=100,
            last_seen_ms=200,
            platform="pc",
        )
        self.assertEqual(set(mem_fields.keys()), {"uid", "displayName", "roleId", "joinedAtMs", "lastSeenMs", "platform"})
        self.assertEqual(decode_member_doc({"fields": mem_fields})["platform"], "pc")

    def test_sora_jam_service_multi_user_lifecycle(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            world = _FakeFirebaseWorld()
            host = SoraJamService(tmp_path / "host")
            host._http = world  # type: ignore[assignment]
            guest = SoraJamService(tmp_path / "guest")
            guest._http = world  # type: ignore[assignment]

            created = host.create_room("Chill Room", initial_track=_sample_track("vid11111111", "Song 1", "A1"))
            self.assertTrue(created["inRoom"])
            self.assertEqual(created["me"]["displayName"], "User-00000")
            self.assertTrue(created["me"]["isHost"])
            room_code = created["room"]["roomCode"]
            self.assertTrue(is_valid_room_code(room_code))
            self.assertTrue((tmp_path / "host" / "jam_guest.json").exists())

            # Restart keeps User-00000 identity
            host_restarted = SoraJamService(tmp_path / "host")
            host_restarted._http = world  # type: ignore[assignment]
            self.assertEqual(host_restarted.status()["guestName"], "User-00000")

            # Signed-in Sora Cloud session is reused instead of anonymous signup
            class _FakeCloud:
                def status(self):
                    return {"signedIn": True, "account": {"uid": "cloud_u1", "displayName": "Minh Sora"}}
                def _ensure_valid_token(self):
                    return {"uid": "cloud_u1", "idToken": "cloud_tok", "displayName": "Minh Sora"}

            world.tokens["cloud_tok"] = "cloud_u1"
            signed = SoraJamService(tmp_path / "signed", sora_cloud=_FakeCloud())
            signed._http = world  # type: ignore[assignment]
            s_join = signed.join_room(room_code)
            self.assertEqual(s_join["me"]["displayName"], "Minh Sora")
            self.assertTrue(s_join["status"]["isSignedIn"])

            # Anonymous guest joins -> User-00001
            joined = guest.join_room(room_code)
            self.assertEqual(joined["me"]["displayName"], "User-00001")
            self.assertEqual(joined["me"]["roleId"], "member")

            with self.assertRaises(PermissionError):
                guest.control_playback("pause")

            q_snap = guest.add_queue(_sample_track("vid22222222", "Song 2", "A2"))
            q_item = q_snap["room"]["state"]["queue"][0]
            self.assertEqual(q_item["addedByName"], "User-00001")
            self.assertEqual(q_item["addedByRoleName"], "Thành viên")
            self.assertEqual(q_item["addedByRoleColor"], "#94A3B8")

            # Host creates DJ role, assigns it to Guest
            r_snap = host.create_role("DJ", "#22C55E", {"canControlPlayback": True, "canAddQueue": True, "canEditQueue": True})
            dj_role = next(r for r in r_snap["room"]["state"]["roles"] if r["name"] == "DJ")
            a_snap = host.assign_member_role(joined["me"]["uid"], dj_role["id"])
            self.assertTrue(any(m["uid"] == joined["me"]["uid"] and m["roleName"] == "DJ" for m in a_snap["members"]))

            off_snap = guest.control_playback("set_offset", lyric_offset_ms=5000)
            self.assertEqual(off_snap["room"]["state"]["playback"]["lyricOffsetMs"], 2000)

            nxt_snap = guest.control_playback("next")
            self.assertEqual(nxt_snap["room"]["state"]["playback"]["track"]["id"], "vid22222222")
            self.assertEqual(len(nxt_snap["room"]["state"]["queue"]), 0)

            for i in range(14):
                rx_snap = guest.send_reaction(ALLOWED_REACTIONS[i % len(ALLOWED_REACTIONS)])
            self.assertEqual(len(rx_snap["room"]["state"]["reactions"]), 12)

            del_snap = host.delete_role(dj_role["id"])
            g_mem = next(m for m in del_snap["members"] if m["uid"] == joined["me"]["uid"])
            self.assertEqual(g_mem["roleId"], "member")

            host.kick_member(joined["me"]["uid"])
            kicked_state = guest.get_state()
            self.assertTrue(kicked_state["kicked"])
            self.assertFalse(kicked_state["inRoom"])
            self.assertFalse(guest.status()["inRoom"])

            host.leave_room(delete_room=True)
            self.assertFalse(host.status()["inRoom"])

    def test_mood_flow_scoring_cooldown_skip_and_interleave(self) -> None:
        self.assertEqual(len(MOOD_PRESETS), 6)
        self.assertEqual(len(GENRE_OPTIONS), 9)
        sleep_mood = next(m for m in MOOD_PRESETS if m["id"] == "deep_sleep")
        self.assertEqual((sleep_mood["label"], sleep_mood["autoSleepMinutes"]), ("Ngủ sâu", 30))

        now = int(time.time())
        t_good = _sample_track("good1", "Midnight Rain Ballad", "Artist A")
        t_skip = _sample_track("skip1", "Midnight Rain Skip", "Artist B")
        t_cool = _sample_track("cool1", "Midnight Rain Recent", "Artist C")
        t_calm = _sample_track("calm1", "Rainy Acoustic Song", "Artist D")

        cur_hour = datetime.fromtimestamp(now).hour
        yesterday = now - 86400
        events = [
            {**t_good, "ts": yesterday, "sec": 200, "completed": True},
            {**t_good, "ts": yesterday - 300, "sec": 195, "completed": True},
            {**t_good, "ts": yesterday - 600, "sec": 190, "completed": True},
            {**t_skip, "ts": yesterday, "sec": 12, "completed": False},
            {**t_skip, "ts": yesterday - 120, "sec": 18, "completed": False},
            {**t_cool, "ts": now - 600, "sec": 200, "completed": True},
            {**t_calm, "ts": yesterday - 1000, "sec": 180, "completed": True},
        ]

        plan_low = build_mood_plan(
            mood_id="rainy_chill",
            taste=TasteProfile(selected_genres=["ballad"], explore_ratio=10),
            events=events,
            liked_tracks=[t_good, t_calm, t_skip, t_cool],
            now_ts=now,
            current_hour=cur_hour,
        )
        ranked_ids = [t["id"] for t in plan_low["familiarRanked"]]
        self.assertEqual(ranked_ids[0], "good1")
        self.assertLess(ranked_ids.index("calm1"), ranked_ids.index("skip1"))
        self.assertLess(ranked_ids.index("calm1"), ranked_ids.index("cool1"))

        plan_high = build_mood_plan(
            mood_id="deep_focus",
            taste=TasteProfile(selected_genres=["indie", "lofi"], explore_ratio=65),
            events=events,
            liked_tracks=[t_good, t_calm, t_skip, t_cool, _sample_track("f5", "Focus 5", "E"), _sample_track("f6", "Focus 6", "F")],
            now_ts=now,
            current_hour=cur_hour,
        )
        self.assertGreaterEqual(len(plan_high["discoveryQueries"]), 1)

        familiar = [
            _sample_track(f"fam_{i}", f"Fam {i}", "SameArtist" if i < 6 else f"FamArt{i}")
            for i in range(15)
        ]
        radio = [_sample_track(f"rad_{i}", f"Rad {i}", f"RadArt{i}") for i in range(10)]
        discovery = [_sample_track(f"disc_{i}", f"Disc {i}", f"DiscArt{i}") for i in range(10)]
        out, fam_c, exp_c = interleave_mood_queue(familiar, radio, discovery, explore_ratio=40, target_size=22)
        self.assertEqual(len(out), 22)
        self.assertEqual(len({t["id"] for t in out}), 22)
        self.assertTrue(6 <= exp_c <= 11)
        self.assertEqual(fam_c + exp_c, 22)
        for a, b in zip(out, out[1:]):
            self.assertNotEqual(primary_artist(a["artist"]), primary_artist(b["artist"]))

    def test_mood_flow_service_deep_sleep_timer(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            store = AppState(tmp_path)
            stats = StatsService(tmp_path)
            for i in range(6):
                stats.record(_sample_track(f"loc_{i}", f"Sleep Piano {i}", f"Pianist {i}"), 180, completed=True)

            class _FakeYTM:
                is_authenticated = False
                def get_radio_tracks(self, vid: str, limit: int = 18):
                    return [_sample_track(f"r_{vid}_{i}", f"Radio {i}", f"RArt {i}") for i in range(8)]
                def search(self, q: str, filter_type: str = "songs", limit: int = 15):
                    return [_sample_track(f"s_{i}", f"Search {i}", f"SArt {i}") for i in range(8)]

            svc = MoodFlowService(state_store=store, stats_service=stats, ytm_service=_FakeYTM())
            saved = svc.save_taste(["lofi", "jpop_anime", "invalid_genre"], 55)
            self.assertEqual(saved["tasteGenres"], ["lofi", "jpop_anime"])
            self.assertEqual(saved["tasteExplore"], 55)

            res = svc.start_mood("deep_sleep", target_size=22)
            self.assertTrue(res["ok"])
            self.assertEqual(res["mood"], "deep_sleep")
            self.assertEqual(res["autoSleepMinutes"], 30)
            self.assertTrue(20 <= len(res["tracks"]) <= 22)

    def test_sora_cloud_taste_settings_compat(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            store = AppState(tmp_path)
            stats = StatsService(tmp_path)
            store.update({"tasteGenres": ["indie", "lofi"], "tasteExplore": 60})
            cloud = SoraCloudService(tmp_path, state_store=store, stats_service=stats, ytm_service=None)

            local_set = cloud._build_local_settings(store.get(), updated_at=100)
            self.assertEqual(local_set["tasteGenres"], ["indie", "lofi"])
            self.assertEqual(local_set["tasteExplore"], 60)

            cloud._apply_remote_settings({"theme": "tokyo-night", "eqPreset": "flat", "eqBands": [0] * 10}, True)
            st_after_legacy = store.get()
            self.assertEqual(st_after_legacy["theme"], "tokyo-night")
            self.assertEqual(st_after_legacy["tasteGenres"], ["indie", "lofi"])
            self.assertEqual(st_after_legacy["tasteExplore"], 60)

            cloud._apply_remote_settings(
                {"theme": "obsidian", "taste_genres": ["vpop", "unknown_xyz", "bolero"], "taste_explore": 140},
                True,
            )
            st_after_snake = store.get()
            self.assertEqual(st_after_snake["tasteGenres"], ["vpop", "bolero"])
            self.assertEqual(st_after_snake["tasteExplore"], 100)

    def test_api_jam_and_mood_endpoints(self) -> None:
        import backend.server as srv

        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            world = _FakeFirebaseWorld()
            iso_state = AppState(tmp_path)
            iso_stats = StatsService(tmp_path)
            iso_jam = SoraJamService(tmp_path, sora_cloud=None)
            iso_jam._http = world  # type: ignore[assignment]

            class _FakeYTM:
                is_authenticated = False
                def get_radio_tracks(self, vid: str, limit: int = 18):
                    return [_sample_track(f"api_r_{i}", f"R {i}", f"RA {i}") for i in range(12)]
                def search(self, q: str, filter_type: str = "songs", limit: int = 15):
                    return [_sample_track(f"api_s_{i}", f"S {i}", f"SA {i}") for i in range(12)]

            iso_mood = MoodFlowService(state_store=iso_state, stats_service=iso_stats, ytm_service=_FakeYTM(), sora_cloud=None)

            with (
                patch.object(srv, "state_store", iso_state),
                patch.object(srv, "stats_service", iso_stats),
                patch.object(srv, "sora_jam", iso_jam),
                patch.object(srv, "mood_flow", iso_mood),
            ):
                client = TestClient(srv.app)

                pr = client.get("/api/mood/presets")
                self.assertEqual(pr.status_code, 200)
                self.assertEqual(len(pr.json()["presets"]), 6)
                self.assertEqual(len(pr.json()["genres"]), 9)

                ts_save = client.post("/api/mood/taste", json={"tasteGenres": ["vpop", "indie"], "tasteExplore": 70})
                self.assertEqual(ts_save.status_code, 200)
                self.assertEqual(ts_save.json()["tasteGenres"], ["vpop", "indie"])
                self.assertEqual(ts_save.json()["tasteExplore"], 70)

                ts_get = client.get("/api/mood/taste")
                self.assertEqual(ts_get.status_code, 200)
                self.assertEqual(ts_get.json()["tasteExplore"], 70)

                m_start = client.post("/api/mood/start", json={"mood": "deep_sleep", "targetSize": 20})
                self.assertEqual(m_start.status_code, 200)
                self.assertEqual(m_start.json()["autoSleepMinutes"], 30)
                self.assertEqual(len(m_start.json()["tracks"]), 20)

                self.assertEqual(client.get("/api/jam/status").status_code, 200)
                self.assertFalse(client.get("/api/jam/status").json()["inRoom"])

                c_resp = client.post("/api/jam/create", json={"name": "API Jam", "initialTrack": _sample_track("api11111111", "Init", "Art")})
                self.assertEqual(c_resp.status_code, 200)
                self.assertEqual(c_resp.headers.get("cache-control"), "no-store")
                room_code = c_resp.json()["room"]["roomCode"]
                self.assertEqual(c_resp.json()["me"]["displayName"], "User-00000")

                self.assertTrue(client.get("/api/jam/state").json()["inRoom"])

                pb_resp = client.post("/api/jam/playback", json={"action": "play", "positionMs": 5000})
                self.assertEqual(pb_resp.status_code, 200)
                self.assertTrue(pb_resp.json()["room"]["state"]["playback"]["isPlaying"])

                qa_resp = client.post("/api/jam/queue/add", json={"track": _sample_track("api22222222", "Next", "Art2")})
                self.assertEqual(qa_resp.status_code, 200)
                qid = qa_resp.json()["room"]["state"]["queue"][0]["queueId"]

                qr_resp = client.post("/api/jam/queue/remove", json={"queueId": qid})
                self.assertEqual(qr_resp.status_code, 200)
                self.assertEqual(len(qr_resp.json()["room"]["state"]["queue"]), 0)

                rc_resp = client.post("/api/jam/roles", json={"name": "VIP", "color": "#A855F7", "permissions": {"canControlPlayback": True}})
                self.assertEqual(rc_resp.status_code, 200)
                vip_id = next(r["id"] for r in rc_resp.json()["room"]["state"]["roles"] if r["name"] == "VIP")

                ru_resp = client.put("/api/jam/roles", json={"id": vip_id, "name": "Mod", "color": "#EC4899"})
                self.assertEqual(ru_resp.status_code, 200)
                self.assertTrue(any(r["name"] == "Mod" for r in ru_resp.json()["room"]["state"]["roles"]))

                rd_resp = client.delete(f"/api/jam/roles?id={vip_id}")
                self.assertEqual(rd_resp.status_code, 200)

                rx_resp = client.post("/api/jam/react", json={"emoji": "🔥"})
                self.assertEqual(rx_resp.status_code, 200)
                self.assertEqual(rx_resp.json()["room"]["state"]["reactions"][-1]["emoji"], "🔥")
                self.assertEqual(client.post("/api/jam/react", json={"emoji": "x"}).status_code, 400)

                lv_resp = client.post("/api/jam/leave", json={"deleteRoom": False})
                self.assertEqual(lv_resp.status_code, 200)
                self.assertFalse(lv_resp.json()["inRoom"])

                jn_resp = client.post("/api/jam/join", json={"roomCode": room_code})
                self.assertEqual(jn_resp.status_code, 200)
                self.assertTrue(jn_resp.json()["inRoom"])

                my_uid = jn_resp.json()["me"]["uid"]
                self.assertEqual(client.post("/api/jam/members/kick", json={"uid": my_uid}).status_code, 400)
                self.assertEqual(client.post("/api/jam/members/role", json={"uid": my_uid, "roleId": "member"}).status_code, 400)

                chat_post = client.post("/api/jam/chat", json={"text": "Xin chào API chat!"})
                self.assertEqual(chat_post.status_code, 200)
                self.assertEqual(len(chat_post.json()["messages"]), 1)
                msg_id = chat_post.json()["message"]["id"]
                self.assertEqual(client.get("/api/jam/state").json()["messages"][0]["text"], "Xin chào API chat!")

                vj = client.post("/api/jam/voice/join", json={"sessionId": "vs_api_1", "muted": False, "deafened": False})
                self.assertEqual(vj.status_code, 200)
                self.assertEqual(len(vj.json()["voicePeers"]), 1)

                vs = client.post("/api/jam/voice/state", json={"muted": True, "deafened": False, "speaking": False})
                self.assertEqual(vs.status_code, 200)
                self.assertTrue(vs.json()["muted"])

                vp = client.get("/api/jam/voice/poll")
                self.assertEqual(vp.status_code, 200)
                self.assertTrue(vp.json()["voicePeers"][0]["muted"])

                vl = client.post("/api/jam/voice/leave")
                self.assertEqual(vl.status_code, 200)
                self.assertFalse(vl.json()["inVoice"])
                self.assertEqual(len(client.get("/api/jam/state").json()["voicePeers"]), 0)

                cd = client.post("/api/jam/chat/delete", json={"messageId": msg_id})
                self.assertEqual(cd.status_code, 200)
                self.assertEqual(len(cd.json()["messages"]), 0)

    def test_sora_jam_chat_and_voice_signaling_lifecycle(self) -> None:
        with tempfile.TemporaryDirectory() as td1, tempfile.TemporaryDirectory() as td2:
            world = _FakeFirebaseWorld()
            host = SoraJamService(Path(td1), sora_cloud=None)
            guest = SoraJamService(Path(td2), sora_cloud=None)
            host._http = world  # type: ignore[assignment]
            guest._http = world  # type: ignore[assignment]

            created = host.create_room(
                "Voice & Chat Test",
                display_name="HostA",
                initial_track=_sample_track("vc111111111", "Song V", "Art V"),
            )
            code = created["room"]["roomCode"]
            joined = guest.join_room(code, display_name="GuestB")

            host_uid = created["me"]["uid"]
            guest_uid = joined["me"]["uid"]
            self.assertNotEqual(host_uid, guest_uid)

            # Real-time Chat: host sends, guest sees, guest replies, host deletes own msg
            m1 = host.send_chat("Hello Mobile!")["message"]
            with guest._lock:
                guest._cached_messages_at_ms = 0
            g_msgs = guest.get_state()["messages"]
            self.assertEqual(len(g_msgs), 1)
            self.assertEqual(g_msgs[0]["text"], "Hello Mobile!")

            time.sleep(0.005)
            m2 = guest.send_chat("Chào Host!")["message"]
            with host._lock:
                host._cached_messages_at_ms = 0
            h_msgs = host.get_state()["messages"]
            self.assertEqual([m["text"] for m in h_msgs], ["Hello Mobile!", "Chào Host!"])

            host.delete_chat(m1["id"])
            with guest._lock:
                guest._cached_messages_at_ms = 0
            self.assertEqual([m["id"] for m in guest.get_state()["messages"]], [m2["id"]])

            # Real-time WebRTC Signaling: both join voice, exchange offer & answer, cleanup on leave
            host.join_voice("vs_host_1", muted=False, deafened=False)
            guest.join_voice("vs_guest_1", muted=True, deafened=False)
            self.assertEqual(len(host.poll_voice()["voicePeers"]), 2)

            host.send_voice_signal(guest_uid, "vs_host_1", "offer", "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\n")
            guest_inc = [s for s in guest.poll_voice()["signals"] if s["toUid"] == guest_uid]
            self.assertEqual(len(guest_inc), 1)
            self.assertEqual(guest_inc[0]["kind"], "offer")

            guest.send_voice_signal(host_uid, "vs_host_1", "answer", "v=0\r\no=- 2 2 IN IP4 127.0.0.1\r\n")
            host_inc = [s for s in host.poll_voice()["signals"] if s["toUid"] == host_uid]
            self.assertEqual(len(host_inc), 1)
            self.assertEqual(host_inc[0]["kind"], "answer")

            guest.leave_voice()
            after_leave = host.poll_voice()
            self.assertEqual([p["uid"] for p in after_leave["voicePeers"]], [host_uid])
            host.leave_voice()

    def test_jam_superseded_same_account_kick_and_safe_leave(self) -> None:
        with tempfile.TemporaryDirectory() as td_host, tempfile.TemporaryDirectory() as td_mob, tempfile.TemporaryDirectory() as td_pc:
            world = _FakeFirebaseWorld()
            host = SoraJamService(Path(td_host))
            host._http = world  # type: ignore[assignment]
            created = host.create_room("Same Acc Room", initial_track=_sample_track("sa111111111", "Track 1", "A"))
            code = created["room"]["roomCode"]

            class _SharedCloud:
                def status(self):
                    return {"signedIn": True, "account": {"uid": "shared_u1", "displayName": "Shared User"}}

                def _ensure_valid_token(self):
                    return {"uid": "shared_u1", "idToken": "shared_tok", "displayName": "Shared User"}

            world.tokens["shared_tok"] = "shared_u1"

            # Mobile joins first with shared_u1 (simulated Firestore state + member doc)
            mob = SoraJamService(Path(td_mob), sora_cloud=_SharedCloud())
            mob._http = world  # type: ignore[assignment]
            mob_joined = mob.join_room(code, display_name="Shared User")
            self.assertTrue(mob_joined["inRoom"])
            # Tag mobile's member & state session as mobile
            room_path = f"jam_rooms/{code}"
            mem_path = f"jam_rooms/{code}/members/shared_u1"
            world.docs[mem_path]["fields"]["platform"] = {"stringValue": "mobile"}
            st_mob = decode_room_doc(world.docs[room_path])["state"]
            st_mob["memberSessions"]["shared_u1"]["platform"] = "mobile"
            world.docs[room_path]["fields"] = encode_room_fields(
                room_code=code,
                name="Same Acc Room",
                host_uid=created["room"]["hostUid"],
                revision=2,
                created_at_ms=created["room"]["createdAtMs"],
                updated_at_ms=int(time.time() * 1000),
                state=st_mob,
            )

            # PC joins with the SAME account shared_u1
            pc = SoraJamService(Path(td_pc), sora_cloud=_SharedCloud())
            pc._http = world  # type: ignore[assignment]
            pc_joined = pc.join_room(code, display_name="Shared User")
            self.assertTrue(pc_joined["inRoom"])
            pc_joined_voice = pc.join_voice("vs_pc_active", muted=False, deafened=False)
            self.assertTrue(pc_joined_voice["ok"])
            self.assertTrue(pc.get_state()["inVoice"])

            # Superseded device polling MUST get kicked locally without deleting PC's member or voice doc
            kicked_snap = mob.get_state()
            self.assertFalse(kicked_snap["inRoom"])
            self.assertTrue(kicked_snap["kicked"])
            self.assertEqual(kicked_snap["kickedReason"], "superseded")
            self.assertIn(mem_path, world.docs)
            self.assertIn(f"jam_rooms/{code}/voice_peers/shared_u1", world.docs)

            # Calling leave_room on superseded device must ALSO preserve PC's remote docs
            mob.leave_room(delete_room=False)
            self.assertIn(mem_path, world.docs)
            self.assertIn(f"jam_rooms/{code}/voice_peers/shared_u1", world.docs)

            # PC stays in room and can still mutate queue
            added = pc.add_queue(_sample_track("sa222222222", "Track 2", "B"))
            self.assertEqual(len(added["room"]["state"]["queue"]), 1)

            # Active PC leaving cleans up its own member doc
            pc.leave_room(delete_room=False)
            self.assertNotIn(mem_path, world.docs)

    def test_jam_queue_radio_clear_rbac_and_avatar_eviction(self) -> None:
        from backend import server as srv

        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            world = _FakeFirebaseWorld()
            host = SoraJamService(tmp_path / "host")
            host._http = world  # type: ignore[assignment]
            created = host.create_room("Radio & Clear", initial_track=_sample_track("rd111111111", "Seed Song", "Artist Seed"))
            code = created["room"]["roomCode"]

            guest_state = AppState(tmp_path / "guest_state")
            guest_state.update({
                "tasteGenres": ["vpop", "indie"],
                "tasteExplore": 40,
                "likedIds": ["lk111111111", "lk222222222"],
                "recentTracks": [_sample_track("rc111111111", "Recent Chill", "Sơn Tùng M-TP")],
            })
            guest_stats = StatsService(tmp_path / "guest_stats")
            guest = SoraJamService(tmp_path / "guest", state_store=guest_state)
            guest._http = world  # type: ignore[assignment]
            guest_joined = guest.join_room(code, display_name="Guest Radio")
            guest_uid = guest_joined["me"]["uid"]

            class _FakeYtm:
                is_authenticated = False
                def get_hybrid_radio(self, vid, limit=24):
                    return [
                        _sample_track(f"rad{i:08d}", f"Radio Indie {i}", f"Artist {i % 4}")
                        for i in range(1, 12)
                    ] + [{"id": "local::bad.mp3", "title": "Local Skip", "artist": "Me", "duration": 100}]
                def search(self, q, **kw):
                    return {"tracks": []}

            mood = MoodFlowService(state_store=guest_state, stats_service=guest_stats, ytm_service=_FakeYtm())

            with patch.object(srv, "sora_jam", guest), patch.object(srv, "mood_flow", mood):
                client = TestClient(srv.app)
                # Guest has canAddQueue=True by default -> + Radio adds 8 personalized tracks (excludes local:: and seed)
                r_radio = client.post("/api/jam/queue/radio", json={"count": 8})
                self.assertEqual(r_radio.status_code, 200)
                self.assertEqual(r_radio.json()["addedCount"], 8)
                q_ids = [item["track"]["id"] for item in r_radio.json()["room"]["state"]["queue"]]
                self.assertNotIn("rd111111111", q_ids)
                self.assertNotIn("local::bad.mp3", q_ids)

                # Guest lacks canEditQueue -> /api/jam/queue/clear is denied (403)
                r_clear_denied = client.post("/api/jam/queue/clear")
                self.assertEqual(r_clear_denied.status_code, 403)

            # Host removes canAddQueue from member role -> guest /api/jam/queue/radio is denied (403)
            host.update_role("member", permissions={
                "canControlPlayback": False,
                "canAddQueue": False,
                "canEditQueue": False,
                "canManageMembers": False,
            })
            with patch.object(srv, "sora_jam", guest), patch.object(srv, "mood_flow", mood):
                client = TestClient(srv.app)
                self.assertEqual(client.post("/api/jam/queue/radio", json={"count": 6}).status_code, 403)

            # Grant guest canEditQueue -> /api/jam/queue/clear succeeds and preserves playback
            host.update_role("member", permissions={
                "canControlPlayback": False,
                "canAddQueue": True,
                "canEditQueue": True,
                "canManageMembers": False,
            })
            with patch.object(srv, "sora_jam", guest), patch.object(srv, "mood_flow", mood):
                client = TestClient(srv.app)
                r_clear_ok = client.post("/api/jam/queue/clear")
                self.assertEqual(r_clear_ok.status_code, 200)
                self.assertEqual(r_clear_ok.json()["room"]["state"]["queue"], [])
                self.assertEqual(r_clear_ok.json()["room"]["state"]["playback"]["track"]["id"], "rd111111111")

            # Verify avatar eviction runs before trimming queue when approaching MAX_STATE_JSON_CHARS
            huge_state = default_jam_state(1000)
            huge_state["queue"] = [
                {
                    "queueId": f"q{i}",
                    "track": _sample_track(f"tr{i:09d}", f"Song {i} " + ("x" * 180), "Artist"),
                    "addedByUid": "u_host",
                    "addedByName": "Host",
                    "addedByRoleName": "Chủ phòng",
                    "addedByRoleColor": "#F59E0B",
                    "addedAtMs": 1000 + i,
                }
                for i in range(40)
            ]
            huge_state["memberAvatars"] = {
                f"u{i}": "data:image/jpeg;base64," + ("A" * 12000)
                for i in range(18)
            }
            encoded = encode_room_fields(
                room_code="ABC234",
                name="Evict Test",
                host_uid="u_host",
                revision=1,
                created_at_ms=1000,
                updated_at_ms=2000,
                state=huge_state,
            )
            decoded = decode_room_doc({"fields": encoded})
            self.assertLessEqual(len(encoded["stateJson"]["stringValue"]), 220_000)
            self.assertEqual(len(decoded["state"]["queue"]), 40)
            self.assertLess(len(decoded["state"]["memberAvatars"]), 18)

    def test_sync_barrier_modes_failed_timeout_and_clock_window(self) -> None:
        self.assertEqual(resolve_effective_sync_mode("auto", 2), "strict")
        self.assertEqual(resolve_effective_sync_mode("auto", 6), "strict")
        self.assertEqual(resolve_effective_sync_mode("auto", 7), "quorum")
        self.assertEqual(resolve_effective_sync_mode("auto", 15), "quorum")
        self.assertEqual(resolve_effective_sync_mode("auto", 16), "live")
        self.assertEqual(resolve_effective_sync_mode("live", 2), "live")
        self.assertEqual(resolve_effective_sync_mode("strict", 20), "strict")

        now_ms = 2_000_000
        members2 = [
            {"uid": "u0", "lastSeenMs": now_ms},
            {"uid": "u1", "lastSeenMs": now_ms},
        ]
        pb = {
            "syncPhase": "preparing",
            "trackEpoch": 1,
            "prepareDeadlineMs": now_ms + 7_500,
            "readyMap": {"u0": "r"},
            "syncMode": "auto",
        }
        s1 = evaluate_sync_barrier(pb, members2, now_ms)
        self.assertEqual(s1["effectiveMode"], "strict")
        self.assertEqual(s1["readyCount"], 1)
        self.assertEqual(s1["eligibleCount"], 2)
        self.assertFalse(s1["shouldCommitGo"])

        # Failed member never blocks room (excluded from eligibleCount)
        pb["readyMap"]["u1"] = "f"
        s2 = evaluate_sync_barrier(pb, members2, now_ms)
        self.assertEqual(s2["failedCount"], 1)
        self.assertEqual(s2["eligibleCount"], 1)
        self.assertTrue(s2["shouldCommitGo"])

        # Timeout auto-GO even while still buffering
        pb["readyMap"]["u1"] = "b"
        s3 = evaluate_sync_barrier(pb, members2, now_ms + 7_600)
        self.assertTrue(s3["shouldCommitGo"])

        # Quorum 80% for 10 eligible members = 8 ready
        members10 = [{"uid": f"u{i}", "lastSeenMs": now_ms} for i in range(10)]
        pb["readyMap"] = {f"u{i}": "r" for i in range(7)}
        self.assertFalse(evaluate_sync_barrier(pb, members10, now_ms)["shouldCommitGo"])
        pb["readyMap"]["u7"] = "r"
        sq = evaluate_sync_barrier(pb, members10, now_ms)
        self.assertEqual(sq["effectiveMode"], "quorum")
        self.assertEqual(sq["readyCount"], 8)
        self.assertEqual(sq["eligibleCount"], 10)
        self.assertTrue(sq["shouldCommitGo"])

        # ClockSync min-RTT sliding window rejects noisy spike
        cs = ClockSync()
        self.assertTrue(cs.update_from_server_ms(10_000, 10_040, 11_020, precise=True))  # rtt=40, off=1000
        self.assertEqual(cs.rtt_ms, 40)
        self.assertEqual(cs.offset_ms, 1000)
        self.assertTrue(cs.update_from_server_ms(12_000, 12_400, 13_300, precise=True))  # rtt=400 spike
        self.assertEqual(cs.rtt_ms, 40)
        self.assertEqual(cs.offset_ms, 1000)

        # Legacy playback JSON missing barrier fields decodes cleanly
        legacy_fields = encode_room_fields(
            room_code="XYZ234",
            name="Legacy",
            host_uid="u0",
            revision=1,
            created_at_ms=1000,
            updated_at_ms=1000,
            state={
                "playback": {
                    "track": None,
                    "isPlaying": False,
                    "anchorPositionMs": 0,
                    "anchorServerMs": 0,
                    "playbackRate": 1.0,
                    "lyricOffsetMs": 0,
                }
            },
        )
        decoded = decode_room_doc({"fields": legacy_fields})
        self.assertEqual(decoded["state"]["playback"]["syncPhase"], "idle")
        self.assertEqual(decoded["state"]["playback"]["syncMode"], "auto")
        self.assertEqual(decoded["state"]["playback"]["readyMap"], {})

        # End-to-end 2-client barrier lifecycle
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            world = _FakeFirebaseWorld()
            host = SoraJamService(tmp_path / "host")
            host._http = world  # type: ignore[assignment]
            guest = SoraJamService(tmp_path / "guest")
            guest._http = world  # type: ignore[assignment]

            created = host.create_room("Sync Room")
            code = created["room"]["roomCode"]
            guest.join_room(code)

            prep = host.control_playback("set_track", track=_sample_track("sync1111111", "Barrier Track", "Artist"), is_playing=True)
            pb_prep = prep["room"]["state"]["playback"]
            self.assertEqual(pb_prep["syncPhase"], "preparing")
            self.assertFalse(pb_prep["isPlaying"])
            epoch = pb_prep["trackEpoch"]
            self.assertTrue(str(epoch).startswith("ep_"))
            self.assertEqual(prep["syncSummary"]["activeCount"], 2)

            # Host reports ready -> still waiting for guest
            after_host = host.report_sync_ready(epoch, "r")
            self.assertEqual(after_host["room"]["state"]["playback"]["syncPhase"], "preparing")
            self.assertFalse(after_host["room"]["state"]["playback"]["isPlaying"])

            # Guest reports ready -> auto-commits GO with future anchorServerMs!
            after_guest = guest.report_sync_ready(epoch, "r")
            pb_go = after_guest["room"]["state"]["playback"]
            self.assertEqual(pb_go["syncPhase"], "playing")
            self.assertTrue(pb_go["isPlaying"])
            self.assertEqual(pb_go["anchorPositionMs"], 0)
            self.assertGreater(pb_go["anchorServerMs"], after_guest["serverNowMs"])

            # Switch syncMode to live -> starts directly without preparing phase
            host.set_sync_mode("live")
            live_snap = host.control_playback("set_track", track=_sample_track("live2222222", "Live Track", "Artist"), is_playing=True)
            pb_live = live_snap["room"]["state"]["playback"]
            self.assertEqual(pb_live["syncPhase"], "playing")
            self.assertTrue(pb_live["isPlaying"])
            self.assertGreater(pb_live["anchorServerMs"], live_snap["serverNowMs"])


if __name__ == "__main__":
    unittest.main()
