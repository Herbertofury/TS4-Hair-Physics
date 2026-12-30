#pragma once
#include <cstdint>
namespace ts4hp::capture {
using u32=uint32_t;
using u64=uint64_t;
struct Part {u64 address{},revision{};u32 offset{},bytes{};};
struct Request {
    u64 batch{},ordinal{},draw{},creation{},revision{},mapped{},unmapped{},bound{};
    u32 first{},count{},shader{},mode{},index_count{},index_width{},morph_stride{};
    u32 shader_size{},cas_layout{};
    char shader_digest[65]{};
    u64 cb{};
    Part ib{},vb{},morph{},cb1{},cb4{};
    u64 map_scope{};
};
// All graphics calls occur on the invoking command lane. The worker owns
// provisioning, digesting and logging only.
bool record(void *context,const Request &r) noexcept;
void seal(void *context,u64 batch,void *list) noexcept;
void executed(void *immediate,void *list,u64 batch,u64 serial) noexcept;
void service(void(*log)(const char*),bool stopping) noexcept;
}
