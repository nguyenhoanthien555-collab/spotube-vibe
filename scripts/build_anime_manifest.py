"""Index all osu! Fanart Contest Anime wallpapers from Google Drive and extract per-artwork adaptive palettes."""
from __future__ import annotations

import colorsys
import concurrent.futures
import json
import re
import time
from io import BytesIO
from pathlib import Path
from typing import Any

import requests
from PIL import Image

ROOT_DIR = Path(__file__).resolve().parent.parent
OUT_FILE = ROOT_DIR / "assets" / "anime_themes.json"
DRIVE_ROOT_ID = "1Nm4zB7QWDt6u4piY9MBQwlfVnTq9eos8"
IMAGE_EXTS = (".png", ".jpg", ".jpeg", ".webp")


def make_session() -> requests.Session:
    s = requests.Session()
    adapter = requests.adapters.HTTPAdapter(pool_connections=32, pool_maxsize=32)
    s.mount("https://", adapter)
    s.mount("http://", adapter)
    s.headers.update({"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36"})
    return s


def parse_drive_entries(html: str) -> list[tuple[str, str]]:
    return re.findall(r'id="entry-([A-Za-z0-9_-]+)"[\s\S]*?flip-entry-title">([^<]+)<', html)


def rgb_to_hex(r: float, g: float, b: float) -> str:
    return "#{:02x}{:02x}{:02x}".format(
        max(0, min(255, int(round(r * 255)))),
        max(0, min(255, int(round(g * 255)))),
        max(0, min(255, int(round(b * 255)))),
    )


def extract_palette_from_bytes(raw: bytes, fallback_idx: int = 0) -> dict[str, Any]:
    img = Image.open(BytesIO(raw)).convert("RGB").resize((48, 27), Image.Resampling.BILINEAR)
    pixels = list(img.getdata())

    # Bucket hues (18 bins of 20 deg) to discover top 2 dominant chromatic colors + overall average hue
    bins: list[list[tuple[float, float, float, float]]] = [[] for _ in range(18)]
    all_r = 0.0
    all_g = 0.0
    all_b = 0.0
    for r8, g8, b8 in pixels:
        r, g, b = r8 / 255.0, g8 / 255.0, b8 / 255.0
        all_r += r
        all_g += g
        all_b += b
        h, s, v = colorsys.rgb_to_hsv(r, g, b)
        if s >= 0.22 and 0.18 <= v <= 0.96:
            idx = int(h * 18) % 18
            # Weight vivid mid-bright pixels higher
            w = (s ** 1.4) * (1.0 - abs(v - 0.65) * 0.4)
            bins[idx].append((h, s, v, w))

    scored_bins = []
    for idx, items in enumerate(bins):
        if items:
            tot_w = sum(x[3] for x in items)
            avg_h = sum(x[0] * x[3] for x in items) / tot_w
            avg_s = sum(x[1] * x[3] for x in items) / tot_w
            avg_v = sum(x[2] * x[3] for x in items) / tot_w
            scored_bins.append((tot_w, idx, avg_h, avg_s, avg_v))
    scored_bins.sort(reverse=True)

    if scored_bins:
        _, idx1, h1, s1, _ = scored_bins[0]
        # Soft luminous accent for dark frosted glass
        ac_s1 = max(0.45, min(0.78, s1 * 0.92))
        ac_v1 = 0.93
        accent = rgb_to_hex(*colorsys.hsv_to_rgb(h1, ac_s1, ac_v1))

        # Second accent: prefer distinct hue bucket (>=2 bins away), else shift hue gently +0.11
        second = next((b for b in scored_bins[1:] if min(abs(b[1] - idx1), 18 - abs(b[1] - idx1)) >= 2), None)
        if second:
            _, _, h2, s2, _ = second
            ac_s2 = max(0.42, min(0.76, s2 * 0.9))
            accent2 = rgb_to_hex(*colorsys.hsv_to_rgb(h2, ac_s2, 0.92))
        else:
            h2 = (h1 + 0.11) % 1.0
            accent2 = rgb_to_hex(*colorsys.hsv_to_rgb(h2, ac_s1 * 0.9, 0.94))

        # Deep soft scrim tint matching artwork's primary atmosphere
        tint_r, tint_g, tint_b = colorsys.hsv_to_rgb(h1, min(0.42, ac_s1 * 0.55), 0.10)
        bg_tint = rgb_to_hex(tint_r, tint_g, tint_b)
        glow_r, glow_g, glow_b = colorsys.hsv_to_rgb(h1, min(0.70, ac_s1), 0.65)
        glow_rgb = f"{int(glow_r * 255)}, {int(glow_g * 255)}, {int(glow_b * 255)}"
    else:
        n = max(1, len(pixels))
        h_fb = ((fallback_idx * 37) % 360) / 360.0
        accent = rgb_to_hex(*colorsys.hsv_to_rgb(h_fb, 0.55, 0.92))
        accent2 = rgb_to_hex(*colorsys.hsv_to_rgb((h_fb + 0.12) % 1.0, 0.52, 0.92))
        bg_tint = rgb_to_hex(*colorsys.hsv_to_rgb(h_fb, 0.30, 0.10))
        glow_r, glow_g, glow_b = colorsys.hsv_to_rgb(h_fb, 0.60, 0.62)
        glow_rgb = f"{int(glow_r * 255)}, {int(glow_g * 255)}, {int(glow_b * 255)}"

    return {
        "accent": accent,
        "accent2": accent2,
        "bgTint": bg_tint,
        "glow": glow_rgb,
    }


def main() -> None:
    t0 = time.perf_counter()
    s = make_session()
    r = s.get(f"https://drive.google.com/embeddedfolderview?id={DRIVE_ROOT_ID}#list", timeout=15)
    r.raise_for_status()
    folders = parse_drive_entries(r.text)
    print(f"Discovered {len(folders)} contest folders")

    collections: list[dict[str, Any]] = []
    raw_items: list[dict[str, Any]] = []

    def fetch_folder(f_idx_tuple: tuple[int, tuple[str, str]]):
        idx, (sub_id, sub_name) = f_idx_tuple
        try:
            resp = s.get(f"https://drive.google.com/embeddedfolderview?id={sub_id}#list", timeout=15)
            resp.raise_for_status()
            entries = parse_drive_entries(resp.text)
            imgs = [(eid, ename) for eid, ename in entries if ename.lower().endswith(IMAGE_EXTS)]
            return idx, sub_id, sub_name.strip(), imgs
        except Exception as exc:
            print(f"WARN folder {sub_name}: {exc}")
            return idx, sub_id, sub_name.strip(), []

    with concurrent.futures.ThreadPoolExecutor(max_workers=12) as pool:
        results = list(pool.map(fetch_folder, enumerate(folders)))

    results.sort(key=lambda x: x[0])
    # Show newest contests first in UI (reverse chronological: 2026 -> 2014)
    results.reverse()

    for _, sub_id, sub_name, imgs in results:
        if not imgs:
            continue
        collections.append({"id": sub_id, "name": sub_name, "count": len(imgs)})
        for eid, ename in imgs:
            stem = Path(ename).stem
            raw_items.append({"id": eid, "name": stem, "file": ename, "colId": sub_id, "colName": sub_name})

    print(f"Collected {len(raw_items)} anime artworks across {len(collections)} folders in {time.perf_counter()-t0:.2f}s")

    # Extract adaptive color palettes in parallel using lightweight w240 thumbnails
    def enrich_palette(idx_item: tuple[int, dict[str, Any]]) -> dict[str, Any]:
        idx, item = idx_item
        fid = item["id"]
        pal = None
        for attempt in range(2):
            try:
                resp = s.get(f"https://drive.google.com/thumbnail?id={fid}&sz=w240", timeout=8)
                if resp.status_code == 200 and resp.content:
                    pal = extract_palette_from_bytes(resp.content, idx)
                    break
            except Exception:
                pass
        if pal is None:
            h_fb = ((idx * 41) % 360) / 360.0
            pal = {
                "accent": rgb_to_hex(*colorsys.hsv_to_rgb(h_fb, 0.58, 0.92)),
                "accent2": rgb_to_hex(*colorsys.hsv_to_rgb((h_fb + 0.1) % 1.0, 0.55, 0.94)),
                "bgTint": rgb_to_hex(*colorsys.hsv_to_rgb(h_fb, 0.30, 0.10)),
                "glow": "96, 165, 250",
            }
        return {**item, **pal}

    t1 = time.perf_counter()
    enriched: list[dict[str, Any]] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=20) as pool:
        for res in pool.map(enrich_palette, enumerate(raw_items)):
            enriched.append(res)

    print(f"Extracted adaptive palettes for {len(enriched)} artworks in {time.perf_counter()-t1:.2f}s")

    OUT_FILE.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "sourceFolder": DRIVE_ROOT_ID,
        "generatedAt": int(time.time()),
        "total": len(enriched),
        "collections": collections,
        "items": enriched,
    }
    OUT_FILE.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    size_kb = OUT_FILE.stat().st_size / 1024.0
    print(f"WROTE {OUT_FILE} ({size_kb:.1f} KB, {len(enriched)} items)")


if __name__ == "__main__":
    main()
