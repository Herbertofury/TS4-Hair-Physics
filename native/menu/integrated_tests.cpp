// Exercise real control notifications with the production Rust settings store.
// No game, external input, screenshots or foreground window are involved.
#include "hair_menu.cpp"
#include <filesystem>
#include <cstdio>
#define CHECK(c) do { if(!(c)){ std::fprintf(stderr,"Failure %d: %s\n",__LINE__,#c);return 1;} } while(0)
int wmain(int argc,wchar_t **argv){
    namespace fs=std::filesystem;
    CHECK(argc==3);
    fs::path folder(argv[1]);
    CHECK(folder.is_absolute() && folder.filename()==L"panel-fixture");
    CHECK(SetEnvironmentVariableW(L"LOCALAPPDATA",folder.c_str()));
    CHECK(thp_settings_open());
    ThpSettings active{};
    CHECK(thp_settings_get(0,0,&active));
    if(!wcscmp(argv[2],L"verify")){
        CHECK(active.preset==2 && active.strength==1.23f && active.wetness_enabled==0);
        CHECK(thp_settings_get(50,80,&active) && active.preset==3);
        CHECK(thp_settings_get(51,80,&active) && active.preset==2);
        CHECK(thp_settings_get(50,81,&active) && active.preset==2);
        std::puts("PASS independent process readback / exact owner specificity");
        return 0;
    }
    CHECK(!wcscmp(argv[2],L"write"));
    auto module=GetModuleHandleW(nullptr);
    CHECK(register_panel(module));
    auto owner=CreateWindowExW(0,L"STATIC",L"Private test surface",WS_POPUP,-10000,-10000,1200,800,
        nullptr,nullptr,module,nullptr);
    CHECK(owner);
    Panel ui;
    ui.ready=true;
    CHECK(ui.create(module,owner,100));
    ui.load();CHECK(!IsWindowVisible(ui.wnd));
    ui.command(kReset,BN_CLICKED);
    SendMessageW(ui.preset,CB_SETCURSEL,2,0);ui.command(kPreset,CBN_SELCHANGE);
    SendMessageW(ui.sliders[0],TBM_SETPOS,TRUE,123);
    SendMessageW(ui.wnd,WM_HSCROLL,TB_THUMBTRACK,reinterpret_cast<LPARAM>(ui.sliders[0]));
    SendMessageW(ui.water,BM_CLICK,0,0);
    CHECK(thp_settings_get(0,0,&active)&&active.strength==1.23f&&active.wetness_enabled==0);
    CHECK(thp_menu_observe_v1(50,80,1,1));ui.update(latest());
    SendMessageW(ui.scope,CB_SETCURSEL,3,0);ui.command(kScope,CBN_SELCHANGE);
    SendMessageW(ui.preset,CB_SETCURSEL,3,0);ui.command(kPreset,CBN_SELCHANGE);
    CHECK(thp_settings_get(50,80,&active)&&active.preset==3);
    ui.command(kDone,BN_CLICKED);CHECK(!ui.failed);
    ui.destroy();DestroyWindow(owner);UnregisterClassW(kClass,module);
    CHECK(fs::is_regular_file(folder/L"TS4HairPhysics/settings.v1"));
    std::puts("PASS hidden production menu / Rust ABI / isolated persisted settings");
    return 0;
}
