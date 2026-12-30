#include "hair/abi.h"
#include <cassert>
#include <cmath>
#include <limits>
#include <thread>

int main() {
    assert(thp_abi_version()==THP_ABI_VERSION);
    const thp_vec3 points[]={{0,0,0},{0,-.2f,0},{0,-.4f,0}};
    thp_guide *a=nullptr,*b=nullptr;
    assert(thp_guide_create(points,3,&a)==THP_OK && a);
    assert(thp_guide_create(points,3,&b)==THP_OK && b);
    for(int i=0;i<240;++i) assert(thp_guide_step(a,{0.2f,0,0},{1,0,0},nullptr,0)==THP_OK);
    thp_vec3 pa[3]{},pb[3]{};
    assert(thp_guide_copy_positions(a,pa,3)==THP_OK);
    assert(thp_guide_copy_positions(b,pb,3)==THP_OK);
    assert(std::fabs(pa[0].x-.2f)<1e-6f && pb[0].x==0);
    assert(thp_guide_copy_positions(a,pa,2)==THP_INVALID);
    assert(thp_guide_step(a,{std::numeric_limits<float>::quiet_NaN(),0,0},{0,0,0},nullptr,0)==THP_INVALID);
    thp_result foreign=THP_OK;
    std::thread t([&]{foreign=thp_guide_copy_positions(a,pa,3);});
    t.join();assert(foreign==THP_INVALID);
    thp_guide_destroy(a);thp_guide_destroy(b);
    return 0;
}
