"""Daily index eligibility and duplicate-provider controls. No user data."""
from collections import Counter
import sqlite3
import unittest

from qa_daily_hair import patterns, priorities
from qa_daily_coverage import geometry_status, summarize


class DailyCoverage(unittest.TestCase):
    def test_config_depth_and_conflicting_priority(self):
        rules = patterns(b"Priority 500\nPackedFile *.package\nPackedFile */*.package\n"
                         b"Priority 600\nPackedFile Overrides/*.package\n")
        self.assertEqual(priorities("Base.PACKAGE", rules), (500,))
        self.assertEqual(priorities("Only/Base.package", rules), (500,))
        self.assertEqual(priorities("Only/Sub/B.package", rules), ())
        self.assertEqual(priorities("overrides/A.package", rules), (500,600))
        self.assertEqual(priorities("off.package.disabled", rules), ())
        for bad in (b"", b"PackedFile *.package", b"Priority 2\nPackedFile **/*.package",
                    b"Priority 1\nDirectoryFiles Mods", b"Priority 1\nPackedFile ../*.package"):
            with self.assertRaises(ValueError):
                patterns(bad)

    def test_incomplete_evidence_never_promoted(self):
        base = ("idx", None, 1, 500)
        for rows, shared, seen, ea, expected in (
            ([], False, {}, set(), "missing"),
            ([base], True, {}, set(), "also_nonhair"),
            ([base,base], False, {}, set(), "duplicate_provider"),
            ([base[:3]+(None,)], False, {}, set(), "overlapping_priorities"),
            ([("idx","invalid",0,500)], False, {}, set(), "rejected_geometry"),
            ([("idx",None,0,500)], False, {}, set(), "different_rig"),
            ([base], False, {"idx":2}, set(), "shared_index_pattern"),
            ([base], False, {"idx":1}, {"idx"}, "same_index_as_ea_hair"),
            ([base], False, {"idx":1}, set(), "static_candidate")):
            self.assertEqual(geometry_status(rows,shared,Counter(seen),ea),expected)

    def test_links_recolors_and_competing_records(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        db.executescript("""
            ATTACH ':memory:' AS inv;
            ATTACH ':memory:' AS parts;
            ATTACH ':memory:' AS meshes;
            CREATE TABLE inv.resource(id,p);
            CREATE TABLE inv.package(p,priority);
            CREATE TABLE parts.part(id,body);
            CREATE TABLE parts.link(id,hair,lod,mesh);
            CREATE TABLE meshes.geom(id,p,idx,error,adult_rig,version,shader);
            INSERT INTO inv.package VALUES(1,500),(2,500);
            INSERT INTO meshes.geom VALUES ('one',1,'a',NULL,1,14,1),
              ('two',1,'b',NULL,1,14,1),('other',2,'b',NULL,NULL,14,1),
              ('mixed',1,'c',NULL,1,12,1);
            INSERT INTO parts.link VALUES('shirt',0,0,'mixed');
        """)
        for i,meshes in enumerate([['one'],['one'],['two'],['mixed'],['base'],['one','missing'],['one']]):
            key = "034AEECB:"+str(i)
            db.execute("INSERT INTO parts.part VALUES(?,2)",(key,))
            db.execute("INSERT INTO inv.resource VALUES(?,1)",(key,))
            db.executemany("INSERT INTO parts.link VALUES(?,1,0,?)",((key,m) for m in meshes))
        db.execute("INSERT INTO inv.resource VALUES(?,2)",(key,))
        result = summarize(db, {"base"}, set())
        self.assertEqual(result["distinct_complete_lod0_sets"],1)
        self.assertEqual(result["parts"], dict(all_lod0_links_candidates=2,partial_lod0=1,
                                               no_lod0_candidate=3,duplicate_part=1))
        self.assertEqual(result["meshes"],dict(missing=1,also_nonhair=1,shared_index_pattern=1,
                                               static_candidate=1,ea_reference=1))


if __name__ == "__main__":
    unittest.main()
