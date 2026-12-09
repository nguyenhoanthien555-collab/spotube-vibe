"""Bilingual lyrics translation & transliteration (Romaji / Pinyin / Hangul / Vietnamese / English).
Zero external pip dependencies: Google GTX -> MyMemory fallback + built-in offline Kana & Hangul romanizers.
"""
from __future__ import annotations

import concurrent.futures
import html
import re
from typing import Any

import requests

# --- Offline Japanese Hiragana & Katakana -> Hepburn Romaji ---
_KANA_DIGRAPHS = {
    "きゃ": "kya", "きゅ": "kyu", "きょ": "kyo",
    "しゃ": "sha", "しゅ": "shu", "しょ": "sho",
    "ちゃ": "cha", "ちゅ": "chu", "ちょ": "cho",
    "にゃ": "nya", "にゅ": "nyu", "にょ": "nyo",
    "ひゃ": "hya", "ひゅ": "hyu", "ひょ": "hyo",
    "みゃ": "mya", "みゅ": "myu", "みょ": "myo",
    "りゃ": "rya", "りゅ": "ryu", "りょ": "ryo",
    "ぎゃ": "gya", "ぎゅ": "gyu", "ぎょ": "gyo",
    "じゃ": "ja", "じゅ": "ju", "じょ": "jo",
    "びゃ": "bya", "びゅ": "byu", "びょ": "byo",
    "ぴゃ": "pya", "ぴゅ": "pyu", "ぴょ": "pyo",
    "ふぁ": "fa", "ふぃ": "fi", "ふぇ": "fe", "ふぉ": "fo",
    "てぃ": "ti", "でぃ": "di", "ちぇ": "che", "しぇ": "she", "じぇ": "je",
    "うぃ": "wi", "うぇ": "we", "うぉ": "wo", "ゔぁ": "va", "ゔぃ": "vi", "ゔぇ": "ve", "ゔぉ": "vo",
}

_KANA_MONO = {
    "あ": "a", "い": "i", "う": "u", "え": "e", "お": "o",
    "か": "ka", "き": "ki", "く": "ku", "け": "ke", "こ": "ko",
    "さ": "sa", "し": "shi", "す": "su", "せ": "se", "そ": "so",
    "た": "ta", "ち": "chi", "つ": "tsu", "て": "te", "と": "to",
    "な": "na", "に": "ni", "ぬ": "nu", "ね": "ne", "の": "no",
    "は": "ha", "ひ": "hi", "ふ": "fu", "へ": "he", "ほ": "ho",
    "ま": "ma", "み": "mi", "む": "mu", "め": "me", "も": "mo",
    "や": "ya", "ゆ": "yu", "よ": "yo",
    "ら": "ra", "り": "ri", "る": "ru", "れ": "re", "ろ": "ro",
    "わ": "wa", "ゐ": "wi", "ゑ": "we", "を": "wo", "ん": "n",
    "が": "ga", "ぎ": "gi", "ぐ": "gu", "げ": "ge", "ご": "go",
    "ざ": "za", "じ": "ji", "ず": "zu", "ぜ": "ze", "ぞ": "zo",
    "だ": "da", "ぢ": "ji", "づ": "zu", "で": "de", "ど": "do",
    "ば": "ba", "び": "bi", "ぶ": "bu", "べ": "be", "ぼ": "bo",
    "ぱ": "pa", "ぴ": "pi", "ぷ": "pu", "ぺ": "pe", "ぽ": "po",
    "ぁ": "a", "ぃ": "i", "ぅ": "u", "ぇ": "e", "ぉ": "o",
    "ゃ": "ya", "ゅ": "yu", "ょ": "yo", "ゔ": "vu",
}

# --- Offline Korean Hangul -> Revised Romanization ---
_HG_L = ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"]
_HG_V = ["a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu", "ui", "i"]
_HG_T = ["", "k", "k", "k", "n", "n", "n", "t", "l", "l", "l", "l", "l", "l", "l", "l", "m", "p", "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t"]


def _kata_to_hira(ch: str) -> str:
    code = ord(ch)
    if 0x30A1 <= code <= 0x30F6:
        return chr(code - 0x60)
    return ch


def romanize_offline(text: str) -> str:
    """Offline Hepburn Romaji (for Kana) + Revised Romanization (for Hangul)."""
    if not text:
        return ""
    norm = "".join(_kata_to_hira(c) for c in text)
    out: list[str] = []
    i = 0
    n = len(norm)
    while i < n:
        ch = norm[i]
        code = ord(ch)
        # Korean Hangul syllable block (AC00..D7A3)
        if 0xAC00 <= code <= 0xD7A3:
            s_idx = code - 0xAC00
            l_i = s_idx // 588
            v_i = (s_idx % 588) // 28
            t_i = s_idx % 28
            syll = _HG_L[l_i] + _HG_V[v_i] + _HG_T[t_i]
            if out and out[-1].isalpha() and not out[-1].endswith(" "):
                out.append("-")
            out.append(syll)
            i += 1
            continue
        # Japanese sokuon (small tsu)
        if ch == "っ" and i + 1 < n:
            nxt_pair = norm[i + 1 : i + 3]
            nxt_rom = _KANA_DIGRAPHS.get(nxt_pair) or _KANA_MONO.get(norm[i + 1], "")
            if nxt_rom and nxt_rom[0].isalpha():
                out.append("t" if nxt_rom.startswith("ch") else nxt_rom[0])
            i += 1
            continue
        # Katakana prolonged sound mark
        if ch == "ー":
            if out and out[-1] and out[-1][-1] in "aeiou":
                out.append(out[-1][-1])
            i += 1
            continue
        # Digraph kana
        if i + 1 < n and norm[i : i + 2] in _KANA_DIGRAPHS:
            out.append(_KANA_DIGRAPHS[norm[i : i + 2]])
            i += 2
            continue
        if ch in _KANA_MONO:
            out.append(_KANA_MONO[ch])
            i += 1
            continue
        out.append(ch)
        i += 1
    res = "".join(out)
    res = re.sub(r"\s{2,}", " ", res).strip()
    return res


def detect_source_lang(lines: list[str]) -> str:
    sample = " ".join(lines[:30])
    if re.search(r"[\u3040-\u30ff]", sample):
        return "ja"
    if re.search(r"[\uac00-\ud7af]", sample):
        return "ko"
    if re.search(r"[\u4e00-\u9fff]", sample):
        return "zh-CN"
    if re.search(r"[ăâđêôơưàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵ]", sample, re.I):
        return "vi"
    if re.search(r"[\u0400-\u04ff]", sample):
        return "ru"
    return "en"


def _gtx_translate_batch(http: requests.Session, lines: list[str], target_lang: str, roman_only: bool) -> list[str] | None:
    """Try Google Translate GTX in chunks (returns aligned list on 200, None on 429/error)."""
    out = [""] * len(lines)
    chunks: list[list[int]] = []
    cur: list[int] = []
    cur_len = 0
    for idx, ln in enumerate(lines):
        t = (ln or "").strip()
        if not t or t == "♪":
            continue
        if cur and (cur_len + len(t) > 1400 or len(cur) >= 30):
            chunks.append(cur)
            cur = []
            cur_len = 0
        cur.append(idx)
        cur_len += len(t) + 1
    if cur:
        chunks.append(cur)

    hdrs = {"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36"}
    for idxs in chunks:
        joined = "\n".join(lines[i].strip() for i in idxs)
        params: list[tuple[str, str]] = [
            ("client", "gtx"),
            ("sl", "auto"),
            ("tl", target_lang),
            ("dt", "rm" if roman_only else "t"),
            ("q", joined),
        ]
        if not roman_only:
            params.append(("dt", "rm"))
        r = http.get("https://translate.googleapis.com/translate_a/single", params=params, headers=hdrs, timeout=(3.0, 6.0))
        if r.status_code != 200:
            return None
        data = r.json()
        if not isinstance(data, list) or not data or not isinstance(data[0], list):
            return None
        if roman_only:
            # Source transliteration is usually in the last tuple element index 3
            rm_parts = [str(seg[3]) for seg in data[0] if isinstance(seg, list) and len(seg) > 3 and seg[3]]
            if not rm_parts:
                return None
            rm_lines = "".join(rm_parts).splitlines()
            if len(rm_lines) == len(idxs):
                for j, idx in enumerate(idxs):
                    out[idx] = rm_lines[j].strip()
            else:
                return None
        else:
            tr_text = "".join(str(seg[0]) for seg in data[0] if isinstance(seg, list) and seg and seg[0])
            tr_lines = tr_text.splitlines()
            if len(tr_lines) == len(idxs):
                for j, idx in enumerate(idxs):
                    out[idx] = tr_lines[j].strip()
            else:
                # Best-effort map
                for j, idx in enumerate(idxs):
                    if j < len(tr_lines):
                        out[idx] = tr_lines[j].strip()
    return out


def _mymemory_translate_batch(http: requests.Session, lines: list[str], src_lang: str, target_lang: str) -> list[str]:
    """Reliable parallel translation fallback via MyMemory API (with deduplication)."""
    out = [""] * len(lines)
    if src_lang == target_lang:
        return list(lines)

    unique_map: dict[str, list[int]] = {}
    for idx, raw in enumerate(lines):
        t = (raw or "").strip()
        if not t or t == "♪":
            continue
        unique_map.setdefault(t, []).append(idx)

    unique_texts = list(unique_map.keys())
    pair = f"{src_lang}|{target_lang}"
    hdrs = {"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"}

    # Pack 2-3 short lines per request separated by " / " only when tiny, or individual parallel calls for exact fidelity
    def _tr_one(text: str) -> tuple[str, str]:
        try:
            r = http.get(
                "https://api.mymemory.translated.net/get",
                params={"q": text[:480], "langpair": pair},
                headers=hdrs,
                timeout=(3.5, 7.0),
            )
            if r.status_code == 200:
                j = r.json()
                best_tr = ""
                best_rank = -1.0
                for m in (j.get("matches") or []):
                    cand = html.unescape(str(m.get("translation") or "")).strip()
                    if not cand or "MYMEMORY WARNING" in cand.upper():
                        continue
                    creator = str(m.get("created-by") or "")
                    match_sc = float(m.get("match") or 0.0)
                    qual = float(m.get("quality") or 0.0) / 100.0
                    # Strongly prefer MateCat / MT! neural translations over noisy Public Web entries
                    bonus = 0.35 if creator in ("MT!", "MateCat") else (-0.25 if creator == "Public Web" else 0.0)
                    rank = match_sc + qual * 0.25 + bonus
                    if rank > best_rank:
                        best_rank = rank
                        best_tr = cand
                if not best_tr:
                    tr = html.unescape(str((j.get("responseData") or {}).get("translatedText") or "")).strip()
                    if tr and "MYMEMORY WARNING" not in tr.upper():
                        best_tr = tr
                if best_tr:
                    return text, best_tr
        except Exception:
            pass
        return text, ""

    # Cap at 75 unique lines across 12 keep-alive workers for ~1.2-1.8s full-song translation
    with concurrent.futures.ThreadPoolExecutor(max_workers=12) as pool:
        for orig, tr in pool.map(_tr_one, unique_texts[:75]):
            if tr:
                for idx in unique_map[orig]:
                    out[idx] = tr
    return out


def translate_or_romanize_lines(
    http: requests.Session,
    lines: list[str],
    mode: str = "vi",
) -> dict[str, Any]:
    """Translate or romanize a list of lyric lines. mode: 'vi' | 'en' | 'roman'."""
    if not lines:
        return {"items": [], "mode": mode, "provider": "empty"}
    src_lang = detect_source_lang(lines)

    if mode == "roman":
        # 1. Try Google GTX dt=rm (handles Kanji + Pinyin + Hangul)
        try:
            gtx = _gtx_translate_batch(http, lines, "en", roman_only=True)
            if gtx and any(gtx):
                return {"items": gtx, "mode": mode, "srcLang": src_lang, "provider": "GTX Romaji/Pinyin"}
        except Exception:
            pass
        # 2. Pure-Python offline Kana/Hangul romanizer
        items = [romanize_offline(ln) if (ln or "").strip() and ln.strip() != "♪" else "" for ln in lines]
        return {"items": items, "mode": mode, "srcLang": src_lang, "provider": "Offline Romanizer"}

    target_lang = "en" if mode == "en" else "vi"
    if src_lang == target_lang:
        return {"items": ["" for _ in lines], "mode": mode, "srcLang": src_lang, "provider": "same_lang"}

    try:
        gtx = _gtx_translate_batch(http, lines, target_lang, roman_only=False)
        if gtx and any(gtx):
            return {"items": gtx, "mode": mode, "srcLang": src_lang, "provider": "Google Translate"}
    except Exception:
        pass

    mm = _mymemory_translate_batch(http, lines, src_lang, target_lang)
    return {"items": mm, "mode": mode, "srcLang": src_lang, "provider": "MyMemory"}
