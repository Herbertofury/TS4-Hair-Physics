"""Run with python -B tools/qa_daily_preflight_test.py on the QA machine."""
import contextlib
import io
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

import qa_daily_preflight as preflight


@unittest.skipUnless(os.name == "nt", "Requires Windows sharing semantics")
class DailyTest(unittest.TestCase):
    def setUp(self):
        scratch = preflight.PROJECT / "evidence"
        work = tempfile.TemporaryDirectory(dir=preflight.checked(scratch))
        self.addCleanup(work.cleanup)
        self.project = Path(work.name)
        self.evidence = self.project / "evidence"
        self.evidence.mkdir()
        self.daily = self.project / "daily"
        self.mods = self.daily / "Mods"
        self.hair = self.mods / "CC" / "Fixture.package"
        self.hair.parent.mkdir(parents=True)
        self.hair.write_bytes(b"distinct physical fixture")
        (self.mods / "Resource.cfg").write_bytes(b"Priority 500")
        profile = self.project / "test"
        (profile / "Mods").mkdir(parents=True)
        marker = profile / ".apex-disposable-profile.json"
        marker.write_text(json.dumps(dict(disposable=True, validation_safety=True,
                                          token="a" * 32)))
        self.stage = self.evidence / "stage.json"
        preflight.qa.write_new(self.stage, dict(
            state="COPIED_EXACT_SELECTED_CC_NO_GAME", profile=str(profile),
            protected=str(self.daily), marker=preflight.qa.pin(marker),
            fixtures=[preflight.qa.pin(self.hair)]))
        self.copy = self.project / "copy"
        shutil.copytree(self.mods, self.copy)

    def run_action(self, action, name, *args):
        argv = ["qa_daily_preflight.py", action, "--stage", str(self.stage),
                "--output", name, *args]
        output = io.StringIO()
        with patch.object(preflight, "PROJECT", self.project), patch.object(sys, "argv", argv), \
                contextlib.redirect_stdout(output):
            preflight.main()
        return json.loads(output.getvalue())

    def seal(self):
        name = "daily-before.json"
        sealed = self.run_action("seal", name)
        return "--baseline", name, "--baseline-sha256", sealed["receipt_sha256"]

    def test_independent_copy_and_byte_verified_original(self):
        args = self.seal()
        result = self.run_action("verify-copy", "daily-copy.json", *args, "--copy", str(self.copy))
        self.assertTrue(result["snapshot_bytes_verified"])
        self.assertFalse(result["source_bytes_verified"])
        self.assertFalse(result["daily_links_allowed"])
        self.assertFalse(result["deployment_verified"])
        self.assertTrue(self.run_action("verify", "daily-after.json", *args)["source_bytes_verified"])

    def test_same_size_mtime_rewrite_rejected(self):
        args = self.seal()
        cfg = self.mods / "Resource.cfg"
        info = cfg.stat()
        cfg.write_bytes(b"Priority 900")
        os.utime(cfg, ns=(info.st_atime_ns, info.st_mtime_ns))
        with self.assertRaisesRegex(ValueError, "Source content mismatch"):
            self.run_action("verify", "daily-after.json", *args)
        self.assertFalse((self.evidence / "daily-after.json").exists())

    def test_copy_missing_extra_changed_or_shared(self):
        args = self.seal()
        extra = self.copy / "extra"
        extra.write_bytes(b"unexpected")
        with self.assertRaisesRegex(ValueError, "membership"):
            self.run_action("verify-copy", "daily-copy.json", *args, "--copy", str(self.copy))
        extra.unlink()
        cfg = self.copy / "Resource.cfg"
        cfg.write_bytes(b"Priority 900")
        with self.assertRaisesRegex(ValueError, "content mismatch"):
            self.run_action("verify-copy", "daily-copy.json", *args, "--copy", str(self.copy))
        cfg.unlink()
        with self.assertRaisesRegex(ValueError, "Root Resource.cfg missing"):
            self.run_action("verify-copy", "daily-copy.json", *args, "--copy", str(self.copy))
        os.link(self.mods / "Resource.cfg", cfg)
        with self.assertRaisesRegex(ValueError, "shared hardlink"):
            self.run_action("verify-copy", "daily-copy.json", *args, "--copy", str(self.copy))

    def test_overlap_forged_baseline_and_receipt_reuse(self):
        args = self.seal()
        with self.assertRaisesRegex(ValueError, "Overlapping"):
            self.run_action("verify-copy", "daily-copy.json", *args, "--copy", str(self.mods))
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            self.run_action("verify", "daily-after.json", *args[:-1], "0" * 64)
        with self.assertRaisesRegex(ValueError, "already exists"):
            self.run_action("census", "daily-before.json")
        with self.assertRaisesRegex(ValueError, "Invalid evidence"):
            self.run_action("census", "../daily-escaped.json")

    def test_directory_junction_refused_before_recursion(self):
        target = self.project / "target"
        target.mkdir()
        link = self.mods / "junction"
        import _winapi
        _winapi.CreateJunction(str(target), str(link))
        try:
            with self.assertRaisesRegex(ValueError, "Redirected"):
                preflight.inventory(self.mods)
        finally:
            link.rmdir()
        self.assertTrue(target.exists())


if __name__ == "__main__":
    unittest.main()
