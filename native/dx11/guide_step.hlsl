// One proposal per chain. Reject the entire next buffer on any status bit.
cbuffer Control : register(b0) {
    uint4 dims;  // vertex count, node count, guide count, reset
    float4 drive; // substep h, downward gravity, inertia, damping multiplier
    float4 tune;  // strength, stiffness, wetness, displacement limit
    uint4 geometry;
};
Buffer<float4> colliders : register(t4);
Buffer<float4> posed : register(t0);
Buffer<uint> nodeVertex : register(t1);
Buffer<uint4> guide : register(t2);
Buffer<float4> history : register(t3);
RWBuffer<float4> next : register(u0);
RWBuffer<uint> status : register(u1);
// The host can specialize to the largest verified chain at prepare time.
// Never truncate a chain to fit an undersized specialization.
#ifndef THP_GUIDE_CAPACITY
#define THP_GUIDE_CAPACITY 128
#endif
#if THP_GUIDE_CAPACITY < 2 || THP_GUIDE_CAPACITY > 128
#error Invalid guide capacity
#endif
// FXC type-checks even the unreachable torsion loop at capacities 2/3.
#if THP_GUIDE_CAPACITY < 4
static const uint MAX_NODES=4;
#else
static const uint MAX_NODES=THP_GUIDE_CAPACITY;
#endif
static const float EPS=1e-7;
static const float PI=3.141592653589793;
void fail(uint bit) { InterlockedOr(status[0],bit); }
bool finite4(float4 x) { return all((asuint(x)&0x7f800000u)!=0x7f800000u); }
bool valid3(float3 x) { return finite4(float4(x,0)) && all(abs(x)<=1e6); }
float len2(float3 v) { return dot(v,v); }

// Rust StylePhysics::for_kind: bend, damping, twist, chord compliance.
float4 policy(uint style, out float massInv, out float3 response) {
    if(style==0) { massInv=1; response=float3(4.8,6,1.95); return float4(.25,1.45,2e-5,4e-6); }
    if(style==1) { massInv=.85; response=float3(.92,4.8,1.45); return float4(1.15,1.2,1.5e-3,5e-4); }
    if(style==2) { massInv=.82; response=float3(.2,.6,.7); return float4(.68,.84,2.8e-4,4e-5); }
    if(style==3) { massInv=.8; response=float3(12,36,1.4); return float4(.3,1.3,1e-5,2e-6); }
    if(style==4) { massInv=.9; response=float3(12,36,1.4); return float4(.4,1.25,4e-5,8e-6); }
    if(style==5) { massInv=.95; response=float3(1.6,4.2,1.75); return float4(.5,1.15,7e-5,1.5e-5); }
    massInv=1; response=float3(1.45,3.8,1.55); return float4(1.25,.9,4e-3,8e-4);
}

// Undefined twist axes retain the independent chord constraints.
bool torsion(float3 a, float3 e, float3 b, out float phi,
             out float3 g0, out float3 g1, out float3 g2, out float3 g3) {
    phi=0; g0=0; g1=0; g2=0; g3=0;
    float aa=len2(a), ee=len2(e), bb=len2(b);
    float3 n0=cross(a,e), n1=cross(e,b);
    float nn0=len2(n0), nn1=len2(n1);
    if(min(aa,min(ee,bb))<=EPS*EPS || nn0<=aa*ee*1e-6 || nn1<=ee*bb*1e-6) return false;
    float le=sqrt(ee);
    phi=atan2(dot(e/le,cross(n0,n1)),dot(n0,n1));
    g0=n0*(-le/nn0); g3=n1*(le/nn1);
    float ta=-dot(a,e)/ee, tb=1+dot(b,e)/ee;
    g1=g0*(ta-1)+g3*(tb-1); g2=-g0*ta-g3*tb;
    return true;
}
void chord(inout float3 a, inout float3 b, float3 refDiff, float goal,
           float wa, float wb, float alpha, inout float lambda) {
    float3 d=a-b;
    float l=length(d);
    float3 axis=l>EPS ? d/max(l,EPS) : refDiff/max(goal,EPS);
    float dl=(goal-l-alpha*lambda)/(wa+wb+alpha);
    lambda+=dl;
    a+=axis*(wa*dl); b-=axis*(wb*dl);
}

// Keep the previous supporting half-space of a moving segment. The
// candidate must still pass the whole indexed swept contact test later.
float segmentU(float3 p,float3 a,float3 b) {
    float3 axis=b-a;
    return saturate(dot(p-a,axis)/max(dot(axis,axis),1e-24));
}
float3 contactNormal(float3 prev,float3 a,float3 b) {
    float3 delta=prev-lerp(a,b,segmentU(prev,a,b));
    return delta*rsqrt(max(dot(delta,delta),1e-24));
}
// Keep per-group register demand under the SM5 compiler recommendation.
// No chain truncation. The host selects the matching dispatch dimensions.
#if THP_GUIDE_CAPACITY > 32
[numthreads(16,1,1)]
#else
[numthreads(64,1,1)]
#endif
void main(uint3 threadID : SV_DispatchThreadID) {
    uint id=threadID.x;
    if(id>=dims.z && id!=0) return;
    uint np,nv,ng,nh,no;
    posed.GetDimensions(np); nodeVertex.GetDimensions(nv); guide.GetDimensions(ng);
    history.GetDimensions(nh); next.GetDimensions(no);
    if(!dims.x || dims.x>np || !dims.y || dims.y>nv || dims.y>no/3 ||
       !dims.z || dims.z>ng || (!dims.w && dims.y>nh/3)) { fail(1); return; }
    uint4 spec=guide[id];
    uint base=spec.x, n=spec.y, kind=spec.z;
    if(n<2 || n>THP_GUIDE_CAPACITY || n>dims.y || base>dims.y-n || kind>6 || spec.w!=0 ||
       (id==0 && base!=0) || (id+1==dims.z && base+n!=dims.y)) { fail(1); return; }
    if(id+1<dims.z) { if(guide[id+1].x!=base+n) { fail(1); return; } }
    if(id>0) {
        uint4 prior=guide[id-1];
        if(prior.x>base || base-prior.x!=prior.y) { fail(1); return; }
    }
    uint rows;
    colliders.GetDimensions(rows);
    if(geometry.y<1 || geometry.y>64 || rows<geometry.y*4){fail(1);return;}
    const float h=drive.x;
    if(dims.w>1 || !finite4(drive) || !finite4(tune) ||
        h<.001 || h>(1.0/120.0+1e-8) || drive.y<0 || drive.y>1e4 ||
        drive.z<0 || drive.z>2 || drive.w<0 || drive.w>1e3 ||
        tune.x<0 || tune.x>2 || tune.y<.1 || tune.y>2 ||
        tune.z<0 || tune.z>1 || tune.w<=0 || tune.w>1e3) { fail(2); return; }

    // Current post-skin points supply geometric targets for this interval.
    // Keep local coordinates near zero; preserve the exact native tie.
    float3 rest[MAX_NODES];
    float3 x[MAX_NODES];
    float4 metrics[MAX_NODES]; // link length, bend chord, shape chord, dihedral
    float3 lambda[MAX_NODES];  // bend, shape, torsion
    float3 origin=0, firstMoment=0;
    float arc=0, secondMoment=0;
    // Quantization can collapse consecutive guide sites to exactly one
    // native point. Integrate the surviving spans, then scatter to every
    // original slot. No epsilon welding or changes to mesh connectivity.
    uint sites[MAX_NODES];
    uint originalCount=n;
    n=0;
    float3 priorPoint=0;
    [loop] for(uint i=0;i<originalCount;++i) {
        uint v=nodeVertex[base+i];
        if(v>=dims.x) { fail(4); return; }
        float4 p=posed[v];
        if(!valid3(p.xyz) || p.w!=1) { fail(4); return; }
        if(i==0) origin=p.xyz;
        if(i>0 && all(p.xyz==priorPoint)) continue;
        priorPoint=p.xyz;
        sites[n]=base+i;
        rest[n]=p.xyz-origin;
        ++n;
        if(n>1) {
            float3 a=rest[n-2], b=rest[n-1];
            float ds=length(b-a);
            if(ds<=EPS) { fail(16); return; }
            firstMoment+=(a+b)*(.5*ds);
            secondMoment+=(len2(a)+dot(a,b)+len2(b))*(ds/3);
            arc+=ds;
        }
    }
    if(dims.w!=0 || tune.x==0 || n==1) {
        [loop] for(uint r=0;r<originalCount;++r) {
            uint dst=3*(base+r);
            float4 p=posed[nodeVertex[base+r]];
            next[dst]=p; next[dst+1]=p; next[dst+2]=0;
        }
        return;
    }
    float massInv;
    float3 response;
    float4 policyValues=policy(kind,massInv,response);
    float bend=policyValues.x*tune.x/tune.y;
    float shape=policyValues.w/tune.y;
    float twist=policyValues.z/tune.y;
    float straight=saturate(length(rest[n-1])/arc);
    float pendulum=min(arc,secondMoment/max(length(firstMoment),1e-30));
    float frequency=1;
    if(kind!=3 && kind!=4) {
        float span=clamp(arc/.3,.2,3.);
        bend*=sqrt(span);
        shape*=span*(.4+.6*straight);
        frequency=sqrt(9.81/max(pendulum,.003));
        if(kind==5) response.x*=clamp(.12/arc,.55,3.);
    }
    massInv/=1+.5*tune.z;
    frequency*=sqrt(massInv/max(.1,bend));
    float damp=exp(-3.5*policyValues.y*drive.w*(1+.6*tune.z)*h);
    float invH2=1/(h*h);
    float3 gravity=float3(0,0,-drive.y*tune.x*h*h);
    float3 priorOrigin=history[3*base].xyz;
    float3 rootVelocity=history[3*base+2].xyz;
    float3 rootShift=origin-priorOrigin;
    float3 relative=(rootVelocity*h-rootShift)*drive.z;
    float along=0;

    [loop] for(uint j=0;j<n;++j) {
        uint src=3*sites[j];
        float4 native=history[src], solved=history[src+1], velocity=history[src+2];
        if(!valid3(native.xyz)||!valid3(solved.xyz)||!valid3(velocity.xyz)||
           native.w!=1||solved.w!=1||velocity.w!=0||
           (j==0 && any(native.xyz!=solved.xyz))) { fail(8); return; }
        float4 metric=float4(0,0,0,8);
        if(j+1<n) metric.x=length(rest[j+1]-rest[j]);
        if(j+2<n) metric.y=length(rest[j+2]-rest[j]);
        if(j+3<n) {
            metric.z=length(rest[j+3]-rest[j]);
            float3 a,b,c,d;
            float phi;
            if(torsion(rest[j+1]-rest[j],rest[j+2]-rest[j+1],rest[j+3]-rest[j+2],
                phi,a,b,c,d)) metric.w=phi;
        }
        metrics[j]=metric;
        lambda[j]=0;
        float proximal=saturate(1-along/arc);
        float wh=min(450.,frequency*(response.x+response.y*proximal*proximal))*h;
        float drag=response.z*wh;
        float3 old=solved.xyz-priorOrigin;
        float3 predicted=old+relative+(velocity.xyz-rootVelocity)*(damp*h)+gravity;
        float3 poseChange=rest[j]-(native.xyz-priorOrigin);
        x[j]=j==0 ? 0 : predicted+((rest[j]-predicted)*(wh*wh)+
            (poseChange-(predicted-old))*drag)/(1+wh*wh+drag);
        along+=metric.x;
    }

    // Project the perpendicular angular mode of the whole tail about its
    // moving tie. Integrate the line moments over segments, not node count.
    if(kind==2) {
        float3 torque=0, r0=0, u0=relative+gravity;
        float moment=0;
        [loop] for(uint k=1;k<n;++k) {
            float3 q=history[3*sites[k]+1].xyz-priorOrigin;
            float3 v=x[k]-q;
            float ds=metrics[k-1].x;
            torque+=(cross(r0,2*u0+v)+cross(q,u0+2*v))*(ds/6);
            moment+=(len2(r0)+dot(r0,q)+len2(q))*(ds/3);
            r0=q; u0=v;
        }
        if(moment<=1e-30 || !finite4(float4(torque,moment))) { fail(32); return; }
        float3 rotation=torque/moment;
        float angle=length(rotation);
        if(angle>PI*.5) { fail(32); return; }
        float s=1, c=.5;
        if(angle>=1e-3) { s=sin(angle)/angle; c=(1-cos(angle))/(angle*angle); }
        float coherence=1/(1+.12*bend+.15*(1-straight));
        [loop] for(uint t=1;t<n;++t) {
            float3 old=history[3*sites[t]+1].xyz-priorOrigin;
            float3 tangent=cross(rotation,old);
            x[t]=lerp(x[t],old+s*tangent+c*cross(rotation,tangent),coherence);
        }
    }

    // Six XPBD sweeps, matching the default CPU iteration count.
    [loop] for(uint iter=0;iter<6;++iter) {
#if THP_GUIDE_CAPACITY >= 4
        [loop] for(uint m=0;m+3<n;++m) {
            float wa=m==0?0:massInv;
            if(metrics[m].w<=PI) {
                float3 a=x[m+1]-x[m], b=x[m+2]-x[m+1], c=x[m+3]-x[m+2];
                float3 g0,g1,g2,g3;
                float phi;
                if(torsion(a,b,c,phi,g0,g1,g2,g3)) {
                    float error=phi-metrics[m].w;
                    if(error>PI) error-=2*PI;
                    if(error< -PI) error+=2*PI;
                    float4 normSq=float4(len2(g0),len2(g1),len2(g2),len2(g3));
                    float alpha=twist*invH2;
                    float w=dot(normSq,float4(wa,massInv,massInv,massInv));
                    if(w<=EPS || !finite4(normSq)) { fail(32); return; }
                    float dl=(-error-alpha*lambda[m].z)/(w+alpha);
                    dl*=.12/max(.12,abs(error));
                    float4 spanSq=float4(len2(a),min(len2(a),len2(b)),min(len2(b),len2(c)),len2(c));
                    float4 shiftSq=normSq*(dl*massInv)*(dl*massInv);
                    if(m==0) shiftSq.x=0;
                    float4 ratio=(spanSq*(.025*.025))/max(shiftSq,1e-30);
                    dl*=sqrt(saturate(min(min(ratio.x,ratio.y),min(ratio.z,ratio.w))));
                    lambda[m].z+=dl;
                    if(m>0) x[m]+=g0*(massInv*dl);
                    x[m+1]+=g1*(massInv*dl); x[m+2]+=g2*(massInv*dl); x[m+3]+=g3*(massInv*dl);
                }
            }
            chord(x[m],x[m+3],rest[m]-rest[m+3],metrics[m].z,wa,massInv,
                shape*invH2,lambda[m].y);
        }
#endif
#if THP_GUIDE_CAPACITY >= 3
        [loop] for(uint b0=0;b0+2<n;++b0) {
            chord(x[b0],x[b0+2],rest[b0]-rest[b0+2],metrics[b0].y,
                b0==0?0:massInv,massInv,1e-6*bend*invH2,lambda[b0].x);
        }
#endif
        [loop] for(uint e=0;e+1<n;++e) {
            float unused=0;
            chord(x[e],x[e+1],rest[e]-rest[e+1],metrics[e].x,
                e==0?0:massInv,massInv,0,unused);
        }
        [loop] for(uint contact=0;contact<geometry.y;++contact){
            float4 a=colliders[4*contact], b=colliders[4*contact+1];
            float3 c=colliders[4*contact+2].xyz-origin,d=colliders[4*contact+3].xyz-origin;
            float separation=a.w+b.w+.00005;
            [loop] for(uint k=1;k<n;++k){
                float3 closest=lerp(c,d,segmentU(x[k],c,d));
                float3 diff=x[k]-closest;
                if(len2(diff)<separation*separation){
                    float3 prev=history[3*sites[k]+1].xyz;
                    float3 normal=contactNormal(prev,a.xyz,b.xyz);
                    float reach=max(dot(c,normal),dot(d,normal))+separation;
                    float push=max(0,reach-dot(x[k],normal));
                    x[k]+=normal*push;
                }
            }
        }
    }

    [loop] for(uint p0=0;p0<n;++p0) {
        uint dst=3*sites[p0];
        float3 vel=(x[p0]-(history[dst+1].xyz-priorOrigin)+rootShift)/h;
        if(p0>0) {
            // Repair dense short links from the pin out. Keep the uncorrected
            // velocity so length repair cannot inject rebound energy.
            float3 segment=x[p0]-x[p0-1];
            float target=metrics[p0-1].x, l=length(segment);
            if(abs(l-target)>target*.02+EPS) {
                if(l<=EPS || l>2*target || l<.5*target) { fail(64); return; }
                x[p0]=x[p0-1]+segment*(target/l);
            }
        }
        if(p0>0){
            [loop] for(uint k=0;k<geometry.y;++k){
                float4 a=colliders[4*k],b=colliders[4*k+1];
                float3 c=colliders[4*k+2].xyz,d=colliders[4*k+3].xyz;
                float3 pt=origin+x[p0];
                float u=segmentU(pt,c,d);
                float3 sep=pt-lerp(c,d,u);
                float nearBand=a.w+b.w+.0001;
                if(len2(sep)<nearBand*nearBand){
                    float3 normal=sep*rsqrt(max(len2(sep),1e-24));
                    float3 surfaceSpeed=lerp(c-a.xyz,d-b.xyz,u)/h;
                    vel-=normal*min(0,dot(vel-surfaceSpeed,normal));
                }
            }
        }
        float4 source=posed[nodeVertex[sites[p0]]];
        float3 finalPos=p0==0?origin:origin+x[p0];
        if(!valid3(finalPos) || !valid3(vel) || length(finalPos-source.xyz)>tune.w) {
            fail(128); return;
        }
        uint stop=base+originalCount;
        if(p0+1<n)stop=sites[p0+1];
        [loop] for(uint scatter=sites[p0];scatter<stop;++scatter){
            uint offset=3*scatter;
            next[offset]=posed[nodeVertex[scatter]];
            next[offset+1]=float4(finalPos,1);
            next[offset+2]=float4(vel,0);
        }
    }
}
