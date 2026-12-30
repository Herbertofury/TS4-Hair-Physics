"""Offline negative controls. No game or assets required."""
import struct
import unittest

import qa_style_fixtures as qa


class FixtureTests(unittest.TestCase):
    def test_little_endian_frame_length_includes_full_tgi(self):
        data = qa.frame(b"SCAL", qa.SCAL, b"GEOM")
        self.assertEqual(struct.unpack("<4sIIIQ", data[:24]),
                         (b"SCAL", 20, 0x015A1849, 0x00D1B738, 0x3E68F8B6F44DA2AA))
        self.assertEqual(data[24:], b"GEOM")
        for tag, blob in ((b"NAME", b"data"), (b"GEOM", b"")):
            with self.assertRaises(ValueError):
                qa.frame(tag, qa.SCAL, blob)

    def test_provider_conflict_never_admitted(self):
        normal = [[-20, qa.PROVIDER, False], [-30, "other", False]]
        index = dict(overrides={qa.HEAD: normal}, equal_priority=[], tombstones=[])
        qa.assert_winner(index, qa.HEAD)
        for invalid in (dict(equal_priority=[qa.HEAD]), dict(tombstones=[qa.HEAD]),
                        dict(overrides={qa.HEAD: normal + [[-10, "superseding", False]]}),
                        dict(overrides={qa.HEAD: normal + [[-20, "same priority", False]]}),
                        dict(overrides={qa.HEAD: [[-20, qa.PROVIDER, True]]})):
            with self.assertRaises(ValueError):
                qa.assert_winner(index | invalid, qa.HEAD)

    def test_head_link_must_be_unique_and_matching(self):
        lod = dict(level=0, mesh_keys=[qa.SCAL])
        head = dict(name="yfHead", species=1, age_gender_bits=8312, body_type=3, lods=[lod])
        qa.validate_link(head, qa.SCAL, "yfHead", 3)
        for bad in (dict(species=2), dict(age_gender_bits=4216), dict(body_type=2),
                    dict(lods=[lod, lod]), dict(lods=[lod | dict(level=1)])):
            with self.assertRaises(ValueError):
                qa.validate_link(head | bad, qa.SCAL, "yfHead", 3)

    def test_keep_only_scalar_diagnostics(self):
        ok = dict(ok=True, live_verified=False)
        self.assertEqual(qa.metrics(ok | dict(points=[[1, 2, 3]], profile="private")), ok)
        for bad in (dict(anchors=[0, 1]), dict(live_verified=True), dict(error="C:/private/file"),
                    dict(peak_displacement=float("nan")), dict(root_error=-1), dict(tie=1)):
            with self.assertRaises(ValueError):
                qa.metrics(ok | bad)

    def test_whole_style_motion_does_not_certify_tail(self):
        reply = dict(ok=True, vertices=6, triangles=4, anchors=2, mobile=4, guides=2, tie=True,
                     compatible_rigs=1, tail_length=.25, native_fallback=0, chain_checks=480,
                     chain_failures=0, peak_displacement=.01, live_verified=False,
                     root_error=0, residual=.00001)
        def check(**extra):
            row = dict(tag="GEOM", name="fixture", review_role="pony", vertices=6, triangles=4,
                       probe=qa.metrics(reply | extra))
            return qa.evaluate([row])[0]
        self.assertFalse(check()["moving_tail_observed"])
        self.assertTrue(check(tail_peak_displacement=.006, tail_checks=240)["moving_tail_observed"])
        self.assertFalse(check(tail_peak_displacement=.006, tail_checks=240, chain_failures=1)
                         ["moving_tail_observed"])
        for change in (dict(tail_length=.01), dict(native_fallback=1), dict(tail_checks=1)):
            self.assertFalse(check(**(dict(tail_peak_displacement=.006, tail_checks=240) | change))
                             ["moving_tail_observed"])
        self.assertFalse(check(ok=False, error="rejected")["tie_matches"])


if __name__ == "__main__":
    unittest.main()
