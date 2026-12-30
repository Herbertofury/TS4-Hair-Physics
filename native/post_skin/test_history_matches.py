import unittest
from history_matches import analyse

class HistoryTests(unittest.TestCase):
    def setUp(self):
        self.index={"a"*64:[("EA","opaque",300,2,110)]}
        self.row=("THP_HISTORY ordinal=2 batch=3 exec=6 lane=2 delay_ticks16=3 vs=992 count=300 "
                  "width=2 cb_offset=256 cb_owner=0 mode=5 cb_sha="+"c"*64+
                  " ib_bytes=600 index_sha="+"a"*64+" vb_bytes=3960 vertex_sha="+"b"*64+
                  " morph_stride=16 morph_bytes=1760 morph_sha="+"d"*64+" current=0 identity_unqualified=1")

    def test_no_draw_authority(self):
        result=analyse([self.row],self.index,set())
        self.assertEqual(len(result['candidates']),1)
        self.assertFalse(result['current_pose_verified'] or result['runtime_qualified'])
        self.assertFalse(result['candidates'][0]['cb_owner_known'])

    def test_pose_and_draw_must_share_submission(self):
        pose="THP_POSE ordinal=2 batch=3 exec=6 rc=0 vs=992 vertices=110 palette=ff digest=abcd current=0"
        result=analyse([pose,self.row],self.index,set())
        self.assertEqual(result["counts"]["decoded_candidate"],1)
        other=analyse([pose.replace("exec=6","exec=5"),self.row],self.index,set())
        self.assertNotIn("decoded_candidate",other["counts"])
        with self.assertRaises(ValueError):
            analyse([pose.replace("vertices=110","vertices=111"),self.row],self.index,set())

    def test_identity_collisions_and_stale_data(self):
        self.assertFalse(analyse([self.row],self.index,set(self.index))['candidates'])
        for a,b in [('current=0','current=1'),('ticks16=3','ticks16=46'),('mode=5','mode=2'),
                    ('morph_bytes=1760','morph_bytes=1792'),('exec=6','exec=0'),
                    ('vb_bytes=3960','vb_bytes=3984'),('vs=992','vs=5634')]:
            with self.subTest(a=a):
                self.assertFalse(analyse([self.row.replace(a,b)],self.index,set())['candidates'])
        with self.assertRaises(ValueError):
            analyse([self.row,self.row],self.index,set())

if __name__=='__main__':
    unittest.main()
