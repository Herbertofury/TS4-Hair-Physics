"""Compare matched sequential C++ reference/Rust solver positions. No game data."""
import csv, math, sys
def main(a,b):
    with open(a,newline='') as f: ref=list(csv.reader(f))
    with open(b,newline='') as f: cand=list(csv.reader(f))
    if len(ref)!=4800 or len(cand)!=4800: raise ValueError("Expected 4,800 vertex samples")
    for mode in ('0','1'):
        differences=[]
        for x,y in zip(ref,cand):
            if x[:2]!=y[:2] or len(x)!=5 or len(y)!=5: raise ValueError("Mismatched sample identity")
            if x[0]!=mode: continue
            p=[float(t) for t in x[2:]]
            q=[float(t) for t in y[2:]]
            if not all(map(math.isfinite,p+q)): raise ValueError("Non-finite position")
            differences.append(math.dist(p,q))
        if len(differences)!=2400: raise ValueError("Incomplete mode")
        peak=max(differences)
        rms=(sum(x*x for x in differences)/len(differences))**.5
        print(f"mode {mode}: max {peak:.9g}, RMS {rms:.9g}")
        if peak>=1e-4: raise ValueError("Exceeded synthetic trajectory tolerance")
    print("PASS matched 4,800-sample trajectory gate")
if __name__=='__main__': main(*sys.argv[1:])
