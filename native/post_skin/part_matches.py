"""Group recorded parts by world, distinct joint transforms and posed geometry.

Only compact historical data. Repeated poses can span many animation frames.
Neither a group nor a peer identifies a Sim or permits drawing.
"""
from collections import Counter, defaultdict
import json
from pathlib import Path
import sys

from direct_matches import parse, HASH


def summarize(lines):
    tables = {name: {} for name in ('THP_PART', 'THP_HISTORY', 'THP_SCOPE', 'THP_POSE')}
    for line in lines:
        name = line.partition(' ')[0]
        if name not in tables:
            continue
        row = parse(line)
        ordinal = int(row['ordinal'])
        if ordinal <= 0 or ordinal in tables[name] or row['current'] != '0':
            raise ValueError('Invalid or duplicate event')
        tables[name][ordinal] = row
    groups = defaultdict(list)
    history = tables['THP_HISTORY']
    parts = tables['THP_PART']
    totals = Counter()
    for ordinal, part in parts.items():
        h = history[ordinal]
        scope = tables['THP_SCOPE'][ordinal]
        pose = tables['THP_POSE'][ordinal]
        for k in ('batch', 'exec'):
            if int(h[k]) <= 0 or not h[k] == scope[k] == pose[k]:
                raise ValueError('Mixed submissions')
        palette = int(pose['palette'], 16)
        if (not 0 < palette < 1 << 60 or int(pose['vs']) not in {900,931,902,933,967,992}
                or not 0 < int(pose['vertices']) <= 250000 or int(h['morph_stride']) != 16
                or not 0 < int(pose['digest'], 16) < 1 << 64 or int(part['bucket']) <= 0
                or not 0 <= int(h['delay_ticks16']) <= 45 or int(h['cb_offset']) % 256
                or int(scope['retained_map']) < 0 or int(h['cb_owner']) < 0
                or h['cb_owner'] != scope['cb_created'] or pose['rc'] != '0' or pose['vs'] != h['vs']
                or int(h['vb_bytes']) != 36*int(pose['vertices']) or int(h['morph_bytes']) != 16*int(pose['vertices'])
                or not 1 <= int(part['transforms']) <= palette.bit_count() <= 60
                or h['identity_unqualified'] != '1' or part['identity_unqualified'] != '1'):
            raise ValueError('Mismatched part')
        key = (h['index_sha'], h['vertex_sha'], h['morph_sha'], h['weight_pattern'],
               part['world'], part['joints'])
        if not all(HASH.fullmatch(k) and int(k, 16) for k in key):
            raise ValueError('Incomplete part signature')
        peer = int(part['peer'])
        ties, shared = int(part['ties']), int(part['shared'])
        if (not 0 <= ties <= int(part['same_world']) <= 64 or bool(peer) != (ties == 1)
                or not 0 <= shared <= int(part['transforms']) or bool(ties) != bool(shared)):
            raise ValueError('Invalid peer set')
        if peer:
            other = parts[peer]
            if (peer == ordinal or other['bucket'] != part['bucket'] or other['world'] != part['world']
                    or int(part['ties']) != 1 or not 0 < int(part['shared']) <= min(
                        int(other['transforms']), int(part['transforms']))):
                raise ValueError('Inconsistent shared transforms')
            if h['index_sha'] != history[peer]['index_sha']:
                totals['distinct_geometry_links'] += 1
        totals['tied_peers'] += int(int(part['ties']) > 1)
        totals['retained_map'] += int(int(scope['retained_map']) > 0)
        totals['observed_creation'] += int(int(scope['cb_created']) > 0)
        groups[key + (pose['digest'],)].append(ordinal)
    pairs = []
    for group in groups.values():
        stages = {int(history[i]['vs']) for i in group}
        if len(group) != 2 or not stages & {900, 931} or not stages & {902, 933, 967, 992}:
            continue
        a, b = group
        # Ordinal only resolves draws within one batch. Never break a tie by log arrival.
        same_list = history[a]['batch'] == history[b]['batch']
        same_exec = history[a]['exec'] == history[b]['exec']
        if same_list != same_exec:
            totals['inconsistent_execution_pair'] += 1
            continue
        ordered = sorted(group, key=lambda i: (int(history[i]['exec']), i))
        first = int(history[ordered[0]]['vs'])
        totals['shadow_first' if first in {900, 931} else 'visible_first'] += 1
        pairs.append(dict(ordinals=group, indices=int(history[a]['count']), stages=sorted(stages),
                          execution_order=ordered, first_stage=first,
                          first_recorded_stage=int(history[min(group)]['vs']),
                          separate_lists=not same_list,
                          bucket_gap=abs(int(parts[a]['bucket'])-int(parts[b]['bucket']))))
    return dict(historical=True, owner_verified=False, submitted=len(history), parts=len(parts),
                worlds=len({p['world'] for p in parts.values()}), counts=dict(totals),
                signature_groups=len(groups), unique_two_pass_groups=pairs)


if __name__ == '__main__':
    print(json.dumps(summarize(Path(sys.argv[1]).read_text(encoding='utf-8').splitlines()), indent=2))
