"""A stream can have valid events and still give the planner no text (#832)."""

import asyncio

import httpx
import pytest

from freefall.providers import _http
from freefall.providers.openai_compatible import OpenAICompatibleProvider
from test_brain import make

ROLE = 'data: {"choices":[{"delta":{"role":"assistant"}}]}\n\n'
BLANK = 'data: {"choices":[{"delta":{"content":" \\t\\n"}}]}\n\n'
COMMAND = 'data: {"choices":[{"delta":{"content":"done \\"ready\\""}}]}\n\n'
USAGE = 'data: {"choices":[],"usage":{"prompt_tokens":7}}\n\n'
USAGE_SPENT = 'data: {"choices":[],"usage":{"prompt_tokens":7,"completion_tokens":2048}}\n\n'
REASONING = 'data: {"choices":[{"delta":{"reasoning_content":"Let me look at the frame."}}]}\n\n'
REASONING_OPENROUTER = 'data: {"choices":[{"delta":{"reasoning":"thinking"}}]}\n\n'
EMPTY_AT_LIMIT = 'data: {"choices":[{"delta":{},"finish_reason":"length"}]}\n\n'
END = "data: [DONE]\n\n"


def plan(monkeypatch, body, *, stop=False):
    brain, _, backend, _ = make("", verify_done=False)
    brain.provider = OpenAICompatibleProvider("test", None, "https://example.invalid")
    requests = []

    def reply(request):
        requests.append(request)
        if stop:
            brain.killswitch.trigger("user stop")
        return httpx.Response(200, text=body, headers={"content-type": "text/event-stream"})

    async def run():
        async with httpx.AsyncClient(transport=httpx.MockTransport(reply)) as client:
            monkeypatch.setattr(_http, "client", lambda base_url: client)
            return await brain.run("read the label")

    result = asyncio.run(run())
    assert len(requests) == 1
    assert not backend.posted
    return result


@pytest.mark.parametrize("body", [END, USAGE, ROLE + END, BLANK + BLANK + END, EMPTY_AT_LIMIT])
def test_empty_plan_stops_without_sending_the_screen_again(monkeypatch, body):
    result = plan(monkeypatch, body)
    assert result.status == "error" and result.failed_model == "openai-compatible:test"
    assert result.error == "the planner returned no text"
    assert result.commands == 0


@pytest.mark.parametrize("delta_key", ["reasoning_content", "reasoning"])
def test_reasoning_only_reply_says_so_instead_of_sounding_broken(monkeypatch, delta_key):
    # #2895: a reasoning model given a frame with nothing to act on can spend
    # its whole budget reasoning and end the stream with no content at all.
    body = f'data: {{"choices":[{{"delta":{{"{delta_key}":"thinking"}}}}]}}\n\n' + END
    result = plan(monkeypatch, body)
    assert result.status == "error"
    assert result.error == (
        "the planner returned no text (reasoning-only reply: the model reasoned but wrote no content)"
    )
    assert result.commands == 0


def test_reasoning_only_reply_names_the_tokens_it_spent(monkeypatch):
    result = plan(monkeypatch, REASONING + USAGE_SPENT + END)
    assert result.status == "error"
    assert result.error == (
        "the planner returned no text (reasoning-only reply, 2048 tokens: the model reasoned but wrote no content)"
    )


def test_reasoning_before_text_still_completes(monkeypatch):
    result = plan(monkeypatch, REASONING + REASONING_OPENROUTER + COMMAND + USAGE + END)
    assert result.status == "done" and result.commands == 1 and result.summary == "ready"


def test_text_can_follow_a_role_and_whitespace_and_end_with_usage(monkeypatch):
    result = plan(monkeypatch, ROLE + BLANK + COMMAND + USAGE + END)
    assert result.status == "done" and result.commands == 1 and result.summary == "ready"


def test_stopping_before_the_first_token_is_not_a_model_failure(monkeypatch):
    result = plan(monkeypatch, END, stop=True)
    assert result.status == "stopped" and result.summary == "user stop"
    assert not result.failed_model
