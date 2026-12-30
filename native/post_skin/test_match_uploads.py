import unittest
from match_uploads import match


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.digest = "a"*64
        self.index = {self.digest: [("EA", "fixture", 123, 2, 40)]}
        self.row = dict(index_sha=self.digest, ib="10:11:2+0/246:1", vb="12:13:36+0/1440:1",
                        count="123", base="0", first="0", inst="1", start="0", packed="1",
                        f="12", vs="924", **{"def": "1"})

    def test_static_candidate_only(self):
        reason, result = match(self.row, self.index, set())
        self.assertEqual(reason, "static_upload_candidate")
        self.assertTrue(result["deferred_recording"])
        self.assertEqual(result["tgi"], "fixture")

    def test_negative_precedence(self):
        self.assertIsNone(match(self.row, self.index, {self.digest})[1])
        self.index[self.digest].append(("CC", "other", 123, 2, 40))
        self.assertIsNone(match(self.row, self.index, set())[1])

    def test_no_partial_aliases(self):
        for key, value in [("base", "-1"), ("inst", "2"), ("first", "1"), ("count", "120"),
                           ("packed", "0"), ("index_sha", ""), ("vb", "12:13:36+0/1450:1"),
                           ("ib", "10:11:2+0/246:4"), ("ib", "10:11:2+2/246:1")]:
            with self.subTest(key=key, value=value):
                self.assertIsNone(match(dict(self.row, **{key: value}), self.index, set())[1])


if __name__ == "__main__":
    unittest.main()

