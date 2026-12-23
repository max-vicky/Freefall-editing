"""`freefall key-check`: the app asks the provider before it saves a key."""

import io
import json

import httpx
import pytest

from freefall import cli, key_check
from freefall.config import Config

KEY = "<TEST_KEY>"


def _answer(status, seen=None):
    def handle(request):
        if seen is not None:
            seen.append(request)
        return httpx.Response(status, headers={"location": "https://elsewhere.example/"})

    return httpx.MockTransport(handle)


def test_the_cli_and_the_routes_offer_the_same_vendors():
    assert set(cli.KEY_CHECK_VENDORS) == set(key_check.ROUTES)


@pytest.mark.parametrize(
    "status, expected",
    [(200, "valid"), (401, "refused"), (403, "refused"), (400, "refused"), (402, "limited"), (429, "limited"),
     (302, "unreachable"), (404, "unreachable"), (500, "unreachable")],
)  # fmt: skip
def test_a_status_is_a_verdict(status, expected):
    assert key_check.check("gemini", KEY, Config(), _answer(status)) == expected


@pytest.mark.parametrize(
    "vendor, url, header, value",
    [
        ("openai", "https://api.openai.com/v1/models", "authorization", f"Bearer {KEY}"),
        ("anthropic", "https://api.anthropic.com/v1/models", "x-api-key", KEY),
        ("gemini", "https://generativelanguage.googleapis.com/v1beta/models", "x-goog-api-key", KEY),
        ("openrouter", "https://openrouter.ai/api/v1/key", "authorization", f"Bearer {KEY}"),
        ("deepseek", "https://api.deepseek.com/models", "authorization", f"Bearer {KEY}"),
    ],
)
def test_each_key_goes_only_to_its_own_company_in_a_header(vendor, url, header, value):
    seen = []
    assert key_check.check(vendor, f" {KEY}\n", Config(), _answer(200, seen)) == "valid"
    assert [str(r.url) for r in seen] == [url]
    assert seen[0].headers[header] == value and seen[0].method == "GET"


def test_a_redirect_never_carries_the_key_on():
    seen = []
    key_check.check("anthropic", KEY, Config(), _answer(307, seen))
    assert len(seen) == 1


def test_no_connection_is_unreachable():
    def down(request):
        raise httpx.ConnectError("offline", request=request)

    assert key_check.check("openai", KEY, Config(), httpx.MockTransport(down)) == "unreachable"


def test_a_custom_base_url_that_cannot_confirm_is_not_verified(monkeypatch):
    monkeypatch.setenv("FREEFALL_OPENAI_BASE_URL", "https://gateway.example/v1")
    assert key_check.check("openai", KEY, Config(), _answer(404)) == "not-verified"
    assert key_check.check("openai", KEY, Config(), _answer(401)) == "refused"


def test_a_base_url_the_brain_refuses_never_gets_the_key(monkeypatch):
    monkeypatch.delenv("FREEFALL_ALLOW_CLEARTEXT_BASE_URL", raising=False)
    monkeypatch.setenv("FREEFALL_OPENAI_BASE_URL", "http://gateway.example/v1")
    seen = []
    assert key_check.check("openai", KEY, Config(), _answer(200, seen)) == "not-verified"
    assert seen == []


@pytest.mark.parametrize("bad", ["", "  ", "a\nb", "sleutel\u00e9", "x" * 5000])
def test_what_cannot_be_a_key_is_refused_without_a_request(bad):
    seen = []
    assert key_check.check("openai", bad, Config(), _answer(200, seen)) == "refused"
    assert seen == []


def test_the_command_reads_stdin_and_prints_only_the_verdict(monkeypatch, capsys, tmp_path):
    monkeypatch.setenv("FREEFALL_DATA_DIR", str(tmp_path))
    monkeypatch.setattr(cli.sys, "stdin", io.StringIO(KEY + "\n"))
    got = []
    monkeypatch.setattr(key_check, "check", lambda vendor, key, cfg: got.append((vendor, key.strip())) or "valid")
    assert cli.main(["key-check", "--provider", "anthropic"]) == 0
    out = capsys.readouterr()
    assert json.loads(out.out) == {"verdict": "valid"}
    assert got == [("anthropic", KEY)] and KEY not in out.out + out.err
