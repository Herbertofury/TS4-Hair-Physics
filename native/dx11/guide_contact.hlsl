// Complete linearly swept realized mesh vs moving capsules in a common space.
// Dispatch ceil((geometry.x + dims.x)/64) after the displacement pass. The
// owner must verify identities, topology, generations and collider completeness.
cbuffer GuideConstants : register(b0) {
    uint4 dims; float4 drive; float4 tune; uint4 geometry;
};
Buffer<float4> pose : register(t0);
Buffer<float4> changes : register(t1);
Buffer<float4> previous : register(t2);
Buffer<uint> indices : register(t3);
Buffer<float4> capsules : register(t4);
RWBuffer<uint> status : register(u1);

static const uint BAD_EXTENT = 1u << 16;
static const uint BAD_INDEX = 1u << 17;
static const uint BAD_POSITION = 1u << 18;
static const uint BAD_CAPSULE = 1u << 19;
static const uint BLOCKED = 1u << 20;
static const uint EXHAUSTED = 1u << 21;

void reject(uint bits) { InterlockedOr(status[0], bits); }
float largest(float3 v) { return max(abs(v.x), max(abs(v.y), abs(v.z))); }
bool bounded(float4 v) {
    return all((asuint(v) & 0x7f800000u) != 0x7f800000u) && all(abs(v) <= 1.0e6);
}

struct Realized { float3 oldP, newP; };
bool vertex(uint id, out Realized v) {
    float4 p = pose[id], d = changes[id*3u];
    float4 q = p;
    [branch] if (dims.w == 0) q = previous[id];
    v.oldP = q.xyz;
    precise float3 realized = p.xyz + d.xyz;
    v.newP = realized;
    return bounded(p) && p.w == 1 && bounded(q) && q.w == 1 &&
           bounded(d) && (asuint(d.w) & 0x7fffffffu) == 0 &&
           bounded(float4(v.newP, 1));
}

// Subtract the capsule's A endpoint at each time. This is a linearly
// translating reference frame, preserving every simultaneous separation.
struct Sample { float3 a, b, c, endB; };
Sample relativeSample(float3 a, float3 b, float3 c, float3 start, float3 end) {
    Sample s;
    s.a = a - start;
    s.b = b - start;
    s.c = c - start;
    s.endB = end - start;
    return s;
}
Sample sampleAt(Sample lo, Sample hi, float t) {
    Sample s;
    s.a = lerp(lo.a, hi.a, t);
    s.b = lerp(lo.b, hi.b, t);
    s.c = lerp(lo.c, hi.c, t);
    s.endB = lerp(lo.endB, hi.endB, t);
    return s;
}
float magnitude(Sample s) {
    return max(max(largest(s.a), largest(s.b)), max(largest(s.c), largest(s.endB)));
}
bool boxClear(Sample lo, Sample hi, float margin) {
    float3 low = min(min(lo.a, min(lo.b, lo.c)), min(hi.a, min(hi.b, hi.c)));
    float3 high = max(max(lo.a, max(lo.b, lo.c)), max(hi.a, max(hi.b, hi.c)));
    return any(low > max(0.0, max(lo.endB, hi.endB)) + margin) ||
           any(high < min(0.0, min(lo.endB, hi.endB)) - margin);
}

// Only this test (or the swept box above) may accept a time interval.
// For each of the six vertex/endpoint pairs the projected separation
// is affine in time. Strict separation at both ends by the SAME oriented
// normal therefore covers all times and convex combinations, including
// triangle interiors. Approximate axis selection can only reject.
bool beyond(Sample s, float3 n, float margin) {
    precise float limit = max(0.0, dot(n, s.endB)) + margin;
    return min(dot(n, s.a), min(dot(n, s.b), dot(n, s.c))) > limit;
}
bool planeClear(Sample lo, Sample hi, float3 axis, float margin) {
    float scale = largest(axis);
    if (!(scale > 1.0e-20)) return false;
    float3 n = axis / scale;
    if (dot(n, lo.a) < 0) n = -n;
    precise float threshold = margin * sqrt(dot(n, n));
    return beyond(lo, n, threshold) && beyond(hi, n, threshold);
}
float3 closestOffset(float3 v, float3 edge) {
    float t = saturate(dot(v, edge) / max(dot(edge, edge), 1.0e-30));
    return v - edge*t;
}
bool separated(Sample lo, Sample hi, float margin, bool singleton) {
    Sample m = sampleAt(lo, hi, 0.5);
    // Closest-feature pairs of a static triangle and segment suggest
    // axes. Near-parallel edges need no division by a determinant.
    bool found = false;
    [branch] if (!singleton) found = planeClear(lo, hi, cross(m.b-m.a, m.c-m.a), margin);
    [loop] for (uint k=0; k<3; ++k) {
        if (found) break;
        float3 edge = m.b - m.a;
        found = planeClear(lo, hi, closestOffset(m.a, m.endB), margin);
        if (found || singleton) break;
        found = planeClear(lo, hi, cross(edge, m.endB), margin);
        if (found) break;
        found = planeClear(lo, hi, closestOffset(-m.a, edge), margin);
        if (found) break;
        found = planeClear(lo, hi, closestOffset(m.endB-m.a, edge), margin);
        float3 tmp = m.a;
        m.a = m.b;
        m.b = m.c;
        m.c = tmp;
    }
    return found;
}

uint sweep(Sample start, Sample finish, float margin, bool singleton, inout uint budget) {
    uint result = EXHAUSTED;
    if (boxClear(start, finish, margin)) result = 0;
    // Stackless depth-first partition of [0,1] into dyadic intervals.
    // Endpoints are computed from the original samples, never recursively.
    uint cell = 0, count = 1;
    [loop] while (budget > 0 && result != 0) {
        budget--;
        float stepSize = 1.0 / (float)count;
        Sample lo = sampleAt(start, finish, (float)cell * stepSize);
        Sample hi = sampleAt(start, finish, (float)(cell+1u) * stepSize);
        bool clear = false;
        [branch] if (count > 1) clear = boxClear(lo, hi, margin);
        [branch] if (!clear) clear = separated(lo, hi, margin, singleton);
        if (!clear) {
            if (count >= 4096u) { result = BLOCKED; break; }
            cell <<= 1;
            count <<= 1;
        } else {
            cell++;
            if (cell == count) { result = 0; break; }
            uint completed = firstbitlow(cell);
            cell >>= completed;
            count >>= completed;
        }
    }
    return result;
}

[numthreads(64,1,1)]
void certify(uint3 id : SV_DispatchThreadID) {
    uint n = dims.x, nt = geometry.x, nc = geometry.y;
    uint np, nd, nq, ni, nk;
    pose.GetDimensions(np);
    changes.GetDimensions(nd);
    previous.GetDimensions(nq);
    indices.GetDimensions(ni);
    capsules.GetDimensions(nk);
    if (!n || n > 250000u || !nt || nt > 500000u || !nc || nc > 64u ||
        dims.w > 1u || any(geometry.zw != 0) ||
        np < n || nd != 3u*n || (!dims.w && nq < n) || ni != 3u*nt || nk < 4u*nc) {
        if (id.x == 0) reject(BAD_EXTENT);
        return;
    }
    if (id.x >= nt+n) return;
    // Independent vertex lanes also cover vertices outside the index list.
    bool singleton = id.x >= nt;
    uint3 tri;
    [branch] if (singleton) {
        tri = id.x - nt;
    } else {
        uint base = id.x * 3u;
        tri = uint3(indices[base], indices[base+1], indices[base+2]);
        if (any(tri >= n)) { reject(BAD_INDEX); return; }
    }
    Realized a, b, c;
    if (!vertex(tri.x, a)) { reject(BAD_POSITION); return; }
    b = a;
    c = a;
    [branch] if (!singleton) {
        bool validB = vertex(tri.y, b);
        bool validC = vertex(tri.z, c);
        if (!validB || !validC) { reject(BAD_POSITION); return; }
    }
    uint budget = 256;
    [loop] for (uint k=0; k<nc; ++k) {
        float4 p = capsules[k*4], q = capsules[k*4+1];
        float4 r = capsules[k*4+2], s = capsules[k*4+3];
        if (!bounded(p) || !bounded(q) || !bounded(r) || !bounded(s) ||
            any(asuint(float2(p.w, q.w)) > 0x80000000u) ||
            any((asuint(float2(r.w, s.w)) & 0x7fffffffu) != 0)) {
            reject(BAD_CAPSULE);
            return;
        }
        Sample start = relativeSample(a.oldP, b.oldP, c.oldP, p.xyz, q.xyz);
        Sample finish = relativeSample(a.newP, b.newP, c.newP, r.xyz, s.xyz);
        // 128 float32 epsilons at relative scale cover subtraction, lerp,
        // support products, length and addition. Tangencies fail closed.
        float radius = p.w + q.w;
        float scale = max(radius, max(magnitude(start), magnitude(finish)));
        precise float margin = radius + max(1.0e-8, scale * 0.0000152587890625);
        uint failed = sweep(start, finish, margin, singleton, budget);
        if (failed != 0) { reject(failed); return; }
    }
}
