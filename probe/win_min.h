#pragma once
#include <stdarg.h>

typedef signed char        int8_t;
typedef short              int16_t;
typedef int                int32_t;
typedef long long          int64_t;
typedef unsigned char      uint8_t;
typedef unsigned short     uint16_t;
typedef unsigned int       uint32_t;
typedef unsigned long long uint64_t;
typedef unsigned long long size_t;

typedef int            BOOL;
typedef unsigned char  BYTE;
typedef unsigned short WORD;
typedef unsigned long  DWORD;
typedef long           LONG;
typedef unsigned long  ULONG;
typedef unsigned short USHORT;
typedef uint64_t       ULONG_PTR;
typedef int64_t        LONG_PTR;
typedef void*          HANDLE;
typedef void*          HMODULE;
typedef void*          HINSTANCE;
typedef void*          LPVOID;
typedef const void*    LPCVOID;
typedef char*          LPSTR;
typedef const char*    LPCSTR;
typedef wchar_t*       LPWSTR;
typedef const wchar_t* LPCWSTR;

#define WINAPI   __stdcall
#define CALLBACK __stdcall
#define NTAPI    __stdcall

#define TRUE  1
#define FALSE 0
#define INVALID_HANDLE_VALUE ((HANDLE)(LONG_PTR)-1)

#define DLL_PROCESS_ATTACH 1
#define DLL_PROCESS_DETACH 0

#define GENERIC_READ    0x80000000UL
#define GENERIC_WRITE   0x40000000UL
#define FILE_APPEND_DATA 0x00000004UL
#define FILE_SHARE_READ  0x00000001UL
#define FILE_SHARE_WRITE 0x00000002UL
#define OPEN_EXISTING   3UL
#define OPEN_ALWAYS     4UL
#define FILE_ATTRIBUTE_NORMAL 0x00000080UL
#define FILE_FLAG_OVERLAPPED  0x40000000UL

#define PIPE_ACCESS_DUPLEX       0x00000003UL
#define PIPE_TYPE_BYTE           0x00000000UL
#define PIPE_READMODE_BYTE       0x00000000UL
#define PIPE_WAIT                0x00000000UL
#define PIPE_UNLIMITED_INSTANCES 255UL

#define ERROR_IO_PENDING     997UL
#define ERROR_PIPE_CONNECTED 535UL
#define WAIT_OBJECT_0        0UL

#define PAGE_READWRITE 0x04UL
#define GET_MODULE_HANDLE_EX_FLAG_PIN          0x00000001UL
#define GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS 0x00000004UL

#define CTRL_C_EVENT     0UL
#define CTRL_BREAK_EVENT 1UL
#define CTRL_CLOSE_EVENT 2UL

struct OVERLAPPED {
    ULONG_PTR Internal;
    ULONG_PTR InternalHigh;
    DWORD     Offset;
    DWORD     OffsetHigh;
    HANDLE    hEvent;
};

struct SYSTEMTIME {
    WORD wYear, wMonth, wDayOfWeek, wDay;
    WORD wHour, wMinute, wSecond, wMilliseconds;
};

struct alignas(8) CRITICAL_SECTION {
    BYTE opaque[64];
};

typedef DWORD (WINAPI *LPTHREAD_START_ROUTINE)(LPVOID);
typedef BOOL  (WINAPI *PHANDLER_ROUTINE)(DWORD);

extern "C" {
    HANDLE  WINAPI CreateFileA(LPCSTR, DWORD, DWORD, LPVOID, DWORD, DWORD, HANDLE);
    HANDLE  WINAPI CreateFileW(LPCWSTR, DWORD, DWORD, LPVOID, DWORD, DWORD, HANDLE);
    HANDLE  WINAPI CreateNamedPipeA(LPCSTR, DWORD, DWORD, DWORD, DWORD, DWORD, DWORD, LPVOID);
    BOOL    WINAPI ConnectNamedPipe(HANDLE, OVERLAPPED*);
    BOOL    WINAPI DisconnectNamedPipe(HANDLE);
    BOOL    WINAPI ReadFile(HANDLE, LPVOID, DWORD, DWORD*, OVERLAPPED*);
    BOOL    WINAPI WriteFile(HANDLE, LPCVOID, DWORD, DWORD*, OVERLAPPED*);
    BOOL    WINAPI GetOverlappedResult(HANDLE, OVERLAPPED*, DWORD*, BOOL);
    BOOL    WINAPI CancelIoEx(HANDLE, OVERLAPPED*);
    BOOL    WINAPI CloseHandle(HANDLE);
    HANDLE  WINAPI CreateEventA(LPVOID, BOOL, BOOL, LPCSTR);
    BOOL    WINAPI ResetEvent(HANDLE);
    DWORD   WINAPI WaitForSingleObject(HANDLE, DWORD);
    HANDLE  WINAPI CreateThread(LPVOID, size_t, LPTHREAD_START_ROUTINE, LPVOID, DWORD, DWORD*);
    DWORD   WINAPI GetLastError(void);
    DWORD   WINAPI GetCurrentProcessId(void);
    void    WINAPI GetLocalTime(SYSTEMTIME*);
    uint64_t WINAPI GetTickCount64(void);
    void    WINAPI Sleep(DWORD);
    BOOL    WINAPI VirtualProtect(LPVOID, size_t, DWORD, DWORD*);
    HMODULE WINAPI GetModuleHandleA(LPCSTR);
    BOOL    WINAPI GetModuleHandleExW(DWORD, LPCWSTR, HMODULE*);
    LPVOID  WINAPI GetProcAddress(HMODULE, LPCSTR);
    BOOL    WINAPI DisableThreadLibraryCalls(HMODULE);
    DWORD   WINAPI GetEnvironmentVariableA(LPCSTR, LPSTR, DWORD);
    BOOL    WINAPI CreateDirectoryA(LPCSTR, LPVOID);
    void    WINAPI InitializeCriticalSection(CRITICAL_SECTION*);
    void    WINAPI EnterCriticalSection(CRITICAL_SECTION*);
    void    WINAPI LeaveCriticalSection(CRITICAL_SECTION*);
    void    WINAPI DeleteCriticalSection(CRITICAL_SECTION*);
    BOOL    WINAPI SetConsoleCtrlHandler(PHANDLER_ROUTINE, BOOL);
    void    WINAPI ExitProcess(DWORD);
    LPSTR   WINAPI GetCommandLineA(void);
}
