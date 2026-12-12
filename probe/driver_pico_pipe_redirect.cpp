#include "win_min.h"

extern "C" {
    int _vsnprintf(char*, size_t, const char*, va_list);
    int _snprintf(char*, size_t, const char*, ...);
    int strcmp(const char*, const char*);
    int _stricmp(const char*, const char*);
    int _wcsicmp(const wchar_t*, const wchar_t*);
    int _wcsnicmp(const wchar_t*, const wchar_t*, size_t);
}

static const char*    kOrigPipeA  = "\\\\.\\pipe\\pico_connect_pipe";
static const char*    kProxyPipeA = "\\\\.\\pipe\\pico_connect_pipe_proxy";
static const wchar_t* kOrigPipeW  = L"\\\\.\\pipe\\pico_connect_pipe";
static const wchar_t* kProxyPipeW = L"\\\\.\\pipe\\pico_connect_pipe_proxy";

typedef HANDLE (WINAPI *CreateFileA_t)(LPCSTR, DWORD, DWORD, LPVOID, DWORD, DWORD, HANDLE);
typedef HANDLE (WINAPI *CreateFileW_t)(LPCWSTR, DWORD, DWORD, LPVOID, DWORD, DWORD, HANDLE);

static CreateFileA_t g_origCreateFileA = nullptr;
static CreateFileW_t g_origCreateFileW = nullptr;
static void*         g_dllNotifCookie  = nullptr;

static char             g_logPath[260] = {};
static CRITICAL_SECTION g_logCs;
static bool             g_logCsReady = false;

static void InitLogPath() {
    InitializeCriticalSection(&g_logCs);
    g_logCsReady = true;
    char dir[260] = {};
    DWORD n = GetEnvironmentVariableA("LOCALAPPDATA", dir, 220);
    if (n == 0 || n >= 220) return;
    char fullDir[260];
    _snprintf(fullDir, sizeof(fullDir), "%s\\pico-face-adapter", dir);
    CreateDirectoryA(fullDir, nullptr);
    _snprintf(g_logPath, sizeof(g_logPath), "%s\\redirect.log", fullDir);
}

static void LogMsg(const char* fmt, ...) {
    if (!g_logCsReady || g_logPath[0] == '\0') return;
    char line[512];
    SYSTEMTIME st;
    GetLocalTime(&st);
    int off = _snprintf(line, sizeof(line) - 4, "[%02u:%02u:%02u.%03u][pid=%lu] ",
                        st.wHour, st.wMinute, st.wSecond, st.wMilliseconds, GetCurrentProcessId());
    if (off < 0) off = 0;
    va_list ap;
    va_start(ap, fmt);
    int n = _vsnprintf(line + off, sizeof(line) - off - 3, fmt, ap);
    va_end(ap);
    if (n < 0) n = (int)(sizeof(line) - off - 3);
    size_t total = (size_t)(off + n);
    if (total > sizeof(line) - 2) total = sizeof(line) - 2;
    line[total++] = '\r';
    line[total++] = '\n';

    EnterCriticalSection(&g_logCs);
    CreateFileA_t cf = g_origCreateFileA ? g_origCreateFileA : &CreateFileA;
    HANDLE h = cf(g_logPath, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE,
                  nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (h != INVALID_HANDLE_VALUE) {
        DWORD written = 0;
        WriteFile(h, line, (DWORD)total, &written, nullptr);
        CloseHandle(h);
    }
    LeaveCriticalSection(&g_logCs);
}

static HANDLE WINAPI Hook_CreateFileA(
    LPCSTR lpFileName, DWORD dwDesiredAccess, DWORD dwShareMode,
    LPVOID lpSec, DWORD dwCreationDisp, DWORD dwFlags, HANDLE hTpl)
{
    CreateFileA_t orig = g_origCreateFileA ? g_origCreateFileA : &CreateFileA;
    if (lpFileName && _stricmp(lpFileName, kOrigPipeA) == 0) {
        HANDLE h = orig(kProxyPipeA, dwDesiredAccess, dwShareMode, lpSec, dwCreationDisp, dwFlags, hTpl);
        if (h != INVALID_HANDLE_VALUE) {
            LogMsg("CreateFileA REDIRECTED %s -> %s (h=%p flags=0x%08lx)", lpFileName, kProxyPipeA, h, dwFlags);
            return h;
        }
        DWORD err = GetLastError();
        LogMsg("CreateFileA proxy unavailable (err=%lu), fallback to %s", err, lpFileName);
    }
    return orig(lpFileName, dwDesiredAccess, dwShareMode, lpSec, dwCreationDisp, dwFlags, hTpl);
}

static HANDLE WINAPI Hook_CreateFileW(
    LPCWSTR lpFileName, DWORD dwDesiredAccess, DWORD dwShareMode,
    LPVOID lpSec, DWORD dwCreationDisp, DWORD dwFlags, HANDLE hTpl)
{
    CreateFileW_t orig = g_origCreateFileW ? g_origCreateFileW : &CreateFileW;
    if (lpFileName && _wcsicmp(lpFileName, kOrigPipeW) == 0) {
        HANDLE h = orig(kProxyPipeW, dwDesiredAccess, dwShareMode, lpSec, dwCreationDisp, dwFlags, hTpl);
        if (h != INVALID_HANDLE_VALUE) {
            LogMsg("CreateFileW REDIRECTED -> proxy (h=%p flags=0x%08lx)", h, dwFlags);
            return h;
        }
        DWORD err = GetLastError();
        LogMsg("CreateFileW proxy unavailable (err=%lu), fallback", err);
    }
    return orig(lpFileName, dwDesiredAccess, dwShareMode, lpSec, dwCreationDisp, dwFlags, hTpl);
}

struct PEImportDesc {
    uint32_t OriginalFirstThunk;
    uint32_t TimeDateStamp;
    uint32_t ForwarderChain;
    uint32_t Name;
    uint32_t FirstThunk;
};

static bool PatchModuleIAT(HMODULE hMod, const char* modLabel) {
    if (!hMod) return false;
    BYTE* base = (BYTE*)hMod;
    if (*(uint16_t*)base != 0x5A4D) return false;
    uint32_t lfanew = *(uint32_t*)(base + 0x3C);
    BYTE* nt = base + lfanew;
    if (*(uint32_t*)nt != 0x00004550) return false;
    uint32_t impRva  = *(uint32_t*)(nt + 0x90);
    uint32_t impSize = *(uint32_t*)(nt + 0x94);
    if (!impRva || !impSize) return false;

    bool patched = false;
    PEImportDesc* imp = (PEImportDesc*)(base + impRva);
    for (; imp->Name != 0; ++imp) {
        const char* dllName = (const char*)(base + imp->Name);
        if (_stricmp(dllName, "KERNEL32.dll") != 0 &&
            _stricmp(dllName, "api-ms-win-core-file-l1-1-0.dll") != 0) {
            continue;
        }
        uint64_t* origThunk = (uint64_t*)(base + (imp->OriginalFirstThunk ? imp->OriginalFirstThunk : imp->FirstThunk));
        uint64_t* iatThunk  = (uint64_t*)(base + imp->FirstThunk);
        for (; *origThunk != 0; ++origThunk, ++iatThunk) {
            if (*origThunk & (1ULL << 63)) continue;
            const char* fnName = (const char*)(base + (uint32_t)(*origThunk) + 2);
            void* repl = nullptr;
            if (strcmp(fnName, "CreateFileA") == 0) {
                if (!g_origCreateFileA) g_origCreateFileA = (CreateFileA_t)(*iatThunk);
                repl = (void*)&Hook_CreateFileA;
            } else if (strcmp(fnName, "CreateFileW") == 0) {
                if (!g_origCreateFileW) g_origCreateFileW = (CreateFileW_t)(*iatThunk);
                repl = (void*)&Hook_CreateFileW;
            }
            if (repl && (void*)(*iatThunk) != repl) {
                DWORD oldProt = 0;
                if (VirtualProtect(iatThunk, sizeof(uint64_t), PAGE_READWRITE, &oldProt)) {
                    *iatThunk = (uint64_t)repl;
                    VirtualProtect(iatThunk, sizeof(uint64_t), oldProt, &oldProt);
                    LogMsg("Patched IAT %s!%s in %s", dllName, fnName, modLabel);
                    patched = true;
                } else {
                    LogMsg("VirtualProtect failed err=%lu", GetLastError());
                }
            }
        }
    }
    return patched;
}

struct UNICODE_STRING_T {
    USHORT Length;
    USHORT MaximumLength;
    LPWSTR Buffer;
};
struct LDR_DLL_LOADED_NOTIFICATION_DATA_T {
    ULONG Flags;
    const UNICODE_STRING_T* FullDllName;
    const UNICODE_STRING_T* BaseDllName;
    void* DllBase;
    ULONG SizeOfImage;
};
typedef void (CALLBACK *PLDR_DLL_NOTIFICATION_FUNCTION_T)(ULONG, const LDR_DLL_LOADED_NOTIFICATION_DATA_T*, void*);
typedef LONG (NTAPI *LdrRegisterDllNotification_t)(ULONG, PLDR_DLL_NOTIFICATION_FUNCTION_T, void*, void**);

static void CALLBACK OnDllNotification(ULONG reason, const LDR_DLL_LOADED_NOTIFICATION_DATA_T* data, void*) {
    if (reason != 1 || !data || !data->BaseDllName || !data->BaseDllName->Buffer) return;
    size_t len = data->BaseDllName->Length / sizeof(wchar_t);
    if (len == 11 && _wcsnicmp(data->BaseDllName->Buffer, L"ps_base.dll", 11) == 0) {
        LogMsg("LdrDllNotification: ps_base.dll loaded at %p", data->DllBase);
        PatchModuleIAT((HMODULE)data->DllBase, "ps_base.dll");
    }
}

static void InstallHooks() {
    HMODULE k32 = GetModuleHandleA("KERNEL32.dll");
    if (k32) {
        g_origCreateFileA = (CreateFileA_t)GetProcAddress(k32, "CreateFileA");
        g_origCreateFileW = (CreateFileW_t)GetProcAddress(k32, "CreateFileW");
    }
    HMODULE psBase = GetModuleHandleA("ps_base.dll");
    if (psBase) {
        LogMsg("ps_base.dll already loaded at %p", psBase);
        PatchModuleIAT(psBase, "ps_base.dll");
    }
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    if (ntdll) {
        LdrRegisterDllNotification_t regFn = (LdrRegisterDllNotification_t)GetProcAddress(ntdll, "LdrRegisterDllNotification");
        if (regFn) {
            LONG st = regFn(0, &OnDllNotification, nullptr, &g_dllNotifCookie);
            LogMsg("LdrRegisterDllNotification status=0x%08lx cookie=%p", st, g_dllNotifCookie);
        }
    }
}

class DummyProvider {
public:
    virtual int Init(void*) {
        LogMsg("DummyProvider::Init called -> returning VRInitError_Init_HmdNotFound(108) so SteamVR loads pico next");
        HMODULE psBase = GetModuleHandleA("ps_base.dll");
        if (psBase) PatchModuleIAT(psBase, "ps_base.dll (Init)");
        return 108;
    }
    virtual void Cleanup() {
        LogMsg("DummyProvider::Cleanup called");
    }
    virtual const char* const* GetInterfaceVersions() {
        static const char* const kVersions[] = { "IServerTrackedDeviceProvider_004", nullptr };
        return kVersions;
    }
    virtual void RunFrame() {}
    virtual bool ShouldBlockStandbyMode() { return false; }
    virtual void EnterStandby() {}
    virtual void LeaveStandby() {}
};

static DummyProvider g_provider;

extern "C" __declspec(dllexport) void* HmdDriverFactory(const char* pInterfaceName, int* pReturnCode) {
    LogMsg("HmdDriverFactory(%s)", pInterfaceName ? pInterfaceName : "<null>");
    if (pInterfaceName && strcmp(pInterfaceName, "IServerTrackedDeviceProvider_004") == 0) {
        if (pReturnCode) *pReturnCode = 0;
        return &g_provider;
    }
    if (pReturnCode) *pReturnCode = 105;
    return nullptr;
}

extern "C" BOOL WINAPI DllMain(HINSTANCE hInst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        DisableThreadLibraryCalls((HMODULE)hInst);
        HMODULE pinned = nullptr;
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            (LPCWSTR)&DllMain, &pinned);
        InitLogPath();
        LogMsg("driver_pico_pipe_redirect.dll attached (base=%p)", hInst);
        InstallHooks();
    }
    return TRUE;
}
