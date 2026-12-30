#include "hair/solver.hpp"
#include <cstdio>
int main(){
 for(int mode=0;mode<2;++mode){
  hair::Guide g;if(!hair::initialize(g,{{0,0,0},{0,0,-.1f},{0,0,-.2f},{0,0,-.3f}}))return 1;
  hair::Config c;std::vector<hair::Sphere>s;
  if(mode)s.push_back({{.02f,0,-.18f},.035f});
  for(int i=0;i<600;i++){
   float r=.02f*std::sin(i*.025f);
   if(!hair::step(g,{r,0,0},{3,0,0},s,c))return 1;
   for(auto p:g.position)std::printf("%d,%d,%.9g,%.9g,%.9g\n",mode,i,p.x,p.y,p.z);
  }
 }
}
