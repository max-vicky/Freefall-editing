"""A disposable image challenge for planner diagnostics."""

import random
from io import BytesIO

from PIL import Image

from ..types import Frame

PROMPT = (
    "Name the four vertical stripes in this image from left to right. "
    "Use only red, green, blue, yellow, black or white. Reply with four color names separated by spaces."
)


def challenge() -> tuple[Frame, list[str]]:
    colors = random.sample(("red", "green", "blue", "yellow", "black", "white"), k=4)
    image = Image.new("RGB", (256, 256))
    for i, color in enumerate(colors):
        image.paste(color, (i * 64, 0, (i + 1) * 64, 256))
    buffer = BytesIO()
    image.save(buffer, format="JPEG")
    return Frame(buffer.getvalue(), *image.size, t=0), colors


def matches(reply: str, colors: list[str]) -> bool:
    return reply.strip().lower().rstrip(".").replace(",", " ").split() == colors
