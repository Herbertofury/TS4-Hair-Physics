// Compute shader 5.0. Dispatch follow, then unbind its UAV and bind that
// same buffer as proposal (t6) for basis. Output is a different buffer.
// Any error invalidates the whole packet via status[0]. Only a later
// dispatch, after ALL checks and contact certification, may publish it.
cbuffer Parameters : register(b0) {
    uint4 dims;  // vertex count, node count, guide count, reset
    float4 drive;
    float4 tune; // strength already applied by solver, stiffness, wetness, max delta
};
Buffer<float4> pose : register(t0);
Buffer<float4> next : register(t1);
Buffer<uint4> bindings : register(t2);
Buffer<uint> offsets : register(t3);
Buffer<uint2> pairs : register(t4);
Buffer<float4> axes : register(t5);
Buffer<float4> proposal : register(t6);
RWBuffer<float4> changes : register(u0);
RWBuffer<uint> status : register(u1);

static const uint BAD_LAYOUT = 1u << 8;
static const uint BAD_BINDING = 1u << 9;
static const uint BAD_GUIDE = 1u << 10;
static const uint BAD_MOTION = 1u << 11;
static const uint BAD_CSR = 1u << 12;
static const uint BAD_FACE = 1u << 13;
static const uint BAD_AXES = 1u << 14;
static const uint BAD_ROTATION = 1u << 15;

void reject(uint bit) { InterlockedOr(status[0], bit); }
bool finite4(float4 v) { return all((asuint(v) & 0x7f800000u) != 0x7f800000u); }
bool finite3(float3 v) { return finite4(float4(v, 0)); }
bool bounded(float3 p) { return finite3(p) && all(abs(p) <= 1.0e6); }
bool validPose(float4 p) { return bounded(p.xyz) && p.w == 1; }

bool layoutOK() {
    uint p, b, rows;
    pose.GetDimensions(p);
    bindings.GetDimensions(b);
    changes.GetDimensions(rows);
    return dims.x > 0 && dims.x <= 250000 && dims.y >= 2 && dims.y <= 4096 &&
           dims.z > 0 && dims.z <= dims.y / 2 && dims.w <= 1 &&
           p >= dims.x && b == dims.x && rows == 3*dims.x &&
           finite4(tune) && tune.w >= 0 && tune.w <= 1000;
}
bool bindingOK(uint4 b) {
    float2 weight = asfloat(b.zw);
    return all(b.xy < dims.y) && finite4(float4(weight, 0, 0)) &&
           all(weight >= 0) && all(weight <= 1);
}
bool validDelta(float4 p, float4 d) {
    return validPose(p) && bounded(d.xyz) && d.w == 0 &&
           bounded(p.xyz+d.xyz) && dot(d.xyz,d.xyz) <= tune.w*tune.w;
}
void clearRows(uint i) {
    changes[3*i] = 0;
    changes[3*i+1] = 0;
    changes[3*i+2] = 0;
}

// Native vertices retain their authored skinning. The only additional
// motion is the interpolated residual of the two bound guide nodes.
[numthreads(64,1,1)]
void follow(uint3 lane : SV_DispatchThreadID) {
    uint i = lane.x;
    uint nodeRows;
    next.GetDimensions(nodeRows);
    if (!layoutOK() || nodeRows != 3*dims.y) { reject(BAD_LAYOUT); return; }
    if (i >= dims.x) return;
    clearRows(i);
    float4 p = pose[i];
    if (!validPose(p)) { reject(BAD_MOTION); return; }
    uint4 binding = bindings[i];
    if (!bindingOK(binding)) { reject(BAD_BINDING); return; }
    float blend = asfloat(binding.z);
    float mobility = asfloat(binding.w);
    if (mobility == 0) return;
    uint a = 3*binding.x, b = 3*binding.y;
    float4 na = next[a], sa = next[a+1], va = next[a+2];
    float4 nb = next[b], sb = next[b+1], vb = next[b+2];
    if (!validPose(na) || !validPose(sa) || !validPose(nb) || !validPose(sb) ||
        !finite4(va) || !finite4(vb) || va.w != 0 || vb.w != 0) {
        reject(BAD_GUIDE); return;
    }
    precise float3 delta = ((sa.xyz-na.xyz)*(1-blend)+(sb.xyz-nb.xyz)*blend)*mobility;
    precise float3 realized = p.xyz + delta;
    // Match the actual rounded stream consumed by the area test and GS.
    precise float4 d = float4(realized-p.xyz, 0);
    if (!validDelta(p, float4(delta,0)) || !validDelta(p,d)) { reject(BAD_MOTION); return; }
    changes[3*i] = d;
}


// Optional position-only Jacobi pass. Rebind t6 and u0 to opposite
// buffers on each iteration. Run four times, then basis and full contact
// validation regardless of convergence. The adapter checks the permutation
// of exact follower links once at build time. Verify again against this pose.
// Find a canonical start so every copy sums corrections in the same order.
Buffer<uint> followerLinks : register(t7);
bool ringStart(uint i, uint4 binding, float4 p, float4 d, out uint start) {
    start = i;
    uint cursor = i;
    uint fast = i;
    [loop] for (uint count=0; count<dims.x; ++count) {
        cursor = followerLinks[cursor];
        if (cursor == i) return true;
        if (cursor >= dims.x) return false;
        start = min(start,cursor);
        if (any(bindings[cursor] != binding) || any(pose[cursor] != p) ||
            any(proposal[3*cursor] != d)) return false;
        // Reject a bad link entering a loop that excludes i.
        fast = followerLinks[fast];
        if (fast >= dims.x) return false;
        fast = followerLinks[fast];
        if (fast >= dims.x || fast == cursor) return false;
    }
    return false;
}

// Packed native positions can collapse a narrow indexed edge. Its endpoints
// must remain coincident. Choose a common conservative displacement with a
// stable tie break, treating a zero displacement as dominant. Never bridge
// disconnected vertices or join by an epsilon distance.
float4 commonMotion(float4 a,float4 b) {
    float x=dot(a.xyz,a.xyz), y=dot(b.xyz,b.xyz);
    if(x!=y) return x<y?a:b;
    if(a.x!=b.x) return a.x<b.x?a:b;
    if(a.y!=b.y) return a.y<b.y?a:b;
    return a.z<b.z?a:b;
}
[numthreads(64,1,1)]
void condition(uint3 lane : SV_DispatchThreadID) {
    uint i=lane.x;
    // The first complete pass marks any nontrivial neighborhood.
    // The next dispatch observes a frozen flag after the UAV barrier.
    // If no constraint activated, all later sweeps are identity maps.
    // Preserve the same ping-pong representation and final verification.
#ifdef THP_REPEAT_CONDITION
    if (status[1]==0) {
        if (i<dims.x) {
            changes[3*i]=proposal[3*i];
            changes[3*i+1]=proposal[3*i+1];
            changes[3*i+2]=proposal[3*i+2];
        }
        return;
    }
#endif
    uint csrRows, pairCount, proposals, links;
    offsets.GetDimensions(csrRows);
    pairs.GetDimensions(pairCount);
    proposal.GetDimensions(proposals);
    followerLinks.GetDimensions(links);
    if (!layoutOK() || csrRows != dims.x+1 || links != dims.x ||
        proposals != 3*dims.x || pairCount == 0 || pairCount > 1500000 ||
        pairCount%3 != 0) { reject(BAD_LAYOUT); return; }
    if (i>=dims.x) return;
    clearRows(i);
    uint4 binding=bindings[i];
    if (!bindingOK(binding)) { reject(BAD_BINDING); return; }
    float mobility=asfloat(binding.w);
    float4 p=pose[i], d=proposal[3*i];
    if (!validDelta(p,d) || any(proposal[3*i+1]!=0) || any(proposal[3*i+2]!=0)) {
        reject(BAD_MOTION); return;
    }
    if (mobility==0) {
        if (any(d.xyz!=0) || followerLinks[i]!=i) reject(BAD_BINDING);
        return;
    }
    uint start;
    if (!ringStart(i,binding,p,d,start)) { reject(BAD_BINDING); return; }
    precise float3 moved=p.xyz+d.xyz;
    precise float3 correction=0;
    uint active=0;
    bool collapsed=false;
    float4 joined=d;
    uint v=start;
    [loop] do {
        uint first=offsets[v], end=offsets[v+1];
        if (first>end || end>pairCount) { reject(BAD_CSR); return; }
        [loop] for (uint k=first; k<end; ++k) {
            uint2 e=pairs[k];
            if (any(e>=dims.x) || any(e==v) || e.x==e.y) { reject(BAD_CSR); return; }
            float4 b=pose[e.x], c=pose[e.y];
            float4 db=proposal[3*e.x], dc=proposal[3*e.y];
            if (!validDelta(b,db) || !validDelta(c,dc)) { reject(BAD_MOTION); return; }
            uint4 bindB=bindings[e.x], bindC=bindings[e.y];
            if (!bindingOK(bindB) || !bindingOK(bindC)) { reject(BAD_BINDING); return; }
            bool ab=all(p.xyz==b.xyz), ac=all(p.xyz==c.xyz);
            if(ab || ac || all(b.xyz==c.xyz)){
                if(ab) joined=commonMotion(joined,db);
                if(ac) joined=commonMotion(joined,dc);
                collapsed=collapsed||ab||ac;
                // Exactly zero original area. Endpoint equality, orientation
                // and swept contact are checked again on the final surface.
                continue;
            }
            precise float3 y=b.xyz+db.xyz, z=c.xyz+dc.xyz;
            precise float3 old=cross(b.xyz-p.xyz,c.xyz-p.xyz);
            precise float3 updated=cross(y-moved,z-moved);
            if (!finite3(old) || !finite3(updated)) { reject(BAD_FACE); return; }
            if (all(old==updated)) continue;
            precise float area2=dot(old,old);
            precise float signedArea=dot(old,updated);
            if (!finite4(float4(area2,signedArea,0,0)) || area2<=0) {
                reject(BAD_FACE); return;
            }
            // Same projected-area target and inverse masses as the worker.
            precise float target=0.25*area2;
            if (signedArea>=target) continue;
            precise float3 ga=cross(y-z,old);
            precise float3 gb=cross(z-moved,old);
            precise float3 gc=cross(moved-y,old);
            precise float den=mobility*dot(ga,ga) +
                asfloat(bindB.w)*dot(gb,gb) + asfloat(bindC.w)*dot(gc,gc);
            if (!finite4(float4(den,0,0,0)) || den<=0) { reject(BAD_FACE); return; }
            correction+=ga*(((target-signedArea)/den)*mobility);
            ++active;
        }
        v=followerLinks[v];
    } while (v!=start);
    if (collapsed) {
#ifndef THP_REPEAT_CONDITION
        if (any(d!=joined)) InterlockedOr(status[1],1);
#endif
        if(!validDelta(p,joined)){reject(BAD_MOTION);return;}
        d=joined;
    } else if (active!=0) {
#ifndef THP_REPEAT_CONDITION
        InterlockedOr(status[1],1);
#endif
        precise float3 corrected=moved+correction/float(active);
        d=float4(corrected-p.xyz,0);
        if (!validDelta(p,d)) { reject(BAD_MOTION); return; }
    }
    changes[3*i]=d;
}

// Rodrigues' shortest rotation in the same verified world basis as the
// current pose. Return an additive delta, preserving authored vector lengths.
float3 rotationDelta(float3 v, float3 axis, float den) {
    precise float3 w = cross(axis,v);
    return w + cross(axis,w)/den;
}

[numthreads(64,1,1)]
void basis(uint3 lane : SV_DispatchThreadID) {
    uint i = lane.x;
    uint csrRows, pairCount, axisRows, proposals;
    offsets.GetDimensions(csrRows);
    pairs.GetDimensions(pairCount);
    axes.GetDimensions(axisRows);
    proposal.GetDimensions(proposals);
    if (!layoutOK() || csrRows != dims.x+1 || axisRows != 2*dims.x ||
        proposals != 3*dims.x || pairCount == 0 || pairCount > 1500000 ||
        pairCount%3 != 0) { reject(BAD_LAYOUT); return; }
    if (i >= dims.x) return;
    clearRows(i);
    uint first = offsets[i], end = offsets[i+1];
    if (first > end || end > pairCount || (i == 0 && first != 0) ||
        (i+1 == dims.x && end != pairCount)) { reject(BAD_CSR); return; }

    uint4 binding = bindings[i];
    if (!bindingOK(binding)) { reject(BAD_BINDING); return; }
    bool pinned = asfloat(binding.w) == 0;
    float4 p = pose[i], d = proposal[3*i];
    if (!validDelta(p,d) || (pinned && any(d.xyz != 0)) ||
        any(proposal[3*i+1] != 0) || any(proposal[3*i+2] != 0)) {
        reject(BAD_MOTION); return;
    }
    float4 normal = axes[2*i], tangent = axes[2*i+1];
    if (!finite4(normal) || !finite4(tangent)) { reject(BAD_AXES); return; }
    precise float3 moved = p.xyz+d.xyz;
    precise float3 before = 0, after = 0;
    uint2 firstEdge = 0;

    // Each row lists ordered (b,c) for an incident triangle (i,b,c).
    // The adapter constructs and qualifies the CSR against the original
    // triangle list. No triangle is omitted, even for a fixed root.
    [loop] for (uint k=first; k<end; ++k) {
        uint2 e = pairs[k];
        if (any(e >= dims.x) || any(e == i) || e.x == e.y) { reject(BAD_CSR); return; }
        if (k == first) firstEdge = e;
        float4 b = pose[e.x], c = pose[e.y];
        float4 db = proposal[3*e.x], dc = proposal[3*e.y];
        if (!validDelta(b,db) || !validDelta(c,dc)) { reject(BAD_MOTION); return; }
        if((all(p.xyz==b.xyz)&&any(d!=db)) || (all(p.xyz==c.xyz)&&any(d!=dc)) ||
           (all(b.xyz==c.xyz)&&any(db!=dc))) { reject(BAD_FACE); return; }
        precise float3 source = cross(b.xyz-p.xyz,c.xyz-p.xyz);
        precise float3 target = cross((b.xyz+db.xyz)-moved,(c.xyz+dc.xyz)-moved);
        if (!finite3(source) || !finite3(target) ||
            (any(source != target) && dot(source,target) <= 0)) {
            reject(BAD_FACE); return;
        }
        // Both sides of a single indexed plane produce equal and opposite
        // areas. Keep one orientation only for this exact two-face case.
        // Both windings were checked above. No general cancellation bypass.
        if (end-first == 2 && k != first && all(e == firstEdge.yx)) {
            if (firstEdge.x > firstEdge.y) {
                before = source;
                after = target;
            }
        } else {
            before += source;
            after += target;
        }
    }
    if (pinned) return;
    if (!finite3(before) || !finite3(after)) { reject(BAD_FACE); return; }
    if (any(before != after)) {
        float la = length(before), lb = length(after);
        if (!finite4(float4(la,lb,0,0)) || la <= 1.0e-12 || lb <= 1.0e-12) {
            reject(BAD_ROTATION); return;
        }
        precise float3 aUnit = before/la, bUnit = after/lb;
        precise float3 axis = cross(aUnit,bUnit);
        precise float den = 1 + dot(aUnit,bUnit);
        if (den <= 1.0e-5 || !finite3(axis)) { reject(BAD_ROTATION); return; }
        float3 dn = rotationDelta(normal.xyz, axis, den);
        float3 dt = rotationDelta(tangent.xyz, axis, den);
        if (!finite3(dn) || !finite3(dt)) { reject(BAD_ROTATION); return; }
        changes[3*i+1] = float4(dn,0);
        changes[3*i+2] = float4(dt,0);
    }
    changes[3*i] = d;
}
