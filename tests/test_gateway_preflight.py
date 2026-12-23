import asyncio
import json

import httpx
import pytest

from freefall import cli
from freefall.config import CWD_CONFIG_UNTRUSTED, Config
from freefall.providers import _http, gateway, get_provider, vision_probe
from freefall.providers.base import Frame, Message
from freefall.safety import egress


@pytest.fixture
def transport(monkeypatch):
    clients = []

    def install(handler):
        client = httpx.AsyncClient(transport=httpx.MockTransport(handler))
        clients.append(client)
        monkeypatch.setattr(_http, "client", lambda _url: client)

    yield install
    for client in clients:
        asyncio.run(client.aclose())


def sse(*events):
    body = "".join(f"data: {json.dumps(event)}\n\n" for event in events)
    return httpx.Response(200, text=body, headers={"content-type": "text/event-stream"})


@pytest.mark.parametrize("vendor", ["magpie", "cc-switch"])
def test_preflight_and_serve_use_the_same_loopback_route(monkeypatch, transport, capsys, tmp_path, vendor):
    spec = f"{vendor}:group/vision"
    port = 9325
    frame = Frame(b"fixture-image", 256, 256, t=0)
    colors = ["red", "green", "blue", "white"]
    monkeypatch.setattr(vision_probe, "challenge", lambda: (frame, colors))
    monkeypatch.setenv("MAGPIE_GATEWAY_API_KEY", "gateway-fixture")
    monkeypatch.setenv("ANTHROPIC_API_KEY", "anthropic-fixture")
    monkeypatch.setenv("FREEFALL_ANTHROPIC_BASE_URL", "https://configured.invalid/v1")
    monkeypatch.setenv("FREEFALL_OPENAI_COMPATIBLE_BASE_URL", "https://configured.invalid/v1")
    monkeypatch.setenv("FREEFALL_PROVIDER", f"{vendor}:different-from-environment")
    monkeypatch.setenv("FREEFALL_GATEWAY_PORT", "9244")
    config_path = tmp_path / "config.toml"
    config_path.write_text(f'provider = "{vendor}:different-from-file"\ngateway_port = 9199\n', encoding="utf-8")
    requests = []

    def route(request):
        requests.append(request)
        payload = json.loads(request.content)
        assert payload["model"] == "group/vision" and payload["stream"]
        if vendor == "magpie":
            assert str(request.url) == f"http://127.0.0.1:{port}/v1/chat/completions"
            assert request.headers["authorization"] == "Bearer gateway-fixture"
            assert payload["messages"][0]["content"][0]["image_url"]["url"] == frame.data_url()
            return sse({"choices": [{"delta": {"content": "red green blue white"}}]})
        assert str(request.url) == f"http://127.0.0.1:{port}/v1/messages"
        assert request.headers["x-api-key"] == "PROXY_MANAGED"
        assert payload["messages"][0]["content"][0]["source"]["data"] == frame.b64()
        return sse(
            {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Red, green, blue, white."}},
            {"type": "message_stop"},
        )

    transport(route)
    assert cli.main(["gateway-check", "--provider", spec, "--gateway-port", str(port)]) == 0
    assert json.loads(capsys.readouterr().out) == {"result": "ready"}
    args = cli.build_parser().parse_args(
        ["serve", "--provider", spec, "--gateway-port", str(port), "--config", str(config_path)]
    )
    cfg = cli._config_from_args(args)
    assert cfg.provider == spec and cfg.gateway_port == port
    planner = get_provider(cfg.provider, cfg)

    async def plan():
        return "".join([text async for text in planner.stream([Message("user", "test run")], images=(frame,))])

    assert vision_probe.matches(asyncio.run(plan()), colors)
    assert len(requests) == 2 and requests[0].url == requests[1].url


@pytest.mark.parametrize(
    ("status", "result"), [(401, "auth"), (403, "auth"), (404, "route"), (429, "limit"), (400, "request")]
)
def test_gateway_preflight_reports_failure_without_echoing_provider_body(transport, capsys, status, result):
    transport(lambda _r: httpx.Response(status, json={"error": {"message": "private upstream body"}}))
    assert cli.main(["gateway-check", "--provider", "magpie:example"]) == 1
    assert json.loads(capsys.readouterr().out) == {"result": result}


def test_successful_text_stream_cannot_pass_image_preflight(transport, capsys):
    transport(lambda _r: sse({"choices": [{"delta": {"content": "ok"}}]}))
    assert cli.main(["gateway-check", "--provider", "magpie:example"]) == 1
    assert json.loads(capsys.readouterr().out) == {"result": "image"}


def test_connection_error_is_distinct_from_rejected_model(transport, capsys):
    def refused(_request):
        raise httpx.ConnectError("connection refused")

    transport(refused)
    assert cli.main(["gateway-check", "--provider", "cc-switch:alias"]) == 1
    assert json.loads(capsys.readouterr().out) == {"result": "connection"}


def test_gateway_preflight_times_out_even_if_the_connection_stays_open(transport):
    async def stall(_request):
        await asyncio.Event().wait()

    transport(stall)
    assert asyncio.run(gateway.check("magpie:example", 3425, timeout=0.01)) == "timeout"


def test_gateway_is_not_an_offline_egress_exception():
    assert "gateway_port" in CWD_CONFIG_UNTRUSTED
    with pytest.raises(ValueError, match="not allowed"):
        egress.check("provider", "magpie:example", Config())
    assert egress.check("provider", "magpie:example", Config(provider="magpie:example")) == "magpie:example"
