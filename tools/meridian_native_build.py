#!/usr/bin/env python3
"""Meridian local native mod compiler, .smod normalizer, and LAN build server.

Pure Python 3 standard library only (no third-party pip packages).

HTTP LAN build server protocol and incremental Android native staging flow
adapted from Starling (https://github.com/starling-client/starling, commit 5432370d57):
  packaging/android/mod_build_server.py
  packaging/android/native_build.sh
Copyright (c) 2026 Ludovic Marie and the Starling / Horizon contributors.
Licensed under the MIT License (see THIRD_PARTY_NOTICES.md).
"""

from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass, field
import datetime
import hashlib
import http.server
import io
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import tomllib
from typing import Any, Callable, Sequence
import urllib.error
import urllib.parse
import urllib.request
import zipfile

# Pinned horizon-mixins revision from crates/horizon-mod-package/src/mixins_tool.rs.
MIXINS_REV = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0"
MIXINS_PATCH_REL = Path("tools/mixins/narrow-reference-rule.patch")
MIXINS_PATCH_PREFIX = "52eaeef7cac1"
MIXINS_MIRROR_BASE = "https://dl.playhorizon.dev"
MIXINS_PREBUILT = {
    ("win32", "AMD64"): (
        "horizon-mixins-windows-x64.exe",
        "5eb81e37a712f0394e73b6d7bd13bff17bd182238511cb971486c6914aac892b",
    ),
    ("linux", "x86_64"): (
        "Horizon-Mixins-Linux-x64.tar.gz",
        "4f3ec9d24deaa626840cdd09eb821a5173f93a299fbaaf0b26408999cbe92d81",
    ),
    ("linux", "aarch64"): (
        "Horizon-Mixins-Linux-arm64.tar.gz",
        "8a46644a81c4da919bb3f4f1c5cb704fe830613398734f8edf6bc5d6b1e391c",
    ),
}
MIXINS_PATCHED_SRC = (
    f"horizon-mixins-{MIXINS_REV[:12]}-patched-{MIXINS_PATCH_PREFIX}-src.tar.gz",
    "ff9043eb685ac9e9e5f58d08b5b785e609828a18b4064c1c5b8d0c20b3abad72",
)

HORIZON_API_VERSION = "0.2"
DEFAULT_GAME_VERSION = "26.3"
DEFAULT_ABI = "arm64-v8a"
DEFAULT_ANDROID_MIN_SDK = 26
DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 7890

MAX_ARCHIVE_BYTES = 512 * 1024 * 1024
MAX_ARCHIVE_ENTRIES = 100_000
MAX_MANIFEST_BYTES = 32 * 1024 * 1024
MAX_BODY = 64 * 1024 * 1024
MAX_MODS = 16
MAX_QUEUE = 16

MOD_ID_RE = re.compile(r"^[a-z0-9_]{1,64}$")
JOB_ID_RE = re.compile(r"^[0-9a-f]{16,64}$")
BARE_TOML_KEY_RE = re.compile(r"^[A-Za-z0-9_-]+$")
HEX_40_RE = re.compile(r"^[0-9a-f]{40}$")

LEGACY_PATHS = frozenset({"horizon-native.json", "horizon-mixin.toml", "native", "rust"})
UNSUPPORTED_SUNRISE_FIELDS = ("served_by", "builtin", "library", "runtime", "serves_content")
CARGO_DEP_TABLES = (
    "dependencies",
    "dev-dependencies",
    "build-dependencies",
    "dev_dependencies",
    "build_dependencies",
)
SUNRISE_TO_HORIZON_PACKAGES = {
    "sunrise-mod-api": "horizon-mod-api",
    "sunrise-mod-points": "horizon-mod-points",
    "sunrise-internals": "horizon-internals",
}
SUNRISE_TO_HORIZON_CRATES = {
    "sunrise_mod_api": "horizon_mod_api",
    "sunrise_mod_points": "horizon_mod_points",
    "sunrise_internals": "horizon_internals",
}
IGNORED_MOD_DIRS = frozenset({".git", "target", ".horizon", ".sunrise"})

EXE_SUFFIX = ".exe" if sys.platform == "win32" else ""


class ModBuildError(Exception):
    """Raised when a mod archive, manifest, patch, or build step is invalid."""


class ModSecurityError(ModBuildError):
    """Raised when an archive contains zip-slip, symlinks, or oversized entries."""


@dataclass
class ModInfo:
    id: str
    name: str
    version: str
    side: str
    kind: str  # content | wasm | native-api | native-mixin | native-state
    source_format: str  # horizon | sunrise
    pinned_commit: str | None = None
    pinned_mixins: str | None = None
    mixins_count: int = 0
    states_count: int = 0
    internals_count: int = 0
    supported_modes: dict[str, bool] = field(default_factory=dict)
    issues: list[str] = field(default_factory=list)

    @property
    def has_mixins(self) -> bool:
        return self.kind in ("native-mixin", "native-state") or self.mixins_count > 0

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)


def repo_root(start: Path | None = None) -> Path:
    here = (start or Path(__file__).resolve()).resolve()
    if here.is_file():
        here = here.parent
    for candidate in (here, *here.parents):
        if (candidate / "Cargo.toml").is_file() and (candidate / "crates" / "meridian-android").is_dir():
            return candidate
    raise ModBuildError(f"Could not locate Meridian repository root from {here}")


def _validate_archive_entry_path(raw: str, is_dir: bool) -> list[str]:
    if not raw or "\\" in raw or ":" in raw or raw.startswith("/") or "\x00" in raw:
        raise ModSecurityError(f"Unsafe path in archive: {raw!r}")
    trimmed = raw.rstrip("/") if is_dir else raw
    if not trimmed:
        return []
    parts = trimmed.split("/")
    for part in parts:
        if part in ("", ".", ".."):
            raise ModSecurityError(f"Unsafe path component in archive: {raw!r}")
    return parts


def _read_zip_entries(source: Path | bytes) -> tuple[dict[str, bytes], set[str]]:
    """Safely read all regular files from a ZIP archive, enforcing size and path bounds."""
    if isinstance(source, (bytes, bytearray, memoryview)):
        size_bytes = len(source)
        opener: Any = io.BytesIO(source)
    else:
        path = Path(source)
        if not path.is_file():
            raise ModBuildError(f"Archive does not exist: {path}")
        size_bytes = path.stat().st_size
        opener = path
    if size_bytes > MAX_ARCHIVE_BYTES:
        raise ModSecurityError(f"Archive exceeds 512 MiB limit ({size_bytes} bytes)")

    files: dict[str, bytes] = {}
    seen_lower: set[str] = set()
    total_declared = 0
    total_read = 0

    try:
        with zipfile.ZipFile(opener, "r") as zf:
            infos = zf.infolist()
            if len(infos) > MAX_ARCHIVE_ENTRIES:
                raise ModSecurityError(f"Archive has too many entries ({len(infos)})")
            for info in infos:
                unix_mode = info.external_attr >> 16
                file_type = unix_mode & 0o170000
                if file_type == 0o120000:
                    raise ModSecurityError(f"Symlink is not allowed in archive: {info.filename!r}")
                if not info.is_dir() and file_type not in (0, 0o100000):
                    raise ModSecurityError(f"Non-regular file in archive: {info.filename!r}")
                parts = _validate_archive_entry_path(info.filename, info.is_dir())
                if info.is_dir() or not parts:
                    continue
                canonical = "/".join(parts)
                lower = canonical.lower()
                if lower in seen_lower:
                    raise ModSecurityError(f"Duplicate archive entry: {canonical}")
                seen_lower.add(lower)

                total_declared += info.file_size
                if total_declared > MAX_ARCHIVE_BYTES:
                    raise ModSecurityError("Archive unpacked size exceeds 512 MiB limit")

                remaining = MAX_ARCHIVE_BYTES - total_read
                with zf.open(info, "r") as member:
                    data = member.read(remaining + 1)
                if len(data) > remaining:
                    raise ModSecurityError("Archive unpacked bytes exceed 512 MiB limit")
                total_read += len(data)
                files[canonical] = data
    except zipfile.BadZipFile as exc:
        raise ModBuildError(f"Invalid ZIP archive: {exc}") from exc

    return files, seen_lower


def _detect_manifest_and_format(files: dict[str, bytes]) -> tuple[str, dict[str, Any]]:
    has_horizon = "horizon-mod.toml" in files
    has_sunrise = "sunrise-mod.toml" in files
    if has_horizon and has_sunrise:
        raise ModBuildError("Archive contains both horizon-mod.toml and sunrise-mod.toml")
    if not has_horizon and not has_sunrise:
        for name in files:
            parts = name.split("/")
            if len(parts) > 1 and parts[0] != "__MACOSX" and parts[-1] in ("horizon-mod.toml", "sunrise-mod.toml"):
                raise ModBuildError(f"Manifest must be at archive root, found nested {name}")
        raise ModBuildError("Archive is missing horizon-mod.toml or sunrise-mod.toml")

    for name in files:
        top = name.split("/", 1)[0]
        if top in LEGACY_PATHS:
            raise ModBuildError(f"Legacy .hnmod path is not supported: {name}")

    manifest_name = "sunrise-mod.toml" if has_sunrise else "horizon-mod.toml"
    raw = files[manifest_name]
    if len(raw) > MAX_MANIFEST_BYTES:
        raise ModSecurityError(f"{manifest_name} exceeds {MAX_MANIFEST_BYTES} bytes")
    try:
        text = raw.decode("utf-8")
        table = tomllib.loads(text)
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        raise ModBuildError(f"Invalid {manifest_name}: {exc}") from exc
    return ("sunrise" if has_sunrise else "horizon"), table


def _classify_mod(
    table: dict[str, Any],
    source_format: str,
    file_names: set[str],
) -> ModInfo:
    mod_id = str(table.get("id") or "")
    if not re.fullmatch(r"[a-z0-9_]{1,64}", mod_id) or re.fullmatch(
        r"(?:con|prn|aux|nul|com[1-9]|lpt[1-9])", mod_id
    ):
        raise ModBuildError(f"Invalid manifest `id`: {mod_id!r}")
    name = str(table.get("name") or mod_id)
    raw_version = table.get("version")
    version = str(raw_version) if raw_version is not None else ""
    if not re.fullmatch(r"[0-9][0-9A-Za-z.+-]*", version):
        raise ModBuildError(f"{mod_id}: invalid manifest `version`: {version!r}")
    side = str(table.get("side") or "both")
    if side not in ("client", "server", "both"):
        raise ModBuildError(f"{mod_id}: invalid manifest `side`: {side!r}")

    issues: list[str] = []
    if source_format == "sunrise":
        for bad_field in UNSUPPORTED_SUNRISE_FIELDS:
            if bad_field in table:
                issues.append(f"unsupported Sunrise field `{bad_field}`")

    native = table.get("native")
    wasm = table.get("wasm")
    internals = table.get("internals")
    internals_count = len(internals) if isinstance(internals, list) else 0

    pinned_commit: str | None = None
    pinned_mixins: str | None = None
    mixins_count = 0
    states_count = 0

    if isinstance(native, dict):
        pinned_commit = native.get("horizon") or native.get("sunrise")
        if pinned_commit is not None:
            pinned_commit = str(pinned_commit)
        raw_mixins_rev = native.get("mixins")
        if raw_mixins_rev is not None:
            pinned_mixins = str(raw_mixins_rev)

        mixin_rows = native.get("mixin") or []
        state_rows = native.get("state") or []
        bridge_rows = native.get("bridge") or []
        module_rows = native.get("module") or []
        loop_rows = native.get("loop") or []

        mixins_count = len(mixin_rows) if isinstance(mixin_rows, list) else 0
        states_count = len(state_rows) if isinstance(state_rows, list) else 0
        bridges_count = len(bridge_rows) if isinstance(bridge_rows, list) else 0
        modules_count = len(module_rows) if isinstance(module_rows, list) else 0
        loops_count = len(loop_rows) if isinstance(loop_rows, list) else 0

        if states_count > 0:
            kind = "native-state"
        elif mixins_count > 0 or bridges_count > 0 or modules_count > 0 or loops_count > 0:
            kind = "native-mixin"
        else:
            kind = "native-api"
    elif isinstance(wasm, dict) or "mod.wasm" in file_names:
        kind = "wasm"
    else:
        kind = "content"

    if issues:
        modes = {"wasm": False, "desktop": False, "android": False}
    elif kind == "content":
        modes = {"wasm": False, "desktop": True, "android": True}
    elif kind == "wasm":
        modes = {"wasm": True, "desktop": True, "android": True}
    elif kind == "native-api":
        modes = {"wasm": internals_count == 0, "desktop": True, "android": True}
    else:
        modes = {"wasm": False, "desktop": True, "android": True}

    return ModInfo(
        id=mod_id,
        name=name,
        version=version,
        side=side,
        kind=kind,
        source_format=source_format,
        pinned_commit=pinned_commit,
        pinned_mixins=pinned_mixins,
        mixins_count=mixins_count,
        states_count=states_count,
        internals_count=internals_count,
        supported_modes=modes,
        issues=issues,
    )


def inspect_archive(path: str | os.PathLike[str] | bytes) -> ModInfo:
    """Inspect a .hmod, .smod, or .zip archive safely and report its kind and mode support."""
    files, _ = _read_zip_entries(path if isinstance(path, (bytes, bytearray, memoryview)) else Path(path))
    source_format, table = _detect_manifest_and_format(files)
    return _classify_mod(table, source_format, set(files.keys()))


def inspect_path(path: str | os.PathLike[str]) -> ModInfo:
    """Inspect either a mod archive (.hmod/.smod/.zip) or an unpacked mod directory."""
    p = Path(path)
    if p.is_dir():
        has_h = (p / "horizon-mod.toml").is_file()
        has_s = (p / "sunrise-mod.toml").is_file()
        if has_h and has_s:
            raise ModBuildError(f"{p}: contains both horizon-mod.toml and sunrise-mod.toml")
        if not has_h and not has_s:
            raise ModBuildError(f"{p}: missing horizon-mod.toml or sunrise-mod.toml")
        manifest_path = p / ("sunrise-mod.toml" if has_s else "horizon-mod.toml")
        table = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        file_names = {
            rel.as_posix()
            for item in p.rglob("*")
            if item.is_file()
            for rel in [item.relative_to(p)]
            if not set(rel.parts).intersection(IGNORED_MOD_DIRS)
        }
        return _classify_mod(table, "sunrise" if has_s else "horizon", file_names)
    return inspect_archive(p)


def pad_semver(version: str | int) -> str:
    """Pad short versions like '1' -> '1.0.0' or '1.2' -> '1.2.0'."""
    text = str(version).strip()
    if not text:
        return "0.1.0"
    suffix = ""
    core = text
    for sep in ("-", "+"):
        if sep in core:
            idx = core.index(sep)
            suffix = core[idx:]
            core = core[:idx]
            break
    parts = core.split(".")
    if len(parts) == 1 and parts[0].isdigit():
        return f"{parts[0]}.0.0{suffix}"
    if len(parts) == 2 and all(p.isdigit() for p in parts):
        return f"{parts[0]}.{parts[1]}.0{suffix}"
    return text


def _rewrite_sunrise_strings(value: Any) -> Any:
    if isinstance(value, str):
        return (
            value.replace("sunrise_client::", "horizon_client::")
            .replace("sunrise_core::", "horizon_core::")
            .replace("crates/sunrise-", "crates/horizon-")
        )
    if isinstance(value, list):
        return [_rewrite_sunrise_strings(item) for item in value]
    if isinstance(value, dict):
        return {k: _rewrite_sunrise_strings(v) for k, v in value.items()}
    return value


def _rewrite_sunrise_rust_source(text: str) -> str:
    text = (
        text.replace("sunrise_client::", "horizon_client::")
        .replace("sunrise_core::", "horizon_core::")
        .replace("crates/sunrise-", "crates/horizon-")
    )
    for src_crate, dst_crate in SUNRISE_TO_HORIZON_CRATES.items():
        text = re.sub(rf"\b{src_crate}\b", dst_crate, text)
    return text


def _rewrite_cargo_dep_value(value: Any) -> Any:
    if isinstance(value, str):
        return value
    if not isinstance(value, dict):
        return value
    updated = dict(value)
    pkg = updated.get("package")
    if isinstance(pkg, str) and pkg in SUNRISE_TO_HORIZON_PACKAGES:
        updated["package"] = SUNRISE_TO_HORIZON_PACKAGES[pkg]
    dep_path = updated.get("path")
    if isinstance(dep_path, str):
        new_path = dep_path.replace(".sunrise/sdk/", ".horizon/sdk/")
        for old_pkg, new_pkg in SUNRISE_TO_HORIZON_PACKAGES.items():
            new_path = new_path.replace(old_pkg, new_pkg)
        updated["path"] = new_path
    return updated


def _rewrite_cargo_dep_table(table: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for key, val in table.items():
        new_key = SUNRISE_TO_HORIZON_PACKAGES.get(key, key)
        new_val = _rewrite_cargo_dep_value(val)
        if new_key in out and new_key != key:
            raise ModBuildError(f"Cargo.toml dependency conflict for {new_key}")
        out[new_key] = new_val
    return out


def _rewrite_cargo_toml(text: str, *, translate_sunrise: bool) -> str:
    cargo = tomllib.loads(text)
    if "package" in cargo and isinstance(cargo["package"], dict):
        pkg = dict(cargo["package"])
        if "version" in pkg:
            pkg["version"] = pad_semver(pkg["version"])
        cargo["package"] = pkg

    if translate_sunrise:
        for section in CARGO_DEP_TABLES:
            if section in cargo and isinstance(cargo[section], dict):
                cargo[section] = _rewrite_cargo_dep_table(cargo[section])
        if "target" in cargo and isinstance(cargo["target"], dict):
            targets: dict[str, Any] = {}
            for target_cfg, target_table in cargo["target"].items():
                if isinstance(target_table, dict):
                    updated_target = dict(target_table)
                    for section in CARGO_DEP_TABLES:
                        if section in updated_target and isinstance(updated_target[section], dict):
                            updated_target[section] = _rewrite_cargo_dep_table(updated_target[section])
                    targets[target_cfg] = updated_target
                else:
                    targets[target_cfg] = target_table
            cargo["target"] = targets

    return dump_toml(cargo)


def _format_toml_key(key: str) -> str:
    if BARE_TOML_KEY_RE.match(key):
        return key
    return _format_toml_str(key)


def _format_toml_str(value: str) -> str:
    escaped = (
        value.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\b", "\\b")
        .replace("\t", "\\t")
        .replace("\n", "\\n")
        .replace("\f", "\\f")
        .replace("\r", "\\r")
    )
    out = []
    for ch in escaped:
        code = ord(ch)
        if code < 0x20 or code == 0x7F:
            out.append(f"\\u{code:04x}")
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def _format_toml_inline(value: Any) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float):
        if value != value:
            return "nan"
        return repr(value)
    if isinstance(value, str):
        return _format_toml_str(value)
    if isinstance(value, (datetime.datetime, datetime.date, datetime.time)):
        return value.isoformat()
    if isinstance(value, list):
        return "[" + ", ".join(_format_toml_inline(item) for item in value) + "]"
    if isinstance(value, dict):
        items = ", ".join(f"{_format_toml_key(k)} = {_format_toml_inline(v)}" for k, v in value.items())
        return "{ " + items + " }" if items else "{}"
    raise TypeError(f"Unsupported TOML value type: {type(value).__name__}")


def _is_array_of_tables(value: Any) -> bool:
    return isinstance(value, list) and len(value) > 0 and all(isinstance(item, dict) for item in value)


def _emit_toml_table(lines: list[str], table: dict[str, Any], prefix: tuple[str, ...]) -> None:
    scalars: list[tuple[str, Any]] = []
    subtables: list[tuple[str, dict[str, Any]]] = []
    table_arrays: list[tuple[str, list[dict[str, Any]]]] = []

    for key, val in table.items():
        if isinstance(val, dict):
            subtables.append((key, val))
        elif _is_array_of_tables(val):
            table_arrays.append((key, val))
        else:
            scalars.append((key, val))

    if prefix:
        lines.append("[" + ".".join(_format_toml_key(p) for p in prefix) + "]")
    for key, val in scalars:
        lines.append(f"{_format_toml_key(key)} = {_format_toml_inline(val)}")
    if scalars and (subtables or table_arrays):
        lines.append("")

    for idx, (key, sub) in enumerate(subtables):
        _emit_toml_table(lines, sub, (*prefix, key))
        if idx + 1 < len(subtables) or table_arrays:
            lines.append("")

    for idx, (key, items) in enumerate(table_arrays):
        header = "[[" + ".".join(_format_toml_key(p) for p in (*prefix, key)) + "]]"
        for item_idx, item in enumerate(items):
            lines.append(header)
            # Inside an array-of-tables element, emit scalars and inline nested dicts cleanly.
            nested_subtables: list[tuple[str, dict[str, Any]]] = []
            nested_arrays: list[tuple[str, list[dict[str, Any]]]] = []
            for k, v in item.items():
                if isinstance(v, dict):
                    nested_subtables.append((k, v))
                elif _is_array_of_tables(v):
                    nested_arrays.append((k, v))
                else:
                    lines.append(f"{_format_toml_key(k)} = {_format_toml_inline(v)}")
            for k, sub in nested_subtables:
                _emit_toml_table(lines, sub, (*prefix, key, k))
            for k, arr in nested_arrays:
                sub_header = "[[" + ".".join(_format_toml_key(p) for p in (*prefix, key, k)) + "]]"
                for sub_item in arr:
                    lines.append(sub_header)
                    for sk, sv in sub_item.items():
                        lines.append(f"{_format_toml_key(sk)} = {_format_toml_inline(sv)}")
            if item_idx + 1 < len(items) or idx + 1 < len(table_arrays):
                lines.append("")


def dump_toml(data: dict[str, Any]) -> str:
    """Serialize a Python dict into TOML (stdlib-only)."""
    lines: list[str] = []
    _emit_toml_table(lines, data, ())
    while lines and lines[-1] == "":
        lines.pop()
    return "\n".join(lines) + "\n"


def _translate_manifest(
    table: dict[str, Any],
    *,
    source_format: str,
    repin_commit: str | None,
    mixins_rev: str,
) -> dict[str, Any]:
    out = dict(table)
    if source_format == "sunrise":
        for bad_field in UNSUPPORTED_SUNRISE_FIELDS:
            if bad_field in out:
                raise ModBuildError(f"Unsupported Sunrise manifest field: {bad_field}")
        if "version" in out:
            out["version"] = pad_semver(out["version"])
        out.setdefault("api", HORIZON_API_VERSION)
        out.setdefault("capabilities", ["registries"])
        out.setdefault("side", "both")

        if "native" in out:
            if not isinstance(out["native"], dict):
                raise ModBuildError("[native] must be a table")
            native = dict(out["native"])
            if "sunrise" in native:
                sunrise_rev = native.pop("sunrise")
                native.setdefault("horizon", sunrise_rev)
            native.setdefault("game", DEFAULT_GAME_VERSION)
            native.setdefault("mixins", mixins_rev)
            out["native"] = _rewrite_sunrise_strings(native)

        for key in ("inject", "internals"):
            if key in out:
                out[key] = _rewrite_sunrise_strings(out[key])

    if repin_commit is not None and isinstance(out.get("native"), dict):
        native = dict(out["native"])
        native["horizon"] = repin_commit
        native["mixins"] = mixins_rev
        out["native"] = native

    return out


def normalize_mod_dir(
    src_archive: str | os.PathLike[str],
    dst_dir: str | os.PathLike[str],
    repin_commit: str | None = None,
    mixins_rev: str = MIXINS_REV,
) -> ModInfo:
    """Safely unpack a .hmod/.smod/.zip archive into dst_dir and normalize Sunrise->Horizon."""
    src_path = Path(src_archive)
    dst = Path(dst_dir)

    if src_path.is_dir():
        has_h = (src_path / "horizon-mod.toml").is_file()
        has_s = (src_path / "sunrise-mod.toml").is_file()
        if has_h and has_s:
            raise ModBuildError(f"{src_path}: contains both horizon-mod.toml and sunrise-mod.toml")
        if not has_h and not has_s:
            raise ModBuildError(f"{src_path}: missing horizon-mod.toml or sunrise-mod.toml")
        source_format = "sunrise" if has_s else "horizon"
        files: dict[str, bytes] = {}
        for item in src_path.rglob("*"):
            if item.is_symlink():
                raise ModSecurityError(f"Symlink in mod directory: {item}")
            if not item.is_file():
                continue
            rel = item.relative_to(src_path)
            if set(rel.parts).intersection(IGNORED_MOD_DIRS):
                continue
            files[rel.as_posix()] = item.read_bytes()
        manifest_name = "sunrise-mod.toml" if has_s else "horizon-mod.toml"
        table = tomllib.loads(files[manifest_name].decode("utf-8"))
    else:
        files, _ = _read_zip_entries(src_path)
        source_format, table = _detect_manifest_and_format(files)

    translated = _translate_manifest(
        table,
        source_format=source_format,
        repin_commit=repin_commit,
        mixins_rev=mixins_rev,
    )

    dst.mkdir(parents=True, exist_ok=True)
    dst_resolved = dst.resolve()

    mapped_paths: dict[str, bytes] = {}
    seen_lower: set[str] = set()
    for rel_path, content in files.items():
        if rel_path in ("sunrise-mod.toml", "horizon-mod.toml"):
            continue
        parts = rel_path.split("/")
        if source_format == "sunrise" and len(parts) >= 4 and parts[0] == "data" and parts[2] == "sunrise":
            parts = [parts[0], parts[1], "horizon", *parts[3:]]
        out_rel = "/".join(parts)
        if out_rel.lower() in seen_lower:
            raise ModBuildError(f"Conflicting normalized path: {out_rel}")
        seen_lower.add(out_rel.lower())

        if rel_path == "Cargo.toml":
            text = content.decode("utf-8")
            content = _rewrite_cargo_toml(text, translate_sunrise=(source_format == "sunrise")).encode("utf-8")
        elif source_format == "sunrise" and (
            rel_path == "build.rs" or (rel_path.startswith("src/") and rel_path.endswith(".rs"))
        ):
            text = content.decode("utf-8")
            content = _rewrite_sunrise_rust_source(text).encode("utf-8")

        mapped_paths[out_rel] = content

    mapped_paths["horizon-mod.toml"] = dump_toml(translated).encode("utf-8")

    for out_rel, content in mapped_paths.items():
        target = (dst / out_rel).resolve()
        if not target.is_relative_to(dst_resolved):
            raise ModSecurityError(f"Normalized output path escapes dst_dir: {out_rel}")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)

    return _classify_mod(translated, "horizon", set(mapped_paths.keys()))


def apply_unified_diff(root: Path, patch_text: str) -> None:
    """Apply a unified diff strictly (mirrors crates/horizon-mod-package/src/mixins_tool.rs)."""
    changed: list[tuple[Path, str]] = []
    lines = patch_text.splitlines()
    idx = 0
    root_resolved = root.resolve()

    while idx < len(lines):
        line = lines[idx]
        idx += 1
        if not line.startswith("+++ b/"):
            continue
        rel = line[len("+++ b/") :]
        if (
            not rel
            or "\\" in rel
            or rel.startswith("/")
            or any(part == ".." or ":" in part for part in rel.split("/"))
        ):
            raise ModSecurityError(f"{rel}: patch names a path outside root")
        file_path = (root / rel).resolve()
        if not file_path.is_relative_to(root_resolved):
            raise ModSecurityError(f"{rel}: patch escapes root")
        text = file_path.read_text(encoding="utf-8")
        old = text.splitlines()
        new: list[str] = []
        at = 0
        while idx < len(lines) and lines[idx].startswith("@@ "):
            header = lines[idx]
            idx += 1
            match = re.match(r"^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@", header)
            if not match:
                raise ModBuildError(f"{rel}: bad hunk header `{header}`")
            start = max(int(match.group(1)) - 1, 0)
            if start < at:
                raise ModBuildError(f"{rel}: hunks out of order at `{header}`")
            new.extend(old[at : min(start, len(old))])
            at = start
            while idx < len(lines):
                body = lines[idx]
                if body.startswith(("--- ", "+++ ", "diff ", "index ", "@@ ")):
                    break
                if body and body[0] not in (" ", "-", "+"):
                    break
                idx += 1
                mark = body[:1]
                rest = body[1:] if len(body) > 1 else ""
                if mark == "+":
                    new.append(rest)
                else:
                    if at >= len(old) or old[at] != rest:
                        raise ModBuildError(f"{rel}: line {at + 1} differs at `{header}`")
                    at += 1
                    if mark != "-":
                        new.append(rest)
        new.extend(old[at:])
        out = "\n".join(new)
        if text.endswith("\n"):
            out += "\n"
        changed.append((file_path, out))

    if not changed:
        raise ModBuildError("Patch changes no file")
    for file_path, out in changed:
        file_path.write_text(out, encoding="utf-8", newline="\n")


def sync_tree_incremental(
    src_dir: Path,
    dst_dir: Path,
    *,
    exclude_top: Sequence[str] = ("target",),
) -> tuple[int, int]:
    """Incrementally sync src_dir -> dst_dir, preserving mtimes of unchanged files.

    Returns (copied_or_updated_count, removed_count).
    """
    dst_dir.mkdir(parents=True, exist_ok=True)
    src_files: dict[str, Path] = {}
    excluded = set(exclude_top)

    for item in src_dir.rglob("*"):
        if not item.is_file():
            continue
        rel = item.relative_to(src_dir)
        if rel.parts and rel.parts[0] in excluded:
            continue
        src_files[rel.as_posix()] = item

    dst_files: dict[str, Path] = {}
    for item in dst_dir.rglob("*"):
        if not item.is_file():
            continue
        rel = item.relative_to(dst_dir)
        if rel.parts and rel.parts[0] in excluded:
            continue
        dst_files[rel.as_posix()] = item

    updated = 0
    for rel_str, src_file in src_files.items():
        dst_file = dst_dir / rel_str
        src_bytes = src_file.read_bytes()
        if dst_file.is_file():
            try:
                if dst_file.read_bytes() == src_bytes:
                    continue
            except OSError:
                pass
        dst_file.parent.mkdir(parents=True, exist_ok=True)
        dst_file.write_bytes(src_bytes)
        updated += 1

    removed = 0
    for rel_str, dst_file in dst_files.items():
        if rel_str not in src_files:
            dst_file.unlink(missing_ok=True)
            removed += 1

    return updated, removed


def _default_cache_dir(target_dir: Path) -> Path:
    if env := os.environ.get("MERIDIAN_NATIVE_CACHE"):
        return Path(env)
    return target_dir / "meridian-native-cache"


def _cargo_target_dir(root: Path) -> Path:
    if env := os.environ.get("CARGO_TARGET_DIR"):
        return Path(env).resolve()
    # A linked worktree shares the primary checkout's Cargo target directory.
    try:
        common = subprocess.check_output(
            ["git", "-C", str(root), "rev-parse", "--path-format=absolute", "--git-common-dir"],
            stderr=subprocess.DEVNULL,
            text=True,
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return (root / "target").resolve()
    return Path(common).resolve().parent / "target"


def _head_commit(root: Path) -> str:
    return subprocess.check_output(
        ["git", "-C", str(root), "rev-parse", "HEAD"],
        text=True,
    ).strip()


def _apk_version(root: Path) -> str:
    toml_path = root / "crates" / "meridian-launcher" / "Cargo.toml"
    data = tomllib.loads(toml_path.read_text(encoding="utf-8"))
    return str(data["package"]["version"])


def _prebuilt_mixins_asset(
    sys_platform: str | None = None,
    machine: str | None = None,
) -> tuple[str, str] | None:
    """Return pinned (filename, sha256) for host prebuilt horizon-mixins, or None to build source."""
    plat = sys.platform if sys_platform is None else sys_platform
    arch = (platform.machine() if machine is None else machine).lower()
    if plat == "win32" and arch in ("amd64", "x86_64"):
        return MIXINS_PREBUILT[("win32", "AMD64")]
    if plat.startswith("linux") and arch in ("amd64", "x86_64"):
        return MIXINS_PREBUILT[("linux", "x86_64")]
    if plat.startswith("linux") and arch in ("arm64", "aarch64"):
        return MIXINS_PREBUILT[("linux", "aarch64")]
    return None


def _download_verified(url: str, dest: Path, expected_sha256: str) -> None:
    """Download url to dest while verifying its SHA-256 hex digest."""
    req = urllib.request.Request(url, headers={"User-Agent": "meridian-native-build"})
    for attempt in range(2):
        digest = hashlib.sha256()
        try:
            with urllib.request.urlopen(req, timeout=30) as resp, dest.open("wb") as out:
                while chunk := resp.read(65536):
                    digest.update(chunk)
                    out.write(chunk)
        except (TimeoutError, urllib.error.URLError) as exc:
            dest.unlink(missing_ok=True)
            timed_out = isinstance(exc, TimeoutError) or (
                isinstance(exc, urllib.error.URLError) and isinstance(exc.reason, TimeoutError)
            )
            if isinstance(exc, urllib.error.HTTPError):
                exc.close()
            if not timed_out or attempt == 1:
                raise
            continue
        actual = digest.hexdigest()
        if actual != expected_sha256.lower():
            dest.unlink(missing_ok=True)
            raise ModSecurityError(
                f"SHA-256 mismatch for {url}: expected {expected_sha256}, got {actual}"
            )
        return


def _extract_tar_binary(tar_path: Path, bin_path: Path) -> None:
    """Extract the horizon-mixins binary from a tar.gz release archive safely."""
    with tarfile.open(tar_path, "r:gz") as tf:
        for member in tf.getmembers():
            if member.issym() or member.islnk():
                continue
            parts = PurePosixPath(member.name).parts
            if ".." in parts or member.name.startswith("/"):
                raise ModSecurityError(f"Unsafe path in horizon-mixins archive: {member.name}")
            if member.isfile() and PurePosixPath(member.name).name == bin_path.name:
                src = tf.extractfile(member)
                if src is None:
                    break
                with src, bin_path.open("wb") as out:
                    shutil.copyfileobj(src, out)
                bin_path.chmod(0o755)
                return
    raise ModBuildError(f"Missing {bin_path.name} inside {tar_path.name}")


def ensure_horizon_mixins(root: Path, cache_dir: Path, target_dir: Path) -> Path:
    """Return path to patched horizon-mixins binary at MIXINS_REV using verified mirror assets."""
    if "HORIZON_MIXINS_BIN" in os.environ:
        override = os.environ["HORIZON_MIXINS_BIN"]
        override_path = Path(override)
        if not override or not override_path.is_file():
            raise ModBuildError(f"HORIZON_MIXINS_BIN is not a file: {override!r}")
        return override_path

    patch_file = root / MIXINS_PATCH_REL
    patch_text = patch_file.read_text(encoding="utf-8")
    patch_hash = hashlib.sha256(patch_text.encode("utf-8")).hexdigest()[:12]
    if patch_hash != MIXINS_PATCH_PREFIX:
        raise ModBuildError(
            f"Local patch {MIXINS_PATCH_REL} hash {patch_hash} does not match pinned mirror {MIXINS_PATCH_PREFIX}"
        )

    tool_dir = cache_dir / "tools" / f"mixins-{MIXINS_REV[:12]}-{patch_hash}"
    bin_path = tool_dir / "bin" / f"horizon-mixins{EXE_SUFFIX}"
    sidecar = bin_path.with_name(bin_path.name + ".sha256")
    prebuilt = _prebuilt_mixins_asset()
    asset_hash = prebuilt[1] if prebuilt else MIXINS_PATCHED_SRC[1]
    if bin_path.is_file():
        actual = hashlib.sha256(bin_path.read_bytes()).hexdigest()
        if prebuilt and prebuilt[0].endswith(".exe"):
            if actual == asset_hash:
                return bin_path
        elif sidecar.is_file() and sidecar.read_text(encoding="ascii", errors="replace") == f"{asset_hash} {actual}":
            return bin_path

    bin_path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=tool_dir) as tmp:
        tmp_path = Path(tmp)
        staged_bin = tmp_path / bin_path.name
        if prebuilt:
            filename, expected_sha256 = prebuilt
            dl_path = tmp_path / filename
            _download_verified(f"{MIXINS_MIRROR_BASE}/{filename}", dl_path, expected_sha256)
            if filename.endswith(".exe"):
                shutil.copy2(dl_path, staged_bin)
            else:
                _extract_tar_binary(dl_path, staged_bin)
        else:
            src_name, expected_sha256 = MIXINS_PATCHED_SRC
            tar_path = tmp_path / src_name
            _download_verified(f"{MIXINS_MIRROR_BASE}/{src_name}", tar_path, expected_sha256)

            src_extract = tmp_path / "src"
            src_extract.mkdir(parents=True, exist_ok=True)
            with tarfile.open(tar_path, "r:gz") as tf:
                for member in tf.getmembers():
                    if member.issym() or member.islnk():
                        continue
                    if ".." in PurePosixPath(member.name).parts or member.name.startswith("/"):
                        raise ModSecurityError(f"Unsafe path in horizon-mixins tarball: {member.name}")
                    tf.extract(member, src_extract, filter="data")

            if (src_extract / "crates" / "horizon-mixins-cli").is_dir():
                top = src_extract
            else:
                subdirs = [p for p in src_extract.iterdir() if p.is_dir()]
                if len(subdirs) != 1:
                    raise ModBuildError("Unexpected horizon-mixins archive layout")
                top = subdirs[0]

            cli_dir = top / "crates" / "horizon-mixins-cli"
            install_root = tmp_path / "install"
            subprocess.run(
                ["cargo", "install", "--locked", "--path", str(cli_dir), "--root", str(install_root)],
                env={**os.environ, "CARGO_TARGET_DIR": str(target_dir)},
                check=True,
            )
            staged_bin = install_root / "bin" / bin_path.name

        if not staged_bin.is_file():
            raise ModBuildError(f"horizon-mixins build did not produce {staged_bin}")
        digest = hashlib.sha256(staged_bin.read_bytes()).hexdigest()
        staged_sidecar = tmp_path / "sha256"
        staged_sidecar.write_text(f"{asset_hash} {digest}", encoding="ascii")
        # Publish the receipt first: an interrupted install cannot validate old bytes as new.
        os.replace(staged_sidecar, sidecar)
        os.replace(staged_bin, bin_path)
    return bin_path


def _export_clean_source(root: Path, dst: Path, commit: str) -> None:
    dst.mkdir(parents=True, exist_ok=True)
    proc = subprocess.Popen(
        ["git", "-C", str(root), "archive", "--format=tar", commit],
        stdout=subprocess.PIPE,
    )
    assert proc.stdout is not None
    try:
        with tarfile.open(fileobj=proc.stdout, mode="r|") as tf:
            for member in tf:
                if member.issym() or member.islnk():
                    continue
                tf.extract(member, dst, filter="data")
        # tarfile can stop before git has finished writing archive padding.
        while proc.stdout.read(64 * 1024):
            pass
    except BaseException:
        # Nobody reads the pipe any more: stop git, or wait() would hang and hide this error.
        proc.kill()
        proc.stdout.close()
        proc.wait()
        raise
    rc = proc.wait()
    if rc != 0:
        raise ModBuildError(f"git archive failed with exit code {rc}")
    (dst / ".horizon-revision").write_text(commit, encoding="utf-8")


def _stage_mixins_inputs(mod_dirs: list[tuple[ModInfo, Path]], mixins_dir: Path, commit: str) -> bool:
    """Create horizon-mixin.toml inputs for mods with mixins/bridges/states/modules.

    Returns True if any mod needs horizon-mixins apply.
    """
    if mixins_dir.exists():
        shutil.rmtree(mixins_dir)
    mixins_dir.mkdir(parents=True, exist_ok=True)
    needs_apply = False

    for info, mod_dir in mod_dirs:
        manifest = tomllib.loads((mod_dir / "horizon-mod.toml").read_text(encoding="utf-8"))
        native = manifest.get("native")
        if not isinstance(native, dict):
            continue
        if native.get("loop") or manifest.get("inject"):
            raise ModBuildError(f"{info.id}: loop and injection-point registrations require a different native build route")
        mixin_rows = native.get("mixin") or []
        bridge_rows = native.get("bridge") or []
        state_rows = native.get("state") or []
        module_rows = native.get("module") or []
        if not (mixin_rows or bridge_rows or state_rows or module_rows):
            continue

        needs_apply = True
        dest = mixins_dir / info.id
        dest.mkdir(parents=True, exist_ok=True)
        helpers = {row.get(key) for rows in (mixin_rows, module_rows, bridge_rows, state_rows)
                   for row in rows if isinstance(row, dict) for key in ("helper", "source")}
        for item in mod_dir.rglob("*"):
            if item.is_symlink():
                raise ModSecurityError(f"Symlink in staged mod: {item}")
            if not item.is_file():
                continue
            rel = item.relative_to(mod_dir)
            if set(rel.parts).intersection(IGNORED_MOD_DIRS):
                continue
            name = rel.as_posix()
            source = (name in ("Cargo.toml", "Cargo.lock", "build.rs")
                      or (name.startswith("src/") and name.endswith((".rs", ".toml")))
                      or ("/" not in name and name.startswith(("README", "LICENSE", "LICENCE", "COPYING", "NOTICE"))))
            if not source and name not in helpers:
                continue
            out_file = dest / rel
            out_file.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(item, out_file)

        tool_manifest: dict[str, Any] = {
            "mod": {"id": info.id, "version": info.version},
            "compatibility": {"horizon_revision": commit},
        }
        if mixin_rows:
            tool_manifest["injection"] = mixin_rows
        if bridge_rows:
            tool_manifest["bridge"] = bridge_rows
        if state_rows:
            tool_manifest["state"] = state_rows
        if module_rows:
            tool_manifest["module"] = module_rows
        (dest / "horizon-mixin.toml").write_text(dump_toml(tool_manifest), encoding="utf-8")

    return needs_apply


def _side_expr(side: str) -> str:
    return {
        "both": "mod_api::Side::Both",
        "client": "mod_api::Side::Client",
        "server": "mod_api::Side::Server",
    }.get(side.lower(), "mod_api::Side::Both")


def generate_native_mods_rs(
    mods_meta: Sequence[tuple[ModInfo, str]],
    slot_expressions: Sequence[str] = (),
) -> str:
    """Generate Rust registration module for compiled native mods (ModEntry, SlotListener, BuiltMod)."""
    entry_lines = "".join(f'        "{info.id}" => {crate_ident}::hooks,\n' for info, crate_ident in mods_meta)
    slot_lines = "".join(f"        {expr},\n" for expr in slot_expressions)
    built_lines = "".join(
        f'    mod_api::__private::native::BuiltMod {{ id: "{info.id}", version: "{info.version}", side: {_side_expr(info.side)} }},\n'
        for info, _ in mods_meta
    )
    return (
        "// Generated by tools/meridian_native_build.py. Do not edit by hand.\n"
        "extern crate mod_api;\n\n"
        "macro_rules! native_mods {\n"
        "    ($($id:literal => $hooks:path,)*) => {\n"
        "        vec![$(mod_api::ModEntry::new($id, $hooks()),)*]\n"
        "    };\n"
        "}\n\n"
        "#[inline(never)]\n"
        "pub fn entries() -> Vec<mod_api::ModEntry> {\n"
        "    native_mods! {\n"
        f"{entry_lines}"
        "    }\n"
        "}\n\n"
        "#[inline(never)]\n"
        "pub fn slots() -> Vec<mod_api::__private::points::SlotListener> {\n"
        "    vec![\n"
        f"{slot_lines}"
        "    ]\n"
        "}\n\n"
        "pub static BUILT: &[mod_api::__private::native::BuiltMod] = &[\n"
        f"{built_lines}"
        "];\n\n"
        "pub(super) fn start() {\n"
        "    horizon_game::main_with_android_built_mods(entries(), &slots(), BUILT);\n"
        "}\n"
    )


def _rewrite_mod_cargo_for_workspace(mod_dir: Path, crates_rel_prefix: str) -> str:
    """Point a normalized mod's SDK dependencies to the staged workspace crates and return package name."""
    cargo_path = mod_dir / "Cargo.toml"
    cargo = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    pkg_name = str(cargo["package"]["name"])

    def rewrite_deps(deps: dict[str, Any]) -> dict[str, Any]:
        updated = dict(deps)
        for key, val in deps.items():
            if not isinstance(val, dict):
                continue
            pkg = val.get("package", key)
            if pkg in ("horizon-mod-api", "horizon-mod-points", "horizon-internals"):
                new_val = dict(val)
                new_val["path"] = f"{crates_rel_prefix}/{pkg}"
                updated[key] = new_val
        return updated

    for section in CARGO_DEP_TABLES:
        if section in cargo and isinstance(cargo[section], dict):
            cargo[section] = rewrite_deps(cargo[section])
    if "target" in cargo and isinstance(cargo["target"], dict):
        for tcfg, tval in list(cargo["target"].items()):
            if isinstance(tval, dict):
                tcopy = dict(tval)
                for section in CARGO_DEP_TABLES:
                    if section in tcopy and isinstance(tcopy[section], dict):
                        tcopy[section] = rewrite_deps(tcopy[section])
                cargo["target"][tcfg] = tcopy

    cargo_path.write_text(dump_toml(cargo), encoding="utf-8", newline="\n")
    return pkg_name


def _wire_mixin_dependencies(workspace: Path, mods: Sequence[tuple[ModInfo, Path]]) -> None:
    """Expose each mod under its real Rust library name to patched game crates."""
    manifests = list((workspace / "crates").glob("*/Cargo.toml"))
    for info, mod_dir in mods:
        manifest = tomllib.loads((mod_dir / "horizon-mod.toml").read_text(encoding="utf-8"))
        native = manifest.get("native", {})
        targets = {str(row.get("target", "")).split("::", 1)[0]
                   for row in native.get("mixin", []) if isinstance(row, dict)}
        if not targets:
            continue
        cargo = tomllib.loads((mod_dir / "Cargo.toml").read_text(encoding="utf-8"))
        package = cargo["package"]["name"]
        alias = cargo.get("lib", {}).get("name", package.replace("-", "_"))
        if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", alias):
            raise ModBuildError(f"{info.id}: invalid Rust library name {alias!r}")
        matched = set()
        for path in manifests:
            game_cargo = tomllib.loads(path.read_text(encoding="utf-8"))
            game_package = game_cargo.get("package", {}).get("name", "")
            lib_path = game_cargo.get("lib", {}).get("path", "")
            changed = False
            for target in targets:
                source_dir = workspace / "crates" / target.replace("_", "-")
                shared = lib_path and (path.parent / lib_path).resolve().is_relative_to(source_dir.resolve())
                if game_package.replace("-", "_") != target and not shared:
                    continue
                matched.add(target)
                deps = game_cargo.setdefault("dependencies", {})
                rel = os.path.relpath(workspace / "native-mods" / info.id, path.parent).replace("\\", "/")
                dep = {"package": package, "path": rel}
                if alias in deps and deps[alias] != dep:
                    raise ModBuildError(f"{info.id}: dependency alias {alias} conflicts in {path}")
                deps[alias] = dep
                changed = True
            if changed:
                path.write_text(dump_toml(game_cargo), encoding="utf-8", newline="\n")
        if targets - matched:
            raise ModBuildError(f"{info.id}: no workspace crate for mixin targets {sorted(targets - matched)}")


def _package_hmod_from_dir(mod_dir: Path, out_hmod: Path) -> Path:
    out_hmod.parent.mkdir(parents=True, exist_ok=True)
    part = out_hmod.with_name(f".{out_hmod.name}.part")
    try:
        with zipfile.ZipFile(part, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for item in sorted(mod_dir.rglob("*")):
                if not item.is_file():
                    continue
                rel = item.relative_to(mod_dir)
                if set(rel.parts).intersection(IGNORED_MOD_DIRS):
                    continue
                zf.write(item, rel.as_posix())
        os.replace(part, out_hmod)
    except Exception:
        part.unlink(missing_ok=True)
        raise
    return out_hmod


def _find_llvm_strip() -> Path | None:
    if found := shutil.which("llvm-strip"):
        return Path(found)
    ndk_candidates: list[Path] = []
    if ndk_env := os.environ.get("ANDROID_NDK_HOME"):
        ndk_candidates.append(Path(ndk_env))
    if sdk_env := os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT"):
        ndk_root = Path(sdk_env) / "ndk"
        if ndk_root.is_dir():
            ndk_candidates.extend(sorted(ndk_root.iterdir(), reverse=True))
    exe = f"llvm-strip{EXE_SUFFIX}"
    for ndk in ndk_candidates:
        for match in ndk.glob(f"toolchains/llvm/prebuilt/*/bin/{exe}"):
            if match.is_file():
                return match
    return None


def _ensure_cargo_horizon_mod(root: Path, target_dir: Path) -> Path:
    exe = target_dir / "debug" / f"cargo-horizon-mod{EXE_SUFFIX}"
    if exe.is_file():
        return exe
    subprocess.run(
        ["cargo", "build", "--locked", "-p", "cargo-horizon-mod", "--target-dir", str(target_dir)],
        cwd=root,
        check=True,
    )
    if not exe.is_file():
        raise ModBuildError(f"Failed to build {exe}")
    return exe


def _ensure_horizon_stage(root: Path, target_dir: Path) -> Path:
    # Always build: a stale horizon-stage in the shared target lacks `materialize`; cargo no-ops when current.
    subprocess.run(
        ["cargo", "build", "--locked", "-p", "horizon-mod-api-gen", "--bin", "horizon-stage", "--target-dir", str(target_dir)],
        cwd=root,
        check=True,
    )
    return target_dir / "debug" / f"horizon-stage{EXE_SUFFIX}"


def _apply_mixins(stage_tool: Path, mixins_tool: Path, src: Path, mods_in: Path, out: Path) -> None:
    # horizon-mixins follows plain `mod` declarations, not game.rs's generated include; Horizon's launcher does
    # the same step (launcher/src/native_mods.rs prepare_mixins_source). `src` is a disposable export, so in place is fine.
    subprocess.run([str(stage_tool), "materialize", str(src)], check=True)
    subprocess.run(
        [str(mixins_tool), "apply", "--workspace", str(src), "--mods", str(mods_in), "--out", str(out)],
        check=True,
    )


def pack_bundle(
    out_zip: str | os.PathLike[str],
    build_json_dict: dict[str, Any],
    lib_path: str | os.PathLike[str],
    mod_archives: Sequence[str | os.PathLike[str] | tuple[str, str | os.PathLike[str]]],
) -> Path:
    """Create a .mnbundle ZIP (build.json + libmeridian.so + mods/*.hmod) with SHA-256."""
    lib_file = Path(lib_path)
    if not lib_file.is_file():
        raise ModBuildError(f"Library does not exist: {lib_file}")
    lib_bytes = lib_file.read_bytes()
    sha256_hex = hashlib.sha256(lib_bytes).hexdigest()

    record = dict(build_json_dict)
    record.setdefault("schema", 1)
    record.setdefault("abi", DEFAULT_ABI)
    record.setdefault("library", lib_file.name)
    record["sha256"] = sha256_hex

    for required in ("meridian_commit", "apk_version", "abi", "library", "sha256", "mods"):
        if required not in record:
            raise ModBuildError(f"build.json is missing required field `{required}`")
    if record["schema"] != 1:
        raise ModBuildError(f"Unsupported NativeBuildRecord schema: {record['schema']}")
    if not isinstance(record["mods"], list):
        raise ModBuildError("build.json `mods` must be a list")

    out_path = Path(out_zip)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    part = out_path.with_name(f".{out_path.name}.part")

    seen_arcs: set[str] = {"build.json", record["library"]}
    try:
        with zipfile.ZipFile(part, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            zf.writestr("build.json", json.dumps(record, indent=2) + "\n")
            zf.writestr(record["library"], lib_bytes)
            for item in mod_archives:
                if isinstance(item, tuple):
                    arcname, mod_path = item[0], Path(item[1])
                else:
                    mod_path = Path(item)
                    arcname = f"mods/{mod_path.name}"
                parts = _validate_archive_entry_path(arcname, False)
                canonical = "/".join(parts)
                if not canonical.startswith("mods/"):
                    canonical = f"mods/{canonical}"
                if canonical in seen_arcs:
                    raise ModBuildError(f"Duplicate bundle archive entry: {canonical}")
                seen_arcs.add(canonical)
                zf.writestr(canonical, mod_path.read_bytes())
        os.replace(part, out_path)
    except Exception:
        part.unlink(missing_ok=True)
        raise

    return out_path


def _build_wasm(
    mod_sources: Sequence[Path],
    out_dir: Path,
    *,
    root: Path,
    target_dir: Path,
) -> list[Path]:
    out_dir.mkdir(parents=True, exist_ok=True)
    horizon_mod_bin = _ensure_cargo_horizon_mod(root, target_dir)
    built_paths: list[Path] = []

    with tempfile.TemporaryDirectory(dir=target_dir) as tmp:
        tmp_path = Path(tmp)
        for idx, mod_src in enumerate(mod_sources):
            work_mod = tmp_path / f"mod_{idx}"
            info = normalize_mod_dir(mod_src, work_mod, repin_commit=None)
            manifest = tomllib.loads((work_mod / "horizon-mod.toml").read_text(encoding="utf-8"))
            native = manifest.get("native")
            internals = manifest.get("internals") or []
            if internals:
                raise ModBuildError(f"{info.id}: --mode wasm refuses [[internals]]")
            if isinstance(native, dict):
                for forbidden in ("mixin", "state", "bridge", "module", "loop"):
                    if native.get(forbidden):
                        raise ModBuildError(f"{info.id}: --mode wasm refuses [[native.{forbidden}]]")
                manifest.pop("native", None)
                (work_mod / "horizon-mod.toml").write_text(dump_toml(manifest), encoding="utf-8")

            out_hmod = out_dir / f"{info.id}.hmod"
            if not (work_mod / "Cargo.toml").is_file():
                _package_hmod_from_dir(work_mod, out_hmod)
                built_paths.append(out_hmod)
                continue

            _rewrite_mod_cargo_for_workspace(work_mod, str(root / "crates").replace("\\", "/"))
            subprocess.run(
                [str(horizon_mod_bin), "build", "--wasm"],
                cwd=work_mod,
                check=True,
            )
            produced = work_mod / "target" / "horizon-mod" / f"{info.id}.hmod"
            if not produced.is_file():
                raise ModBuildError(f"{info.id}: cargo-horizon-mod did not produce {produced}")
            shutil.copy2(produced, out_hmod)
            built_paths.append(out_hmod)

    return built_paths


ANDROID_BUILD_ENV_FILE = Path("android") / "meridian-build-env.json"
_ANDROID_ENV_FILES = (
    "MERIDIAN_WASM_STD",
    "MERIDIAN_BUILTIN_LOGICAL_ZOOM",
    "MERIDIAN_EXPORTERS_ZIP",
    "MERIDIAN_BUILTIN_BEDROCK_HUD",
)


def load_android_build_env(target_dir: Path, commit: str) -> dict[str, str | None]:
    """Reads the environment `Build-Apk.ps1` built the APK's game library with.

    Returns the variables to set (a `None` value means "unset it"). A custom `libmeridian.so`
    replaces the whole game library, so it must be built the way the APK was.
    """
    path = target_dir / ANDROID_BUILD_ENV_FILE
    hint = f"Run packaging/android/Build-Apk.ps1 for commit {commit[:12]} first."
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise ModBuildError(f"No APK build environment at {path}. {hint}") from None
    except (OSError, ValueError) as e:
        raise ModBuildError(f"Unreadable APK build environment {path}: {e}. {hint}") from None
    if not isinstance(raw, dict):
        raise ModBuildError(f"Invalid APK build environment {path}. {hint}")
    if raw.get("MERIDIAN_GAME_BUILD_ID") != commit:
        raise ModBuildError(f"The APK build environment is for another commit ({raw.get('MERIDIAN_GAME_BUILD_ID')}). {hint}")
    out: dict[str, str | None] = {"MERIDIAN_RELEASE": "1" if raw.get("MERIDIAN_RELEASE") is True else None}
    for key in ("HORIZON_MSA_CLIENT_ID", *_ANDROID_ENV_FILES):
        value = raw.get(key)
        if value is not None and not isinstance(value, str):
            raise ModBuildError(f"Invalid {key} in {path}. {hint}")
        if key in _ANDROID_ENV_FILES and value and not Path(value).is_file():
            raise ModBuildError(f"{key} points to a missing file: {value}. {hint}")
        out[key] = value
    return out


def _native_stage_dir(cache_dir: Path, mode: str, profile: str, mod_ids: Sequence[str]) -> Path:
    """A stable build directory per mode, profile and mod set, so Cargo's fingerprints
    (which follow the source path) stay valid between runs."""
    key = hashlib.sha256("\x00".join([mode, profile, *sorted(mod_ids)]).encode("utf-8")).hexdigest()[:16]
    return cache_dir / "stage" / key


def _build_native(
    mod_sources: Sequence[Path],
    out_dir: Path,
    *,
    mode: str,
    profile: str,
    repin: bool,
    root: Path,
    target_dir: Path,
) -> Path:
    assert mode in ("desktop", "android")
    out_dir.mkdir(parents=True, exist_ok=True)
    cache_dir = _default_cache_dir(target_dir)
    commit = _head_commit(root)
    repin_commit = commit if repin else None
    android_env = load_android_build_env(target_dir, commit) if mode == "android" else None

    target_dir.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(dir=cache_dir if cache_dir.exists() else target_dir) as tmp:
        tmp_path = Path(tmp)
        mods_stage = tmp_path / "mods"
        mods_stage.mkdir(parents=True, exist_ok=True)
        hmods_dir = tmp_path / "hmods"
        hmods_dir.mkdir(parents=True, exist_ok=True)

        normalized_mods: list[tuple[ModInfo, Path]] = []
        hmod_archives: list[Path] = []
        seen_ids: set[str] = set()
        for idx, mod_src in enumerate(mod_sources):
            mod_work = mods_stage / f"mod_{idx}"
            info = normalize_mod_dir(
                mod_src,
                mod_work,
                repin_commit=repin_commit,
                mixins_rev=MIXINS_REV,
            )
            if info.kind not in ("native-api", "native-mixin", "native-state"):
                raise ModBuildError(f"{info.id}: expected a native Rust source package, got {info.kind}")
            if info.pinned_commit != commit or (info.has_mixins and info.pinned_mixins != MIXINS_REV):
                raise ModBuildError(f"{info.id}: native source is pinned to a different game or mixin build")
            if info.id in seen_ids:
                raise ModBuildError(f"Duplicate mod id: {info.id}")
            seen_ids.add(info.id)
            normalized_mods.append((info, mod_work))
            hmod_archives.append(_package_hmod_from_dir(mod_work, hmods_dir / f"{info.id}.hmod"))

        clean_src = tmp_path / "source"
        _export_clean_source(root, clean_src, commit)
        apk_ver = _apk_version(clean_src)

        # Stub crates/meridian-android/src/lib.rs during horizon-mixins planning to avoid E_TARGET_AMBIGUOUS.
        android_lib = clean_src / "crates" / "meridian-android" / "src" / "lib.rs"
        android_lib_orig = android_lib.read_text(encoding="utf-8") if android_lib.is_file() else None
        if android_lib_orig is not None:
            android_lib.write_text("// planning stub\n", encoding="utf-8")

        mixins_in = tmp_path / "mixins-in"
        applied_src = tmp_path / "applied"
        needs_apply = _stage_mixins_inputs(normalized_mods, mixins_in, commit)
        if needs_apply:
            mixins_tool = ensure_horizon_mixins(clean_src, cache_dir, target_dir)
            stage_tool = _ensure_horizon_stage(clean_src, target_dir)
            _apply_mixins(stage_tool, mixins_tool, clean_src, mixins_in, applied_src)
        else:
            applied_src = clean_src

        if android_lib_orig is not None:
            (applied_src / "crates" / "meridian-android" / "src" / "lib.rs").write_text(
                android_lib_orig, encoding="utf-8"
            )

        # Place normalized Rust mods inside the staged workspace and wire them up.
        native_mods_root = applied_src / "native-mods"
        native_mods_root.mkdir(parents=True, exist_ok=True)
        mods_meta: list[tuple[ModInfo, str]] = []
        rust_mods: list[tuple[ModInfo, str, str, str]] = []
        for idx, (info, mod_work) in enumerate(normalized_mods):
            if not (mod_work / "Cargo.toml").is_file():
                raise ModBuildError(f"{info.id}: native package is missing Cargo.toml")
            mod_dest = native_mods_root / info.id
            shutil.copytree(mod_work, mod_dest)
            pkg_name = _rewrite_mod_cargo_for_workspace(mod_dest, "../../crates")
            dep_alias = f"meridian_native_mod_{idx}"
            mods_meta.append((info, dep_alias))
            rust_mods.append((info, dep_alias, pkg_name, f"../../native-mods/{info.id}"))

        _wire_mixin_dependencies(applied_src, normalized_mods)

        if mode == "android":
            gen_rs = generate_native_mods_rs(mods_meta)
            (applied_src / "crates" / "meridian-android" / "src" / "generated_native_mods.rs").write_text(
                gen_rs, encoding="utf-8"
            )
            android_cargo_path = applied_src / "crates" / "meridian-android" / "Cargo.toml"
            android_cargo = tomllib.loads(android_cargo_path.read_text(encoding="utf-8"))
            android_target_key = 'cfg(target_os = "android")'
            t_deps = android_cargo.setdefault("target", {}).setdefault(android_target_key, {}).setdefault("dependencies", {})
            t_deps.setdefault("mod_api", {"package": "horizon-mod-vocab", "path": "../horizon-mod-vocab"})
            for _, dep_alias, pkg_name, rel_path in rust_mods:
                t_deps[dep_alias] = {"package": pkg_name, "path": rel_path}
            android_cargo_path.write_text(dump_toml(android_cargo), encoding="utf-8")

        build_dir = _native_stage_dir(cache_dir, mode, profile, [info.id for info, _ in normalized_mods])
        sync_tree_incremental(applied_src, build_dir)

        env = dict(os.environ)
        env["CARGO_TARGET_DIR"] = str(target_dir)
        env["HORIZON_GAME_BUILD_ID"] = commit
        env["MERIDIAN_GAME_BUILD_ID"] = commit
        for key, value in (android_env or {}).items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = value

        mods_json = [
            {
                "id": info.id,
                "name": info.name,
                "version": info.version,
                "side": info.side,
                "has_mixins": info.has_mixins,
            }
            for info, _ in normalized_mods
        ]

        if mode == "android":
            if "ANDROID_NDK_HOME" not in env:
                if sdk := env.get("ANDROID_HOME") or env.get("ANDROID_SDK_ROOT"):
                    candidate = Path(sdk) / "ndk" / "28.2.13676358"
                    if candidate.is_dir():
                        env["ANDROID_NDK_HOME"] = str(candidate)
            subprocess.run(
                [
                    "cargo",
                    "ndk",
                    "-t",
                    DEFAULT_ABI,
                    "-P",
                    str(DEFAULT_ANDROID_MIN_SDK),
                    "build",
                    "--profile",
                    profile,
                    "-p",
                    "meridian-android",
                ],
                cwd=build_dir,
                env=env,
                check=True,
            )
            built_so = target_dir / "aarch64-linux-android" / profile / "libmeridian.so"
            if not built_so.is_file():
                raise ModBuildError(f"Expected Android library not found: {built_so}")
            stripped_so = tmp_path / "libmeridian.so"
            shutil.copy2(built_so, stripped_so)
            if strip_bin := _find_llvm_strip():
                subprocess.run([str(strip_bin), "--strip-unneeded", str(stripped_so)], check=True)

            build_record = {
                "schema": 1,
                "meridian_commit": commit,
                "apk_version": apk_ver,
                "abi": DEFAULT_ABI,
                "library": "libmeridian.so",
                "release": android_env["MERIDIAN_RELEASE"] is not None,
                "mods": mods_json,
            }
            bundle_out = out_dir / "meridian-native.mnbundle"
            return pack_bundle(bundle_out, build_record, stripped_so, hmod_archives)

        # Desktop mode
        subprocess.run(
            ["cargo", "build", "--profile", profile, "-p", "horizon-official"],
            cwd=build_dir,
            env=env,
            check=True,
        )
        bin_name = f"horizon-official{EXE_SUFFIX}"
        built_bin = target_dir / profile / bin_name
        if not built_bin.is_file():
            raise ModBuildError(f"Expected desktop binary not found: {built_bin}")
        out_bin = out_dir / bin_name
        shutil.copy2(built_bin, out_bin)
        out_mods = out_dir / "mods"
        out_mods.mkdir(parents=True, exist_ok=True)
        for archive in hmod_archives:
            shutil.copy2(archive, out_mods / archive.name)

        desktop_record = {
            "schema": 1,
            "meridian_commit": commit,
            "apk_version": apk_ver,
            "abi": sys.platform,
            "library": bin_name,
            "sha256": hashlib.sha256(out_bin.read_bytes()).hexdigest(),
            "mods": mods_json,
        }
        (out_dir / "build.json").write_text(json.dumps(desktop_record, indent=2) + "\n", encoding="utf-8")
        return out_dir / "build.json"


# ---------------------------------------------------------------------------
# HTTP LAN Build Server
# ---------------------------------------------------------------------------


def split_build_body(body: bytes, max_mods: int = MAX_MODS) -> list[bytes]:
    """Split a POST /v1/build body of 4-byte big-endian length-prefixed archives."""
    mods: list[bytes] = []
    at = 0
    total = len(body)
    while at < total:
        if at + 4 > total:
            raise ModBuildError("Build request body truncated at length header")
        size = int.from_bytes(body[at : at + 4], "big")
        at += 4
        if size == 0 or at + size > total:
            raise ModBuildError("Build request body truncated or empty mod payload")
        mods.append(body[at : at + size])
        at += size
    if not mods:
        raise ModBuildError("Build request must include at least one mod")
    if len(mods) > max_mods:
        raise ModBuildError(f"Too many mods in request (max {max_mods})")
    return mods


def compute_job_id(meridian_commit: str, mod_blobs: Sequence[bytes]) -> str:
    """Compute deduplicated SHA-256 job id from (commit, sorted_mod_hashes)."""
    sorted_hashes = sorted(hashlib.sha256(blob).hexdigest() for blob in mod_blobs)
    digest = hashlib.sha256()
    digest.update(meridian_commit.encode("utf-8"))
    digest.update(b"\0")
    for mod_hash in sorted_hashes:
        digest.update(mod_hash.encode("ascii"))
        digest.update(b"\0")
    return digest.hexdigest()


BuilderFn = Callable[[str, list[Path], Path, str, str], Path | None]


class BuildCoordinator:
    """Thread-safe queue, deduplication, and job state store for the LAN build server."""

    def __init__(
        self,
        *,
        work_root: Path,
        meridian_commit: str,
        abi: str = DEFAULT_ABI,
        mode: str = "android",
        profile: str = "fast",
        repin: bool = True,
        repo: Path | None = None,
        builder_fn: BuilderFn | None = None,
    ) -> None:
        self.work_root = Path(work_root)
        self.jobs_dir = self.work_root / "jobs"
        self.results_dir = self.work_root / "results"
        self.jobs_dir.mkdir(parents=True, exist_ok=True)
        self.results_dir.mkdir(parents=True, exist_ok=True)

        self.meridian_commit = meridian_commit
        self.abi = abi
        self.mode = mode
        self.profile = profile
        self.repin = repin
        self.repo = repo
        self.builder_fn = builder_fn or self._default_builder

        self._lock = threading.Lock()
        self._wake = threading.Condition(self._lock)
        self._jobs: dict[str, dict[str, Any]] = {}
        self._queue: list[str] = []
        self._stop = False
        self._worker: threading.Thread | None = None

    def _default_builder(
        self,
        job_id: str,
        mod_paths: list[Path],
        out_bundle: Path,
        commit: str,
        mode: str,
    ) -> Path:
        root = self.repo or repo_root()
        target_dir = _cargo_target_dir(root)
        job_out = out_bundle.parent / f"out-{job_id[:12]}"
        result = _build_native(
            mod_paths,
            job_out,
            mode=mode,
            profile=self.profile,
            repin=self.repin,
            root=root,
            target_dir=target_dir,
        )
        shutil.copy2(result, out_bundle)
        return out_bundle

    def start(self) -> None:
        with self._lock:
            if self._worker is not None and self._worker.is_alive():
                return
            self._stop = False
            self._worker = threading.Thread(target=self._run_worker, daemon=True)
            self._worker.start()

    def stop(self) -> None:
        with self._wake:
            self._stop = True
            self._wake.notify_all()
        if self._worker is not None:
            self._worker.join(timeout=5.0)
            self._worker = None

    def is_busy(self) -> bool:
        with self._lock:
            return bool(self._queue) or any(
                job["state"] in ("queued", "building") for job in self._jobs.values()
            )

    def bundle_path(self, job_id: str) -> Path:
        return self.results_dir / f"{job_id}.mnbundle"

    def submit(self, body: bytes) -> str:
        blobs = split_build_body(body, max_mods=MAX_MODS)
        seen_ids: set[str] = set()
        for blob in blobs:
            info = inspect_archive(blob)
            if info.id in seen_ids:
                raise ModBuildError(f"Duplicate mod id in build request: {info.id}")
            seen_ids.add(info.id)

        job_id = compute_job_id(self.meridian_commit, blobs)
        bundle = self.bundle_path(job_id)

        with self._lock:
            existing = self._jobs.get(job_id)
            if existing and existing["state"] in ("queued", "building", "done"):
                return job_id
            if bundle.is_file():
                self._jobs[job_id] = {"state": "done", "error": None}
                return job_id
            if len(self._queue) >= MAX_QUEUE:
                raise ModBuildError("Build queue is full")

            job_work = self.jobs_dir / job_id
            shutil.rmtree(job_work, ignore_errors=True)
            job_work.mkdir(parents=True, exist_ok=True)
            mod_paths: list[Path] = []
            for idx, blob in enumerate(blobs):
                mod_file = job_work / f"mod_{idx}.zip"
                mod_file.write_bytes(blob)
                mod_paths.append(mod_file)

            self._jobs[job_id] = {
                "state": "queued",
                "error": None,
                "mod_paths": mod_paths,
            }
            self._queue.append(job_id)
            self._wake.notify()
            return job_id

    def status(self, job_id: str) -> dict[str, Any] | None:
        with self._lock:
            job = self._jobs.get(job_id)
            if job is not None:
                return {"state": job["state"], "error": job.get("error")}
        if self.bundle_path(job_id).is_file():
            return {"state": "done", "error": None}
        return None

    def _run_worker(self) -> None:
        while True:
            with self._wake:
                while not self._queue and not self._stop:
                    self._wake.wait()
                if self._stop:
                    return
                job_id = self._queue[0]
                job = self._jobs[job_id]
                job["state"] = "building"
                mod_paths = list(job["mod_paths"])

            out_bundle = self.bundle_path(job_id)
            tmp_bundle = self.results_dir / f".{job_id}.part"
            error_msg: str | None = None
            try:
                produced = self.builder_fn(
                    job_id,
                    mod_paths,
                    tmp_bundle,
                    self.meridian_commit,
                    self.mode,
                )
                src_path = Path(produced) if produced is not None else tmp_bundle
                if not src_path.is_file():
                    raise ModBuildError(f"Builder did not produce bundle at {src_path}")
                if src_path.resolve() != out_bundle.resolve():
                    os.replace(src_path, out_bundle)
            except Exception as exc:
                tmp_bundle.unlink(missing_ok=True)
                error_msg = str(exc) or repr(exc)
            finally:
                shutil.rmtree(self.jobs_dir / job_id, ignore_errors=True)

            with self._lock:
                if self._queue and self._queue[0] == job_id:
                    self._queue.pop(0)
                if error_msg is None:
                    self._jobs[job_id] = {"state": "done", "error": None}
                else:
                    self._jobs[job_id] = {"state": "failed", "error": error_msg}


def _parse_byte_range(header: str, total_size: int) -> tuple[int, int] | None:
    """Parse HTTP Range header ('bytes=A-B', 'bytes=A-', 'bytes=-N').

    Returns (start, end) inclusive, or None if invalid/unsatisfiable.
    """
    match = re.fullmatch(r"\s*bytes=(\d*)-(\d*)\s*", header)
    if not match or total_size <= 0:
        return None
    start_s, end_s = match.group(1), match.group(2)
    if not start_s and not end_s:
        return None
    if start_s:
        start = int(start_s)
        end = int(end_s) if end_s else total_size - 1
        if start >= total_size or start > end:
            return None
        end = min(end, total_size - 1)
        return start, end
    suffix = int(end_s)
    if suffix <= 0:
        return None
    start = max(total_size - suffix, 0)
    return start, total_size - 1


def _make_handler(coordinator: BuildCoordinator) -> type[http.server.BaseHTTPRequestHandler]:
    class NativeBuildHandler(http.server.BaseHTTPRequestHandler):
        server_version = "MeridianNativeBuild/1"
        timeout = 60

        def log_message(self, format: str, *args: Any) -> None:
            return

        def _send_json(self, code: int, payload: dict[str, Any]) -> None:
            data = json.dumps(payload).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self) -> None:
            path = urllib.parse.urlparse(self.path).path.rstrip("/")
            if path == "/v1/health":
                self._send_json(
                    200,
                    {
                        "status": "ok",
                        "meridian_commit": coordinator.meridian_commit,
                        "abi": coordinator.abi,
                        "busy": coordinator.is_busy(),
                    },
                )
                return

            parts = [p for p in path.split("/") if p]
            if len(parts) < 3 or parts[:2] != ["v1", "job"] or not JOB_ID_RE.fullmatch(parts[2]):
                self._send_json(404, {"error": "Not found"})
                return

            job_id = parts[2]
            if len(parts) == 3:
                status = coordinator.status(job_id)
                if status is None:
                    self._send_json(404, {"error": "Job not found"})
                else:
                    self._send_json(200, status)
                return

            if len(parts) == 4 and parts[3] == "bundle":
                status = coordinator.status(job_id)
                bundle = coordinator.bundle_path(job_id)
                if status is None or status.get("state") != "done" or not bundle.is_file():
                    self._send_json(404, {"error": "Bundle not available"})
                    return

                size = bundle.stat().st_size
                range_header = self.headers.get("Range")
                if range_header is not None:
                    parsed = _parse_byte_range(range_header, size)
                    if parsed is None:
                        self.send_response(416)
                        self.send_header("Content-Range", f"bytes */{size}")
                        self.send_header("Content-Length", "0")
                        self.end_headers()
                        return
                    start, end = parsed
                    length = end - start + 1
                    self.send_response(206)
                    self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
                else:
                    start = 0
                    length = size
                    self.send_response(200)

                self.send_header("Accept-Ranges", "bytes")
                self.send_header("Content-Type", "application/zip")
                self.send_header("Content-Length", str(length))
                self.end_headers()

                with bundle.open("rb") as fh:
                    fh.seek(start)
                    remaining = length
                    while remaining > 0:
                        chunk = fh.read(min(256 * 1024, remaining))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        remaining -= len(chunk)
                return

            self._send_json(404, {"error": "Not found"})

        def do_POST(self) -> None:
            path = urllib.parse.urlparse(self.path).path.rstrip("/")
            if path != "/v1/build":
                self._send_json(404, {"error": "Not found"})
                return

            raw_len = self.headers.get("Content-Length")
            try:
                content_len = int(raw_len) if raw_len is not None else 0
            except ValueError:
                self._send_json(400, {"error": "Invalid Content-Length"})
                return
            if content_len <= 0:
                self._send_json(400, {"error": "Empty build request"})
                return
            if content_len > MAX_BODY:
                self._send_json(413, {"error": f"Request exceeds {MAX_BODY} byte limit"})
                return

            body = self.rfile.read(content_len)
            if len(body) != content_len:
                self._send_json(400, {"error": "Truncated request body"})
                return

            try:
                job_id = coordinator.submit(body)
            except ModBuildError as exc:
                self._send_json(400, {"error": str(exc)})
                return

            self._send_json(200, {"job_id": job_id})

    return NativeBuildHandler


class NativeBuildHTTPServer(http.server.ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(
        self,
        server_address: tuple[str, int],
        coordinator: BuildCoordinator,
    ) -> None:
        self.coordinator = coordinator
        super().__init__(server_address, _make_handler(coordinator))


def create_server(
    host: str = DEFAULT_HOST,
    port: int = DEFAULT_PORT,
    *,
    mode: str = "android",
    profile: str = "fast",
    repin: bool = True,
    work_root: Path | None = None,
    repo: Path | None = None,
    meridian_commit: str | None = None,
    abi: str = DEFAULT_ABI,
    builder_fn: BuilderFn | None = None,
) -> NativeBuildHTTPServer:
    """Create a server with an explicitly supplied isolated/test builder."""
    if builder_fn is None:
        raise ModBuildError("Network compilation is disabled until an isolated executor is available; use the local build command")
    if meridian_commit is None:
        root = repo or repo_root()
        meridian_commit = _head_commit(root)
    else:
        root = repo

    if work_root is None:
        base_root = root or Path.cwd()
        work_root = _default_cache_dir(_cargo_target_dir(base_root)) / "server"

    coordinator = BuildCoordinator(
        work_root=work_root,
        meridian_commit=meridian_commit,
        abi=abi,
        mode=mode,
        profile=profile,
        repin=repin,
        repo=root,
        builder_fn=builder_fn,
    )
    coordinator.start()
    return NativeBuildHTTPServer((host, port), coordinator)


# ---------------------------------------------------------------------------
# CLI Entrypoint
# ---------------------------------------------------------------------------


def _format_human_inspect(info: ModInfo) -> str:
    modes = ", ".join(name for name, ok in info.supported_modes.items() if ok) or "none"
    lines = [
        f"{info.id} ({info.name}) v{info.version}",
        f"  format: {info.source_format} | kind: {info.kind} | side: {info.side}",
        f"  pins: commit={info.pinned_commit or '-'} mixins={info.pinned_mixins or '-'} "
        f"(mixin_rows={info.mixins_count}, states={info.states_count}, internals={info.internals_count})",
        f"  modes: {modes}",
    ]
    if info.issues:
        lines.append(f"  issues: {'; '.join(info.issues)}")
    return "\n".join(lines)


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="meridian_native_build",
        description="Meridian local native mod compiler, .smod normalizer, and LAN build server.",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_inspect = sub.add_parser("inspect", help="Inspect .hmod/.smod archives or mod folders")
    p_inspect.add_argument("--json", action="store_true", help="Output JSON report")
    p_inspect.add_argument("mods", nargs="+", type=Path, help="Mod archives or directories")

    p_build = sub.add_parser("build", help="Compile mods for wasm, desktop, or android")
    p_build.add_argument("--mode", required=True, choices=("wasm", "desktop", "android"))
    p_build.add_argument("--out", required=True, type=Path, help="Output directory")
    p_build.add_argument("--profile", default="fast", choices=("fast", "release"))
    p_build.add_argument("--no-repin", action="store_true", help="Keep original [native] pins")
    p_build.add_argument("mods", nargs="+", type=Path, help="Mod archives or directories")

    p_serve = sub.add_parser("serve", help="Run LAN native mod build HTTP server")
    p_serve.add_argument("--host", default=DEFAULT_HOST)
    p_serve.add_argument("--port", type=int, default=DEFAULT_PORT)
    p_serve.add_argument("--mode", default="android", choices=("android", "desktop"))
    p_serve.add_argument("--profile", default="fast", choices=("fast", "release"))
    p_serve.add_argument("--no-repin", action="store_true")
    p_serve.add_argument("--work-root", type=Path, default=None)

    args = parser.parse_args(list(argv) if argv is not None else None)

    try:
        if args.command == "inspect":
            infos = [inspect_path(p) for p in args.mods]
            if args.json:
                print(json.dumps([info.to_dict() for info in infos], indent=2))
            else:
                print("\n".join(_format_human_inspect(info) for info in infos))
            return 0

        if args.command == "build":
            root = repo_root()
            target_dir = _cargo_target_dir(root)
            if args.mode == "wasm":
                outputs = _build_wasm(args.mods, args.out, root=root, target_dir=target_dir)
                for p in outputs:
                    print(p)
                return 0
            output = _build_native(
                args.mods,
                args.out,
                mode=args.mode,
                profile=args.profile,
                repin=not args.no_repin,
                root=root,
                target_dir=target_dir,
            )
            print(output)
            return 0

        if args.command == "serve":
            server = create_server(
                host=args.host,
                port=args.port,
                mode=args.mode,
                profile=args.profile,
                repin=not args.no_repin,
                work_root=args.work_root,
            )
            actual_host, actual_port = server.server_address[:2]
            print(
                f"Meridian native build server listening on http://{actual_host}:{actual_port} "
                f"(mode={args.mode}, commit={server.coordinator.meridian_commit[:12]})",
                flush=True,
            )
            try:
                server.serve_forever()
            except KeyboardInterrupt:
                pass
            finally:
                server.coordinator.stop()
                server.server_close()
            return 0
    except ModBuildError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    return 1


if __name__ == "__main__":
    raise SystemExit(main())
