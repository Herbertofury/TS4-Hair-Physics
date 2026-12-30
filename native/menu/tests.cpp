// Offscreen-only fixture. Does not start the polling loop or open game files.
#include "hair_menu.cpp"
#include <cstdio>
namespace {
ThpSettings current{};
uint64_t last_sim{},last_hair{};
unsigned sets{},saves{},resets{};
bool can_save=true;
}
extern "C" uint32_t thp_settings_get(uint64_t,uint64_t,ThpSettings* out){*out=current;return 1;}
extern "C" uint32_t thp_settings_set(uint64_t sim,uint64_t hair,const ThpSettings* value){
    ++sets;last_sim=sim;last_hair=hair;current=*value;return 1;
}
extern "C" uint32_t thp_settings_reset(uint64_t sim,uint64_t hair){
    ++resets;last_sim=sim;last_hair=hair;return 1;
}
extern "C" uint32_t thp_settings_preset(uint32_t preset,ThpSettings* out){
    *out={sizeof(ThpSettings),THP_SETTINGS_VERSION,1,preset,1,1,1,0.25f,1,1,0,0};
    return preset<4?1u:0u;
}
extern "C" uint32_t thp_settings_open(){return 1;}
extern "C" uint32_t thp_settings_save(){++saves;return can_save?1u:0u;}
#define CHECK(test) do{if(!(test)){std::fprintf(stderr,"Failed line %d: %s\n",__LINE__,#test);return 1;}}while(false)
int main(){
    CHECK(!thp_menu_start_v1());
    auto module=GetModuleHandleW(nullptr);
    CHECK(register_panel(module));
    auto owner=CreateWindowExW(0,L"STATIC",L"Hidden viewport",WS_POPUP,-10000,-10000,1200,800,
        nullptr,nullptr,module,nullptr);
    CHECK(owner);
    Panel ui;
    ui.ready=true;
    thp_settings_preset(1,&current);
    CHECK(ui.create(module,owner,100));
    ui.update(latest());ui.load();
    CHECK(!IsWindowVisible(ui.wnd)&&GetWindow(ui.wnd,GW_OWNER)==owner);
    CHECK(!IsWindowEnabled(ui.scope)&&!IsWindowEnabled(ui.sliders[6]));
    SendMessageW(ui.sliders[0],TBM_SETPOS,TRUE,123);
    SendMessageW(ui.wnd,WM_HSCROLL,TB_THUMBTRACK,reinterpret_cast<LPARAM>(ui.sliders[0]));
    CHECK(sets==1&&current.strength==1.23f&&!last_sim&&!last_hair);
    SendMessageW(ui.water,BM_CLICK,0,0);
    CHECK(current.wetness_enabled&&IsWindowEnabled(ui.sliders[6]));
    SendMessageW(ui.preset,CB_SETCURSEL,3,0);
    ui.command(kPreset,CBN_SELCHANGE);
    CHECK(current.preset==3&&current.wetness_enabled);
    ui.command(kReset,BN_CLICKED);
    CHECK(!resets&&current.preset==1);
    CHECK(!thp_menu_observe_v1(10,20,0,1));
    CHECK(!latest().sim);
    CHECK(thp_menu_observe_v1(10,20,1,0));
    ui.update(latest());
    CHECK(IsWindowEnabled(ui.scope));
    for(int i=1;i<=3;++i){
        SendMessageW(ui.scope,CB_SETCURSEL,i,0);
        ui.command(kScope,CBN_SELCHANGE);
        ui.command(kReset,BN_CLICKED);
        CHECK(last_sim==((i&1)?10u:0u)&&last_hair==((i&2)?20u:0u));
    }
    CHECK(thp_menu_observe_v1(12,22,1,1));
    const auto before=sets;
    ui.slide(ui.sliders[0]);
    CHECK(!ui.sim&&!ui.hair&&sets==before);
    SendMessageW(ui.sliders[0],TBM_SETPOS,TRUE,197);
    ui.slide(ui.sliders[0]);
    ui.command(kReset,BN_CLICKED);
    CHECK(ui.stale&&!IsWindowEnabled(ui.sliders[0])&&sets==before);
    SendMessageW(ui.scope,CB_SETCURSEL,0,0);
    ui.command(kScope,CBN_SELCHANGE);
    CHECK(!ui.stale&&IsWindowEnabled(ui.sliders[0]));
    observed.stamp=GetTickCount64()-800;
    ui.update(latest());
    CHECK(!IsWindowEnabled(ui.scope));
    can_save=false;ui.save();
    CHECK(ui.failed&&saves==1);
    ui.command(kReset,BN_CLICKED);
    can_save=true;ui.save();
    CHECK(!ui.failed&&saves==2);
    ui.destroy();DestroyWindow(owner);
    CHECK(UnregisterClassW(kClass,module));
    std::puts("PASS hidden panel / slider / scopes / stale target / preset / reset / persistence");
}
