"""Gemini STT sends the same thinking config and budget headroom as the planner.

Issue #2902: GeminiTranscription pinned maxOutputTokens to 256 with no
thinkingConfig, so a thinking model could spend the whole budget on thinking
and return no text (finishReason MAX_TOKENS) -- the same failure the planner
side already fixed with output_budget/thinkingConfig (see
test_gemini_thinking_budget.py).
"""

from __future__ import annotations

import asyncio
import json

import httpx

from freefall.audio.stt import GeminiTranscription
from freefall.providers.gemini import THINKING_HEADROOM

BASE = "https://generativelanguage.googleapis.com/v1beta"


def transcribe_once(model, monkeypatch, seen):
    def handler(request: httpx.Request):
        seen["body"] = json.loads(request.read())
        return httpx.Response(200, json={"candidates": []})

    def fake_client(base_url=""):
        return httpx.AsyncClient(transport=httpx.MockTransport(handler))

    monkeypatch.setattr("freefall.audio.stt.client", fake_client)
    stt = GeminiTranscription(model, "key", BASE)
    asyncio.run(stt.transcribe(b"\0\0" * 100, 16000))
    gen = seen["body"]["generationConfig"]
    return stt, gen


def test_thinking_model_gets_headroom_and_config(monkeypatch):
    seen: dict = {}
    _, gen = transcribe_once("gemini-4-neon", monkeypatch, seen)
    assert gen["thinkingConfig"] == {"thinkingLevel": "low"}
    assert gen["maxOutputTokens"] == 256 + THINKING_HEADROOM
    assert gen["temperature"] == 0.0


def test_default_stt_model_is_pinned_to_minimal_without_headroom(monkeypatch):
    seen: dict = {}
    _, gen = transcribe_once("gemini-3.5-flash-lite", monkeypatch, seen)
    assert gen["thinkingConfig"] == {"thinkingLevel": "minimal"}
    assert gen["maxOutputTokens"] == 256


def test_non_thinking_model_stays_at_256(monkeypatch):
    seen: dict = {}
    _, gen = transcribe_once("gemini-2.5-flash", monkeypatch, seen)
    assert gen["thinkingConfig"] == {"thinkingBudget": 0}  # explicit off, like the planner
    assert gen["maxOutputTokens"] == 256
