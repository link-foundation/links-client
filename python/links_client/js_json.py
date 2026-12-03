"""Serialize values exactly like JavaScript's ``JSON.stringify``.

Content names such as ``menu-item-<hash>`` hash the JSON text of an item, and
every client must derive the same name for the same item. ``json.dumps``
differs from ``JSON.stringify`` in two ways that change the hash:

- JavaScript lists integer-like keys (``"1"``, ``"10"``) first, in ascending
  order, and the other keys after them in insertion order;
- JavaScript writes numbers with ``Number.prototype.toString``: ``1`` for
  ``1.0``, ``1e-7`` for ``1e-07``, ``0`` for ``-0.0`` and ``null`` for NaN and
  the infinities.
"""

import json
from decimal import Decimal
from typing import Any, List, Set

__all__ = ["stringify"]

# JavaScript orders the keys that are array indices (0 .. 2**32 - 2) first
_ARRAY_INDEX_LIMIT = 2**32 - 1
# Integers above this are floats in JavaScript
_MAX_SAFE_INTEGER = 2**53


def _is_array_index(key: str) -> bool:
    if not (key.isascii() and key.isdigit()):
        return False
    if len(key) > 1 and key.startswith("0"):
        return False
    return int(key) < _ARRAY_INDEX_LIMIT


def _number(value: float) -> str:
    """Format a float like ``Number.prototype.toString`` (ECMAScript Number::toString)."""
    if value != value or value in (float("inf"), float("-inf")):
        return "null"
    if value == 0:
        return "0"
    if value < 0:
        return "-" + _number(-value)
    # repr() gives the shortest digits that read back as the same float, as JavaScript does
    _, digit_tuple, exponent = Decimal(repr(value)).as_tuple()
    digits = "".join(map(str, digit_tuple)).rstrip("0")
    exponent += len(digit_tuple) - len(digits)
    k = len(digits)
    n = exponent + k  # value == 0.<digits> * 10**n
    if k <= n <= 21:
        return digits + "0" * (n - k)
    if 0 < n <= 21:
        return digits[:n] + "." + digits[n:]
    if -6 < n <= 0:
        return "0." + "0" * -n + digits
    mantissa = digits if k == 1 else digits[0] + "." + digits[1:]
    power = n - 1
    return f"{mantissa}e{'+' if power >= 0 else '-'}{abs(power)}"


def _integer(value: int) -> str:
    if abs(value) <= _MAX_SAFE_INTEGER:
        return str(value)
    try:
        return _number(float(value))
    except OverflowError:
        return "null"


def _string(value: str) -> str:
    text = json.dumps(value, ensure_ascii=False)
    # JavaScript escapes lone surrogates; a Python str holds them as single code points
    return "".join(f"\\u{ord(char):04x}" if "\ud800" <= char <= "\udfff" else char for char in text)


def _key(key: Any) -> str:
    if isinstance(key, str):
        return key
    if key is None or isinstance(key, (bool, int, float)):
        return _scalar(key)
    raise TypeError(f"keys must be str, int, float, bool or None, not {type(key).__name__}")


def _scalar(value: Any) -> str:
    if value is None:
        return "null"
    if value is True:
        return "true"
    if value is False:
        return "false"
    if isinstance(value, int):
        return _integer(value)
    if isinstance(value, float):
        return _number(value)
    raise TypeError(f"Object of type {type(value).__name__} is not JSON serializable")


def _write(value: Any, out: List[str], active: Set[int]) -> None:
    if isinstance(value, str):
        out.append(_string(value))
        return
    if isinstance(value, dict):
        if id(value) in active:
            raise ValueError("Circular reference detected")
        active.add(id(value))
        entries = [(_key(key), item) for key, item in value.items()]
        indices = sorted((entry for entry in entries if _is_array_index(entry[0])), key=lambda e: int(e[0]))
        others = [entry for entry in entries if not _is_array_index(entry[0])]
        out.append("{")
        for position, (key, item) in enumerate(indices + others):
            if position:
                out.append(",")
            out.append(_string(key))
            out.append(":")
            _write(item, out, active)
        out.append("}")
        active.discard(id(value))
        return
    if isinstance(value, (list, tuple)):
        if id(value) in active:
            raise ValueError("Circular reference detected")
        active.add(id(value))
        out.append("[")
        for position, item in enumerate(value):
            if position:
                out.append(",")
            _write(item, out, active)
        out.append("]")
        active.discard(id(value))
        return
    out.append(_scalar(value))


def stringify(value: Any) -> str:
    """Return the text ``JSON.stringify(value)`` produces for the same data."""
    out: List[str] = []
    _write(value, out, set())
    return "".join(out)
