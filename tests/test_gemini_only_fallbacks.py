"""A Gemini-only setup keeps push to talk and the decision model on Google.

`serve_notes` used to mirror the planner vendor only for DeepSeek: with just
a Gemini key, push to talk was switched off and the safety checker dropped
to the offline heuristics, even though Google was already the named planner
(the screen and the text of the app in use already go there).
"""

from test_firstrun import _clear_keys

from freefall.cli import serve_notes
from freefall.config import Config


def test_gemini_only_setup_falls_back_to_gemini_stt(monkeypatch):
    _clear_keys(monkeypatch)
    monkeypatch.setenv("GEMINI_API_KEY", "synthetic-key")
    cfg = Config(provider="gemini:gemini-4-argon", decider="local", stt="openai:gpt-4o-mini-transcribe")
    notes = serve_notes(cfg)
    assert cfg.stt == "gemini:gemini-3.5-flash-lite"
    assert any("using gemini:gemini-3.5-flash-lite" in n for n in notes)
    assert not any("push to talk is off" in n for n in notes)


def test_gemini_only_setup_falls_back_to_gemini_decider(monkeypatch):
    _clear_keys(monkeypatch)
    monkeypatch.setenv("GEMINI_API_KEY", "synthetic-key")
    cfg = Config(provider="gemini:gemini-4-argon", decider="openai:gpt-6-luna", stt="off")
    notes = serve_notes(cfg)
    assert cfg.decider == "gemini-decision:gemini-decision-2"
    assert "using gemini-decision:gemini-decision-2" in notes[0]
    assert not any("offline 'local' checker" in n for n in notes)


def test_gemini_planner_without_a_gemini_key_still_drops_offline(monkeypatch):
    _clear_keys(monkeypatch)
    cfg = Config(provider="gemini:gemini-4-argon", decider="openai:gpt-6-luna", stt="openai:gpt-4o-mini-transcribe")
    notes = serve_notes(cfg)
    assert cfg.decider == "local" and cfg.stt == "off"
    assert any("offline 'local' checker" in n for n in notes)
    assert any("push to talk is off" in n for n in notes)


def test_gemini_stt_with_its_own_key_is_kept(monkeypatch):
    _clear_keys(monkeypatch)
    monkeypatch.setenv("GEMINI_API_KEY", "synthetic-key")
    cfg = Config(provider="gemini:gemini-4-argon", decider="local", stt="gemini:gemini-3.5-flash-lite")
    notes = serve_notes(cfg)
    assert cfg.stt == "gemini:gemini-3.5-flash-lite"
    assert not any("has no key" in n for n in notes)
