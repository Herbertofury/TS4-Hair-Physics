// Independent app-owned Win32 tool. No input hooks, renderer callbacks,
// global hotkeys, desktop enumeration, or changes to any game window style.
#include "hair_menu.h"
#include "../../include/hair/settings.h"
#include <windows.h>
#include <commctrl.h>
#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cwchar>
#include <iterator>

namespace {
constexpr wchar_t kClass[]=L"TS4HP.Controls.v1";
constexpr int kWidth=402, kHeight=522;
constexpr int kScope=101, kPreset=102, kOn=103, kWater=104, kReset=105, kDone=106, kSlider=110;
constexpr COLORREF kInk=RGB(26,46,71), kOcean=RGB(9,103,111), kPaper=RGB(247,250,252);
struct Field {const wchar_t *label; float ThpSettings::*value; int low, high;};
constexpr Field fields[]={
    {L"Strength", &ThpSettings::strength,0,200},
    {L"Stiffness", &ThpSettings::stiffness,10,200},
    {L"Damping", &ThpSettings::damping,10,200},
    {L"Bounce", &ThpSettings::bounce,0,100},
    {L"Inertia", &ThpSettings::inertia,0,200},
    {L"Gravity", &ThpSettings::gravity,0,200},
    {L"Wetness floor", &ThpSettings::wetness,0,100},
};
constexpr int kFields=static_cast<int>(std::size(fields));
struct Live {uint64_t sim=0,hair=0,stamp=0;bool active=false;};
SRWLOCK observed_lock=SRWLOCK_INIT;
Live observed{};
std::atomic<bool> revoked{true};
Live latest(){
    Live value{};
    if(TryAcquireSRWLockShared(&observed_lock)){
        if(!revoked.load() && GetTickCount64()-observed.stamp<=750)value=observed;
        ReleaseSRWLockShared(&observed_lock);
    }
    return value;
}
bool eligible(HWND h){
    DWORD pid=0;
    if(!h || !GetWindowThreadProcessId(h,&pid) || pid!=GetCurrentProcessId() ||
       !IsWindowVisible(h) || IsIconic(h) || GetWindow(h,GW_OWNER) || GetAncestor(h,GA_ROOT)!=h ||
       (GetWindowLongPtrW(h,GWL_EXSTYLE)&WS_EX_TOOLWINDOW))return false;
    RECT r{};
    return GetClientRect(h,&r) && r.right>=480 && r.bottom>=360;
}
bool chord(){
    return GetAsyncKeyState(VK_CONTROL)<0 && GetAsyncKeyState(VK_SHIFT)<0 &&
           GetAsyncKeyState(VK_MENU)>=0 && GetAsyncKeyState('H')<0;
}
struct Panel {
    HWND owner{},wnd{},scope{},preset{},power{},water{},reset{},status{},feedback{};
    HWND sliders[kFields]{},values[kFields]{};
    HFONT regular{},title{},bold{};
    HBRUSH paper{},header{};
    int scale=100;
    bool ready=false,dirty=false,failed=false,qualified=false,stale=false;
    uint64_t saveAfter=0,sim=0,hair=0;
    ThpSettings settings{};
    int px(int n) const {return MulDiv(n,scale,100);}
    HFONT font(int height,int weight)const{
        return CreateFontW(-px(height),0,0,0,weight,FALSE,FALSE,FALSE,DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,CLIP_DEFAULT_PRECIS,CLEARTYPE_QUALITY,DEFAULT_PITCH,L"Segoe UI");
    }
    HWND control(const wchar_t* kind,const wchar_t* text,DWORD style,int id,
        int x,int y,int width,int height,HFONT face=nullptr)const{
        HWND h=CreateWindowExW(0,kind,text,style|WS_CHILD|WS_VISIBLE,x<0?0:px(x),px(y),
            px(width),px(height),wnd,reinterpret_cast<HMENU>(static_cast<INT_PTR>(id)),
            reinterpret_cast<HINSTANCE>(GetWindowLongPtrW(wnd,GWLP_HINSTANCE)),nullptr);
        if(h)SendMessageW(h,WM_SETFONT,reinterpret_cast<WPARAM>(face?face:regular),FALSE);
        return h;
    }
    bool create(HINSTANCE module,HWND game,int percent){
        owner=game;scale=percent;
        regular=font(15,FW_NORMAL);bold=font(15,FW_SEMIBOLD);title=font(22,FW_SEMIBOLD);
        paper=CreateSolidBrush(kPaper);header=CreateSolidBrush(kInk);
        if(!regular||!bold||!title||!paper||!header)return false;
        constexpr DWORD style=WS_POPUP|WS_CAPTION|WS_SYSMENU|WS_CLIPCHILDREN;
        constexpr DWORD ex=WS_EX_TOOLWINDOW|WS_EX_CONTROLPARENT;
        RECT r{0,0,px(kWidth),px(kHeight)};
        AdjustWindowRectExForDpi(&r,style,FALSE,ex,GetDpiForWindow(owner));
        wnd=CreateWindowExW(ex,kClass,L"Hair physics",style,0,0,r.right-r.left,r.bottom-r.top,
            owner,nullptr,module,this);
        if(!wnd)return false;
        if(!control(L"STATIC",L"Motion controls",SS_LEFT,1,18,10,235,28,title))return false;
        if(!control(L"STATIC",L"Ctrl + Shift + H",SS_RIGHT,2,252,15,132,22))return false;
        status=control(L"STATIC",L"Observing  /  Motion unavailable",SS_LEFT,3,18,42,366,21);
        power=control(L"BUTTON",L"&Enable hair physics",WS_TABSTOP|BS_AUTOCHECKBOX,kOn,18,80,196,26,bold);
        water=control(L"BUTTON",L"&Wet hair effects",WS_TABSTOP|BS_AUTOCHECKBOX,kWater,226,80,160,26);
        if(!control(L"STATIC",L"Apply &to",SS_LEFT,4,18,119,94,22))return false;
        scope=control(L"COMBOBOX",L"",WS_TABSTOP|CBS_DROPDOWNLIST|WS_VSCROLL,kScope,122,115,262,146);
        if(!control(L"STATIC",L"&Preset",SS_LEFT,5,18,155,94,22))return false;
        preset=control(L"COMBOBOX",L"",WS_TABSTOP|CBS_DROPDOWNLIST|WS_VSCROLL,kPreset,122,151,262,162);
        if(!scope||!preset||!status||!power||!water)return false;
        for(auto name:{L"All Sims",L"This Sim",L"This hairstyle",L"This Sim and hairstyle"})
            SendMessageW(scope,CB_ADDSTRING,0,reinterpret_cast<LPARAM>(name));
        SendMessageW(scope,CB_SETCURSEL,0,0);
        for(auto name:{L"Calm",L"Natural",L"Flowing",L"Bold",L"Custom"})
            SendMessageW(preset,CB_ADDSTRING,0,reinterpret_cast<LPARAM>(name));
        for(int i=0;i<kFields;++i){
            const auto& f=fields[i];
            const int y=193+i*34;
            if(!control(L"STATIC",f.label,SS_LEFT,200+i,18,y+3,107,23))return false;
            sliders[i]=control(TRACKBAR_CLASSW,f.label,WS_TABSTOP|TBS_NOTICKS|TBS_TOOLTIPS,
                kSlider+i,122,y,202,26);
            values[i]=control(L"STATIC",L"",SS_RIGHT,220+i,327,y+3,57,21,bold);
            if(!sliders[i]||!values[i])return false;
            SendMessageW(sliders[i],TBM_SETRANGE,TRUE,MAKELONG(f.low,f.high));
            SendMessageW(sliders[i],TBM_SETPAGESIZE,0,10);
        }
        feedback=control(L"STATIC",L"",SS_LEFT,6,18,437,366,23);
        reset=control(L"BUTTON",L"&Reset defaults",WS_TABSTOP|BS_PUSHBUTTON,kReset,18,473,170,32);
        HWND done=control(L"BUTTON",L"&Done",WS_TABSTOP|BS_DEFPUSHBUTTON,kDone,254,473,130,32,bold);
        return feedback && reset && done;
    }
    void destroy(){
        if(wnd)DestroyWindow(wnd);
        wnd=nullptr;
        for(auto obj:{regular,bold,title})if(obj)DeleteObject(obj);
        if(paper)DeleteObject(paper);
        if(header)DeleteObject(header);
        regular=bold=title=nullptr;paper=header=nullptr;
    }
    void refresh(){
        for(int i=0;i<kFields;++i){
            const int percent=static_cast<int>(std::lround(settings.*(fields[i].value)*100.0f));
            SendMessageW(sliders[i],TBM_SETPOS,TRUE,percent);
            wchar_t text[32]{};
            swprintf_s(text,L"%d%%",percent);
            SetWindowTextW(values[i],text);
            EnableWindow(sliders[i],ready && !stale && (i!=kFields-1||settings.wetness_enabled));
        }
        CheckDlgButton(wnd,kOn,settings.enabled?BST_CHECKED:BST_UNCHECKED);
        CheckDlgButton(wnd,kWater,settings.wetness_enabled?BST_CHECKED:BST_UNCHECKED);
        ThpSettings defaults{};
        bool custom=!thp_settings_preset(settings.preset,&defaults);
        for(const auto& f:fields)if(settings.*(f.value)!=defaults.*(f.value))custom=true;
        SendMessageW(preset,CB_SETCURSEL,custom?4:settings.preset,0);
        for(auto h:{power,water,preset,reset})EnableWindow(h,ready && !stale);
        EnableWindow(scope,ready && (qualified || stale));
        SetWindowTextW(reset,sim||hair?L"Remove override":L"&Reset defaults");
        SetWindowTextW(feedback,!ready?L"Settings unavailable. Changes are disabled.":
            stale?L"Target changed. Choose where to apply edits.":
            failed?L"Save failed. Changes are session only.":
            dirty?L"Changes applied. Saving...":
            !qualified?L"Global only until a hair owner is verified.":
            L"Changes apply immediately and save automatically.");
    }
    void load(){
        if(ready && !thp_settings_get(sim,hair,&settings))ready=false;
        refresh();
    }
    void update(const Live& live){
        bool known=live.sim && live.hair;
        const bool lost=(sim && sim!=live.sim)||(hair && hair!=live.hair);
        const bool changed=known!=qualified;
        qualified=known;
        if(lost){
            // A disappearing owner must never redirect a live drag to global.
            stale=true;
            sim=hair=0;
            SendMessageW(scope,CB_SETCURSEL,static_cast<WPARAM>(-1),0);
            for(auto h:sliders)SendMessageW(h,WM_CANCELMODE,0,0);
            refresh();
        }else if(changed)refresh();
        const wchar_t* label=!known?L"Observing  /  Motion unavailable":
            live.active?L"Verified owner  /  Motion active":
            L"Verified owner  /  Motion inactive";
        wchar_t old[96]{};
        GetWindowTextW(status,old,96);
        if(wcscmp(old,label)!=0)SetWindowTextW(status,label);
    }
    void save(){
        if(!dirty)return;
        failed=!thp_settings_save();
        dirty=false;
        if(wnd)refresh();
    }
    void commit(bool ok){
        if(ok){
            dirty=true;failed=false;saveAfter=GetTickCount64()+420;
            load();
        }else{
            load();
            SetWindowTextW(feedback,L"Change rejected. Previous values restored.");
        }
    }
    bool current(){
        if(!ready||stale)return false;
        if(!sim&&!hair)return true;
        const auto data=latest();
        if((!sim||data.sim==sim)&&(!hair||data.hair==hair))return true;
        update(data);
        return false;
    }
    void command(int id,int event){
        if(id==IDCANCEL || id==kDone || id==IDOK){
            ShowWindow(wnd,SW_HIDE);save();return;
        }
        if(id==kScope && event==CBN_SELCHANGE){
            if(!ready)return;
            auto live=latest();
            int n=static_cast<int>(SendMessageW(scope,CB_GETCURSEL,0,0));
            if(n<0||n>3||(n&&(!live.sim||!live.hair))){
                stale=true;sim=hair=0;
                SendMessageW(scope,CB_SETCURSEL,static_cast<WPARAM>(-1),0);
                refresh();return;
            }
            stale=false;
            sim=(n&1)?live.sim:0;hair=(n&2)?live.hair:0;load();return;
        }
        if(!current())return;
        ThpSettings next=settings;
        if(id==kPreset && event==CBN_SELCHANGE){
            auto n=static_cast<uint32_t>(SendMessageW(preset,CB_GETCURSEL,0,0));
            if(n>3||!thp_settings_preset(n,&next)){refresh();return;}
            next.enabled=settings.enabled;
            next.wetness=settings.wetness;
            next.wetness_enabled=settings.wetness_enabled;
        }else if(id==kReset && event==BN_CLICKED){
            // Never erase unrelated per-Sim or hairstyle overrides.
            if(sim||hair){commit(thp_settings_reset(sim,hair)!=0);return;}
            if(!thp_settings_preset(1,&next)){commit(false);return;}
        }else if(id==kOn && event==BN_CLICKED){
            next.enabled=IsDlgButtonChecked(wnd,kOn)==BST_CHECKED;
        }else if(id==kWater && event==BN_CLICKED){
            next.wetness_enabled=IsDlgButtonChecked(wnd,kWater)==BST_CHECKED;
        }else return;
        commit(thp_settings_set(sim,hair,&next)!=0);
    }
    void slide(HWND h){
        if(!current())return;
        for(int i=0;i<kFields;++i)if(sliders[i]==h && IsWindowEnabled(h)){
            ThpSettings next=settings;
            next.*(fields[i].value)=static_cast<float>(SendMessageW(h,TBM_GETPOS,0,0))/100.0f;
            if(next.*(fields[i].value)!=settings.*(fields[i].value))
                commit(thp_settings_set(sim,hair,&next)!=0);
            return;
        }
    }
    void place(){
        RECT r{},p{};
        if(!GetClientRect(owner,&r)||!GetWindowRect(wnd,&p))return;
        POINT top{0,0};
        if(!ClientToScreen(owner,&top))return;
        const int x=top.x+std::max(0L,r.right-(p.right-p.left)-px(14));
        const int y=top.y+std::max(0L,(r.bottom-(p.bottom-p.top))/2);
        if(x!=p.left||y!=p.top)
            SetWindowPos(wnd,nullptr,x,y,0,0,SWP_NOZORDER|SWP_NOSIZE|SWP_NOACTIVATE);
    }
    LRESULT dispatch(UINT msg,WPARAM w,LPARAM l){
        switch(msg){
        case WM_CLOSE:command(IDCANCEL,0);return 0;
        case WM_COMMAND:command(LOWORD(w),HIWORD(w));return 0;
        case WM_HSCROLL:slide(reinterpret_cast<HWND>(l));return 0;
        case WM_CTLCOLORBTN:
        case WM_CTLCOLORSTATIC:{
            auto dc=reinterpret_cast<HDC>(w);
            int id=GetDlgCtrlID(reinterpret_cast<HWND>(l));
            bool dark=id>=1&&id<=3;
            SetTextColor(dc,dark?(id==3?RGB(153,235,224):RGB(255,255,255)):id>=220?kOcean:kInk);
            SetBkColor(dc,dark?kInk:kPaper);
            return reinterpret_cast<LRESULT>(dark?header:paper);
        }
        case WM_ERASEBKGND:{
            RECT r{};GetClientRect(wnd,&r);
            FillRect(reinterpret_cast<HDC>(w),&r,paper);
            r.bottom=px(70);FillRect(reinterpret_cast<HDC>(w),&r,header);
            return 1;
        }
        case WM_NCDESTROY:{
            HWND old=wnd;wnd=nullptr;
            return DefWindowProcW(old,msg,w,l);
        }
        }
        return DefWindowProcW(wnd,msg,w,l);
    }
    static LRESULT CALLBACK proc(HWND h,UINT msg,WPARAM w,LPARAM l){
        auto self=reinterpret_cast<Panel*>(GetWindowLongPtrW(h,GWLP_USERDATA));
        if(msg==WM_NCCREATE){
            self=static_cast<Panel*>(reinterpret_cast<CREATESTRUCTW*>(l)->lpCreateParams);
            self->wnd=h;
            SetWindowLongPtrW(h,GWLP_USERDATA,reinterpret_cast<LONG_PTR>(self));
        }
        return self?self->dispatch(msg,w,l):DefWindowProcW(h,msg,w,l);
    }
};
bool register_panel(HINSTANCE module){
    INITCOMMONCONTROLSEX init{sizeof(INITCOMMONCONTROLSEX),ICC_BAR_CLASSES};
    WNDCLASSEXW wc{};
    wc.cbSize=sizeof(wc);wc.hInstance=module;wc.lpfnWndProc=Panel::proc;
    wc.lpszClassName=kClass;wc.hCursor=LoadCursorW(nullptr,IDC_ARROW);
    return InitCommonControlsEx(&init) && RegisterClassExW(&wc)!=0;
}
int panel_scale(HWND owner){
    RECT r{};GetClientRect(owner,&r);
    int dpi=static_cast<int>(GetDpiForWindow(owner));
    int fit=std::min(MulDiv(r.right-24,100,kWidth),MulDiv(r.bottom-MulDiv(52,dpi,96),100,kHeight));
    return std::clamp(std::min(MulDiv(dpi,100,96),fit),65,300);
}
SRWLOCK lifecycle=SRWLOCK_INIT;
HANDLE worker{},quit{};
DWORD WINAPI loop(void* arg){
    const auto module=static_cast<HINSTANCE>(arg);
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    if(!register_panel(module))return 1;
    Panel ui{};
    ui.ready=thp_settings_open()!=0;
    bool held=false;
    for(;;){
        const DWORD event=MsgWaitForMultipleObjectsEx(1,&quit,32,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
        if(event==WAIT_OBJECT_0||event==WAIT_FAILED)break;
        MSG msg{};
        while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){
            if(msg.message==WM_QUIT)goto done;
            if(ui.wnd&&IsWindowVisible(ui.wnd)&&IsDialogMessageW(ui.wnd,&msg))continue;
            TranslateMessage(&msg);DispatchMessageW(&msg);
        }
        if(ui.dirty && GetTickCount64()>=ui.saveAfter)ui.save();
        auto foreground=GetForegroundWindow();
        const bool focus_panel=ui.wnd && foreground==ui.wnd;
        const bool focus_game=eligible(foreground);
        const bool pressed=(focus_panel||focus_game)&&chord();
        if(pressed&&!held){
            if(ui.wnd && IsWindowVisible(ui.wnd)){
                ui.command(IDCANCEL,0);
            }else if(focus_game){
                const int percent=panel_scale(foreground);
                if(!ui.wnd||ui.owner!=foreground||ui.scale!=percent){
                    ui.destroy();
                    ui.sim=ui.hair=0;ui.stale=false;
                    if(!ui.create(module,foreground,percent)){ui.destroy();held=true;continue;}
                }
                ui.update(latest());ui.load();ui.place();
                ShowWindow(ui.wnd,SW_SHOW);
                SetFocus(ui.ready?ui.power:GetDlgItem(ui.wnd,kDone));
            }
        }
        held=pressed;
        if(ui.wnd && IsWindowVisible(ui.wnd)){
            if(!IsWindow(ui.owner)||IsIconic(ui.owner))ui.command(IDCANCEL,0);
            else{ui.update(latest());ui.place();}
        }
    }
done:
    ui.save();ui.destroy();UnregisterClassW(kClass,module);
    return 0;
}
} // namespace

extern "C" uint32_t thp_menu_start_v1(void){
    wchar_t name[MAX_PATH]{};
    const DWORD n=GetModuleFileNameW(nullptr,name,MAX_PATH);
    if(!n||n>=MAX_PATH)return 0;
    const auto slash=wcsrchr(name,L'\\');
    if(!slash||_wcsicmp(slash+1,L"TS4_x64.exe")!=0)return 0;
    if(!TryAcquireSRWLockExclusive(&lifecycle))return 0;
    if(!worker){
        HINSTANCE module{};
        if(GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS|GET_MODULE_HANDLE_EX_FLAG_PIN,
            reinterpret_cast<LPCWSTR>(thp_menu_start_v1),&module)){
            quit=CreateEventW(nullptr,TRUE,FALSE,nullptr);
            if(quit)worker=CreateThread(nullptr,0,loop,module,0,nullptr);
            if(!worker&&quit){CloseHandle(quit);quit=nullptr;}
        }
    }
    const bool running=worker && WaitForSingleObject(worker,0)==WAIT_TIMEOUT;
    ReleaseSRWLockExclusive(&lifecycle);
    return running?1:0;
}
extern "C" uint32_t thp_menu_stop_v1(void){
    if(!TryAcquireSRWLockExclusive(&lifecycle))return 0;
    if(worker){
        SetEvent(quit);
        if(WaitForSingleObject(worker,2000)==WAIT_OBJECT_0){
            CloseHandle(worker);CloseHandle(quit);worker=quit=nullptr;
        }
    }
    const bool stopped=!worker;
    revoked.store(true);
    ReleaseSRWLockExclusive(&lifecycle);
    return stopped?1:0;
}
extern "C" uint32_t thp_menu_observe_v1(uint64_t sim,uint64_t hair,uint32_t verified,uint32_t active){
    if(!TryAcquireSRWLockExclusive(&observed_lock)){revoked.store(true);return 0;}
    const bool valid=sim&&hair&&verified==1&&active<=1;
    observed=valid?Live{sim,hair,GetTickCount64(),active!=0}:Live{};
    revoked.store(!valid);
    ReleaseSRWLockExclusive(&observed_lock);
    return valid || (!sim&&!hair&&!verified&&!active) ? 1u:0u;
}
