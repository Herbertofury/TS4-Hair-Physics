#include "hair/solver.hpp"
#include "hair/classifier.hpp"
#include <algorithm>
#include <cassert>
#include <cmath>
#include <iostream>
#include <limits>
#include <vector>
using hair::Vec3;
namespace hc=hair::classify;
static bool near(Vec3 a,Vec3 b,float tolerance=1e-5f) {return hair::length(a-b)<=tolerance;}
static void classifier_test() {
    std::vector<hc::Vertex> mesh{
        {0,0,0,0,false},{.025f,0,0,0,false},
        {0,0,-.08f,.08f,false},{.025f,0,-.08f,.08f,false},
        {0,0,-.16f,.16f,false},{.025f,0,-.16f,.16f,false},
        {1,0,0,.2f,false},{1.02f,0,0,.2f,false},{1,0,-.1f,.3f,false},
        {2,0,0,0,true}
    };
    auto original=mesh;
    std::vector<hc::Triangle> triangles{{0,1,2},{1,3,2},{2,3,4},{3,5,4},{6,7,8}};
    auto result=hc::classify(mesh,triangles,true);
    assert(result.weights.size()==mesh.size());
    assert(result.has_mobile());
    assert(result.roots[0]&&result.roots[1]);
    assert(result.weights[0]==0&&result.weights[1]==0);
    assert(result.weights[4]>0.99f&&result.weights[5]>0.99f);
    assert(result.weights[6]==0&&result.weights[7]==0&&result.weights[8]==0&&result.weights[9]==0);
    for(size_t i=0;i<mesh.size();++i) {
        assert(mesh[i].x==original[i].x&&mesh[i].y==original[i].y&&mesh[i].z==original[i].z&&
               mesh[i].scalp_distance==original[i].scalp_distance&&mesh[i].rigid==original[i].rigid);
        assert(result.weights[i]>=0&&result.weights[i]<=1);
    }
    auto other=hc::classify(mesh,triangles,false);
    assert(other.status==hc::Status::UntrustedSemantic&&!other.has_mobile());
    auto bad_tri=triangles;bad_tri[0][0]=9999;
    auto bad=hc::classify(mesh,bad_tri,true);
    assert(bad.status==hc::Status::InvalidInput&&!bad.has_mobile());
    mesh[1].scalp_distance=std::numeric_limits<float>::quiet_NaN();
    assert(hc::classify(mesh,triangles,true).status==hc::Status::InvalidInput);
    hc::Config cap;cap.maximum_vertices=2;
    auto capped=hc::classify(original,triangles,true,cap);
    assert(capped.status==hc::Status::GeometryLimit&&capped.weights.empty());
    std::cout<<"PASS classifier roots/weights, detached island, rigid and no mutation, invalid and untrusted fallback\n";
}
static void solver_test() {
    const std::vector<Vec3> rest{{0,0,0},{0,0,-.1f},{0,0,-.2f},{0,0,-.3f},{0,0,-.4f}};
    hair::Guide a,b;
    assert(hair::initialize(a,rest));
    assert(hair::initialize(b,rest));
    hair::Config c;c.gravity=0;
    for(int i=0;i<120;++i) assert(hair::step(a,{0,0,0},{0,0,0},{},c));
    for(size_t i=0;i<rest.size();++i) assert(near(a.position[i],rest[i]));
    for(int i=0;i<240;++i) {
        Vec3 root{.05f*std::sin(float(i)*.03f),0,0};
        assert(hair::step(a,root,{3,0,0},{},hair::Config{}));
        assert(near(a.position.front(),root,1e-6f));
        for(size_t j=1;j<a.position.size();++j) {
            assert(hair::finite(a.position[j]));
            assert(std::abs(hair::length(a.position[j]-a.position[j-1])-.1f)<0.015f);
        }
    }
    assert(b.position==rest);
    auto before=a.position,prev=a.previous;
    c.dt=std::numeric_limits<float>::quiet_NaN();
    assert(!hair::step(a,{0,0,0},{0,0,0},{},c));
    assert(a.position==before&&a.previous==prev);
    c=hair::Config{};
    assert(hair::reset(a,{.5f,.2f,-.1f}));
    for(size_t i=0;i<rest.size();++i)assert(near(a.position[i],rest[i]+Vec3{.5f,.2f,-.1f}));
    std::vector<hair::Sphere> spheres{{{.5f,.2f,-.42f},.05f}};
    for(int i=0;i<240;++i)assert(hair::step(a,{.5f,.2f,-.1f},{0,0,0},spheres,c));
    for(size_t i=1;i<a.position.size();++i)assert(hair::length(a.position[i]-spheres[0].center)>.048f);
    assert(!hair::initialize(a,{{0,0,0},{0,0,0}}));
    std::cout<<"PASS solver idle, pinned root, motion/length, isolated Sim, invalid transaction, reset, sphere collision\n";
}
int main(){classifier_test();solver_test();}
