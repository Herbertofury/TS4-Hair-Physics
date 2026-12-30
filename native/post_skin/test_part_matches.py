import unittest
from part_matches import summarize


def sample(i, stage):
    k = f'ordinal={i} current=0'
    t = f'{k} batch=3 exec=123'
    return [f'THP_PART {k} transforms=2 bucket=8 identity_unqualified=1 world={"a"*64} joints={"b"*64} same_world=0 peer=0 ties=0 shared=0',
            f'THP_SCOPE {t} cb_created=0 retained_map=8',
            f'THP_POSE {t} rc=0 vertices=3 palette=3 vs={stage} digest=22',
            f'THP_HISTORY {t} count=3 cb_owner=0 cb_offset=256 delay_ticks16=3 morph_stride=16 identity_unqualified=1 vs={stage} vb_bytes=108 morph_bytes=48 '
            f'index_sha={"1"*64} vertex_sha={"2"*64} morph_sha={"3"*64} weight_pattern={"4"*64}']


class Parts(unittest.TestCase):
    def test_exact_pair_only(self):
        rows = sample(1, 992) + sample(2, 931)
        r = summarize(rows)
        self.assertFalse(r['owner_verified'])
        self.assertEqual(r['counts']['retained_map'], 2)
        self.assertEqual(len(r['unique_two_pass_groups']), 1)
        for changed in [rows + sample(3, 992), rows[:4] + sample(2, 992)]:
            self.assertFalse(summarize(changed)['unique_two_pass_groups'])
        for a, b in [('a'*64, 'c'*64), ('b'*64, 'f'*64), ('3'*64, '7'*64), ('digest=22', 'digest=21')]:
            self.assertFalse(summarize(rows[:4] + [s.replace(a,b) for s in rows[4:]])['unique_two_pass_groups'])

    def test_reject_stale(self):
        rows = sample(1, 992)
        for i, k, v in [(0,'current=0','current=1'), (1,'exec=123','exec=9'), (2,'rc=0','rc=1')]:
            with self.assertRaises(ValueError):
                summarize(rows[:i]+[rows[i].replace(k,v)]+rows[i+1:])
        with self.assertRaises(ValueError):
            summarize(rows+rows)


if __name__ == '__main__':
    unittest.main()
