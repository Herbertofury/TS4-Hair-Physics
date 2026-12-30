#pragma once
// Portable position-based hair guide solver; no engine, graphics or OS dependencies.
#include <algorithm>
#include <cmath>
#include <cstddef>
#include <limits>
#include <span>
#include <utility>
#include <vector>

namespace hair {
struct Vec3 {
    float x{}, y{}, z{};
    constexpr Vec3 operator+(Vec3 b) const noexcept { return {x+b.x,y+b.y,z+b.z}; }
    constexpr Vec3 operator-(Vec3 b) const noexcept { return {x-b.x,y-b.y,z-b.z}; }
    constexpr Vec3 operator*(float k) const noexcept { return {x*k,y*k,z*k}; }
    constexpr Vec3 operator/(float k) const noexcept { return {x/k,y/k,z/k}; }
    constexpr Vec3& operator+=(Vec3 b) noexcept { x+=b.x;y+=b.y;z+=b.z;return *this; }
    constexpr Vec3& operator-=(Vec3 b) noexcept { x-=b.x;y-=b.y;z-=b.z;return *this; }
    constexpr bool operator==(const Vec3&) const noexcept = default;
};
constexpr Vec3 operator*(float k, Vec3 v) noexcept { return v*k; }
inline bool finite(Vec3 v) noexcept { return std::isfinite(v.x)&&std::isfinite(v.y)&&std::isfinite(v.z); }
inline float length(Vec3 v) noexcept { return std::hypot(v.x,v.y,v.z); }
constexpr float dot(Vec3 a,Vec3 b) noexcept { return a.x*b.x+a.y*b.y+a.z*b.z; }
constexpr Vec3 cross(Vec3 a,Vec3 b) noexcept { return {a.y*b.z-a.z*b.y,a.z*b.x-a.x*b.z,a.x*b.y-a.y*b.x}; }
struct Sphere { Vec3 center{}; float radius{}; };
struct Config {
    float dt=1.0f/120.0f;
    float damping=3.5f; // inverse seconds; velocity retention = exp(-damping * substep)
    float gravity=9.81f; // positive scalar pulls toward -Z; choose 0 for microgravity
    float stretch_compliance=0.0f;
    float bend_compliance=1.0e-6f;
    unsigned iterations=6;
};
struct Guide {
    std::vector<Vec3> rest, position, previous;
    // Reusable transactional work buffers; allocate only in initialize/reset if needed.
    std::vector<Vec3> candidate, candidate_previous;
    std::vector<float> stretch_multiplier, bend_multiplier;
    float previous_dt=0.0f;
};
namespace detail {
inline constexpr std::size_t max_nodes=4096;
inline constexpr float eps=1.0e-7f;
inline bool bounded(Vec3 v) noexcept {
    // Finite but absurd magnitudes can overflow differences/collision calculations.
    constexpr float lim=1.0e6f;
    return finite(v)&&std::abs(v.x)<=lim&&std::abs(v.y)<=lim&&std::abs(v.z)<=lim;
}
inline bool rest_ok(std::span<const Vec3> points) noexcept {
    if(points.size()<2 || points.size()>max_nodes)return false;
    for(std::size_t i=0;i<points.size();++i) {
        if(!bounded(points[i]))return false;
        if(i && !(length(points[i]-points[i-1])>eps))return false;
    }
    return true;
}
inline bool storage_ok(const Guide& g) noexcept {
    const auto n=g.rest.size();
    return g.position.size()==n&&g.previous.size()==n&&g.candidate.size()==n&&
        g.candidate_previous.size()==n&&g.stretch_multiplier.size()==n-1&&g.bend_multiplier.size()==n-2;
}
inline bool config_ok(const Config& c) noexcept {
    return std::isfinite(c.dt)&&c.dt>=1.0e-6f&&c.dt<=1.0f/15.0f &&
        std::isfinite(c.damping)&&c.damping>=0&&c.damping<=1000 &&
        std::isfinite(c.gravity)&&std::abs(c.gravity)<=1.0e4f &&
        std::isfinite(c.stretch_compliance)&&c.stretch_compliance>=0&&c.stretch_compliance<=1.0e4f &&
        std::isfinite(c.bend_compliance)&&c.bend_compliance>=0&&c.bend_compliance<=1.0e4f &&
        c.iterations>=1&&c.iterations<=64;
}
// XPBD scalar distance constraint. For stretch use adjacent vertices; for bending
// use rest chord (i-1,i+1), preserving authored curvature magnitude at rest.
inline bool distance(std::vector<Vec3>& x,std::size_t a,std::size_t b,
    float target,float compliance,float h,float& lambda,Vec3 rest_delta) noexcept {
    const float wa=a==0?0.0f:1.0f, wb=b==0?0.0f:1.0f;
    const Vec3 d=x[a]-x[b];
    const float l=length(d);
    if(!std::isfinite(l)||!std::isfinite(target))return false;
    Vec3 direction;
    if(l>eps)direction=d/l;
    else {
        if(target<=eps)return true;
        const float r=length(rest_delta);
        direction=r>eps?rest_delta/r:Vec3{1,0,0};
    }
    const float alpha=compliance/(h*h);
    const float dl=(-(l-target)-alpha*lambda)/(wa+wb+alpha);
    if(!std::isfinite(dl))return false;
    lambda+=dl;
    if(wa)x[a]+=direction*(wa*dl);
    if(wb)x[b]-=direction*(wb*dl);
    return bounded(x[a])&&bounded(x[b])&&std::isfinite(lambda);
}
inline Vec3 safe_normal(Vec3 d,Vec3 fallback) noexcept {
    const auto l=length(d);
    if(l>eps)return d/l;
    const auto f=length(fallback);
    return f>eps?fallback/f:Vec3{1,0,0};
}
// Project point out of sphere and suppress only inward velocity after final solve.
inline bool collide(std::vector<Vec3>& x,const std::vector<Vec3>& old,
    std::span<const Sphere> spheres) noexcept {
    for(std::size_t i=1;i<x.size();++i)for(const auto& s:spheres) {
        if(s.radius==0)continue;
        const auto d=x[i]-s.center;
        auto l=length(d);
        if(l<s.radius)x[i]=s.center+safe_normal(d,old[i]-s.center)*s.radius;
        if(!bounded(x[i]))return false;
    }
    // Segment contact: closest point can intersect when endpoints are outside.
    // Apply a coupled endpoint correction using the contact's barycentric weights.
    for(std::size_t i=1;i<x.size();++i)for(const auto& s:spheres) {
        if(s.radius==0)continue;
        auto v=x[i]-x[i-1];
        float vv=dot(v,v);
        if(vv<=eps*eps)continue;
        float t=std::clamp(dot(s.center-x[i-1],v)/vv,0.0f,1.0f);
        auto cp=x[i-1]+v*t; auto d=cp-s.center; float l=length(d);
        if(l>=s.radius)continue;
        float a=1-t,b=t,wa=i==1?0.0f:1.0f,wb=1.0f;
        float denom=wa*a*a+wb*b*b;
        // A pinned root inside the collider cannot be corrected; don't amplify
        // the contact into unbounded displacement for a near-root sample.
        if(denom<0.01f)continue;
        auto fallback=old[i-1]+(old[i]-old[i-1])*t-s.center;
        // At a centreline contact there is no radial direction. Project the
        // prior feature onto the perpendicular plane, then use a stable axis.
        fallback-=v*(dot(fallback,v)/vv);
        if(length(fallback)<=eps) {
            auto axis=std::abs(v.x)<=std::abs(v.y)&&std::abs(v.x)<=std::abs(v.z)?Vec3{1,0,0}:
                      std::abs(v.y)<=std::abs(v.z)?Vec3{0,1,0}:Vec3{0,0,1};
            fallback=cross(v,axis);
        }
        auto n=safe_normal(d,fallback);
        auto corr=n*((s.radius-l)/denom);
        if(wa)x[i-1]+=corr*(wa*a);
        x[i]+=corr*(wb*b);
        if(!bounded(x[i])||!bounded(x[i-1]))return false;
    }
    return true;
}
}

inline bool initialize(Guide& guide,std::vector<Vec3> points) {
    if(!detail::rest_ok(points))return false;
    Guide next;
    next.rest=std::move(points);next.position=next.rest;next.previous=next.rest;
    const auto n=next.rest.size();
    next.candidate.resize(n);next.candidate_previous.resize(n);
    next.stretch_multiplier.resize(n-1);next.bend_multiplier.resize(n-2);
    guide=std::move(next);return true;
}
inline bool reset(Guide& guide,Vec3 root) noexcept {
    if(!detail::bounded(root)||!detail::rest_ok(guide.rest)||!detail::storage_ok(guide))return false;
    const Vec3 offset=root-guide.rest.front();
    for(const auto& p:guide.rest)if(!detail::bounded(p+offset))return false;
    for(std::size_t i=0;i<guide.rest.size();++i)guide.position[i]=guide.previous[i]=guide.rest[i]+offset;
    guide.position.front()=guide.previous.front()=root;
    guide.previous_dt=0.0f;
    return true;
}
inline bool step(Guide& guide,Vec3 root,Vec3 inertial_accel,std::span<const Sphere> spheres,const Config& cfg=Config{}) noexcept {
    using namespace detail;
    if(!bounded(root)||!bounded(inertial_accel)||!rest_ok(guide.rest)||!storage_ok(guide)||!config_ok(cfg))return false;
    if(!std::isfinite(guide.previous_dt)||guide.previous_dt<0||guide.previous_dt>1.0f/15.0f)return false;
    for(const auto& s:spheres)if(!bounded(s.center)||!std::isfinite(s.radius)||s.radius<0||s.radius>1.0e5f)return false;
    for(std::size_t i=0;i<guide.rest.size();++i)if(!bounded(guide.position[i])||!bounded(guide.previous[i]))return false;
    const unsigned substeps=std::max(1u,static_cast<unsigned>(std::ceil(cfg.dt/(1.0f/120.0f))));
    const float h=cfg.dt/static_cast<float>(substeps);
    const float damp=std::exp(-cfg.damping*h);
    if(!std::isfinite(damp))return false;
    auto& x=guide.candidate;auto& prev=guide.candidate_previous;
    std::copy(guide.position.begin(),guide.position.end(),x.begin());
    std::copy(guide.previous.begin(),guide.previous.end(),prev.begin());
    const Vec3 start_root=x[0], accel=inertial_accel+Vec3{0,0,-cfg.gravity};
    float prior=guide.previous_dt>0?guide.previous_dt:h;
    for(unsigned sub=0;sub<substeps;++sub) {
        const float scale=h/prior;
        for(std::size_t i=1;i<x.size();++i) {
            auto now=x[i];x[i]=now+(now-prev[i])*(damp*scale)+accel*(h*h);prev[i]=now;
            if(!bounded(x[i]))return false;
        }
        prev[0]=x[0];x[0]=start_root+(root-start_root)*(static_cast<float>(sub+1)/substeps);
        if(sub+1==substeps)x[0]=root;
        std::fill(guide.stretch_multiplier.begin(),guide.stretch_multiplier.end(),0.0f);
        std::fill(guide.bend_multiplier.begin(),guide.bend_multiplier.end(),0.0f);
        for(unsigned iter=0;iter<cfg.iterations;++iter) {
            for(std::size_t i=1;i+1<x.size();++i) {
                auto d=guide.rest[i-1]-guide.rest[i+1];
                if(!distance(x,i-1,i+1,length(d),cfg.bend_compliance,h,guide.bend_multiplier[i-1],d))return false;
            }
            for(std::size_t i=1;i<x.size();++i) {
                auto d=guide.rest[i-1]-guide.rest[i];
                if(!distance(x,i-1,i,length(d),cfg.stretch_compliance,h,guide.stretch_multiplier[i-1],d))return false;
            }
            if(!collide(x,prev,spheres))return false;
        }
        for(std::size_t i=1;i<x.size();++i)for(const auto& s:spheres) {
            if(s.radius==0)continue;
            auto d=x[i]-s.center; if(length(d)>s.radius+eps)continue;
            auto n=safe_normal(d,prev[i]-s.center);auto motion=x[i]-prev[i];float inward=dot(motion,n);
            if(inward<0)prev[i]+=n*inward;
        }
        for(const auto& p:prev)if(!bounded(p))return false;
        prior=h;
    }
    // Commit only after the entire solve succeeds. Swap equally sized buffers;
    // invalid/unbounded inputs preserve the visible previous/position state.
    guide.position.swap(guide.candidate);guide.previous.swap(guide.candidate_previous);
    guide.previous_dt=h;return true;
}
} // namespace hair
