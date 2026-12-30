"""Exercise exact observer staging in synthetic folders only."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

import qa_sidecar as side

APEX_TOOLS = side.ROOT.parent / "Apex/tools"


def put(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data if isinstance(data, bytes) else json.dumps(data).encode())
    return path


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


@unittest.skipUnless(os.name == "nt", "Windows staging contract")
class SidecarCase(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=side.checked(side.ROOT / "evidence"))
        self.addCleanup(temp.cleanup)
        parent = Path(temp.name)
        root = parent / "project"
        self.enterContext(patch.object(side, "ROOT", root))
        self.closed = self.enterContext(patch.object(side.qa, "game_closed"))
        self.work = root / "evidence/observer"
        self.bundle = root / "generated" / side.MOD
        self.bundle.mkdir(parents=True)
        self.profile = parent / "The Sims 4"
        self.mods = self.profile / "Mods"
        self.target = self.mods / side.MOD
        self.marker = put(self.profile / ".apex-disposable-profile.json", dict(
            token="a" * 32, disposable=True, validation_safety=True))
        self.slot = put(self.profile / "saves/slot.save", b"preserve")
        self.seals = put(self.profile / "TD1_OccultHybridApexData/form_bank_seals.json", b"{}")
        self.hold = put(self.profile / "TD1_OccultHybridApexData/hold.json", b"{}")
        self.cfg = put(self.mods / "Resource.cfg", b"preserve priorities")
        self.apex = put(self.mods / "Apex/ApexOccultHybrid.ts4script", b"unchanged")
        self.state = put(parent / "Apex/.work/current/test-profile-context.json", dict(
            generation=219, mode="reusable-test-only", phase="active", profile=str(self.profile),
            token="a" * 32, artifacts=[dict(relative="Apex/" + self.apex.name, name=self.apex.name,
                                           bytes=self.apex.stat().st_size, sha256=sha(self.apex))]))
        self.game = put(parent / "retail/Game/Bin/TS4_x64.exe", b"Synthetic game")
        self.receipt = put(root / "evidence/stage.json", {})
        self.config = put(root / "evidence/cfg.json", dict(state=str(self.state),
            apex=str(parent / "Apex"), game=str(parent / "retail"), scopes=["read", "preview"]))
        with zipfile.ZipFile(self.bundle / side.SCRIPT, "w") as script:
            script.writestr("fixture.py", "# synthetic\n")
        put(self.bundle / side.DLL, b"MZ" + bytes(58) + bytes([64, 0, 0, 0]) + b"PE\0\0\x64\x86")
        self.manifest = put(self.bundle / side.MANIFEST, dict(schema=1, protocol=1, revision="fixture",
            mode="observe", game_sha256=sha(self.game), dll_sha256=sha(self.bundle / side.DLL),
            script_sha256=sha(self.bundle / side.SCRIPT)))
        self.status = {"ok": True, "result": {"isolated": True, "state": "disconnected"}}
        self.enterContext(patch.object(side.apex, "client", side_effect=self.bind_base))
        self.common = self.config, self.receipt, self.work

    def bind_base(self, config, receipt, work, *, baseline, inspect_only):
        self.assertTrue(inspect_only)
        work.mkdir(exist_ok=True)
        side.apex.same_or_new(work / "test-binding.json", side.read(self.state))
        cfg = side.read(config)
        cfg["scopes"] = cfg["scopes"] if baseline else ["read"]
        side.apex.same_or_new(work / ("baseline.json" if baseline else "read-only.json"), cfg)
        return SimpleNamespace(apex_status=lambda: self.status)

    def stage(self):
        return side.stage(*self.common, self.bundle, sha(self.manifest))["stage_sha256"]

    def test_three_files_only_and_exact_rollback(self):
        before = side.qa.list_files(self.profile)
        digest = self.stage()
        self.assertEqual(set(side.fixed_tree(self.target)), set(side.FILES))
        self.assertTrue(side.audit(*self.common, digest)["original_bytes_exact"])
        self.assertTrue(side.audit(*self.common, digest, rollback=True)["rolled_back"])
        self.assertEqual(side.qa.list_files(self.profile), before)
        self.assertFalse(self.target.exists())

    def test_existing_folder_never_replaced(self):
        existing = put(self.target / "unknown", b"owner")
        with self.assertRaisesRegex(ValueError, "occupied"):
            self.stage()
        self.assertEqual(existing.read_bytes(), b"owner")

    def test_recover_interruption_outside_mods(self):
        digest = self.stage()
        scratch = Path(side.load_plan(self.work, digest)["scratch"])
        self.target.rename(scratch)
        result = side.audit(*self.common, digest, rollback=True)
        self.assertTrue(result["original_bytes_exact"])
        self.assertFalse(scratch.exists())

    def test_manifest_rejects_mismatched_game_and_wrong_mode(self):
        m = side.read(self.manifest)
        for changed in (dict(mode="active"), dict(schema=True), dict(game_sha256="0" * 64),
                        dict(dll_sha256="0" * 64), dict(script_sha256="0" * 64), dict(extra=0)):
            put(self.manifest, m | changed)
            with self.assertRaisesRegex(ValueError, "identity"):
                side.qualify(self.bundle, sha(self.manifest), side.qa.pin(self.game))

    def test_wrong_artifact_or_receipt_preserved(self):
        pin = sha(self.manifest)
        with self.assertRaisesRegex(ValueError, "Manifest pin"):
            side.qualify(self.bundle, "0" * 64, side.qa.pin(self.game))
        digest = side.stage(*self.common, self.bundle, pin)["stage_sha256"]
        with self.assertRaisesRegex(ValueError, "receipt pin"):
            side.audit(*self.common, "0" * 64, rollback=True)
        put(self.target / side.DLL, b"foreign")
        with self.assertRaisesRegex(ValueError, "replaced"):
            side.audit(*self.common, digest, rollback=True)
        self.assertTrue((self.target / side.SCRIPT).exists())

    def test_unexpected_member_blocks_removal(self):
        digest = self.stage()
        put(self.target / "Native/unowned", b"other")
        with self.assertRaisesRegex(ValueError, "membership"):
            side.audit(*self.common, digest, rollback=True)
        self.assertTrue((self.target / side.DLL).exists())

    def test_changed_log_hold_save_reported_without_overwrite(self):
        digest = self.stage()
        log = put(self.mods / "MCCC/mc_cmd_center.log", b"generated")
        put(self.hold, b"new hold")
        put(self.slot, b"autosave")
        result = side.audit(*self.common, digest, rollback=True)
        self.assertFalse(result["original_bytes_exact"])
        self.assertEqual(result["changed_mod_files"], [str(log)])
        self.assertEqual(len(result["changed_protected_state"]), 2)
        self.assertEqual(self.hold.read_bytes(), b"new hold")
        self.assertEqual(self.slot.read_bytes(), b"autosave")

    def test_no_stage_if_running_or_base_not_isolated(self):
        self.closed.side_effect = ValueError("game running")
        with self.assertRaisesRegex(ValueError, "game running"):
            self.stage()
        self.closed.side_effect = None
        self.status["result"]["isolated"] = False
        with self.assertRaisesRegex(ValueError, "isolated"):
            self.stage()
        self.assertFalse(self.target.exists())

    def test_sdk_extension_scoped_and_separate(self):
        digest = self.stage()
        original = self.state.read_bytes()
        old = {"Apex/" + self.apex.name}
        profile = SimpleNamespace(BUNDLE_PATHS=old)
        expected = old | {side.MOD + "/" + n for n in side.FILES}

        def connect(path, grants):
            self.assertEqual(grants, {"read"})
            self.assertEqual(profile.BUNDLE_PATHS, expected)
            journal = side.read(side.read(path)["state"])
            self.assertEqual(journal["artifacts"][:1], json.loads(original)["artifacts"])
            self.assertEqual({r["relative"] for r in journal["artifacts"]}, expected)
            return SimpleNamespace(apex_status=lambda: self.status,
                                   fixture=lambda: profile.BUNDLE_PATHS)

        sdk = SimpleNamespace(Client=connect)
        with patch.dict(sys.modules, {"reusable_profile": profile, "cli_anything.sims4.sdk": sdk}):
            client = side.client(*self.common, digest, baseline=True, inspect_only=True)
            self.assertIs(profile.BUNDLE_PATHS, old)
            self.assertEqual(client.fixture(), expected)
            self.assertIs(profile.BUNDLE_PATHS, old)
        self.assertEqual(self.state.read_bytes(), original)

    @unittest.skipUnless((APEX_TOOLS / "reusable_profile.py").is_file(), "Sibling Apex not installed")
    def test_native_apex_inventory_against_synthetic_profile(self):
        with patch.object(sys, "path", [str(APEX_TOOLS), *sys.path]), patch.dict(sys.modules):
            import reusable_profile
            original = self.profile.with_name("The Sims 4 DO NOT TOUCH")
            original.mkdir()
            journal = side.read(self.state)
            journal.update(schema=2, protected_original=str(original))
            put(self.state, journal)
            self.assertTrue(reusable_profile.status(self.state)["ready_to_launch"])
            digest = self.stage()
            self.assertFalse(reusable_profile.status(self.state)["ready_to_launch"])
            scoped = self.work / "synthetic-bind.json"
            extra = [dict(relative=side.MOD + "/" + n, name=Path(n).name,
                          sha256=sha(self.target / n), bytes=(self.target / n).stat().st_size)
                     for n in side.FILES]
            put(scoped, journal | dict(artifacts=journal["artifacts"] + extra))
            with side.fixture_paths():
                self.assertTrue(reusable_profile.status(scoped)["ready_to_launch"])
                other = put(self.mods / "unexpected.ts4script", b"foreign")
                self.assertFalse(reusable_profile.status(scoped)["ready_to_launch"])
                other.unlink()
            with self.assertRaisesRegex(ValueError, "owned Apex"):
                reusable_profile.status(scoped)
            self.assertTrue(side.audit(*self.common, digest, rollback=True)["original_bytes_exact"])
            self.assertTrue(reusable_profile.status(self.state)["ready_to_launch"])


if __name__ == "__main__":
    unittest.main()
