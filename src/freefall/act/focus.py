"""Bring the target app back to the front before keyboard input (issue #236)."""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time
from typing import Callable, Protocol

LSAPPINFO = "/usr/bin/lsappinfo"
OPEN = "/usr/bin/open"
ACTIVATE_IGNORING_OTHER_APPS = 1 << 1
REFOCUS_TIMEOUT_S = 1.0
REFOCUS_POLL_S = 0.05
_PID = re.compile(r'"pid"\s*=\s*(\d+)')
_BUNDLE = re.compile(r'"CFBundleIdentifier"\s*=\s*"([A-Za-z0-9][A-Za-z0-9.\-]*)"')
_NAME = re.compile(r'"LSDisplayName"\s*=\s*"(.*)"\s*$', re.M)
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
SW_RESTORE = 9


class FrontApp(Protocol):
    def front_pid(self) -> int | None: ...
    def activate(self, pid: int) -> bool: ...
    def open_app(self, pid: int) -> bool: ...
    def bundle_id(self, pid: int) -> str | None: ...
    def app_name(self, pid: int) -> str | None: ...


class MacFrontApp:
    def _run(self, *args: str) -> str:
        return subprocess.run([LSAPPINFO, *args], capture_output=True, text=True, timeout=2, check=False).stdout.strip()

    def front_pid(self) -> int | None:
        try:
            asn = self._run("front")
            if not asn:
                return None
            m = _PID.search(self._run("info", "-only", "pid", asn))
        except Exception:
            return None
        return int(m.group(1)) if m else None

    def activate(self, pid: int) -> bool:
        try:
            from AppKit import NSRunningApplication

            app = NSRunningApplication.runningApplicationWithProcessIdentifier_(pid)
            return bool(app is not None and app.activateWithOptions_(ACTIVATE_IGNORING_OTHER_APPS))
        except Exception:
            return False

    def bundle_id(self, pid: int) -> str | None:
        try:
            m = _BUNDLE.search(self._run("info", "-only", "bundleid", f"#{pid}"))
        except Exception:
            return None
        return m.group(1) if m else None

    def app_name(self, pid: int) -> str | None:
        try:
            m = _NAME.search(self._run("info", "-only", "name", f"#{pid}"))
        except Exception:
            return None
        if not m:
            return None
        name = "".join(ch for ch in m.group(1) if ch.isprintable())[:60].strip()
        return name or None

    def open_app(self, pid: int) -> bool:
        bundle = self.bundle_id(pid)
        if bundle is None:
            return False
        try:
            done = subprocess.run([OPEN, "-b", bundle], capture_output=True, text=True, timeout=5, check=False)
        except Exception:
            return False
        return done.returncode == 0


class WinFrontApp:
    """Windows frontmost-window reader and activator using Win32 APIs."""

    def __init__(self, user32=None, kernel32=None):
        if user32 is None or kernel32 is None:
            import ctypes
            from ctypes import wintypes

            u32 = ctypes.WinDLL("user32", use_last_error=True)
            u32.GetForegroundWindow.restype = wintypes.HWND
            u32.IsWindow.argtypes = [wintypes.HWND]
            u32.IsWindow.restype = wintypes.BOOL
            u32.IsWindowVisible.argtypes = [wintypes.HWND]
            u32.IsWindowVisible.restype = wintypes.BOOL
            u32.IsIconic.argtypes = [wintypes.HWND]
            u32.IsIconic.restype = wintypes.BOOL
            u32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
            u32.ShowWindow.restype = wintypes.BOOL
            u32.SetForegroundWindow.argtypes = [wintypes.HWND]
            u32.SetForegroundWindow.restype = wintypes.BOOL
            u32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
            u32.GetWindowThreadProcessId.restype = wintypes.DWORD
            u32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
            u32.GetWindowTextW.restype = ctypes.c_int

            k32 = ctypes.WinDLL("kernel32", use_last_error=True)
            k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
            k32.OpenProcess.restype = wintypes.HANDLE
            k32.QueryFullProcessImageNameW.argtypes = [
                wintypes.HANDLE,
                wintypes.DWORD,
                wintypes.LPWSTR,
                ctypes.POINTER(wintypes.DWORD),
            ]
            k32.QueryFullProcessImageNameW.restype = wintypes.BOOL
            k32.CloseHandle.argtypes = [wintypes.HANDLE]
            k32.CloseHandle.restype = wintypes.BOOL

            self._user32 = u32
            self._kernel32 = k32
        else:
            self._user32 = user32
            self._kernel32 = kernel32

    def _hwnd_pid(self, hwnd: int | None) -> int | None:
        if not hwnd:
            return None
        try:
            if not self._user32.IsWindow(hwnd):
                return None
            import ctypes
            from ctypes import wintypes

            pid = wintypes.DWORD()
            tid = self._user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            return int(pid.value) if tid and pid.value else None
        except Exception:
            return None

    def _window_for_pid(self, pid: int) -> int | None:
        try:
            fg = self._user32.GetForegroundWindow()
            if fg and self._hwnd_pid(fg) == pid:
                return int(fg)
            import ctypes
            from ctypes import wintypes

            found: list[int] = []
            enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

            def callback(hwnd, _lparam):
                if self._user32.IsWindowVisible(hwnd) and self._hwnd_pid(hwnd) == pid:
                    found.append(int(hwnd))
                    return False
                return True

            self._user32.EnumWindows(enum_proc(callback), 0)
            return found[0] if found else None
        except Exception:
            return None

    def front_pid(self) -> int | None:
        try:
            return self._hwnd_pid(self._user32.GetForegroundWindow())
        except Exception:
            return None

    def activate(self, pid: int) -> bool:
        try:
            if self.front_pid() == pid:
                return True
            hwnd = self._window_for_pid(pid)
            if not hwnd:
                return False
            if self._user32.IsIconic(hwnd):
                self._user32.ShowWindow(hwnd, SW_RESTORE)
            return bool(self._user32.SetForegroundWindow(hwnd))
        except Exception:
            return False

    def open_app(self, pid: int) -> bool:
        return False

    def bundle_id(self, pid: int) -> str | None:
        try:
            import ctypes
            from ctypes import wintypes

            handle = self._kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
            if not handle:
                return None
            try:
                size = wintypes.DWORD(1024)
                buf = ctypes.create_unicode_buffer(1024)
                if not self._kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(size)):
                    return None
                stem = os.path.splitext(os.path.basename(buf.value))[0].lower()
                clean = re.sub(r"[^a-z0-9._\-]", "", stem)
                return f"windows.{clean}" if clean else None
            finally:
                self._kernel32.CloseHandle(handle)
        except Exception:
            return None

    def app_name(self, pid: int) -> str | None:
        try:
            hwnd = self._window_for_pid(pid)
            if not hwnd:
                return None
            import ctypes

            buf = ctypes.create_unicode_buffer(512)
            self._user32.GetWindowTextW(hwnd, buf, 512)
            name = "".join(ch for ch in buf.value if ch.isprintable())[:60].strip()
            return name or None
        except Exception:
            return None


def bring_to_front(
    front: FrontApp,
    pid: int,
    timeout_s: float = REFOCUS_TIMEOUT_S,
    poll_s: float = REFOCUS_POLL_S,
    sleep: Callable[[float], None] = time.sleep,
) -> str | None:
    if front.front_pid() == pid:
        return "already"

    def read_back() -> bool:
        for _ in range(max(1, round(timeout_s / poll_s))):
            sleep(poll_s)
            if front.front_pid() == pid:
                return True
        return False

    if front.activate(pid) and read_back():
        return "activate"
    if front.open_app(pid) and read_back():
        return "open"
    return None


def make_front_app() -> FrontApp | None:
    if sys.platform == "darwin":
        return MacFrontApp()
    if sys.platform == "win32":
        return WinFrontApp()
    return None
