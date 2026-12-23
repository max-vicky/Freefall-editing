"""Windows front-app reader and activator (`WinFrontApp`) offline tests."""

from __future__ import annotations

import ctypes

from freefall.act.focus import WinFrontApp, bring_to_front


class FakeUser32:
    def __init__(self, windows: dict[int, dict], fg: int | None = None):
        self.windows = windows
        self.fg = fg
        self.activated: list[int] = []
        self.restored: list[tuple[int, int]] = []

    def GetForegroundWindow(self):
        return self.fg or 0

    def IsWindow(self, hwnd):
        return int(bool(hwnd and hwnd in self.windows))

    def IsWindowVisible(self, hwnd):
        return int(bool(hwnd in self.windows and self.windows[hwnd].get("visible", True)))

    def IsIconic(self, hwnd):
        return int(bool(hwnd in self.windows and self.windows[hwnd].get("iconic", False)))

    def ShowWindow(self, hwnd, cmd):
        self.restored.append((hwnd, cmd))
        if hwnd in self.windows:
            self.windows[hwnd]["iconic"] = False
        return 1

    def SetForegroundWindow(self, hwnd):
        self.activated.append(hwnd)
        if hwnd in self.windows and self.windows[hwnd].get("obeys", True):
            self.fg = hwnd
            return 1
        return 0

    def GetWindowThreadProcessId(self, hwnd, pid_ptr):
        info = self.windows.get(hwnd)
        if not info:
            return 0
        ctypes.cast(pid_ptr, ctypes.POINTER(ctypes.c_ulong))[0] = info["pid"]
        return info.get("tid", 100)

    def GetWindowTextW(self, hwnd, buf, max_count):
        title = self.windows.get(hwnd, {}).get("title", "")[: max_count - 1]
        buf.value = title
        return len(title)

    def EnumWindows(self, callback, lparam):
        for hwnd in self.windows:
            if not callback(hwnd, lparam):
                break
        return 1


class FakeKernel32:
    def __init__(self, paths: dict[int, str]):
        self.paths = paths
        self.closed: list[int] = []

    def OpenProcess(self, access, inherit, pid):
        return pid if pid in self.paths else 0

    def QueryFullProcessImageNameW(self, handle, flags, buf, size_ptr):
        path = self.paths.get(handle)
        if not path:
            return 0
        buf.value = path
        ctypes.cast(size_ptr, ctypes.POINTER(ctypes.c_ulong))[0] = len(path)
        return 1

    def CloseHandle(self, handle):
        self.closed.append(handle)
        return 1


def test_win_front_app_reads_pid_bundle_and_sanitized_title():
    u32 = FakeUser32(
        {
            10: {"pid": 501, "title": "Untitled - Notepad\x1b[2J" + ("x" * 80)},
            20: {"pid": 502, "title": "Windows PowerShell"},
        },
        fg=10,
    )
    k32 = FakeKernel32({501: r"C:\Windows\System32\notepad.exe"})
    front = WinFrontApp(user32=u32, kernel32=k32)

    assert front.front_pid() == 501
    assert front.bundle_id(501) == "windows.notepad"
    assert 501 in k32.closed
    name = front.app_name(501)
    assert name is not None and len(name) == 60 and "\x1b" not in name
    assert not front.open_app(501)


def test_win_front_app_activates_and_restores_minimized_target():
    u32 = FakeUser32(
        {
            10: {"pid": 501, "title": "Notepad", "iconic": True},
            20: {"pid": 502, "title": "PowerShell"},
        },
        fg=20,
    )
    k32 = FakeKernel32({})
    front = WinFrontApp(user32=u32, kernel32=k32)

    assert bring_to_front(front, 501, timeout_s=0.1, poll_s=0.05, sleep=lambda s: None) == "activate"
    assert u32.restored == [(10, 9)]
    assert u32.activated == [10]
    assert front.front_pid() == 501


def test_win_front_app_fails_closed_when_window_missing_or_refused():
    u32 = FakeUser32({20: {"pid": 502, "title": "PowerShell"}}, fg=20)
    k32 = FakeKernel32({})
    front = WinFrontApp(user32=u32, kernel32=k32)

    assert bring_to_front(front, 999, timeout_s=0.1, poll_s=0.05, sleep=lambda s: None) is None
    assert front.bundle_id(999) is None
    assert front.app_name(999) is None
