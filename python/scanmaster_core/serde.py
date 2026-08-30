"""Generic dataclass <-> camelCase-dict (de)serialization.

Mirrors the Rust `scanmaster-core` crate's `#[serde(rename_all =
"camelCase", default)]` convention on every DOM type, so Python's on-disk
JSON representation matches what the Rust/C# versions already write (and
what real users' existing .smdx files already contain) - field-for-field,
not just "some JSON shape or other". `default` in serde means "a field
missing from the JSON gets the type's own default, not an error" - the
`from_dict` side below does the same via each field's dataclass default.

Deliberately generic (introspects dataclass fields via `dataclasses`/
`typing`) rather than hand-written per type: every DOM type added later
gets this for free, and it can't drift out of sync with a hand-maintained
per-type mapping the way two independent implementations could.
"""

from __future__ import annotations

import dataclasses
import typing
from enum import Enum


def to_camel(snake: str) -> str:
    """`block_kind` -> `blockKind`, matching serde's `rename_all = "camelCase"`."""
    first, *rest = snake.split("_")
    return first + "".join(p.title() for p in rest)


def to_camel_dict(obj):
    """Recursively converts a dataclass instance (or list/dict/Enum/plain
    value) into a plain JSON-able structure with camelCase keys."""
    if dataclasses.is_dataclass(obj) and not isinstance(obj, type):
        out = {}
        for f in dataclasses.fields(obj):
            if f.metadata.get("skip"):
                continue
            out[to_camel(f.name)] = to_camel_dict(getattr(obj, f.name))
        return out
    if isinstance(obj, Enum):
        return obj.value
    if isinstance(obj, (list, tuple)):
        return [to_camel_dict(v) for v in obj]
    if isinstance(obj, dict):
        return {k: to_camel_dict(v) for k, v in obj.items()}
    return obj


def _unwrap_optional(tp):
    """`Optional[X]` (i.e. `Union[X, None]`) -> `X`; anything else -> as-is."""
    if typing.get_origin(tp) is typing.Union:
        args = [a for a in typing.get_args(tp) if a is not type(None)]
        if len(args) == 1:
            return args[0]
    return tp


def from_camel_dict(cls, data: dict):
    """Reconstructs a dataclass instance of `cls` from a camelCase dict -
    the inverse of `to_camel_dict`. Missing keys fall back to the
    dataclass's own field default (matching serde's `default`), rather
    than raising, so old/short JSON from an earlier schema version still
    loads.
    """
    if data is None:
        return None
    hints = typing.get_type_hints(cls)
    kwargs = {}
    for f in dataclasses.fields(cls):
        if f.metadata.get("skip"):
            continue
        key = to_camel(f.name)
        if key not in data:
            continue  # let the dataclass's own default apply
        raw = data[key]
        field_type = _unwrap_optional(hints.get(f.name, type(raw)))
        kwargs[f.name] = _convert_value(field_type, raw)
    return cls(**kwargs)


def _convert_value(field_type, raw):
    if raw is None:
        return None
    origin = typing.get_origin(field_type)
    if dataclasses.is_dataclass(field_type):
        return from_camel_dict(field_type, raw)
    if isinstance(field_type, type) and issubclass(field_type, Enum):
        return field_type(raw)
    if origin in (list,):
        (item_type,) = typing.get_args(field_type) or (object,)
        item_type = _unwrap_optional(item_type)
        return [_convert_value(item_type, v) for v in raw]
    if origin in (dict,):
        args = typing.get_args(field_type)
        val_type = _unwrap_optional(args[1]) if len(args) == 2 else object
        return {k: _convert_value(val_type, v) for k, v in raw.items()}
    return raw
