#pragma once
#include "pose_contract.hpp"
#include <cstddef>
#include <string_view>

namespace ts4hp {
// Pin installed PRECOMP vertex stages by exact DXBC digest and byte length.
// An observation is never a pose, identity or replacement certificate.
constexpr unsigned observed_stage(std::size_t size, const char *hex) noexcept {
    if (!hex) return 0;
    std::size_t n = 0;
    while (n < 64 && hex[n]) ++n;
    if (n != 64 || hex[64]) return 0;
    const std::string_view digest(hex, n);
    switch (size) {
    case 3648: return digest == "7ef6c67ea490d5793ce95d661cd33c59ddf86715da9c350f2e34df93796f7afe" ? 933u : 0u;
    case 2084: return digest == "3bbdc6f3797e62144feaf4c63a7014a121f60216ff054390fe978278471e3372" ? 658u : 0u;
    case 1724: return digest == "0a7c2e45fef76153b1039d7219c234347f4e569c6ea0b14d1a68947405bc7958" ? 900u : 0u;
    case 3140: return digest == "543368172fb115245e7ca052abfcd580df3e9dbf826b0f356f63ae2b6f03b859" ? 902u : 0u;
    case 1756: return digest == "730aa2d7b0ae6ce5e3f35c412f79b216606fd0024112a3bbf521584fe08025d4" ? 931u : 0u;
    case 3624: return digest == "6453fa3d3ca1e738efa6b09052e110ea6bf46dbab5da5c2eb2b7b41261607464" ? 967u : 0u;
    case 4024: return digest == "06a508314174ad6051889e3150172df250c2b874d257bba0fe0737d7992e85e0" ? 992u : 0u;
    case 3096: return digest == "bfaa092d8a38320eb6d233765241dba6c98eac9f7a9a2b97a66a60f9774ee875" ? 5634u : 0u;
    default: return stage_id(size, hex);
    }
}
} // namespace ts4hp
