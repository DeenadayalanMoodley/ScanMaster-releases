"""Data model for the 8 optional voice DSP effects - direct port of
`ScanMaster.Core/Speech/VoiceEffects.cs`. Two-layer design, ported
exactly:

  EffectSelection    - what a speech profile / element style actually
                        stores: per effect type, just "enabled?" + "which
                        named preset?". Always reflects the CURRENT
                        preset definition (presets are editable), not a
                        frozen snapshot of parameters at save time.
  VoiceEffectSettings - the fully-resolved parameter bundle the DSP
                        chain (effects_chain.py) actually consumes.
                        Built by resolving an EffectSelection's preset
                        names against PreferencesDb's effect_presets
                        table (see effect_presets.py).

Each effect's own parameter set is persisted (as JSON) inside a
PreferencesDb effect_presets row, keyed by effect type + preset name -
same real architecture as the C# original.
"""

from __future__ import annotations

import json
from dataclasses import asdict, dataclass, fields
from enum import Enum
from typing import Dict, List, Optional, Type, TypeVar

T = TypeVar("T")


class EffectType(str, Enum):
    REVERB = "Reverb"
    ECHO = "Echo"
    COMPRESSION = "Compression"
    CHORUS = "Chorus"
    DISTORTION = "Distortion"
    FLANGER = "Flanger"
    GARGLE = "Gargle"
    EQUALIZER = "Equalizer"


ALL_EFFECT_TYPES: List[EffectType] = [
    EffectType.REVERB, EffectType.ECHO, EffectType.COMPRESSION, EffectType.CHORUS,
    EffectType.DISTORTION, EffectType.FLANGER, EffectType.GARGLE, EffectType.EQUALIZER,
]


# ── Per-effect parameter records (what a preset row actually stores) ───────


@dataclass
class ReverbParams:
    Mix: float = 0.3
    RoomSize: float = 0.5


@dataclass
class EchoParams:
    DelayMs: float = 250.0
    Feedback: float = 0.35
    Mix: float = 0.3


@dataclass
class CompressionParams:
    ThresholdDb: float = -18.0
    Ratio: float = 3.0


@dataclass
class ChorusParams:
    Mix: float = 0.3
    DepthMs: float = 4.0
    RateHz: float = 1.0
    Feedback: float = 0.15


@dataclass
class DistortionParams:
    GainDb: float = 6.0
    Edge: float = 30.0


@dataclass
class FlangerParams:
    Mix: float = 0.4
    DepthMs: float = 2.5
    RateHz: float = 0.3
    Feedback: float = 0.4


@dataclass
class GargleParams:
    RateHz: float = 20.0
    SquareWave: bool = True


@dataclass
class EqualizerParams:
    """3-band EQ: low-shelf / peaking-mid / high-shelf, each independently
    gained - matches the C# original's own real, fixed band centres
    (200Hz/1kHz/4kHz), see effects_chain.py."""

    BassDb: float = 0.0
    MidDb: float = 0.0
    TrebleDb: float = 0.0


_PARAMS_CLASS_FOR_TYPE: Dict[EffectType, type] = {
    EffectType.REVERB: ReverbParams,
    EffectType.ECHO: EchoParams,
    EffectType.COMPRESSION: CompressionParams,
    EffectType.CHORUS: ChorusParams,
    EffectType.DISTORTION: DistortionParams,
    EffectType.FLANGER: FlangerParams,
    EffectType.GARGLE: GargleParams,
    EffectType.EQUALIZER: EqualizerParams,
}


def params_class_for(effect_type: EffectType) -> type:
    return _PARAMS_CLASS_FOR_TYPE[effect_type]


def params_from_json(effect_type: EffectType, params_json: str):
    cls = params_class_for(effect_type)
    raw = json.loads(params_json)
    field_names = {f.name for f in fields(cls)}
    return cls(**{k: v for k, v in raw.items() if k in field_names})


def params_to_json(params) -> str:
    return json.dumps(asdict(params))


# ── EffectSelection: what a speech profile / element style stores ──────────


@dataclass
class EffectSlot:
    enabled: bool = False
    preset_name: Optional[str] = None


@dataclass
class EffectSelection:
    """`slots` always has all 8 `EffectType` keys once constructed via
    `none()` - matching the C# original's own `Get`/`With` accessors
    always returning a real (possibly default) `EffectSlot`, never
    `None`, for every effect type."""

    slots: Dict[EffectType, EffectSlot]

    @staticmethod
    def none() -> "EffectSelection":
        return EffectSelection(slots={t: EffectSlot() for t in ALL_EFFECT_TYPES})

    def get(self, effect_type: EffectType) -> EffectSlot:
        return self.slots.get(effect_type, EffectSlot())

    def with_slot(self, effect_type: EffectType, slot: EffectSlot) -> "EffectSelection":
        new_slots = dict(self.slots)
        new_slots[effect_type] = slot
        return EffectSelection(slots=new_slots)

    @property
    def is_no_op(self) -> bool:
        return not any(self.get(t).enabled for t in ALL_EFFECT_TYPES)

    def to_json(self) -> str:
        return json.dumps({t.value: {"Enabled": s.enabled, "PresetName": s.preset_name} for t, s in self.slots.items()})

    @staticmethod
    def from_json(raw: Optional[str]) -> Optional["EffectSelection"]:
        if not raw or not raw.strip():
            return None
        try:
            data = json.loads(raw)
        except (ValueError, TypeError):
            return None
        sel = EffectSelection.none()
        for t in ALL_EFFECT_TYPES:
            entry = data.get(t.value)
            if isinstance(entry, dict):
                sel = sel.with_slot(t, EffectSlot(enabled=bool(entry.get("Enabled", False)), preset_name=entry.get("PresetName")))
        return sel


# ── VoiceEffectSettings: the resolved bundle the DSP chain consumes ────────


@dataclass
class VoiceEffectSettings:
    reverb_enabled: bool = False
    reverb: Optional[ReverbParams] = None
    echo_enabled: bool = False
    echo: Optional[EchoParams] = None
    compression_enabled: bool = False
    compression: Optional[CompressionParams] = None
    chorus_enabled: bool = False
    chorus: Optional[ChorusParams] = None
    distortion_enabled: bool = False
    distortion: Optional[DistortionParams] = None
    flanger_enabled: bool = False
    flanger: Optional[FlangerParams] = None
    gargle_enabled: bool = False
    gargle: Optional[GargleParams] = None
    equalizer_enabled: bool = False
    equalizer: Optional[EqualizerParams] = None

    @staticmethod
    def none() -> "VoiceEffectSettings":
        return VoiceEffectSettings()

    @property
    def is_no_op(self) -> bool:
        return not (
            self.reverb_enabled or self.echo_enabled or self.compression_enabled or self.chorus_enabled
            or self.distortion_enabled or self.flanger_enabled or self.gargle_enabled or self.equalizer_enabled
        )
