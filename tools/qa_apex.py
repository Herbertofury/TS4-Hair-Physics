"""Apex local game API for the marked hair QA profile. No profile changes."""
import argparse
import json
from pathlib import Path
import sys
import uuid
from qa_isolated_profile import exact, list_files, load_stage, need, pin, write_new

def read(p):
    return json.loads(p.read_bytes())

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--apex', type=Path, required=True)
    parser.add_argument('--stage', type=Path, required=True)
    parser.add_argument('--host', type=Path, required=True)
    parser.add_argument('--pid', type=int, required=True)
    parser.add_argument('--created', type=int, required=True)
    parser.add_argument('command', choices=['live','status'])
    args = parser.parse_args()
    root = args.apex.resolve(strict=True)
    sys.path.insert(0, str(root / 'tools'))
    import apex_cli
    state = read(root/'.work/current/test-profile-context.json')
    stage = args.stage.resolve(strict=True)
    manifest = read(stage)
    args.profile = state['profile']
    args.protected = manifest['protected']
    args.stage_name = Path(manifest['stage']).name
    args.receipt = str(stage)
    report, profile, daily, mods, folder, _, = load_stage(args)
    need(state['schema'] == 2 and state['mode'] == 'reusable-test-only' and
         state['phase'] == 'active' and profile.name == 'The Sims 4' and
         daily == profile.with_name('The Sims 4 Daily') and
         read(profile/'.apex-disposable-profile.json')['token'] == state['token'],
         'Wrong marked test profile or protected sibling')
    config = read(stage.with_suffix('.config.json'))
    need(exact(config['stage_receipt']) == pin(stage) and
         exact(config['after']) == pin(mods/'Resource.cfg') and
         exact(config['original'])['sha256'].lower() == state['qa_config_sha256'],
         'Configuration provenance mismatch')
    expected = {row['path']:row for row in report['existing_test_mods']}
    expected[str(mods/'Resource.cfg')] = config['after']
    actual = {row['path']:row for row in list_files(mods,exclude=folder)}
    log = str(mods/'MCCC/mc_cmd_center.log')
    if log in expected and log in actual:
        need(actual[log]['file_id']==expected[log]['file_id'], 'MCCC log replaced')
        expected[log]=actual[log]
    need(actual == expected,'Changes outside staged packages')
    for row in state['artifacts']:
        path = mods / apex_cli.reusable_profile.artifact_relative(row)
        need(actual[str(path)]['sha256'].lower()==row['sha256'], 'Apex artifact changed')
    host = read(args.host)
    for row in [host['game'],host['launcher'],*host['temporaryFiles']]:
        exact(row)
    identity = apex_cli.get('/api/bridge')
    script = actual[str(mods/'Apex/ApexOccultHybrid.ts4script')]['sha256'].lower()
    need(identity.get('pid')==args.pid and identity.get('native_cli_available') is True and
         identity.get('test_token')==state['token'] and identity.get('script_sha256')==script and
         apex_cli.game_launch.observe_game_process(args.pid,expected_path=host['game']['path'],
            expected_creation_time=args.created), 'Apex runtime mismatch')
    if args.command=='live':
        need(identity.get('alarm_ready') or identity.get('core_tick_ready'), 'Owner queue unavailable')
        key=uuid.uuid4().hex
        result=apex_cli.get('/api/command',dict(action='test_status',request_id=key,
            value=json.dumps(dict(test_token=state['token'],value=None))))
        if result.get('request_state') in ('pending','running'):
            result=apex_cli.poll_request(key,seconds=5)
        write_new(stage.parent/('live-'+key+'.json'),result)
        print(key,list(result.keys()),result.get('ok'),result.get('message'))
        return
    if args.command=='status':
        print('Verified Apex native bridge',args.pid,script)
        return
if __name__=='__main__':
    main()
