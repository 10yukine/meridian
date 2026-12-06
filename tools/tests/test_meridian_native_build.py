#!/usr/bin/env python3
"""Unit tests for tools/meridian_native_build.py."""

from __future__ import annotations

import hashlib
import io
import json
import os
from pathlib import Path
import struct
import sys
import tempfile
import threading
import time
import tomllib
import unittest
import urllib.error
import urllib.request
import zipfile

TOOLS_DIR = Path(__file__).resolve().parents[1]
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import meridian_native_build as mnb


def _make_zip_bytes(entries: dict[str, bytes | str], *, raw_names: bool = False) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for name, content in entries.items():
            data = content.encode("utf-8") if isinstance(content, str) else content
            if raw_names:
                zi = zipfile.ZipInfo("placeholder")
                zi.filename = name
                zf.writestr(zi, data)
            else:
                zf.writestr(name, data)
    return buf.getvalue()


def _write_zip(path: Path, entries: dict[str, bytes | str], *, raw_names: bool = False) -> Path:
    path.write_bytes(_make_zip_bytes(entries, raw_names=raw_names))
    return path


def _frame_build_body(*blobs: bytes) -> bytes:
    parts = []
    for blob in blobs:
        parts.append(struct.pack(">I", len(blob)))
        parts.append(blob)
    return b"".join(parts)


class InspectArchiveTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_inspect_all_kinds_hmod_and_smod(self) -> None:
        commit_a = "a" * 40
        commit_b = "b" * 40

        content_hmod = _write_zip(
            self.tmp / "content.hmod",
            {
                "horizon-mod.toml": (
                    'id = "demo_content"\n'
                    'name = "Demo Content"\n'
                    'version = "1.0.0"\n'
                    'api = "0.2"\n'
                    'capabilities = ["registries"]\n'
                ),
                "data/demo_content/horizon/block/stone.json": "{}",
            },
        )
        info = mnb.inspect_archive(content_hmod)
        self.assertEqual(info.id, "demo_content")
        self.assertEqual(info.kind, "content")
        self.assertEqual(info.source_format, "horizon")
        self.assertIsNone(info.pinned_commit)
        self.assertEqual(info.mixins_count, 0)
        self.assertEqual(info.supported_modes, {"wasm": False, "desktop": True, "android": True})

        content_smod = _write_zip(
            self.tmp / "content.smod",
            {
                "sunrise-mod.toml": 'id = "sunrise_content"\nname = "SC"\nversion = "1"\n',
                "data/sunrise_content/sunrise/item/gem.json": "{}",
            },
        )
        info = mnb.inspect_archive(content_smod)
        self.assertEqual(info.kind, "content")
        self.assertEqual(info.source_format, "sunrise")

        wasm_hmod = _write_zip(
            self.tmp / "zoom.hmod",
            {
                "horizon-mod.toml": (
                    'id = "zoom"\nname = "Zoom"\nversion = "0.1.0"\napi = "0.2"\n'
                    'capabilities = ["registries"]\n\n'
                    '[wasm]\nsha512 = "' + ("0" * 128) + '"\ntoolchain = "1.99.1"\n'
                ),
                "mod.wasm": b"\x00asm\x01\x00\x00\x00",
            },
        )
        info = mnb.inspect_archive(wasm_hmod)
        self.assertEqual(info.kind, "wasm")
        self.assertTrue(info.supported_modes["wasm"])

        native_api_hmod = _write_zip(
            self.tmp / "api.hmod",
            {
                "horizon-mod.toml": (
                    'id = "api_mod"\nname = "API Mod"\nversion = "0.2.0"\napi = "0.2"\n'
                    'side = "client"\ncapabilities = ["registries"]\n\n'
                    f'[native]\ngame = "26.3"\nhorizon = "{commit_a}"\nmixins = "{mnb.MIXINS_REV}"\n'
                ),
                "Cargo.toml": '[package]\nname = "api_mod"\nversion = "0.2.0"\n',
                "src/lib.rs": "pub fn hooks() {}\n",
            },
        )
        info = mnb.inspect_archive(native_api_hmod)
        self.assertEqual(info.kind, "native-api")
        self.assertEqual(info.side, "client")
        self.assertEqual(info.pinned_commit, commit_a)
        self.assertEqual(info.mixins_count, 0)
        self.assertEqual(info.supported_modes, {"wasm": True, "desktop": True, "android": True})

        native_api_internals = _write_zip(
            self.tmp / "api_internals.hmod",
            {
                "horizon-mod.toml": (
                    'id = "api_int"\nname = "API Int"\nversion = "0.2.0"\napi = "0.2"\n'
                    'capabilities = ["registries"]\n\n'
                    f'[native]\ngame = "26.3"\nhorizon = "{commit_a}"\nmixins = "{mnb.MIXINS_REV}"\n\n'
                    '[[internals]]\npath = "horizon_client::game::Game"\n'
                ),
            },
        )
        info = mnb.inspect_archive(native_api_internals)
        self.assertEqual(info.kind, "native-api")
        self.assertFalse(info.supported_modes["wasm"])
        self.assertTrue(info.supported_modes["android"])

        native_mixin_smod = _write_zip(
            self.tmp / "mixin.smod",
            {
                "sunrise-mod.toml": (
                    'id = "mixin_mod"\nname = "Mixin Mod"\nversion = "2"\n\n'
                    f'[native]\ngame = "26.3"\nsunrise = "{commit_b}"\n\n'
                    '[[native.mixin]]\nid = "tick"\ntarget = "sunrise_client::game::tick"\n'
                    'kind = "HEAD"\nhelper = "src/tick.rs"\n'
                ),
            },
        )
        info = mnb.inspect_archive(native_mixin_smod)
        self.assertEqual(info.kind, "native-mixin")
        self.assertEqual(info.source_format, "sunrise")
        self.assertEqual(info.pinned_commit, commit_b)
        self.assertEqual(info.mixins_count, 1)
        self.assertEqual(info.supported_modes, {"wasm": False, "desktop": True, "android": True})

        native_state_hmod = _write_zip(
            self.tmp / "state.hmod",
            {
                "horizon-mod.toml": (
                    'id = "state_mod"\nname = "State Mod"\nversion = "1.0.0"\napi = "0.2"\n'
                    'capabilities = ["registries"]\n\n'
                    f'[native]\ngame = "26.3"\nhorizon = "{commit_a}"\nmixins = "{mnb.MIXINS_REV}"\n\n'
                    '[[native.state]]\nid = "counter"\nowner = "horizon_client::Game"\nfield = "c"\ntype = "u32"\n'
                ),
            },
        )
        info = mnb.inspect_archive(native_state_hmod)
        self.assertEqual(info.kind, "native-state")
        self.assertEqual(info.states_count, 1)
        self.assertEqual(info.supported_modes, {"wasm": False, "desktop": True, "android": True})

    def test_rejects_zip_slip_symlinks_and_oversized(self) -> None:
        for bad_name in ("../escape.txt", "a/../../b.txt", "C:drive.txt", "/abs.txt"):
            bad_zip = _write_zip(
                self.tmp / "bad.hmod",
                {
                    "horizon-mod.toml": 'id = "bad"\nname = "Bad"\nversion = "1.0.0"\napi = "0.2"\ncapabilities = ["registries"]\n',
                    bad_name: "nope",
                },
                raw_names=True,
            )
            with self.assertRaises(mnb.ModSecurityError, msg=f"expected rejection for {bad_name}"):
                mnb.inspect_archive(bad_zip)

        # Backslash zip-slip crafted in ZIP headers (e.g. ..\..\evil.txt) and direct validator check
        backslash_bytes = _make_zip_bytes(
            {
                "horizon-mod.toml": 'id = "bad"\nname = "Bad"\nversion = "1.0.0"\napi = "0.2"\ncapabilities = ["registries"]\n',
                "../../evil.txt": "nope",
            },
            raw_names=True,
        ).replace(b"../../evil.txt", b"..\\..\\evil.txt")
        backslash_zip = self.tmp / "backslash.hmod"
        backslash_zip.write_bytes(backslash_bytes)
        with self.assertRaises(mnb.ModSecurityError):
            mnb.inspect_archive(backslash_zip)
        with self.assertRaises(mnb.ModSecurityError):
            mnb._validate_archive_entry_path("sub\\file.txt", False)

        symlink_zip = self.tmp / "symlink.hmod"
        with zipfile.ZipFile(symlink_zip, "w") as zf:
            zf.writestr(
                "horizon-mod.toml",
                'id = "sym"\nname = "Sym"\nversion = "1.0.0"\napi = "0.2"\ncapabilities = ["registries"]\n',
            )
            zi = zipfile.ZipInfo("src/link.rs")
            zi.external_attr = (0o120777 << 16)
            zf.writestr(zi, "/etc/passwd")
        with self.assertRaises(mnb.ModSecurityError):
            mnb.inspect_archive(symlink_zip)

        # Oversized declared header (> 512 MiB) in central directory
        raw_big = bytearray(
            _make_zip_bytes(
                {
                    "horizon-mod.toml": 'id = "big"\nname = "Big"\nversion = "1.0.0"\napi = "0.2"\ncapabilities = ["registries"]\n',
                    "assets/big.bin": b"x",
                }
            )
        )
        cd_sig = raw_big.rfind(b"PK\x01\x02")
        self.assertGreater(cd_sig, 0)
        # Central directory header offset 24 = uncompressed size (4 bytes LE)
        raw_big[cd_sig + 24 : cd_sig + 28] = struct.pack("<I", mnb.MAX_ARCHIVE_BYTES + 1)
        big_zip = self.tmp / "big.hmod"
        big_zip.write_bytes(bytes(raw_big))
        with self.assertRaises(mnb.ModSecurityError):
            mnb.inspect_archive(big_zip)

        # Both manifests present
        dual_zip = _write_zip(
            self.tmp / "dual.hmod",
            {
                "horizon-mod.toml": 'id = "x"\nname = "X"\nversion = "1.0.0"\napi = "0.2"\ncapabilities = ["registries"]\n',
                "sunrise-mod.toml": 'id = "x"\nname = "X"\nversion = "1"\n',
            },
        )
        with self.assertRaises(mnb.ModBuildError):
            mnb.inspect_archive(dual_zip)


class NormalizeModDirTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_translates_smod_to_hmod_and_repins(self) -> None:
        old_commit = "1" * 40
        new_commit = "9" * 40
        smod = _write_zip(
            self.tmp / "example.smod",
            {
                "sunrise-mod.toml": (
                    'id = "example_smod"\n'
                    'name = "Example Sunrise Mod"\n'
                    'version = "1"\n'
                    'side = "both"\n\n'
                    '[native]\n'
                    'game = "26.3"\n'
                    f'sunrise = "{old_commit}"\n\n'
                    '[[native.mixin]]\n'
                    'id = "tick_hook"\n'
                    'target = "sunrise_client::game::Game::tick"\n'
                    'kind = "HEAD"\n'
                    'helper = "src/mixins/tick_hook.rs"\n\n'
                    '[[native.module]]\n'
                    'id = "helper"\n'
                    'file = "crates/sunrise-client/src/game/mod.rs"\n'
                    'name = "helper"\n'
                    'source = "src/helper.rs"\n\n'
                    '[[inject]]\n'
                    'id = "world_step"\n'
                    'at = "sunrise_core::world::World::step"\n'
                    'kind = "head"\n'
                    'with = "on_step"\n'
                ),
                "Cargo.toml": (
                    '[package]\n'
                    'name = "example-smod"\n'
                    'version = "1.2"\n'
                    'edition = "2024"\n\n'
                    '[dependencies]\n'
                    'mod_api = { package = "sunrise-mod-api", path = ".sunrise/sdk/api/crates/sunrise-mod-api" }\n'
                    'sunrise-mod-points = { path = ".sunrise/sdk/api/crates/sunrise-mod-points" }\n'
                    'sunrise-internals = { path = ".sunrise/sdk/api/crates/sunrise-internals" }\n'
                ),
                "src/lib.rs": (
                    "use sunrise_mod_points as mod_points;\n"
                    "use sunrise_internals::Foo;\n"
                    "pub fn touch() { sunrise_client::game::ping(); sunrise_core::math::abs(); }\n"
                ),
                "src/mixins/tick_hook.rs": 'pub fn hook() { let _ = "crates/sunrise-client"; }\n',
                "src/helper.rs": "pub fn help() {}\n",
                "data/example_smod/sunrise/block/test.json": '{"id":"example_smod:test"}',
            },
        )

        dst = self.tmp / "out_mod"
        info = mnb.normalize_mod_dir(smod, dst, repin_commit=new_commit)

        self.assertEqual(info.id, "example_smod")
        self.assertEqual(info.version, "1.0.0")
        self.assertEqual(info.kind, "native-mixin")
        self.assertEqual(info.pinned_commit, new_commit)
        self.assertEqual(info.pinned_mixins, mnb.MIXINS_REV)

        self.assertFalse((dst / "sunrise-mod.toml").exists())
        self.assertTrue((dst / "horizon-mod.toml").is_file())
        manifest = tomllib.loads((dst / "horizon-mod.toml").read_text(encoding="utf-8"))
        self.assertEqual(manifest["version"], "1.0.0")
        self.assertEqual(manifest["api"], "0.2")
        self.assertEqual(manifest["capabilities"], ["registries"])
        self.assertNotIn("sunrise", manifest["native"])
        self.assertEqual(manifest["native"]["horizon"], new_commit)
        self.assertEqual(manifest["native"]["mixins"], mnb.MIXINS_REV)
        self.assertEqual(manifest["native"]["mixin"][0]["target"], "horizon_client::game::Game::tick")
        self.assertEqual(manifest["native"]["module"][0]["file"], "crates/horizon-client/src/game/mod.rs")
        self.assertEqual(manifest["inject"][0]["at"], "horizon_core::world::World::step")

        cargo = tomllib.loads((dst / "Cargo.toml").read_text(encoding="utf-8"))
        self.assertEqual(cargo["package"]["version"], "1.2.0")
        deps = cargo["dependencies"]
        self.assertEqual(deps["mod_api"]["package"], "horizon-mod-api")
        self.assertEqual(deps["mod_api"]["path"], ".horizon/sdk/api/crates/horizon-mod-api")
        self.assertIn("horizon-mod-points", deps)
        self.assertEqual(deps["horizon-mod-points"]["path"], ".horizon/sdk/api/crates/horizon-mod-points")
        self.assertIn("horizon-internals", deps)
        self.assertEqual(deps["horizon-internals"]["path"], ".horizon/sdk/api/crates/horizon-internals")
        self.assertNotIn("sunrise-mod-points", deps)
        self.assertNotIn("sunrise-internals", deps)

        lib_rs = (dst / "src" / "lib.rs").read_text(encoding="utf-8")
        self.assertIn("use horizon_mod_points as mod_points;", lib_rs)
        self.assertIn("use horizon_internals::Foo;", lib_rs)
        self.assertIn("horizon_client::game::ping()", lib_rs)
        self.assertIn("horizon_core::math::abs()", lib_rs)

        hook_rs = (dst / "src" / "mixins" / "tick_hook.rs").read_text(encoding="utf-8")
        self.assertIn("crates/horizon-client", hook_rs)

        self.assertFalse((dst / "data" / "example_smod" / "sunrise").exists())
        self.assertTrue((dst / "data" / "example_smod" / "horizon" / "block" / "test.json").is_file())

    def test_rejects_unsupported_sunrise_fields(self) -> None:
        for field_name in ("served_by", "builtin", "library", "runtime", "serves_content"):
            smod = _write_zip(
                self.tmp / f"{field_name}.smod",
                {
                    "sunrise-mod.toml": (
                        f'id = "bad_{field_name}"\nname = "Bad"\nversion = "1"\n{field_name} = true\n'
                    ),
                },
            )
            info = mnb.inspect_archive(smod)
            self.assertFalse(any(info.supported_modes.values()))
            with self.assertRaises(mnb.ModBuildError):
                mnb.normalize_mod_dir(smod, self.tmp / f"out_{field_name}")


class BundleAndStagingHelpersTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_pack_bundle_writes_valid_record_and_sha256(self) -> None:
        lib_so = self.tmp / "libmeridian.so"
        lib_payload = b"\x7fELF" + b"meridian-test-so-bytes" * 16
        lib_so.write_bytes(lib_payload)
        expected_sha = hashlib.sha256(lib_payload).hexdigest()

        mod_hmod = _write_zip(
            self.tmp / "alpha.hmod",
            {"horizon-mod.toml": 'id = "alpha"\nname = "Alpha"\nversion = "0.1.0"\napi = "0.2"\ncapabilities = ["registries"]\n'},
        )
        out_bundle = self.tmp / "out" / "meridian-native.mnbundle"
        record = {
            "schema": 1,
            "meridian_commit": "c" * 40,
            "apk_version": "0.1.3",
            "abi": "arm64-v8a",
            "mods": [
                {
                    "id": "alpha",
                    "name": "Alpha",
                    "version": "0.1.0",
                    "side": "both",
                    "has_mixins": True,
                }
            ],
        }
        result = mnb.pack_bundle(out_bundle, record, lib_so, [mod_hmod])
        self.assertEqual(result, out_bundle)
        self.assertTrue(out_bundle.is_file())

        with zipfile.ZipFile(out_bundle, "r") as zf:
            names = set(zf.namelist())
            self.assertEqual(names, {"build.json", "libmeridian.so", "mods/alpha.hmod"})
            parsed = json.loads(zf.read("build.json").decode("utf-8"))
            self.assertEqual(parsed["schema"], 1)
            self.assertEqual(parsed["meridian_commit"], "c" * 40)
            self.assertEqual(parsed["apk_version"], "0.1.3")
            self.assertEqual(parsed["abi"], "arm64-v8a")
            self.assertEqual(parsed["library"], "libmeridian.so")
            self.assertEqual(parsed["sha256"], expected_sha)
            self.assertEqual(parsed["mods"][0]["id"], "alpha")
            self.assertEqual(zf.read("libmeridian.so"), lib_payload)
            self.assertEqual(zf.read("mods/alpha.hmod"), mod_hmod.read_bytes())

    def test_sync_tree_incremental_preserves_mtimes(self) -> None:
        src = self.tmp / "src"
        dst = self.tmp / "dst"
        (src / "crates").mkdir(parents=True)
        (src / "crates" / "keep.rs").write_text("unchanged\n", encoding="utf-8")
        (src / "crates" / "change.rs").write_text("v1\n", encoding="utf-8")
        (dst / "target").mkdir(parents=True)
        (dst / "target" / "artifact.rlib").write_bytes(b"cached")

        updated, removed = mnb.sync_tree_incremental(src, dst)
        self.assertEqual((updated, removed), (2, 0))

        old_mtime = 1_700_000_000.0
        os.utime(dst / "crates" / "keep.rs", (old_mtime, old_mtime))

        (src / "crates" / "change.rs").write_text("v2\n", encoding="utf-8")
        (src / "crates" / "extra.rs").write_text("new\n", encoding="utf-8")
        updated, removed = mnb.sync_tree_incremental(src, dst)
        self.assertEqual((updated, removed), (2, 0))
        self.assertEqual((dst / "crates" / "keep.rs").stat().st_mtime, old_mtime)
        self.assertEqual((dst / "crates" / "change.rs").read_text(encoding="utf-8"), "v2\n")
        self.assertTrue((dst / "target" / "artifact.rlib").is_file())

    def _write_build_env(self, commit: str, **over) -> Path:
        files = {}
        for name in ("wasm", "zoom", "hud"):
            files[name] = self.tmp / f"{name}.bin"
            files[name].write_bytes(b"x")
        data = {
            "HORIZON_MSA_CLIENT_ID": "client",
            "MERIDIAN_RELEASE": True,
            "MERIDIAN_GAME_BUILD_ID": commit,
            "MERIDIAN_WASM_STD": str(files["wasm"]),
            "MERIDIAN_BUILTIN_LOGICAL_ZOOM": str(files["zoom"]),
            "MERIDIAN_EXPORTERS_ZIP": None,
            "MERIDIAN_BUILTIN_BEDROCK_HUD": str(files["hud"]),
        }
        data.update(over)
        path = self.tmp / mnb.ANDROID_BUILD_ENV_FILE
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data), encoding="utf-8")
        return path

    def test_android_build_env_is_required_and_checked(self) -> None:
        commit = "a" * 40
        with self.assertRaisesRegex(mnb.ModBuildError, "Build-Apk.ps1"):
            mnb.load_android_build_env(self.tmp, commit)
        self._write_build_env("b" * 40)
        with self.assertRaisesRegex(mnb.ModBuildError, "another commit"):
            mnb.load_android_build_env(self.tmp, commit)
        self._write_build_env(commit, MERIDIAN_WASM_STD=str(self.tmp / "gone.wasm"))
        with self.assertRaisesRegex(mnb.ModBuildError, "missing file"):
            mnb.load_android_build_env(self.tmp, commit)
        env_file = self._write_build_env(commit)
        env = mnb.load_android_build_env(self.tmp, commit)
        self.assertEqual(env["MERIDIAN_RELEASE"], "1")
        self.assertEqual(env["HORIZON_MSA_CLIENT_ID"], "client")
        self.assertIsNone(env["MERIDIAN_EXPORTERS_ZIP"])
        self.assertTrue(Path(env["MERIDIAN_WASM_STD"]).is_file())
        self._write_build_env(commit, MERIDIAN_RELEASE=False)
        self.assertIsNone(mnb.load_android_build_env(self.tmp, commit)["MERIDIAN_RELEASE"])
        self.assertTrue(env_file.is_file())

    def test_native_stage_dir_is_stable_per_mod_set(self) -> None:
        a = mnb._native_stage_dir(self.tmp, "android", "fast", ["b", "a"])
        self.assertEqual(a, mnb._native_stage_dir(self.tmp, "android", "fast", ["a", "b"]))
        self.assertNotEqual(a, mnb._native_stage_dir(self.tmp, "android", "fast", ["a"]))
        self.assertNotEqual(a, mnb._native_stage_dir(self.tmp, "android", "release", ["a", "b"]))

    def test_export_clean_source_drains_archive_before_waiting(self) -> None:
        import tarfile
        from unittest import mock

        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w") as tf:
            data = b"source"
            member = tarfile.TarInfo("source.txt")
            member.size = len(data)
            tf.addfile(member, io.BytesIO(data))
        archive.write(b"\0" * 200_000)
        archive.seek(0)

        proc = mock.Mock(stdout=archive)
        def wait():
            self.assertEqual(archive.tell(), len(archive.getbuffer()))
            return 0
        proc.wait.side_effect = wait
        with mock.patch.object(mnb.subprocess, "Popen", return_value=proc):
            mnb._export_clean_source(self.tmp, self.tmp / "out", "revision")
        self.assertEqual((self.tmp / "out" / "source.txt").read_bytes(), b"source")

    def test_apply_mixins_materializes_before_apply_on_same_dir(self) -> None:
        from unittest import mock

        src = self.tmp / "source"
        with mock.patch.object(mnb.subprocess, "run") as run:
            mnb._apply_mixins(Path("stage"), Path("mixins"), src, self.tmp / "in", self.tmp / "out")
        first, second = (call.args[0] for call in run.call_args_list)
        self.assertEqual(first, ["stage", "materialize", str(src)])
        self.assertEqual(second[:4], ["mixins", "apply", "--workspace", str(src)])

    def test_export_clean_source_does_not_hang_when_extraction_fails(self) -> None:
        import subprocess
        from unittest import mock

        repo = self.tmp / "repo"
        repo.mkdir()
        for i in range(200):
            (repo / f"f{i}.txt").write_bytes(os.urandom(50_000))
        git = ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t"]
        subprocess.run([*git, "init", "-q"], check=True)
        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "commit", "-qm", "x"], check=True)
        commit = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
        with mock.patch.object(mnb.tarfile, "open", side_effect=OSError("disk full")):
            with self.assertRaisesRegex(OSError, "disk full"):
                mnb._export_clean_source(repo, self.tmp / "out", commit)

    def test_apply_unified_diff_and_generate_native_mods_rs(self) -> None:
        tree = self.tmp / "patch_tree"
        (tree / "src").mkdir(parents=True)
        (tree / "src" / "lib.rs").write_text("one\ntwo\nthree\nfour\n", encoding="utf-8")
        diff = (
            "--- a/src/lib.rs\n"
            "+++ b/src/lib.rs\n"
            "@@ -2,2 +2,3 @@\n"
            " two\n"
            "-three\n"
            "+three_patched\n"
            "+three_extra\n"
            " four\n"
        )
        mnb.apply_unified_diff(tree, diff)
        self.assertEqual(
            (tree / "src" / "lib.rs").read_text(encoding="utf-8"),
            "one\ntwo\nthree_patched\nthree_extra\nfour\n",
        )

        info = mnb.ModInfo(
            id="alpha",
            name="Alpha",
            version="0.1.0",
            side="client",
            kind="native-mixin",
            source_format="horizon",
        )
        rs = mnb.generate_native_mods_rs([(info, "meridian_native_mod_0")])
        self.assertIn("pub(super) fn start()", rs)
        self.assertIn("horizon_game::main_with_android_built_mods(entries(), &slots(), BUILT)", rs)
        self.assertIn('"alpha" => meridian_native_mod_0::hooks,', rs)
        self.assertIn('BuiltMod { id: "alpha", version: "0.1.0", side: mod_api::Side::Client }', rs)


    def test_mixin_staging_and_crate_alias(self) -> None:
        workspace = self.tmp / "workspace"
        mod = self.tmp / "mod"
        (mod / "src" / "mixins").mkdir(parents=True)
        (mod / "src" / "mixins" / "hook.rs").write_text("mod_example::hook();", encoding="utf-8")
        (mod / "icon.png").write_bytes(b"image")
        (mod / "Cargo.toml").write_text('[package]\nname="mod-example"\nversion="1.0.0"\n', encoding="utf-8")
        (mod / "horizon-mod.toml").write_text(
            'id="example"\nversion="1.0.0"\n[native]\n'
            '[[native.mixin]]\nid="hook"\ntarget="horizon_client::game::f"\nkind="HEAD"\nhelper="src/mixins/hook.rs"\n', encoding="utf-8")
        info = mnb.inspect_path(mod)
        staged = self.tmp / "mixins"
        self.assertTrue(mnb._stage_mixins_inputs([(info, mod)], staged, "a" * 40))
        self.assertEqual((staged / "example/src/mixins/hook.rs").read_text(), "mod_example::hook();")
        self.assertFalse((staged / "example/icon.png").exists())
        for name, lib in (("horizon-client", "src/lib.rs"), ("horizon-client-lib", "../horizon-client/src/client_lib.rs")):
            crate = workspace / "crates" / name
            crate.mkdir(parents=True)
            (crate / "Cargo.toml").write_text(f'[package]\nname="{name}"\nversion="1.0.0"\n[lib]\npath="{lib}"\n', encoding="utf-8")
        mnb._wire_mixin_dependencies(workspace, [(info, mod)])
        for name in ("horizon-client", "horizon-client-lib"):
            cargo = tomllib.loads((workspace / "crates" / name / "Cargo.toml").read_text())
            self.assertEqual(cargo["dependencies"]["mod_example"]["package"], "mod-example")
            self.assertEqual(cargo["dependencies"]["mod_example"]["path"], "../../native-mods/example")

    def test_builtin_network_compiler_is_disabled(self) -> None:
        self.assertEqual(mnb.DEFAULT_HOST, "127.0.0.1")
        with self.assertRaisesRegex(mnb.ModBuildError, "Network compilation is disabled"):
            mnb.create_server(host="0.0.0.0", meridian_commit="a" * 40)


class ServeHTTPTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.commit = "d" * 40
        self.build_calls: list[tuple[str, int]] = []
        self.build_gate = threading.Event()
        self.build_gate.set()
        self.fail_next = False

        def fake_builder(
            job_id: str,
            mod_paths: list[Path],
            out_bundle: Path,
            commit: str,
            mode: str,
        ) -> Path:
            self.build_gate.wait(timeout=5.0)
            self.build_calls.append((job_id, len(mod_paths)))
            if self.fail_next:
                raise RuntimeError("simulated compiler failure")
            job_dir = self.tmp / f"job-{job_id[:8]}"
            job_dir.mkdir(parents=True, exist_ok=True)
            lib_path = job_dir / "libmeridian.so"
            lib_path.write_bytes(b"\x7fELF" + os.urandom(128) + b"TAIL-MARKER")
            hmods = []
            for idx, mp in enumerate(mod_paths):
                norm_dir = job_dir / f"norm_{idx}"
                info = mnb.normalize_mod_dir(mp, norm_dir, repin_commit=commit)
                dst_mod = job_dir / f"{info.id}.hmod"
                mnb._package_hmod_from_dir(norm_dir, dst_mod)
                hmods.append(dst_mod)
            return mnb.pack_bundle(
                out_bundle,
                {
                    "schema": 1,
                    "meridian_commit": commit,
                    "apk_version": "0.1.3",
                    "abi": "arm64-v8a",
                    "mods": [
                        {
                            "id": f"m{i}",
                            "name": f"M{i}",
                            "version": "1.0.0",
                            "side": "both",
                            "has_mixins": True,
                        }
                        for i in range(len(mod_paths))
                    ],
                },
                lib_path,
                hmods,
            )

        self.server = mnb.create_server(
            "127.0.0.1",
            0,
            mode="android",
            work_root=self.tmp / "server-work",
            meridian_commit=self.commit,
            builder_fn=fake_builder,
        )
        host, port = self.server.server_address[:2]
        self.base_url = f"http://{host}:{port}"
        self.server_thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.server_thread.start()

    def tearDown(self) -> None:
        self.build_gate.set()
        self.server.shutdown()
        self.server.coordinator.stop()
        self.server.server_close()
        self.server_thread.join(timeout=5.0)
        self._tmp.cleanup()

    def _request(
        self,
        method: str,
        path: str,
        body: bytes | None = None,
        headers: dict[str, str] | None = None,
    ) -> tuple[int, dict[str, str], bytes]:
        req = urllib.request.Request(
            f"{self.base_url}{path}",
            data=body,
            headers=headers or {},
            method=method,
        )
        try:
            with urllib.request.urlopen(req, timeout=5.0) as resp:
                return resp.status, dict(resp.headers.items()), resp.read()
        except urllib.error.HTTPError as err:
            with err:
                return err.code, dict(err.headers.items()), err.read()

    def test_health_build_dedup_poll_and_range_download(self) -> None:
        status, _, data = self._request("GET", "/v1/health")
        self.assertEqual(status, 200)
        health = json.loads(data.decode("utf-8"))
        self.assertEqual(health["status"], "ok")
        self.assertEqual(health["meridian_commit"], self.commit)
        self.assertEqual(health["abi"], "arm64-v8a")
        self.assertFalse(health["busy"])

        mod_a = _make_zip_bytes(
            {
                "horizon-mod.toml": (
                    'id = "alpha"\nname = "Alpha"\nversion = "0.1.0"\napi = "0.2"\n'
                    'capabilities = ["registries"]\n\n'
                    f'[native]\ngame = "26.3"\nhorizon = "{"1" * 40}"\nmixins = "{mnb.MIXINS_REV}"\n'
                ),
            }
        )
        mod_b = _make_zip_bytes(
            {
                "sunrise-mod.toml": 'id = "beta"\nname = "Beta"\nversion = "2"\n',
                "data/beta/sunrise/item/ingot.json": "{}",
            }
        )

        # Submit mod_a + mod_b
        status, _, data = self._request("POST", "/v1/build", body=_frame_build_body(mod_a, mod_b))
        self.assertEqual(status, 200)
        job_id = json.loads(data.decode("utf-8"))["job_id"]
        self.assertRegex(job_id, r"^[0-9a-f]{64}$")

        # Wait until done
        deadline = time.monotonic() + 5.0
        job_state = None
        while time.monotonic() < deadline:
            s_code, _, s_body = self._request("GET", f"/v1/job/{job_id}")
            self.assertEqual(s_code, 200)
            job_state = json.loads(s_body.decode("utf-8"))
            if job_state["state"] in ("done", "failed"):
                break
            time.sleep(0.02)
        self.assertIsNotNone(job_state)
        self.assertEqual(job_state["state"], "done")
        self.assertIsNone(job_state["error"])

        # Deduplication: reversed mod order returns same job_id and does NOT re-run builder
        status, _, data = self._request("POST", "/v1/build", body=_frame_build_body(mod_b, mod_a))
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(data.decode("utf-8"))["job_id"], job_id)
        self.assertEqual(len(self.build_calls), 1)

        # Full download
        status, headers, full_bytes = self._request("GET", f"/v1/job/{job_id}/bundle")
        self.assertEqual(status, 200)
        self.assertGreater(len(full_bytes), 64)
        with zipfile.ZipFile(io.BytesIO(full_bytes), "r") as zf:
            self.assertIn("build.json", zf.namelist())
            self.assertIn("libmeridian.so", zf.namelist())

        # Range download: first 64 bytes + remainder
        status1, h1, part1 = self._request(
            "GET", f"/v1/job/{job_id}/bundle", headers={"Range": "bytes=0-63"}
        )
        self.assertEqual(status1, 206)
        self.assertEqual(len(part1), 64)
        self.assertEqual(h1.get("Content-Range"), f"bytes 0-63/{len(full_bytes)}")

        status2, h2, part2 = self._request(
            "GET", f"/v1/job/{job_id}/bundle", headers={"Range": "bytes=64-"}
        )
        self.assertEqual(status2, 206)
        self.assertEqual(h2.get("Content-Range"), f"bytes 64-{len(full_bytes) - 1}/{len(full_bytes)}")
        self.assertEqual(part1 + part2, full_bytes)

        # Out-of-bounds Range returns 416
        status_oob, _, _ = self._request(
            "GET", f"/v1/job/{job_id}/bundle", headers={"Range": f"bytes={len(full_bytes) + 10}-"}
        )
        self.assertEqual(status_oob, 416)

    def test_build_validation_and_failed_job_reporting(self) -> None:
        # Empty / truncated body
        code, _, _ = self._request("POST", "/v1/build", body=b"\x00\x00")
        self.assertEqual(code, 400)

        # Failed build transitions job to failed with error message
        self.fail_next = True
        mod_c = _make_zip_bytes(
            {"horizon-mod.toml": 'id = "gamma"\nname = "Gamma"\nversion = "1.0.0"\napi = "0.2"\ncapabilities = ["registries"]\n'}
        )
        code, _, body = self._request("POST", "/v1/build", body=_frame_build_body(mod_c))
        self.assertEqual(code, 200)
        job_id = json.loads(body.decode("utf-8"))["job_id"]

        deadline = time.monotonic() + 5.0
        state = None
        while time.monotonic() < deadline:
            _, _, s_body = self._request("GET", f"/v1/job/{job_id}")
            state = json.loads(s_body.decode("utf-8"))
            if state["state"] in ("done", "failed"):
                break
            time.sleep(0.02)
        self.assertEqual(state["state"], "failed")
        self.assertIn("simulated compiler failure", state["error"])


class CLISmokeTests(unittest.TestCase):
    def test_inspect_cli_json_output(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            archive = _write_zip(
                Path(td) / "demo.hmod",
                {"horizon-mod.toml": 'id = "demo"\nname = "Demo"\nversion = "0.1.0"\napi = "0.2"\ncapabilities = ["registries"]\n'},
            )
            stdout_buf = io.StringIO()
            old_stdout = sys.stdout
            try:
                sys.stdout = stdout_buf
                rc = mnb.main(["inspect", "--json", str(archive)])
            finally:
                sys.stdout = old_stdout
            self.assertEqual(rc, 0)
            parsed = json.loads(stdout_buf.getvalue())
            self.assertEqual(len(parsed), 1)
            self.assertEqual(parsed[0]["id"], "demo")
            self.assertEqual(parsed[0]["kind"], "content")


class HorizonMixinsMirrorTests(unittest.TestCase):
    def test_prebuilt_mixins_asset_selection(self) -> None:
        self.assertEqual(
            mnb._prebuilt_mixins_asset("win32", "AMD64"),
            mnb.MIXINS_PREBUILT[("win32", "AMD64")],
        )
        self.assertEqual(
            mnb._prebuilt_mixins_asset("linux", "x86_64"),
            mnb.MIXINS_PREBUILT[("linux", "x86_64")],
        )
        self.assertEqual(
            mnb._prebuilt_mixins_asset("linux", "aarch64"),
            mnb.MIXINS_PREBUILT[("linux", "aarch64")],
        )
        self.assertIsNone(mnb._prebuilt_mixins_asset("darwin", "arm64"))

    def test_download_verified_checks_sha256(self) -> None:
        import io
        import tempfile
        from unittest import mock

        payload = b"horizon-mixins-binary"
        digest = hashlib.sha256(payload).hexdigest()

        class _FakeResp(io.BytesIO):
            def __enter__(self):
                return self

            def __exit__(self, *_args):
                self.close()

        with tempfile.TemporaryDirectory() as tmp:
            ok_dest = Path(tmp) / "ok.bin"
            with mock.patch.object(mnb.urllib.request, "urlopen", return_value=_FakeResp(payload)):
                mnb._download_verified("https://dl.playhorizon.dev/ok.bin", ok_dest, digest)
            self.assertEqual(ok_dest.read_bytes(), payload)

            bad_dest = Path(tmp) / "bad.bin"
            with mock.patch.object(mnb.urllib.request, "urlopen", return_value=_FakeResp(b"tampered")):
                with self.assertRaises(mnb.ModSecurityError):
                    mnb._download_verified("https://dl.playhorizon.dev/bad.bin", bad_dest, digest)
            self.assertFalse(bad_dest.exists())

    def test_download_retries_timeout_but_not_hash_or_http_errors(self) -> None:
        import io
        import tempfile
        import urllib.error
        from unittest import mock

        payload = b"complete"
        digest = hashlib.sha256(payload).hexdigest()
        class TimedOut(io.BytesIO):
            def read(self, *_args):
                raise TimeoutError("timed out")

        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "download"
            with mock.patch.object(mnb.urllib.request, "urlopen", side_effect=[TimedOut(b"partial"), io.BytesIO(payload)]) as request:
                mnb._download_verified("https://example.invalid/tool", dest, digest)
            self.assertEqual(request.call_count, 2)
            self.assertEqual(dest.read_bytes(), payload)
            with mock.patch.object(mnb.urllib.request, "urlopen", return_value=io.BytesIO(b"bad")) as request:
                with self.assertRaises(mnb.ModSecurityError):
                    mnb._download_verified("https://example.invalid/tool", dest, digest)
                self.assertEqual(request.call_count, 1)
            error = urllib.error.HTTPError("https://example.invalid/tool", 404, "missing", {}, None)
            with mock.patch.object(mnb.urllib.request, "urlopen", side_effect=error) as request:
                with self.assertRaises(urllib.error.HTTPError):
                    mnb._download_verified("https://example.invalid/tool", dest, digest)
                self.assertEqual(request.call_count, 1)

    def test_ensure_horizon_mixins_patch_mismatch_and_prebuilt(self) -> None:
        import io
        import tarfile
        import tempfile
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            root = tmp_path / "repo"
            patch_path = root / mnb.MIXINS_PATCH_REL
            patch_path.parent.mkdir(parents=True, exist_ok=True)
            patch_path.write_text("stale patch\n", encoding="utf-8")

            with mock.patch.dict(mnb.os.environ, {}, clear=False):
                mnb.os.environ.pop("HORIZON_MIXINS_BIN", None)
                with self.assertRaises(mnb.ModBuildError):
                    mnb.ensure_horizon_mixins(root, tmp_path / "cache-bad", tmp_path / "target")

            real_patch = Path(__file__).resolve().parents[2] / mnb.MIXINS_PATCH_REL
            patch_path.write_bytes(real_patch.read_bytes())

            archive_buf = io.BytesIO()
            binary_bytes = b"fake-mixins-elf"
            with tarfile.open(fileobj=archive_buf, mode="w:gz") as tf:
                info = tarfile.TarInfo(name=f"horizon-mixins{mnb.EXE_SUFFIX}")
                info.size = len(binary_bytes)
                tf.addfile(info, io.BytesIO(binary_bytes))
            archive_bytes = archive_buf.getvalue()
            archive_sha = hashlib.sha256(archive_bytes).hexdigest()

            def _fake_download(_url: str, dest: Path, expected: str) -> None:
                self.assertEqual(expected, archive_sha)
                dest.write_bytes(archive_bytes)

            with (
                mock.patch.object(mnb, "_prebuilt_mixins_asset", return_value=("test-mixins.tar.gz", archive_sha)),
                mock.patch.object(mnb, "_download_verified", side_effect=_fake_download),
                mock.patch.dict(mnb.os.environ, {}, clear=False),
            ):
                mnb.os.environ.pop("HORIZON_MIXINS_BIN", None)
                bin_path = mnb.ensure_horizon_mixins(root, tmp_path / "cache-ok", tmp_path / "target")
            self.assertTrue(bin_path.is_file())
            self.assertEqual(bin_path.read_bytes(), binary_bytes)

    def test_cache_override_and_atomic_recovery(self) -> None:
        import tempfile
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            root = base / "repo"
            patch = root / mnb.MIXINS_PATCH_REL
            patch.parent.mkdir(parents=True)
            patch.write_bytes((Path(__file__).resolve().parents[2] / mnb.MIXINS_PATCH_REL).read_bytes())
            payload = b"verified executable"
            digest = hashlib.sha256(payload).hexdigest()
            cache = base / "cache"
            target = base / "target"
            override = base / "override"
            override.write_bytes(b"user binary")
            with mock.patch.dict(mnb.os.environ, {"HORIZON_MIXINS_BIN": str(override)}):
                self.assertEqual(mnb.ensure_horizon_mixins(base / "missing", cache, target), override)
            with mock.patch.dict(mnb.os.environ, {"HORIZON_MIXINS_BIN": str(base / "missing")}):
                with self.assertRaisesRegex(mnb.ModBuildError, "HORIZON_MIXINS_BIN"):
                    mnb.ensure_horizon_mixins(root, cache, target)

            def download(_url, dest, _expected):
                dest.write_bytes(payload)

            with (mock.patch.dict(mnb.os.environ, {}, clear=True),
                  mock.patch.object(mnb, "_prebuilt_mixins_asset", return_value=("test.exe", digest)),
                  mock.patch.object(mnb, "_download_verified", side_effect=download) as fetch):
                binary = mnb.ensure_horizon_mixins(root, cache, target)
                self.assertEqual(mnb.ensure_horizon_mixins(root, cache, target), binary)
                self.assertEqual(fetch.call_count, 1)
                binary.write_bytes(b"truncated")
                mnb.ensure_horizon_mixins(root, cache, target)
                self.assertEqual(binary.read_bytes(), payload)
                self.assertEqual(fetch.call_count, 2)
                patch.write_text("changed", encoding="utf-8")
                with self.assertRaises(mnb.ModBuildError):
                    mnb.ensure_horizon_mixins(root, cache, target)

    def test_archive_cache_receipt_and_interrupted_install(self) -> None:
        import io
        import tarfile
        import tempfile
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            root = base / "repo"
            patch = root / mnb.MIXINS_PATCH_REL
            patch.parent.mkdir(parents=True)
            patch.write_bytes((Path(__file__).resolve().parents[2] / mnb.MIXINS_PATCH_REL).read_bytes())
            archive = io.BytesIO()
            with tarfile.open(fileobj=archive, mode="w:gz") as tf:
                member = tarfile.TarInfo(f"horizon-mixins{mnb.EXE_SUFFIX}")
                member.size = 6
                tf.addfile(member, io.BytesIO(b"binary"))
            blob = archive.getvalue()
            digest = hashlib.sha256(blob).hexdigest()
            def download(_url, dest, _expected):
                dest.write_bytes(blob)
            with (mock.patch.dict(mnb.os.environ, {}, clear=True),
                  mock.patch.object(mnb, "_prebuilt_mixins_asset", return_value=("test.tar.gz", digest)),
                  mock.patch.object(mnb, "_download_verified", side_effect=download) as fetch):
                binary = mnb.ensure_horizon_mixins(root, base / "cache", base / "target")
                mnb.ensure_horizon_mixins(root, base / "cache", base / "target")
                self.assertEqual(fetch.call_count, 1)
                binary.write_bytes(b"broken")
                with mock.patch.object(mnb.os, "replace", side_effect=OSError("interrupted")):
                    with self.assertRaisesRegex(OSError, "interrupted"):
                        mnb.ensure_horizon_mixins(root, base / "cache", base / "target")
                self.assertEqual(binary.read_bytes(), b"broken")
                mnb.ensure_horizon_mixins(root, base / "cache", base / "target")
                self.assertEqual(binary.read_bytes(), b"binary")
                self.assertEqual(fetch.call_count, 3)

    def test_source_fallback_installs_to_staging(self) -> None:
        import io
        import tarfile
        import tempfile
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            root = base / "repo"
            patch = root / mnb.MIXINS_PATCH_REL
            patch.parent.mkdir(parents=True)
            patch.write_bytes((Path(__file__).resolve().parents[2] / mnb.MIXINS_PATCH_REL).read_bytes())
            archive = io.BytesIO()
            with tarfile.open(fileobj=archive, mode="w:gz") as tf:
                member = tarfile.TarInfo("crates/horizon-mixins-cli/Cargo.toml")
                member.size = 0
                tf.addfile(member, io.BytesIO())
            def download(_url, dest, _expected):
                dest.write_bytes(archive.getvalue())
            def install(command, **_kwargs):
                install_root = Path(command[command.index("--root") + 1])
                binary = install_root / "bin" / f"horizon-mixins{mnb.EXE_SUFFIX}"
                binary.parent.mkdir(parents=True)
                binary.write_bytes(b"built")
            with (mock.patch.dict(mnb.os.environ, {}, clear=True),
                  mock.patch.object(mnb, "_prebuilt_mixins_asset", return_value=None),
                  mock.patch.object(mnb, "_download_verified", side_effect=download),
                  mock.patch.object(mnb.subprocess, "run", side_effect=install) as cargo):
                binary = mnb.ensure_horizon_mixins(root, base / "cache", base / "target")
                self.assertEqual(binary.read_bytes(), b"built")
                self.assertEqual(mnb.ensure_horizon_mixins(root, base / "cache", base / "target"), binary)
                self.assertEqual(cargo.call_count, 1)


if __name__ == "__main__":
    unittest.main()
