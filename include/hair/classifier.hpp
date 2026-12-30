#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <limits>
#include <queue>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

namespace hair::classify {

// A caller must positively identify a CASP hair part before classification.
// Positions and scalp_distance are in the same caller-defined mesh units.
// The caller must supply geometric scalp distances, not guesses from draw calls.
struct Vertex {
    float x{}, y{}, z{};
    float scalp_distance{};
    bool rigid{};
};
using Triangle = std::array<std::uint32_t, 3>;

struct Config {
    float root_proximity = 0.015f;
    float minimum_geodesic_length = 0.035f;
    float full_mobility_distance = 0.080f;
    std::uint32_t minimum_component_vertices = 3;
    std::uint32_t minimum_scalp_roots = 1;
    std::uint32_t minimum_mobile_vertices = 2;
    std::size_t maximum_vertices = 250000;
    std::size_t maximum_triangles = 500000;
};

enum class Reason : std::uint8_t {
    UntrustedSemantic,
    InvalidInput,
    GeometryLimit,
    IsolatedVertex,
    NoScalpRoot,
    RigidAnchor,
    ScalpRoot,
    ShortComponent,
    AmbiguousComponent,
    Mobile,
};

enum class Status : std::uint8_t {
    UntrustedSemantic,
    InvalidInput,
    GeometryLimit,
    Static,
    Partial,
    Classified,
};

[[nodiscard]] constexpr std::string_view reason_name(Reason r) noexcept {
    switch (r) {
    case Reason::UntrustedSemantic: return "untrusted_hair_semantic";
    case Reason::InvalidInput: return "invalid_input";
    case Reason::GeometryLimit: return "geometry_limit";
    case Reason::IsolatedVertex: return "isolated_vertex";
    case Reason::NoScalpRoot: return "no_scalp_root";
    case Reason::RigidAnchor: return "rigid_anchor";
    case Reason::ScalpRoot: return "scalp_root";
    case Reason::ShortComponent: return "short_component";
    case Reason::AmbiguousComponent: return "ambiguous_component";
    case Reason::Mobile: return "mobile";
    }
    return "unknown";
}

struct Result {
    std::vector<float> weights;            // Mobility in [0,1], not skin weights.
    std::vector<std::uint8_t> roots;       // 1 for pinned scalp or explicit rigid anchors.
    std::vector<Reason> reasons;
    Status status = Status::Static;
    std::size_t component_count{};
    std::size_t classified_components{};
    std::size_t static_components{};
    std::size_t mobile_vertices{};
    std::size_t pinned_vertices{};
    std::size_t degenerate_triangles{};
    // If the safety cap was exceeded, arrays are intentionally empty. Treat as
    // unchanged native geometry; do not turn a hostile size into huge allocations.
    [[nodiscard]] bool has_mobile() const noexcept { return mobile_vertices != 0; }
};

namespace detail {
struct Edge {
    std::uint32_t to;
    double length;
};
using Graph = std::vector<std::vector<Edge>>;

[[nodiscard]] inline bool valid(const Config& cfg) noexcept {
    return std::isfinite(cfg.root_proximity) && cfg.root_proximity >= 0.0f &&
        std::isfinite(cfg.minimum_geodesic_length) &&
        cfg.minimum_geodesic_length > 0.0f &&
        std::isfinite(cfg.full_mobility_distance) &&
        cfg.full_mobility_distance > 0.0f &&
        cfg.minimum_component_vertices >= 3 && cfg.minimum_scalp_roots >= 1 &&
        cfg.minimum_mobile_vertices >= 1 &&
        cfg.maximum_vertices > 0 && cfg.maximum_triangles > 0;
}
[[nodiscard]] inline bool valid(const Vertex& v) noexcept {
    return std::isfinite(v.x) && std::isfinite(v.y) && std::isfinite(v.z) &&
        std::isfinite(v.scalp_distance) && v.scalp_distance >= 0.0f;
}
[[nodiscard]] inline double distance(const Vertex& a, const Vertex& b) noexcept {
    return std::hypot(static_cast<double>(a.x)-b.x,
        static_cast<double>(a.y)-b.y,static_cast<double>(a.z)-b.z);
}
[[nodiscard]] inline bool degenerate(const Vertex& a, const Vertex& b,
                                    const Vertex& c) noexcept {
    const double ax=static_cast<double>(b.x)-a.x, ay=static_cast<double>(b.y)-a.y,
        az=static_cast<double>(b.z)-a.z;
    const double bx=static_cast<double>(c.x)-a.x, by=static_cast<double>(c.y)-a.y,
        bz=static_cast<double>(c.z)-a.z;
    // Double arithmetic also avoids float overflow for exceptionally large input.
    return std::hypot(ay*bz-az*by, az*bx-ax*bz, ax*by-ay*bx) == 0.0;
}
inline void connect(Graph& graph, std::span<const Vertex> vertices,
                    std::uint32_t a, std::uint32_t b) {
    const auto d=distance(vertices[a],vertices[b]);
    graph[a].push_back({b,d});
    graph[b].push_back({a,d});
}
[[nodiscard]] inline float smooth_weight(double d, float scale) noexcept {
    const double t = std::clamp(d/static_cast<double>(scale), 0.0, 1.0);
    return static_cast<float>(t*t*(3.0-2.0*t));
}
} // namespace detail

// Only classifies mesh-relative mobility. It never changes vertex positions,
// triangle topology, materials, rig bindings or packages. No root inference is
// made from shader/draw identity; this takes an independently trusted CASP flag.
[[nodiscard]] inline Result classify(std::span<const Vertex> vertices,
                                     std::span<const Triangle> triangles,
                                     bool trusted_hair,
                                     Config cfg = {}) {
    Result out;
    const auto n = vertices.size();
    const auto static_result = [&](Status status, Reason reason) {
        out.status=status;
        out.weights.assign(n,0.0f);
        out.roots.assign(n,0);
        out.reasons.assign(n,reason);
        return out;
    };
    if (n > cfg.maximum_vertices || triangles.size() > cfg.maximum_triangles ||
        n > std::numeric_limits<std::uint32_t>::max()) {
        out.status = Status::GeometryLimit;
        return out;
    }
    if (!trusted_hair) return static_result(Status::UntrustedSemantic,Reason::UntrustedSemantic);
    if (!detail::valid(cfg) || n == 0 || triangles.empty() ||
        !std::all_of(vertices.begin(),vertices.end(),[](const Vertex& v){return detail::valid(v);}))
        return static_result(Status::InvalidInput,Reason::InvalidInput);

    // Reject malformed index data before partial classification. Ignore degenerate
    // triangles, which cannot establish meaningful connectivity for an attachment.
    for (const Triangle& triangle : triangles) {
        for (auto i : triangle)
            if (i >= n) return static_result(Status::InvalidInput,Reason::InvalidInput);
    }
    detail::Graph graph(n);
    for (const Triangle& t : triangles) {
        if (t[0]==t[1] || t[1]==t[2] || t[0]==t[2] ||
            detail::degenerate(vertices[t[0]],vertices[t[1]],vertices[t[2]])) {
            ++out.degenerate_triangles;
            continue;
        }
        detail::connect(graph,vertices,t[0],t[1]);
        detail::connect(graph,vertices,t[1],t[2]);
        detail::connect(graph,vertices,t[2],t[0]);
    }

    out.weights.assign(n,0.0f);
    out.roots.assign(n,0);
    out.reasons.assign(n,Reason::AmbiguousComponent);

    constexpr auto unassigned=std::numeric_limits<std::uint32_t>::max();
    std::vector<std::uint32_t> component(n,unassigned);
    std::vector<std::uint32_t> members;
    members.reserve(n);
    std::vector<std::size_t> boundaries{0};
    std::vector<std::uint32_t> scalp_count;
    // A component must have its own scalp anchor; another disconnected card or a
    // rigid ornament cannot establish reachability. Weld at import only if the
    // independently verified topology says the seam represents the same vertex.
    for (std::size_t start=0; start<n; ++start) {
        if (component[start]!=unassigned) continue;
        const auto id=static_cast<std::uint32_t>(out.component_count++);
        const auto first=members.size();
        std::uint32_t scalp_roots=0;
        members.push_back(static_cast<std::uint32_t>(start));
        component[start]=id;
        for (std::size_t head=first; head<members.size(); ++head) {
            const auto idx=members[head];
            const bool scalp=vertices[idx].scalp_distance<=cfg.root_proximity;
            if (scalp) ++scalp_roots;
            if (vertices[idx].rigid || scalp) {
                out.roots[idx]=1;
                ++out.pinned_vertices;
            }
            for (const auto& e:graph[idx]) {
                if (component[e.to]==unassigned) {
                    component[e.to]=id;
                    members.push_back(e.to);
                }
            }
        }
        scalp_count.push_back(scalp_roots);
        boundaries.push_back(members.size());
    }

    const auto inf=std::numeric_limits<double>::infinity();
    std::vector<double> d(n,inf);
    using Work=std::pair<double,std::uint32_t>;
    std::priority_queue<Work,std::vector<Work>,std::greater<Work>> heap;
    for (std::size_t i=0;i<n;++i) {
        if (out.roots[i] && scalp_count[component[i]]>=cfg.minimum_scalp_roots) {
            d[i]=0;
            heap.emplace(0,static_cast<std::uint32_t>(i));
        }
    }
    while (!heap.empty()) {
        const auto [distance,idx]=heap.top();
        heap.pop();
        if (distance!=d[idx]) continue;
        for (const auto& e:graph[idx]) {
            const auto candidate=distance+e.length;
            if (candidate<d[e.to]) {
                d[e.to]=candidate;
                heap.emplace(candidate,e.to);
            }
        }
    }

    for (std::size_t id=0;id<out.component_count;++id) {
        const auto begin=boundaries[id], end=boundaries[id+1];
        Reason rejection=Reason::Mobile;
        std::size_t mobile_candidates=0;
        double max_distance=0;
        if (end-begin==1 && graph[members[begin]].empty())
            rejection=Reason::IsolatedVertex;
        else if (scalp_count[id]<cfg.minimum_scalp_roots)
            rejection=Reason::NoScalpRoot;
        else if (end-begin<cfg.minimum_component_vertices)
            rejection=Reason::AmbiguousComponent;
        else {
            for (auto p=begin;p<end;++p) {
                const auto i=members[p];
                if (!out.roots[i] && std::isfinite(d[i]) && d[i]>0.0) {
                    ++mobile_candidates;
                    max_distance=std::max(max_distance,d[i]);
                }
            }
            if (max_distance<cfg.minimum_geodesic_length)
                rejection=Reason::ShortComponent;
            else if (mobile_candidates<cfg.minimum_mobile_vertices)
                rejection=Reason::AmbiguousComponent;
        }
        if (rejection==Reason::Mobile) ++out.classified_components;
        else ++out.static_components;
        for (auto p=begin;p<end;++p) {
            const auto i=members[p];
            if (vertices[i].rigid) out.reasons[i]=Reason::RigidAnchor;
            else if (out.roots[i]) out.reasons[i]=Reason::ScalpRoot;
            else if (rejection!=Reason::Mobile) out.reasons[i]=rejection;
            else if (std::isfinite(d[i]) && d[i]>0.0) {
                out.weights[i]=detail::smooth_weight(d[i],cfg.full_mobility_distance);
                if (out.weights[i]>0.0f) {
                    out.reasons[i]=Reason::Mobile;
                    ++out.mobile_vertices;
                } else out.reasons[i]=Reason::AmbiguousComponent;
            } else out.reasons[i]=Reason::AmbiguousComponent;
        }
    }
    out.status=!out.has_mobile()?Status::Static:
        out.static_components?Status::Partial:Status::Classified;
    return out;
}

} // namespace hair::classify
