"""Record only the Apex-verified TS4 window with a private timing receipt."""
import argparse
import json
from pathlib import Path
import subprocess
import time

from qa_apex_sdk import client
from qa_isolated_profile import need, unlinked, pin, write_new


def record(config, receipt, work, pid, created, seconds, label, stage_sha256=None):
    import re
    need(re.fullmatch(r'[a-z0-9-]{1,48}',label) and 1<=seconds<=120, 'Invalid capture request')
    work=unlinked(work,exists=False)
    if stage_sha256:
        from qa_sidecar import client as sidecar_client
        sdk=sidecar_client(config,receipt,work,stage_sha256,baseline=True,inspect_only=True)
    else:
        sdk=client(config,receipt,work,baseline=True,inspect_only=True)
    import game_launch
    from game_background_window import Native
    def identify():
        response=sdk.apex_status()
        owner=response.get('result',{})
        need(response.get('ok') and owner.get('isolated') and owner.get('pid')==pid
             and owner.get('script_connected') and owner.get('unexpected')==0,'Apex identity unavailable')
        proc=game_launch.observe_game_process(pid,expected_creation_time=created)
        need(proc and proc['Id']==pid,'Game lifetime changed')
        matches=[w for w in Native().windows(pid) if w['visible'] and w['class_name'].startswith('Canvas-')]
        need(len(matches)==1,'No unique game viewport')
        return dict(process=proc,window=matches[0],script=owner['script_sha256'])
    identity=identify()
    window=identity['window']
    movie=work/(label+'.mp4')
    proof=work/(label+'.json')
    need(not movie.exists() and not proof.exists(),'Use a new capture name')
    command=['ffmpeg','-nostdin','-n','-loglevel','error','-filter_complex',
        'gfxcapture=hwnd={}:capture_cursor=0:max_framerate=60:width=-2:height=-2,hwdownload,format=bgra,format=yuv420p'.format(window['hwnd']),
        '-an','-t',str(seconds),'-c:v','h264_nvenc','-preset','p5','-cq','17','-fps_mode','vfr',str(movie)]
    start=time.time_ns()
    subprocess.run(command,check=True,timeout=seconds+15,creationflags=subprocess.CREATE_NO_WINDOW)
    stop=time.time_ns()
    need(identity==identify(),'Ownership or viewport changed during capture')
    meta=json.loads(subprocess.check_output(['ffprobe','-v','error','-show_entries',
        'stream=codec_name,width,height,nb_frames,duration,codec_type','-of','json',str(movie)]))
    stream,=meta['streams']
    need(stream['codec_type']=='video' and int(stream['nb_frames'])>1 and
         abs(float(stream['duration'])-seconds)<0.25 and
         all(abs(window[d]-stream[d])<=1 for d in ('width','height')), 'Incomplete or wrong-sized recording')
    # Verify decode through the last frame. The capture rate is not game FPS.
    subprocess.run(['ffmpeg','-v','error','-xerror','-i',str(movie),'-f','null','-'],check=True)
    result=dict(before_after=identity,utc_start_ns=start,utc_end_ns=stop,
                stage_sha256=stage_sha256,stream=stream,movie=pin(movie),capture_rate_is_game_fps=False)
    write_new(proof,result)
    print(label,stream,result['movie']['sha256'])


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('config','receipt','work'):
        p.add_argument('--'+key,type=Path,required=True)
    for key in ('pid','created','seconds'):
        p.add_argument('--'+key,type=int,required=True)
    p.add_argument('--stage-sha256')
    p.add_argument('--label',required=True)
    record(**vars(p.parse_args()))

