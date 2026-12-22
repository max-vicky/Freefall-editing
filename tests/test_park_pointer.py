"""`park_pointer`: after a CLI task the pointer leaves what the task worked on."""

import pytest

from freefall import cli
from freefall.act.executor import Executor
from freefall.act.quartz import DryRunBackend
from freefall.clock import SessionClock
from freefall.config import Config
from freefall.providers.fake import FakeProvider
from freefall.types import DisplayGeometry, Frame
from test_voice_local import _fake_capture


def frame():
    # A second display to the right of the first, at 2x.
    return Frame(b"", 1000, 500, 0.0, display=DisplayGeometry(2, 1920.0, 0.0, 2000.0, 1000.0, 2.0))


def executor(live=True):
    return Executor(DryRunBackend(), SessionClock(), live=live)


def test_pointer_goes_to_the_right_edge_of_the_display_the_task_used():
    ex = executor()
    assert ex.park_pointer(frame(), idle_s=5)
    (move,) = ex.backend.posted
    assert move.kind == "mouse_move"
    assert 1920 + 2000 - 2 <= move.x < 1920 + 2000 and 240 <= move.y <= 260


@pytest.mark.parametrize("case", ["dry run", "user moves the mouse", "stopped", "button held", "key held", "no frame"])
def test_pointer_stays(case):
    ex = executor(live=case != "dry run")
    if case == "stopped":
        ex.killswitch.trigger("Esc x2")
    if case == "button held":
        ex.held.button = "left"
    if case == "key held":
        ex.held.keys.append("shift")
    idle = 0.2 if case == "user moves the mouse" else 5
    assert not ex.park_pointer(None if case == "no frame" else frame(), idle_s=idle)
    assert ex.backend.posted == []


@pytest.mark.parametrize("on", [False, True])
def test_cli_parks_only_when_asked(monkeypatch, tmp_path, on):
    _fake_capture(monkeypatch)
    calls = []
    monkeypatch.setattr(Executor, "park_pointer", lambda self, frame, idle_s: calls.append(frame))
    monkeypatch.setattr("freefall.providers.get_provider", lambda *_: FakeProvider(script='done "ok"\n'))
    cfg = Config(provider="fake:scripted", decider="fake", data_dir=str(tmp_path), runs_dir=str(tmp_path / "runs"))
    cfg.park_pointer = on
    monkeypatch.setattr(cli, "load_config", lambda *_: cfg)
    assert cli.main(["run", "--text", "job", "--no-tap"]) == 0
    assert len(calls) == (1 if on else 0) and all(f is not None for f in calls)


def test_off_by_default():
    assert Config().park_pointer is False
