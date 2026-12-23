"""Loopback planners that can forward requests to an upstream model."""

from __future__ import annotations

import asyncio
import os
from contextlib import aclosing
from typing import AsyncGenerator, Literal, cast

import httpx

from ..config import Config, split_spec
from . import get_provider, vision_probe
from ._http import aclose_all
from .anthropic import AnthropicProvider
from .base import Message, Provider, ProviderError
from .openai_compatible import OpenAICompatibleProvider

DEFAULT_PORTS = {"magpie": 3425, "cc-switch": 15721}
MAGPIE_TOKEN_ENV = "MAGPIE_GATEWAY_API_KEY"
Check = Literal["ready", "invalid", "connection", "auth", "limit", "route", "request", "image", "timeout"]


def create(model: str, config: Config, *, vendor: str) -> Provider:
    port = config.gateway_port or DEFAULT_PORTS[vendor]
    if not 1 <= port <= 65535:
        raise ValueError("gateway port must be between 1 and 65535")
    # Use only the approved loopback address and the gateway's own token. A
    # vendor key or base_url from another profile never reaches this route.
    url = f"http://127.0.0.1:{port}/v1"
    if vendor == "magpie":
        return OpenAICompatibleProvider(model, os.environ.get(MAGPIE_TOKEN_ENV) or "magpie", url, vendor=vendor)
    provider = AnthropicProvider(model, "PROXY_MANAGED", url)
    provider.name = f"{vendor}:{model}"
    return provider


async def check(spec: str, port: int, *, timeout: float = 20) -> Check:
    """One bounded request through the same adapter used by the planner."""
    vendor, model = split_spec(spec)
    if vendor not in DEFAULT_PORTS or not model or len(spec) > 256 or any(c.isspace() for c in model):
        return "invalid"
    try:
        provider = get_provider(spec, Config(gateway_port=port))
    except ValueError:
        return "invalid"
    frame, colors = vision_probe.challenge()
    text = ""
    # Both gateway adapters yield from async generators, so an early reply
    # failure can close the stream immediately.
    chunks = cast(
        AsyncGenerator[str, None],
        provider.stream([Message("user", vision_probe.PROMPT)], images=(frame,), max_tokens=128),
    )
    try:
        async with asyncio.timeout(timeout), aclosing(chunks) as stream:
            async for chunk in stream:
                text += chunk
                if len(text) > 256:
                    return "image"
    except (TimeoutError, httpx.TimeoutException):
        return "timeout"
    except httpx.ConnectError:
        return "connection"
    except ProviderError as exc:
        match exc.status:
            case 401 | 403:
                return "auth"
            case 402 | 429:
                return "limit"
            case 404 | 405:
                return "route"
            case _:
                return "request"
    except (httpx.HTTPError, ValueError):
        return "request"
    finally:
        await aclose_all()
    return "ready" if vision_probe.matches(text, colors) else "image"
