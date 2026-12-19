"""Standalone native Windows Desktop launcher for Sora."""
from __future__ import annotations

import ctypes
import os
import socket
import subprocess
import sys
import threading
import time
import traceback
from pathlib import Path

ROOT_DIR = Path(__file__).resolve().parent
_LOG_DIR = ROOT_DIR / "data"
_LOG_DIR.mkdir(parents=True, exist_ok=True)
_LOG_PATH = _LOG_DIR / "sora.log"


def _log(msg: str) -> None:
    try:
        with open(_LOG_PATH, "a", encoding="utf-8") as f:
            f.write(f"[{time.strftime('%H:%M:%S')}] {msg}\n")
    except Exception:
        pass


def _trim_log_if_large(max_bytes: int = 5 * 1024 * 1024, keep_bytes: int = 256 * 1024) -> None:
    try:
        if _LOG_PATH.exists() and _LOG_PATH.stat().st_size > max_bytes:
            with open(_LOG_PATH, "rb") as f:
                f.seek(-keep_bytes, os.SEEK_END)
                tail = f.read()
            nl = tail.find(b"\n")
            if nl != -1:
                tail = tail[nl + 1:]
            tmp = _LOG_PATH.with_suffix(".log.tmp")
            tmp.write_bytes(tail)
            tmp.replace(_LOG_PATH)
    except Exception:
        pass


_trim_log_if_large()

# Guarantee stdio is never None under pythonw.exe BEFORE importing any third-party libraries
if sys.stdout is None:
    sys.stdout = open(_LOG_PATH, "a", encoding="utf-8")
if sys.stderr is None:
    sys.stderr = open(_LOG_PATH, "a", encoding="utf-8")

_log("BOOT: main.py started")
# User env has WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222 which collides
# with other WebView2 apps already holding port 9222 -> WebView2 silently fails to create the window.
os.environ.pop("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", None)

def _resolve_site_packages() -> Path | None:
    for base in (ROOT_DIR,):
        for sub in ("runtime", ".venv"):
            cand = base / sub / "Lib" / "site-packages"
            if cand.exists():
                return cand
    # Support running directly inside a git/Orca worktree by falling back to main repo's runtime/.venv
    git_file = ROOT_DIR / ".git"
    if git_file.is_file():
        try:
            txt = git_file.read_text(encoding="utf-8", errors="ignore").strip()
            if txt.lower().startswith("gitdir:"):
                gitdir = Path(txt.split(":", 1)[1].strip())
                if not gitdir.is_absolute():
                    gitdir = (ROOT_DIR / gitdir).resolve()
                # gitdir is <main_repo>/.git/worktrees/<name> -> parent.parent.parent is <main_repo>
                for ancestor in gitdir.parents:
                    if ancestor.name == ".git":
                        main_repo = ancestor.parent
                        for sub in ("runtime", ".venv"):
                            cand = main_repo / sub / "Lib" / "site-packages"
                            if cand.exists():
                                return cand
                        break
        except Exception:
            pass
    return None


_SITE_DIR = _resolve_site_packages()
if _SITE_DIR is not None and str(_SITE_DIR) not in sys.path:
    sys.path.insert(0, str(_SITE_DIR))
sys.path.insert(0, str(ROOT_DIR))

try:
    import uvicorn  # noqa: E402
    import webview  # noqa: E402
    from backend.mobile_bridge import MobileBridge  # noqa: E402
    from backend.server import DOWNLOADS_DIR, app as fastapi_app, discord_rpc, state_store, ytm_service  # noqa: E402
    from backend.spotube_sync import clear_ytmusic_cookies, save_ytmusic_cookies  # noqa: E402
    from backend.tray_service import TrayService  # noqa: E402
    _log("BOOT: imports complete")
except Exception:
    _log("BOOT IMPORT CRASH:\n" + traceback.format_exc())
    raise


def find_free_port(preferred: int = 14820) -> int:
    for port in (preferred, preferred + 1, preferred + 2, 0):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            try:
                s.bind(("127.0.0.1", port))
                return s.getsockname()[1]
            except OSError:
                continue
    return 14825


def _is_native_sora_host() -> bool:
    """Return True when hosted directly inside native Sora.exe (not python.exe/pythonw.exe)."""
    if sys.platform != "win32":
        return False
    try:
        buf = ctypes.create_unicode_buffer(512)
        n = ctypes.windll.kernel32.GetModuleFileNameW(None, buf, 512)
        if n > 0:
            return Path(buf.value).name.lower() == "sora.exe"
    except Exception:
        pass
    return False


def _bind_taskbar_app_properties(hwnd: int, ico_path: Path) -> None:
    """Bind Windows 11 Taskbar AppUserModelID, Icon, DisplayName & RelaunchCommand when hosted via pythonw.exe."""
    try:
        from ctypes import HRESULT, POINTER, Structure, byref, c_uint32, c_ulong, c_ushort, c_void_p, c_wchar_p, cast

        class GUID(Structure):
            _fields_ = [("Data1", c_ulong), ("Data2", c_ushort), ("Data3", c_ushort), ("Data4", ctypes.c_ubyte * 8)]

        class PROPERTYKEY(Structure):
            _fields_ = [("fmtid", GUID), ("pid", c_uint32)]

        class PROPVARIANT(Structure):
            _fields_ = [("vt", c_ushort), ("r1", c_ushort), ("r2", c_ushort), ("r3", c_ushort), ("val", c_wchar_p), ("pad", c_void_p)]

        IID_IPropertyStore = GUID(0x886D8EEB, 0x8CF2, 0x4446, (ctypes.c_ubyte * 8)(0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99))
        FMTID_AppUserModel = GUID(0x9F4C2855, 0x9F79, 0x4B39, (ctypes.c_ubyte * 8)(0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3))

        shell32 = ctypes.windll.shell32
        shell32.SHGetPropertyStoreForWindow.argtypes = [c_void_p, POINTER(GUID), POINTER(c_void_p)]
        shell32.SHGetPropertyStoreForWindow.restype = HRESULT

        store_ptr = c_void_p()
        hr = shell32.SHGetPropertyStoreForWindow(hwnd, byref(IID_IPropertyStore), byref(store_ptr))
        if hr != 0 or not store_ptr.value:
            _log(f"TASKBAR: SHGetPropertyStoreForWindow failed hr={hr}")
            return

        # IPropertyStore vtable: 0=QI, 1=AddRef, 2=Release, 3=GetCount, 4=GetAt, 5=GetValue, 6=SetValue, 7=Commit
        vtbl = cast(cast(store_ptr, POINTER(c_void_p)).contents, POINTER(c_void_p))
        SetValue = ctypes.WINFUNCTYPE(HRESULT, c_void_p, POINTER(PROPERTYKEY), POINTER(PROPVARIANT))(vtbl[6])
        Commit = ctypes.WINFUNCTYPE(HRESULT, c_void_p)(vtbl[7])
        Release = ctypes.WINFUNCTYPE(c_ulong, c_void_p)(vtbl[2])

        exe_path = ROOT_DIR / "Sora.exe"
        if not exe_path.exists():
            exe_path = ROOT_DIR / "Spotube.exe"
        relaunch_cmd = str(exe_path) if exe_path.exists() else f'"{sys.executable}" "{ROOT_DIR / "main.py"}"'
        relaunch_icon = f"{exe_path},0" if exe_path.exists() else f"{ico_path},0"

        VT_LPWSTR = 31
        props = [
            (5, "Sora.Desktop.App.1"),         # PKEY_AppUserModel_ID
            (2, relaunch_cmd),                 # PKEY_AppUserModel_RelaunchCommand
            (3, relaunch_icon),                # PKEY_AppUserModel_RelaunchIconResource
            (4, "Sora"),                       # PKEY_AppUserModel_RelaunchDisplayNameResource
        ]
        for pid, text in props:
            pk = PROPERTYKEY(FMTID_AppUserModel, pid)
            pv = PROPVARIANT(VT_LPWSTR, 0, 0, 0, text, None)
            SetValue(store_ptr, byref(pk), byref(pv))
        Commit(store_ptr)
        Release(store_ptr)
        _log(f"TASKBAR: Bound AUMID + RelaunchCommand={relaunch_cmd}")
    except Exception as exc:
        _log(f"TASKBAR BIND ERROR: {exc}")


def _find_own_window(window_title: str) -> int:
    """Find top-level HWND belonging to THIS process only (never Explorer folder named Spotube)."""
    user32 = ctypes.windll.user32
    my_pid = os.getpid()
    found = 0

    @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
    def _cb(hwnd, _lparam):
        nonlocal found
        pid = ctypes.c_ulong(0)
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value != my_pid:
            return 1
        n = user32.GetWindowTextLengthW(hwnd)
        if n <= 0:
            return 1
        buf = ctypes.create_unicode_buffer(n + 1)
        user32.GetWindowTextW(hwnd, buf, n + 1)
        if buf.value == window_title:
            found = int(hwnd)
            return 0
        return 1

    user32.EnumWindows(_cb, 0)
    return found


def style_windows_native_chrome(window_title: str, ico_path: Path) -> None:
    """Attach Sora's icon (Taskbar + Alt-Tab + Titlebar) and dark Windows 11 titlebar."""
    if sys.platform != "win32":
        return
    try:
        user32 = ctypes.windll.user32
        dwmapi = ctypes.windll.dwmapi
        WM_SETICON = 0x0080
        IMAGE_ICON = 1
        LR_LOADFROMFILE = 0x0010
        LR_DEFAULTSIZE = 0x0040
        GCLP_HICON = -14
        GCLP_HICONSM = -34
        hicon_big = (
            user32.LoadImageW(None, str(ico_path), IMAGE_ICON, 256, 256, LR_LOADFROMFILE)
            or user32.LoadImageW(None, str(ico_path), IMAGE_ICON, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE)
        ) if ico_path.exists() else 0
        hicon_small = user32.LoadImageW(None, str(ico_path), IMAGE_ICON, 16, 16, LR_LOADFROMFILE) if ico_path.exists() else 0

        # Ensure proper pointer-width argtypes on 64-bit Windows
        user32.SendMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_void_p]
        set_class_long = getattr(user32, "SetClassLongPtrW", user32.SetClassLongW)
        set_class_long.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]
        set_class_long.restype = ctypes.c_void_p

        for _ in range(80):
            hwnd = _find_own_window(window_title)
            if hwnd:
                # Native Sora.exe already has its own exe identity, icon & FileDescription;
                # overriding AUMID there would split pinned Sora.lnk shortcuts into a 2nd Taskbar icon.
                if not _is_native_sora_host():
                    _bind_taskbar_app_properties(hwnd, ico_path)
                if hicon_big:
                    set_class_long(hwnd, GCLP_HICON, hicon_big)
                    user32.SendMessageW(hwnd, WM_SETICON, 1, hicon_big)
                if hicon_small:
                    set_class_long(hwnd, GCLP_HICONSM, hicon_small)
                    user32.SendMessageW(hwnd, WM_SETICON, 0, hicon_small)
                # Windows 10/11 immersive dark mode titlebar
                dark = ctypes.c_int(1)
                dwmapi.DwmSetWindowAttribute(hwnd, 20, ctypes.byref(dark), ctypes.sizeof(dark))
                # Windows 11 caption color = #070709 (COLORREF is 0x00BBGGRR)
                caption_bgr = ctypes.c_int(0x00090707)
                dwmapi.DwmSetWindowAttribute(hwnd, 35, ctypes.byref(caption_bgr), ctypes.sizeof(caption_bgr))
                # Subtle dark text color
                text_bgr = ctypes.c_int(0x00F5F5F7)
                dwmapi.DwmSetWindowAttribute(hwnd, 36, ctypes.byref(text_bgr), ctypes.sizeof(text_bgr))
                break
            time.sleep(0.08)
    except Exception:
        pass


class DesktopBridge:
    """Native desktop window controls exposed directly to the UI (no browser needed)."""

    def __init__(self) -> None:
        self._window: webview.Window | None = None
        self._tray: TrayService | None = None
        self._maximized = False
        self._mini_mode = False
        self._saved_geom: tuple[int, int, int, int] | None = None
        self._force_quit = False
        self._mobile_bridge = MobileBridge(fastapi_app)

    def bind(self, window: webview.Window, tray: TrayService | None = None) -> None:
        self._window = window
        self._tray = tray

    def mobile_playback_status(self) -> dict:
        return self._mobile_bridge.status()

    def start_mobile_playback(self, playlist_editing: bool = False, rating_editing: bool = False) -> dict:
        try:
            self._mobile_bridge.start(
                playlist_editing=playlist_editing is True, rating_editing=rating_editing is True,
            )
            return self._mobile_bridge.status()
        except OSError:
            return {"error": "Không mở được kết nối mạng nội bộ. Kiểm tra Wi-Fi trên máy tính."}

    def stop_mobile_playback(self) -> None:
        self._mobile_bridge.stop()

    def minimize(self) -> None:
        if self._window:
            self._window.minimize()

    def toggle_maximize(self) -> bool:
        if not self._window:
            return False
        if self._maximized:
            self._window.restore()
            self._maximized = False
        else:
            self._window.maximize()
            self._maximized = True
        return self._maximized

    def toggle_fullscreen(self) -> None:
        if self._window:
            self._window.toggle_fullscreen()

    def close(self) -> None:
        if self._window:
            self._window.destroy()

    def quit_app(self) -> None:
        self._force_quit = True
        self._mobile_bridge.stop()
        try:
            discord_rpc.shutdown()
        except Exception:
            pass
        try:
            if self._tray:
                self._tray.stop()
        except Exception:
            pass
        if self._window:
            try:
                self._window.destroy()
            except Exception:
                pass

    def hide_to_tray(self) -> dict:
        if not self._window:
            return {"ok": False}
        try:
            self._window.hide()
            return {"ok": True}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def restore_from_tray(self) -> dict:
        if not self._window:
            return {"ok": False}
        try:
            self._window.show()
            try:
                self._window.restore()
            except Exception:
                pass
            if sys.platform == "win32":
                hwnd = _find_own_window("Sora")
                if hwnd:
                    ctypes.windll.user32.ShowWindow(hwnd, 9)  # SW_RESTORE
                    ctypes.windll.user32.SetForegroundWindow(hwnd)
            return {"ok": True}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def update_tray_track(self, title: str = "", artist: str = "", playing: bool = False) -> None:
        if self._tray:
            self._tray.update_state(title=title, artist=artist, playing=playing, mini=self._mini_mode)

    def start_window_drag(self) -> None:
        """Initiate native OS window drag for frameless Mini-Player."""
        if sys.platform != "win32" or not self._window:
            return
        try:
            import webview.platforms.winforms as wf

            form = wf.BrowserView.instances.get(self._window.uid)
            if form is None:
                return

            def _drag():
                try:
                    hwnd = int(form.Handle.ToInt64())
                    user32 = ctypes.windll.user32
                    user32.ReleaseCapture()
                    user32.SendMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_void_p]
                    user32.SendMessageW(hwnd, 0x00A1, 2, 0)  # WM_NCLBUTTONDOWN, HTCAPTION
                except Exception:
                    pass
                return wf.Type

            form.BeginInvoke(wf.Func[wf.Type](_drag))
        except Exception:
            pass

    def set_mini_player(self, enabled: bool) -> dict:
        """Toggle compact Frameless Always-on-Top Mini-Player mode (no Windows titlebar/min/max/close)."""
        if not self._window:
            return {"ok": False, "mini": False}
        target = bool(enabled)
        if target == self._mini_mode:
            return {"ok": True, "mini": self._mini_mode}

        try:
            if target:
                try:
                    self._saved_geom = (
                        int(self._window.x),
                        int(self._window.y),
                        max(960, int(self._window.width)),
                        max(620, int(self._window.height)),
                    )
                except Exception:
                    self._saved_geom = (120, 80, 1340, 840)

                mini_w, mini_h = 460, 156
                self._apply_winforms_geom(
                    mini_w, mini_h, min_w=340, min_h=120, on_top=True, frameless=True, dock_bottom_right=True
                )
                self._mini_mode = True
            else:
                x, y, w, h = self._saved_geom or (120, 80, 1340, 840)
                self._apply_winforms_geom(
                    w, h, min_w=960, min_h=620, on_top=False, frameless=False, pos=(x, y)
                )
                self._mini_mode = False

            if self._tray:
                self._tray.update_state(mini=self._mini_mode)
            return {"ok": True, "mini": self._mini_mode}
        except Exception as exc:
            _log(f"MINI_PLAYER ERROR: {exc}")
            return {"ok": False, "mini": self._mini_mode, "error": str(exc)}

    def _apply_winforms_geom(
        self,
        width: int,
        height: int,
        min_w: int,
        min_h: int,
        on_top: bool,
        frameless: bool = False,
        pos: tuple[int, int] | None = None,
        dock_bottom_right: bool = False,
    ) -> None:
        if not self._window:
            return
        if sys.platform == "win32":
            try:
                import webview.platforms.winforms as wf

                form = wf.BrowserView.instances.get(self._window.uid)
                if form is not None:
                    def _update_form():
                        try:
                            if form.WindowState != wf.WinForms.FormWindowState.Normal:
                                form.WindowState = wf.WinForms.FormWindowState.Normal
                            scale = getattr(form, "_scale", 1.0) or 1.0
                            form.MinimumSize = wf.Size(int(min_w * scale), int(min_h * scale))
                            if frameless:
                                form.ControlBox = False
                                form.FormBorderStyle = getattr(wf.WinForms.FormBorderStyle, "None")
                            else:
                                form.FormBorderStyle = wf.WinForms.FormBorderStyle.Sizable
                                form.ControlBox = True
                            form.TopMost = bool(on_top)
                            pw, ph = int(width * scale), int(height * scale)
                            if dock_bottom_right:
                                wa = wf.WinForms.Screen.FromControl(form).WorkingArea
                                nx = max(wa.Left + 12, wa.Right - pw - 20)
                                ny = max(wa.Top + 12, wa.Bottom - ph - 20)
                            elif pos is not None:
                                nx, ny = int(pos[0]), int(pos[1])
                            else:
                                nx, ny = form.Location.X, form.Location.Y
                            form.Size = wf.Size(pw, ph)
                            form.Location = wf.Point(nx, ny)
                            # Apply Windows 11 native rounded corners + dark titlebar cleanly after style switch
                            hwnd = int(form.Handle.ToInt64())
                            dwmapi = ctypes.windll.dwmapi
                            corner = ctypes.c_int(2)  # DWMWCP_ROUND
                            dwmapi.DwmSetWindowAttribute(hwnd, 33, ctypes.byref(corner), ctypes.sizeof(corner))
                            if not frameless:
                                dark = ctypes.c_int(1)
                                dwmapi.DwmSetWindowAttribute(hwnd, 20, ctypes.byref(dark), ctypes.sizeof(dark))
                                caption_bgr = ctypes.c_int(0x00090707)
                                dwmapi.DwmSetWindowAttribute(hwnd, 35, ctypes.byref(caption_bgr), ctypes.sizeof(caption_bgr))
                                text_bgr = ctypes.c_int(0x00F5F5F7)
                                dwmapi.DwmSetWindowAttribute(hwnd, 36, ctypes.byref(text_bgr), ctypes.sizeof(text_bgr))
                        except Exception as inner_exc:
                            _log(f"WINFORMS GEOM INNER ERR: {inner_exc}")
                        return wf.Type

                    form.Invoke(wf.Func[wf.Type](_update_form))
                    return
            except Exception as exc:
                _log(f"WINFORMS GEOM FALLBACK: {exc}")

        try:
            self._window.on_top = bool(on_top)
        except Exception:
            pass
        try:
            self._window.resize(width, height)
            if pos is not None:
                self._window.move(pos[0], pos[1])
        except Exception:
            pass

    def open_external_url(self, url: str) -> dict:
        if not url or not str(url).startswith(("http://", "https://")):
            return {"ok": False}
        try:
            if sys.platform == "win32":
                os.startfile(str(url))
            else:
                import webbrowser

                webbrowser.open(str(url))
            return {"ok": True}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def restart_app(self) -> None:
        """Spawn a fresh Sora instance after a 1s delay and exit current process."""
        self._force_quit = True
        exe_path = ROOT_DIR / "Sora.exe"
        if not exe_path.exists():
            exe_path = ROOT_DIR / "Spotube.exe"
        if sys.platform == "win32":
            if exe_path.exists():
                cmd = f'ping -n 2 127.0.0.1 >nul && start "" "{exe_path}"'
            else:
                cmd = f'ping -n 2 127.0.0.1 >nul && start "" "{sys.executable}" "{ROOT_DIR / "main.py"}"'
            subprocess.Popen(["cmd", "/c", cmd], creationflags=0x08000000)
        self.quit_app()

    def open_downloads_folder(self) -> None:
        DOWNLOADS_DIR.mkdir(parents=True, exist_ok=True)
        if sys.platform == "win32":
            os.startfile(str(DOWNLOADS_DIR))
        else:
            subprocess.Popen(["xdg-open", str(DOWNLOADS_DIR)])

    def open_ytmusic_login(self, switch_account: bool = False) -> dict:
        """Open a native YouTube Music login popup and capture session cookies automatically."""
        login_title = "Đăng nhập YouTube Music"
        if switch_account:
            login_url = "https://accounts.google.com/AccountChooser?service=youtube&continue=https://music.youtube.com/"
        else:
            login_url = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https://music.youtube.com/"

        ico_path = ROOT_DIR / "assets" / "sora.ico"
        if not ico_path.exists():
            ico_path = ROOT_DIR / "assets" / "spotube_vibe.ico"
        try:
            login_win = webview.create_window(
                title=login_title,
                url=login_url,
                width=520,
                height=720,
                resizable=True,
                background_color="#0B0B0D",
            )
            threading.Thread(
                target=style_windows_native_chrome, args=(login_title, ico_path), daemon=True
            ).start()

            closed_flag = {"closed": False}

            def _on_closed() -> None:
                closed_flag["closed"] = True

            login_win.events.closed += _on_closed

            def _watch_login() -> None:
                if switch_account:
                    time.sleep(0.8)
                    try:
                        login_win.clear_cookies()
                    except Exception:
                        pass
                # Poll until user finishes Google login and lands on music.youtube.com with SAPISID
                for _ in range(300):  # up to ~6 minutes
                    if closed_flag["closed"]:
                        return
                    time.sleep(1.2)
                    try:
                        cur_url = str(login_win.get_current_url() or "")
                        if "music.youtube.com" not in cur_url or "accounts.google.com" in cur_url:
                            continue
                        raw_cookies = login_win.get_cookies() or []
                        pairs: dict[str, str] = {}
                        for c in raw_cookies:
                            try:
                                for k, morsel in c.items():
                                    pairs[str(k)] = str(morsel.value)
                            except Exception:
                                pass
                        has_auth = ("SAPISID" in pairs or "__Secure-3PAPISID" in pairs) and (
                            "__Secure-1PSID" in pairs or "SID" in pairs or "__Secure-3PSID" in pairs
                        )
                        if has_auth:
                            cookie_str = "; ".join(f"{k}={v}" for k, v in pairs.items())
                            save_ytmusic_cookies(cookie_str)
                            auth_ok = ytm_service.refresh_auth()
                            _log(f"AUTH: Captured YouTube Music login cookies ({len(pairs)} cookies), auth={auth_ok}")
                            try:
                                login_win.destroy()
                            except Exception:
                                pass
                            if self._window:
                                try:
                                    self._window.evaluate_js(
                                        f"window.__onYTMAuthUpdated && window.__onYTMAuthUpdated({'true' if auth_ok else 'false'});"
                                    )
                                except Exception:
                                    pass
                            return
                    except Exception:
                        if closed_flag["closed"]:
                            return

            threading.Thread(target=_watch_login, daemon=True).start()
            return {"ok": True}
        except Exception as exc:
            _log(f"AUTH POPUP ERROR: {exc}")
            return {"ok": False, "error": str(exc)}

    def logout_ytmusic(self) -> dict:
        clear_ytmusic_cookies()
        ytm_service.refresh_auth()
        return {"ok": True, "authenticated": ytm_service.is_authenticated}

    def add_local_folder(self) -> list[str]:
        if not self._window:
            return state_store.get().get("localFolders") or []
        res = self._window.create_file_dialog(webview.FOLDER_DIALOG)
        if res and len(res) > 0:
            folder = str(res[0])
            folders = list(state_store.get().get("localFolders") or [])
            if folder not in folders:
                folders.append(folder)
                state_store.update({"localFolders": folders})
            return folders
        return state_store.get().get("localFolders") or []

    def pick_wallpaper_file(self) -> str | None:
        if not self._window:
            return None
        dlg_type = getattr(getattr(webview, "FileDialog", None), "OPEN", None) or getattr(webview, "OPEN_DIALOG", 10)
        res = self._window.create_file_dialog(
            dlg_type,
            allow_multiple=False,
            file_types=("Image Files (*.png;*.jpg;*.jpeg;*.webp)",),
        )
        if res and len(res) > 0:
            return str(res[0])
        return None


def start_server(port: int) -> None:
    import asyncio

    def _ignore_win10054(loop: asyncio.AbstractEventLoop, context: dict) -> None:
        exc = context.get("exception")
        if isinstance(exc, ConnectionResetError) or (
            isinstance(exc, OSError) and getattr(exc, "winerror", None) == 10054
        ):
            return
        loop.default_exception_handler(context)

    config = uvicorn.Config(
        fastapi_app,
        host="127.0.0.1",
        port=port,
        log_level="warning",
        access_log=False,
        log_config=None,
    )
    server = uvicorn.Server(config)

    def _loop_factory() -> asyncio.AbstractEventLoop:
        loop = asyncio.new_event_loop()
        loop.set_exception_handler(_ignore_win10054)
        return loop

    asyncio.run(server.serve(), loop_factory=_loop_factory)


def _show_error_box(title: str, text: str) -> None:
    if sys.platform == "win32":
        try:
            ctypes.windll.user32.MessageBoxW(None, text, title, 0x10)
        except Exception:
            pass


def _bring_existing_to_front(window_title: str) -> bool:
    if sys.platform != "win32":
        return False
    try:
        user32 = ctypes.windll.user32
        target_hwnd = 0

        @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
        def _cb(hwnd, _lparam):
            nonlocal target_hwnd
            n = user32.GetWindowTextLengthW(hwnd)
            if n <= 0:
                return 1
            buf = ctypes.create_unicode_buffer(n + 1)
            user32.GetWindowTextW(hwnd, buf, n + 1)
            if buf.value != window_title:
                return 1
            cls_buf = ctypes.create_unicode_buffer(128)
            user32.GetClassNameW(hwnd, cls_buf, 128)
            cls_name = cls_buf.value
            # Never confuse Windows File Explorer ("CabinetWClass") opened at E:\Spotube with our app!
            if "WindowsForms" in cls_name or "Chrome_WidgetWin" in cls_name:
                target_hwnd = int(hwnd)
                return 0
            return 1

        user32.EnumWindows(_cb, 0)
        if target_hwnd:
            user32.ShowWindow(target_hwnd, 5)  # SW_SHOW (restores if hidden in System Tray!)
            user32.ShowWindow(target_hwnd, 9)  # SW_RESTORE
            user32.SetForegroundWindow(target_hwnd)
            return True
    except Exception:
        pass
    return False


def main() -> None:
    try:
        if _bring_existing_to_front("Sora"):
            _log("BOOT: Existing Sora window brought to front; exiting duplicate.")
            return

        try:
            from backend.updater import cleanup_update_cache

            cleanup_update_cache()
        except Exception:
            pass

        if sys.platform == "win32" and not _is_native_sora_host():
            try:
                ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Sora.Desktop.App.1")
            except Exception:
                pass

        port = find_free_port(14820)
        _log(f"BOOT: starting uvicorn on port {port}")
        t = threading.Thread(target=start_server, args=(port,), daemon=True)
        t.start()

        # Wait briefly for embedded server to accept connections
        deadline = time.time() + 10.0
        ready = False
        while time.time() < deadline:
            with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
                if s.connect_ex(("127.0.0.1", port)) == 0:
                    ready = True
                    break
            time.sleep(0.05)
        _log(f"BOOT: server ready={ready} on port {port}")
        if not ready:
            raise RuntimeError(f"Embedded server failed to bind on port {port}")

        bridge = DesktopBridge()
        win_cfg = (state_store.get().get("window") or {})
        width = max(1080, int(win_cfg.get("width") or 1360))
        height = max(700, int(win_cfg.get("height") or 850))

        window = webview.create_window(
            title="Sora",
            url=f"http://127.0.0.1:{port}/?v=22",
            width=width,
            height=height,
            min_size=(960, 620),
            resizable=True,
            frameless=False,
            background_color="#0B0B0D",
            js_api=bridge,
        )
        ico_path = ROOT_DIR / "assets" / "sora.ico"
        if not ico_path.exists():
            ico_path = ROOT_DIR / "assets" / "spotube_vibe.ico"
        if not ico_path.exists():
            ico_path = ROOT_DIR / "assets" / "spotube.ico"

        def _dispatch_tray_js(action: str) -> None:
            try:
                window.evaluate_js(f"window.__soraTrayAction && window.__soraTrayAction({action!r});")
            except Exception:
                pass

        tray = TrayService(
            ico_path=ico_path,
            on_restore=lambda: bridge.restore_from_tray(),
            on_play_pause=lambda: _dispatch_tray_js("toggle_play"),
            on_next=lambda: _dispatch_tray_js("next"),
            on_prev=lambda: _dispatch_tray_js("prev"),
            on_toggle_mini=lambda: (bridge.restore_from_tray(), _dispatch_tray_js("toggle_mini")),
            on_quit=lambda: bridge.quit_app(),
        )
        bridge.bind(window, tray=tray)

        def _on_window_closing():
            # Always quit completely when closing the window (minimize to tray only via explicit in-app button)
            bridge._force_quit = True
            return True

        _mic_state = {"wired_cores": set(), "init_hooked": set()}

        def _enable_local_mic_permission():
            """Auto-allow microphone for the local Sora origin (idempotent, per-WebView2 core)."""
            if sys.platform != "win32":
                return
            try:
                import webview.platforms.winforms as wf
                from Microsoft.Web.WebView2.Core import (
                    CoreWebView2PermissionKind,
                    CoreWebView2PermissionState,
                )

                form = wf.BrowserView.instances.get(window.uid)
                if form is None:
                    return
                local_origins = (f"http://127.0.0.1:{port}", f"http://localhost:{port}")

                def _wire_core(core):
                    if core is None:
                        return
                    core_key = id(core)
                    if core_key in _mic_state["wired_cores"] or getattr(core, "_sora_mic_wired", False):
                        return
                    _mic_state["wired_cores"].add(core_key)
                    try:
                        core._sora_mic_wired = True  # best-effort marker on the .NET proxy
                    except Exception:
                        pass

                    def _on_perm(_sender, args):
                        try:
                            uri = str(getattr(args, "Uri", "") or "")
                            kind = getattr(args, "PermissionKind", None)
                            if kind == CoreWebView2PermissionKind.Microphone and uri.startswith(
                                ("http://127.0.0.1", "http://localhost")
                            ):
                                args.State = CoreWebView2PermissionState.Allow
                                args.Handled = True
                                try:
                                    args.SavesInProfile = True
                                except Exception:
                                    pass
                        except Exception as exc:
                            _log(f"BOOT: mic PermissionRequested handler error: {exc}")

                    try:
                        core.PermissionRequested += _on_perm
                    except Exception as exc:
                        _log(f"BOOT: mic PermissionRequested subscribe failed: {exc}")
                        return

                    # Pre-grant for the local origins so getUserMedia() never even prompts.
                    try:
                        profile = getattr(core, "Profile", None)
                        if profile is not None:
                            for origin in local_origins:
                                try:
                                    profile.SetPermissionStateAsync(
                                        CoreWebView2PermissionKind.Microphone,
                                        origin,
                                        CoreWebView2PermissionState.Allow,
                                    )
                                except Exception as exc:
                                    _log(f"BOOT: mic SetPermissionStateAsync({origin}) skipped: {exc}")
                    except Exception as exc:
                        _log(f"BOOT: mic profile pre-grant skipped: {exc}")
                    _log("BOOT: WebView2 Microphone PermissionRequested hook active")

                def _wire():
                    try:
                        browser = getattr(form, "browser", None)
                        wv = getattr(browser, "webview", None) if browser else None
                        if wv is None:
                            return
                        core = getattr(wv, "CoreWebView2", None)
                        if core is not None:
                            _wire_core(core)
                            return
                        if id(wv) in _mic_state["init_hooked"]:
                            return
                        _mic_state["init_hooked"].add(id(wv))

                        def _on_init_done(_sender, _args):
                            try:
                                _wire_core(getattr(wv, "CoreWebView2", None))
                            except Exception as exc:
                                _log(f"BOOT: mic init-completed wiring error: {exc}")

                        wv.CoreWebView2InitializationCompleted += _on_init_done
                        _log("BOOT: WebView2 core not ready; mic wiring deferred to CoreWebView2InitializationCompleted")
                    except Exception as exc:
                        _log(f"BOOT: mic hook warn: {exc}")

                form.BeginInvoke(wf.Func[wf.Type](lambda: (_wire(), wf.Type)[1]))
            except Exception as exc:
                _log(f"BOOT: mic permission init skipped: {exc}")

        window.events.closing += _on_window_closing
        window.events.shown += lambda: (_log("BOOT: window SHOWN on screen"), _enable_local_mic_permission())
        window.events.loaded += lambda: (_log("BOOT: UI loaded"), _enable_local_mic_permission())

        tray.start()
        threading.Thread(target=style_windows_native_chrome, args=("Sora", ico_path), daemon=True).start()

        wv_storage = ROOT_DIR / "data" / "webview_profile"
        wv_storage.mkdir(parents=True, exist_ok=True)
        _log("BOOT: calling webview.start(gui='edgechromium')")
        try:
            webview.start(
                gui="edgechromium",
                private_mode=False,
                storage_path=str(wv_storage),
                icon=str(ico_path) if ico_path.exists() else None,
                debug=False,
            )
        finally:
            try:
                tray.stop()
            except Exception:
                pass
            try:
                discord_rpc.shutdown()
            except Exception:
                pass
        _log("BOOT: webview.start exited normally")
    except Exception:
        tb = traceback.format_exc()
        _log("MAIN CRASH:\n" + tb)
        _show_error_box("Sora - Startup Error", f"Không thể mở Sora:\n\n{tb[-900:]}")
        raise


if __name__ == "__main__":
    main()
