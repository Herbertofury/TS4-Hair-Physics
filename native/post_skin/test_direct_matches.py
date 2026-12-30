import unittest

from direct_matches import analyse, STAGES


class DirectTests(unittest.TestCase):
    def setUp(self):
        self.key="b"*64
        self.index={self.key:[("EA","test",30,2,15)]}
        self.ready="THP_DIRECT_READY methods=34 draw_mutation=0"
        self.row=("THP_DRAW ordinal=1 batch=2 deferred=1 count=30 instances=1 first=0 "
                  "base=0 start=0 vs=924 sha="+STAGES["924"]+" ib=9:2+0/60:1 index_sha="+self.key+
                  " vb=8:36+0/540:1 pose_candidate=0 map_type=4 ranged=1 identity_unqualified=1")
        self.done="THP_EXECUTED batch=2 indexed=1 samples=1 restore=1"

    def test_exact_draw_is_only_a_candidate(self):
        result=analyse([self.ready,self.row,self.done],self.index,set())
        self.assertEqual(result["counts"],{"topology_candidate":1,"map_4":1})
        self.assertFalse(result["runtime_qualified"])
        self.assertNotIn("skin",result["records"][0])

    def test_missing_duplicate_or_other_batch(self):
        for items in ([],[self.done,self.done],[self.done.replace("batch=2","batch=1")]):
            result=analyse([self.ready,self.row]+items,self.index,set())
            self.assertIn("missing_or_repeated_execution",result["counts"])

    def test_shared_indices_and_partial_ranges(self):
        result=analyse([self.ready,self.row,self.done],self.index,{self.key})
        self.assertIn("ambiguous_or_nonhair",result["counts"])
        for old,new in [("first=0","first=3"),("540:1","541:1"),("vs=924","vs=978")]:
            result=analyse([self.ready,self.row.replace(old,new),self.done],self.index,set())
            self.assertNotIn("topology_candidate",result["counts"])

    def test_inconsistent_trace(self):
        for row in [self.row+" batch=99",self.row.replace("pose_candidate=0",
                    "pose_candidate=1 range_valid=1 bytes=3024")]:
            with self.assertRaises(ValueError):
                analyse([self.ready,row,self.done],self.index,set())


if __name__=="__main__":
    unittest.main()
