"""Doctor should describe GigaAM as local without loading a recognition model."""

from unittest.mock import AsyncMock

import pytest

from freefall import cli
from freefall.audio import gigaam, gigaam_stream
from freefall.config import Config


@pytest.mark.parametrize(
    ("spec", "module", "variable", "extra", "files"),
    [
        ("gigaam:v4", gigaam, "FREEFALL_GIGAAM_DIR", "[gigaam]", tuple(gigaam.FILES.values())),
        (
            "gigaam:v4-stream",
            gigaam_stream,
            "FREEFALL_GIGAAM_STREAM_DIR",
            "[gigaam-stream]",
            ("v4_rnnt_160ms.streaming.json",),
        ),
    ],
)
@pytest.mark.parametrize("setup", ["missing-runtime", "missing-model", "complete"])
def test_local_gigaam_setup(monkeypatch, tmp_path, spec, module, variable, extra, files, setup):
    cfg = Config(stt=spec, stt_language="ru")
    monkeypatch.setenv(variable, str(tmp_path))
    monkeypatch.setattr(module, "find_spec", lambda _name: None if setup == "missing-runtime" else object())
    if setup == "complete":
        for filename in files:
            (tmp_path / filename).write_text("Not a real model file", encoding="utf-8")

    def no_decode(*_args, **_kwargs):
        pytest.fail("doctor tried to load a model")

    if module is gigaam:
        monkeypatch.setattr(gigaam.GigaAM, "_decode", no_decode)
    else:
        monkeypatch.setattr(gigaam_stream.GigaAMStream, "_load", no_decode)

    line, fix = cli.voice_check(cfg, probe=AsyncMock(side_effect=AssertionError("unexpected server probe")))
    assert f"{spec}, audio stays on this device:" in line
    assert "Russian" in line
    if setup == "complete":
        assert "setup found" in line and fix is None
    elif setup == "missing-runtime":
        assert "not ready" in line and extra in fix
    else:
        assert "not ready" in line and variable in fix


def test_gigaam_rejects_an_unknown_profile_before_checking_dependencies(monkeypatch):
    def unexpected(_):
        pytest.fail("an unrecognized profile should fail before checking dependencies")

    for module in (gigaam, gigaam_stream):
        monkeypatch.setattr(module, "find_spec", unexpected)
    line, fix = cli.voice_check(Config(stt="gigaam:typo"))
    assert "not ready" in line and "sent to" not in line
    assert "gigaam:v4 or gigaam:v4-stream" in fix


def test_gigaam_stream_reports_ambiguous_exports(monkeypatch, tmp_path):
    monkeypatch.setenv("FREEFALL_GIGAAM_STREAM_DIR", str(tmp_path))
    monkeypatch.setattr(gigaam_stream, "find_spec", lambda _name: object())
    for filename in ("v4_rnnt_80ms.streaming.json", "v4_rnnt_160ms.streaming.json"):
        (tmp_path / filename).touch()
    line, fix = cli.voice_check(Config(stt="gigaam:v4-stream"))
    assert "not ready" in line
    assert "ambiguous" in fix


@pytest.mark.parametrize(
    ("spec", "module", "extra"),
    [("gigaam:v4", gigaam, "[gigaam]"), ("gigaam:v4-stream", gigaam_stream, "[gigaam-stream]")],
)
def test_doctor_prints_gigaam_setup_advice(monkeypatch, tmp_path, capsys, spec, module, extra):
    from freefall.capture import displays

    cfg = Config(stt=spec, stt_language="ru", data_dir=tmp_path)
    monkeypatch.setattr(cli, "_config_from_args", lambda _: cfg)
    monkeypatch.setattr(cli, "_perm_checks", lambda: [])
    monkeypatch.setattr(cli.app_status, "check", lambda: ([], [], False))
    monkeypatch.setattr(displays, "list_displays", lambda: [])
    monkeypatch.setattr(displays, "cursor_position", lambda: (0, 0))
    monkeypatch.setattr(cli, "_local_servers", AsyncMock(return_value=[]))
    monkeypatch.setattr(cli, "app_selection", lambda: (None, None))
    monkeypatch.setattr(cli, "_port_open", lambda *args: False)
    monkeypatch.setattr(cli, "chatgpt_plan_check", lambda _: ("not used", None))
    monkeypatch.setattr(cli, "agent_accounts_check", lambda: [])
    monkeypatch.setattr(module, "find_spec", lambda _name: None)
    cmd = cli.main(["doctor", "--stt", spec, "--stt-language", "ru"])
    out = " ".join(capsys.readouterr().out.split())

    assert cmd == 0
    assert f"Voice (speech-to-text): {spec}, audio stays on this device: not ready" in out
    assert "To fix (" in out and extra in out
