"""Typed text never reaches a file or a log: only its length and a kind.

The brain types values for the running task (a search, a reply, a password
after the user said yes, a card number) and keeps them in memory while it
needs them. Every log goes through `scrub` first: the run logs
(runs/*.jsonl), task notes written to tasks.sqlite, and the brain's console
output, which the app keeps as brain.log. Task titles are the user's own
requests and are never scrubbed: a task is re-run from its title. `scrub`
replaces

1. the text of every type line in a string, quoted (`type "..."`,
   `type #N "..."`, `write "..."`) anywhere, unquoted (`type x`,
   `type: x`) where a command line stands, also a line that was refused, and
2. every value this brain typed or was asked to type (the parser and the
   instant commands call `remember`), wherever it appears: a done summary,
   an error, a decider's reason,

with `[typed 12 chars: text]`. The kind is `password` for a password field,
`credential` for a line the credentials rule asked about, `payment` for one
the payments rule asked about, `card number` for 13 to 19 digits that pass
the card checksum, and `text` otherwise. The values are held in this
process's memory only, the newest `MAX_VALUES`, and are never written.
"""

from __future__ import annotations

import json
import re
import sys
import threading
from collections import OrderedDict
from collections.abc import Iterable
from typing import Any, TextIO

MAX_VALUES = 512
# Values shorter than this are scrubbed only inside type lines: a two-letter
# value ("ok", "42") would also scrub every ordinary word or number like it.
MIN_VALUE_CHARS = 3
# Values shorter than this are scrubbed only as a whole word, so a typed
# "done" does not eat the middle of "undone". Longer ones go wherever they are.
WORD_ONLY_BELOW = 6
KINDS = ("text", "payment", "credential", "password", "card number")  # weakest first

_lock = threading.Lock()
_values: OrderedDict[str, str] = OrderedDict()
_pattern: re.Pattern[str] | None = None
_form_meta: dict[str, tuple[int, str]] = {}

_QUOTES = {'"': '"', "'": "'", "“": "”", "”": "”", "‘": "’", "’": "’", "`": "`"}
_ESCAPES = {"n": "\n", "t": "\t", "r": "\r", '"': '"', "'": "'", "\\": "\\"}
# type / write, an optional element id, a space or a colon, then a quote.
# The space or colon keeps a JSON key ("type": "object") out.
_TYPE_START = re.compile(r"""\b(type|write)(\s*#\s*\d+)?(?:\s+|\s*:\s*)(["'“”‘’`])""", re.I)
# The unquoted forms the parser also takes (`type hunter2`, `type: hunter2`,
# `type #3 hunter2`), lowercase like a command, where a command line stands:
# at the start of a line (after bullets), after ": " (a summary, an error) or
# after two spaces (a printed command, a table column).
_TYPE_BARE = re.compile(
    r"""(?:^|(?<=: )|(?<=  ))([\s>*`-]*)(type|write)(\s*#\s*\d+)?(?:\s*:\s*|\s+)(?![\[#"'“”‘’`])([^\r\n]+)""", re.M
)
_PLACEHOLDER = re.compile(r"\[typed \d+ chars?: [a-z ]+\]")
_LINE_SPLIT = re.compile(r"[^\r\n]+(?:\r\n|\n|\r)?|(?:\r\n|\n|\r)")
_SUFFIX_DELIMS = frozenset("),;]}':")
_AFTER_SPACE_DELIMS = frozenset("(,;)]}:")


def kind_of(value: str, hint: str = "text") -> str:
    """The kind a placeholder names: a card number by its shape, else `hint`."""
    digits = re.sub(r"[\s-]", "", value)
    if 13 <= len(digits) <= 19 and digits.isdigit() and _luhn(digits):
        return "card number"
    return hint if hint in KINDS else "text"


def _luhn(digits: str) -> bool:
    total = 0
    for i, ch in enumerate(reversed(digits)):
        d = int(ch)
        if i % 2:
            d = d * 2 - 9 if d > 4 else d * 2
        total += d
    return total % 10 == 0


def placeholder(value: str, kind: str | None = None) -> str:
    """`[typed 12 chars: text]`: what is kept of a typed value."""
    n = len(value)
    return f"[typed {n} char{'' if n == 1 else 's'}: {kind or _known_kind(value)}]"


def _known_kind(value: str) -> str:
    with _lock:
        hint = _values.get(value, "text")
    return kind_of(value, hint)


def remember(value: Any, kind: str = "text") -> None:
    """Scrub `value` from everything written from now on. A stronger kind
    (a password) replaces a weaker one (text) for the same value."""
    global _pattern, _form_meta
    if not isinstance(value, str) or not value:
        return
    kind = kind if kind in KINDS else "text"
    with _lock:
        old = _values.pop(value, None)
        if old is not None and KINDS.index(old) > KINDS.index(kind):
            kind = old
        _values[value] = kind
        while len(_values) > MAX_VALUES:
            _values.popitem(last=False)
        _pattern = None
        _form_meta = {}


def forget_all() -> None:
    """Drop every remembered value (tests)."""
    global _pattern, _form_meta
    with _lock:
        _values.clear()
        _pattern = None
        _form_meta = {}


def _escaped_forms(value: str) -> tuple[str, ...]:
    """JSON/command-escaped forms of `value` when they differ from `value`."""
    if value.isascii() and value.isprintable() and "\\" not in value and '"' not in value:
        return ()
    forms: list[str] = []
    for ensure_ascii in (False, True):
        esc = json.dumps(value, ensure_ascii=ensure_ascii)[1:-1]
        if esc != value and esc not in forms:
            forms.append(esc)
    return tuple(forms)


def _unescape_quoted(body: str, quote: str) -> str:
    """Unescape the escapes `commands._unquote` reads so lengths and remembered
    kinds match the typed value."""
    if quote == "`" or "\\" not in body:
        return body
    out: list[str] = []
    i = 0
    n = len(body)
    while i < n:
        ch = body[i]
        if ch == "\\" and i + 1 < n and body[i + 1] in _ESCAPES:
            out.append(_ESCAPES[body[i + 1]])
            i += 2
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def _value_pattern() -> tuple[re.Pattern[str], dict[str, tuple[int, str]]]:
    global _pattern, _form_meta
    with _lock:
        if _pattern is None:
            meta: dict[str, tuple[int, str]] = {}
            word_only: dict[str, bool] = {}
            for v, hint in _values.items():
                if len(v) < MIN_VALUE_CHARS:
                    continue
                entry = (len(v), kind_of(v, hint))
                short = len(v) < WORD_ONLY_BELOW
                meta[v] = entry
                word_only[v] = short
                for esc in _escaped_forms(v):
                    if esc not in meta:
                        meta[esc] = entry
                        word_only[esc] = short
            parts = []
            # Longest first, so a value that holds a shorter one is replaced whole.
            for form in sorted(meta, key=len, reverse=True):
                e = re.escape(form)
                parts.append(rf"(?<!\w){e}(?!\w)" if word_only[form] else e)
            _pattern = re.compile("|".join(parts)) if parts else re.compile(r"(?!)")
            _form_meta = meta
        return _pattern, _form_meta


def _unescaped_quotes(line: str, start: int, end: int, close: str, escapes: bool) -> list[int]:
    qs: list[int] = []
    j = start
    while j < end:
        if escapes and line[j] == "\\" and j + 1 < end:
            j += 2
            continue
        if line[j] == close:
            qs.append(j)
        j += 1
    return qs


def _is_word_char(ch: str) -> bool:
    return ch.isalnum() or ch == "_"


def _is_suffix_boundary(line: str, pos: int, limit: int) -> bool:
    if pos >= limit:
        return True
    ch = line[pos]
    if ch in _SUFFIX_DELIMS:
        return True
    if ch.isspace():
        k = pos
        while k < limit and line[k].isspace():
            k += 1
        return k >= limit or line[k] in _AFTER_SPACE_DELIMS
    return False


def _scrub_quoted_line(line: str) -> str:
    body = line.rstrip("\r\n")
    ending = line[len(body) :]
    end_idx = len(body)
    out: list[str] = []
    pos = 0
    next_match = _TYPE_START.search(body, pos)
    while next_match is not None:
        m = next_match
        out.append(body[pos : m.start()])
        verb, el, quote = m.group(1), m.group(2) or "", m.group(3)
        close = _QUOTES.get(quote, quote)
        escapes = quote != "`"
        start = m.end()
        # First unescaped closing quote on this line (skipping backslash escapes).
        q0: int | None = None
        j = start
        while j < end_idx:
            if escapes and body[j] == "\\" and j + 1 < end_idx:
                j += 2
                continue
            if body[j] == close:
                q0 = j
                break
            j += 1
        if q0 is None:
            raw_val = body[start:end_idx]
            tail_start = end_idx
            next_match = None
        else:
            later = _TYPE_START.search(body, q0 + 1)
            limit = later.start() if later is not None else end_idx
            rest_qs = _unescaped_quotes(body, q0 + 1, limit, close, escapes)
            at_boundary = q0 + 1 >= limit or not _is_word_char(body[q0 + 1])
            if not rest_qs:
                if at_boundary:
                    raw_val, tail_start = body[start:q0], q0 + 1
                else:
                    # Mid-word unescaped quote with no closing quote after it
                    # (e.g. `type "Tr0ub4"dor`): fail closed so nothing leaks.
                    raw_val, tail_start = body[start:limit], limit
            elif (
                len(rest_qs) % 2 == 0
                and at_boundary
                and (later is not None or _is_suffix_boundary(body, q0 + 1, limit))
            ):
                # Paired quotes in a suffix such as `(field "Password")` or before a
                # later `type` on the same line: stop at the first closing quote.
                raw_val, tail_start = body[start:q0], q0 + 1
            else:
                # Odd unescaped quotes (e.g. `type "Tr0ub4"dor"`): fail closed to
                # the last quote before any later command so nothing leaks.
                close_pos = rest_qs[-1]
                raw_val, tail_start = body[start:close_pos], close_pos + 1
            next_match = (
                later if later is not None and later.start() >= tail_start else _TYPE_START.search(body, tail_start)
            )
        unescaped = _unescape_quoted(raw_val, quote)
        if _PLACEHOLDER.fullmatch(unescaped.strip()):
            out.append(body[m.start() : tail_start])
        else:
            out.append(f"{verb}{el} {placeholder(unescaped)}")
        pos = tail_start
    out.append(body[pos:])
    out.append(ending)
    return "".join(out)


def scrub(text: Any) -> Any:
    """`text` with every typed value replaced by its placeholder. Anything
    that is not a string comes back as it is."""
    if not isinstance(text, str) or not text:
        return text
    out = "".join(_scrub_quoted_line(m.group(0)) for m in _LINE_SPLIT.finditer(text))
    out = _TYPE_BARE.sub(lambda m: f"{m.group(1)}{m.group(2)}{m.group(3) or ''} {placeholder(m.group(4))}", out)
    pattern, form_meta = _value_pattern()
    if pattern.pattern != "(?!)":

        def _replace(m: re.Match[str]) -> str:
            matched = m.group(0)
            info = form_meta.get(matched)
            if info is not None:
                n, kind = info
                return f"[typed {n} char{'' if n == 1 else 's'}: {kind}]"
            return placeholder(matched)

        out = pattern.sub(_replace, out)
    return out


class ScrubbedStream:
    """A text stream that scrubs what is written to it, then passes it on."""

    def __init__(self, inner: TextIO):
        self._inner = inner

    def write(self, s: str) -> int:
        self._inner.write(scrub(s))
        return len(s)

    def writelines(self, lines: Iterable[str]) -> None:
        for line in lines:
            self.write(line)

    def __getattr__(self, name: str) -> Any:
        return getattr(self._inner, name)


def scrub_console() -> None:
    """Scrub everything this process prints on stdout and stderr (the brain
    the app starts: its output is brain.log). Safe to call twice."""
    for name in ("stdout", "stderr"):
        stream = getattr(sys, name)
        if stream is not None and not isinstance(stream, ScrubbedStream):
            setattr(sys, name, ScrubbedStream(stream))


def scrub_obj(obj: Any, keep: frozenset[str] = frozenset()) -> Any:
    """`scrub` on every string in nested dicts, lists and tuples. Dict keys
    and the values of the keys in `keep` stay as they are."""
    if isinstance(obj, str):
        return scrub(obj)
    if isinstance(obj, dict):
        return {k: (v if k in keep else scrub_obj(v)) for k, v in obj.items()}
    if isinstance(obj, (list, tuple)):
        return [scrub_obj(v) for v in obj]
    return obj
