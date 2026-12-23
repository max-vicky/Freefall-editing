"""OpenCode Go gateway (OpenAI Chat Completions), streamed.

The Go gateway (`https://opencode.ai/inference/go/v1`) authenticates with
`OPENCODE_API_KEY` and requires a stable conversation id in
`x-opencode-session` on every request.
"""

from __future__ import annotations

import uuid

from .base import ProviderError
from .openai_compatible import OpenAICompatibleProvider


class OpenCodeGoProvider(OpenAICompatibleProvider):
    vendor = "opencode-go"

    def __init__(self, model: str, api_key: str | None, base_url: str, *, session_id: str | None = None):
        super().__init__(model, api_key, base_url)
        self._session_id = session_id or uuid.uuid4().hex

    def headers(self) -> dict[str, str]:
        if not self._key:
            raise ProviderError("no OpenCode API key (set OPENCODE_API_KEY)")
        h = super().headers()
        h["x-opencode-session"] = self._session_id
        return h


def create(model: str, config) -> OpenCodeGoProvider:
    return OpenCodeGoProvider(model, config.api_key("opencode-go"), config.base_url("opencode-go"))
