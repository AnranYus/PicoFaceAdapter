#![cfg(windows)]

use std::ffi::{c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::{BOOL, HANDLE, HMODULE, INVALID_HANDLE_VALUE, TRUE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{CreateFileA, CreateFileW};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleA, GetModuleHandleExW,
    GetProcAddress, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN,
};
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};

const DLL_PROCESS_ATTACH: u32 = 1;
const VR_INIT_ERROR_NONE: c_int = 0;
const VR_INIT_ERROR_INTERFACE_NOT_FOUND: c_int = 105;
const VR_INIT_ERROR_HMD_NOT_FOUND: c_int = 108;

const ORIG_PIPE_A: &[u8] = b"\\\\.\\pipe\\pico_connect_pipe\0";
const PROXY_PIPE_A: &[u8] = b"\\\\.\\pipe\\pico_connect_pipe_proxy\0";
const ORIG_PIPE_W: &[u16] = &[
    b'\\' as u16,
    b'\\' as u16,
    b'.' as u16,
    b'\\' as u16,
    b'p' as u16,
    b'i' as u16,
    b'p' as u16,
    b'e' as u16,
    b'\\' as u16,
    b'p' as u16,
    b'i' as u16,
    b'c' as u16,
    b'o' as u16,
    b'_' as u16,
    b'c' as u16,
    b'o' as u16,
    b'n' as u16,
    b'n' as u16,
    b'e' as u16,
    b'c' as u16,
    b't' as u16,
    b'_' as u16,
    b'p' as u16,
    b'i' as u16,
    b'p' as u16,
    b'e' as u16,
    0,
];
const PROXY_PIPE_W: &[u16] = &[
    b'\\' as u16,
    b'\\' as u16,
    b'.' as u16,
    b'\\' as u16,
    b'p' as u16,
    b'i' as u16,
    b'p' as u16,
    b'e' as u16,
    b'\\' as u16,
    b'p' as u16,
    b'i' as u16,
    b'c' as u16,
    b'o' as u16,
    b'_' as u16,
    b'c' as u16,
    b'o' as u16,
    b'n' as u16,
    b'n' as u16,
    b'e' as u16,
    b'c' as u16,
    b't' as u16,
    b'_' as u16,
    b'p' as u16,
    b'i' as u16,
    b'p' as u16,
    b'e' as u16,
    b'_' as u16,
    b'p' as u16,
    b'r' as u16,
    b'o' as u16,
    b'x' as u16,
    b'y' as u16,
    0,
];

type CreateFileAFn = unsafe extern "system" fn(
    *const u8,
    u32,
    u32,
    *const SECURITY_ATTRIBUTES,
    u32,
    u32,
    HANDLE,
) -> HANDLE;

type CreateFileWFn = unsafe extern "system" fn(
    *const u16,
    u32,
    u32,
    *const SECURITY_ATTRIBUTES,
    u32,
    u32,
    HANDLE,
) -> HANDLE;

static ORIG_CREATE_FILE_A: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_CREATE_FILE_W: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static DLL_NOTIF_COOKIE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

unsafe extern "system" fn hook_create_file_a(
    file_name: *const u8,
    desired_access: u32,
    share_mode: u32,
    sec_attrs: *const SECURITY_ATTRIBUTES,
    creation_disp: u32,
    flags: u32,
    template: HANDLE,
) -> HANDLE {
    let orig_ptr = ORIG_CREATE_FILE_A.load(Ordering::Acquire);
    let orig: CreateFileAFn = if orig_ptr.is_null() {
        CreateFileA
    } else {
        std::mem::transmute(orig_ptr)
    };

    if !file_name.is_null() && ascii_eq_ignore_case_cstr(file_name, ORIG_PIPE_A) {
        let h = orig(
            PROXY_PIPE_A.as_ptr(),
            desired_access,
            share_mode,
            sec_attrs,
            creation_disp,
            flags,
            template,
        );
        if h != INVALID_HANDLE_VALUE {
            return h;
        }
    }

    orig(
        file_name,
        desired_access,
        share_mode,
        sec_attrs,
        creation_disp,
        flags,
        template,
    )
}

unsafe extern "system" fn hook_create_file_w(
    file_name: *const u16,
    desired_access: u32,
    share_mode: u32,
    sec_attrs: *const SECURITY_ATTRIBUTES,
    creation_disp: u32,
    flags: u32,
    template: HANDLE,
) -> HANDLE {
    let orig_ptr = ORIG_CREATE_FILE_W.load(Ordering::Acquire);
    let orig: CreateFileWFn = if orig_ptr.is_null() {
        CreateFileW
    } else {
        std::mem::transmute(orig_ptr)
    };

    if !file_name.is_null() && wide_eq_ignore_case_cstr(file_name, ORIG_PIPE_W) {
        let h = orig(
            PROXY_PIPE_W.as_ptr(),
            desired_access,
            share_mode,
            sec_attrs,
            creation_disp,
            flags,
            template,
        );
        if h != INVALID_HANDLE_VALUE {
            return h;
        }
    }

    orig(
        file_name,
        desired_access,
        share_mode,
        sec_attrs,
        creation_disp,
        flags,
        template,
    )
}

#[repr(C)]
struct PeImportDescriptor {
    original_first_thunk: u32,
    time_date_stamp: u32,
    forwarder_chain: u32,
    name: u32,
    first_thunk: u32,
}

unsafe fn patch_module_iat(module: HMODULE) -> bool {
    if module.is_null() {
        return false;
    }
    let base = module as *const u8;
    if *(base as *const u16) != 0x5A4D {
        return false;
    }
    let lfanew = *(base.add(0x3C) as *const u32) as usize;
    let nt = base.add(lfanew);
    if *(nt as *const u32) != 0x0000_4550 {
        return false;
    }
    let imp_rva = *(nt.add(0x90) as *const u32) as usize;
    let imp_size = *(nt.add(0x94) as *const u32) as usize;
    if imp_rva == 0 || imp_size == 0 {
        return false;
    }

    let mut patched = false;
    let mut imp = base.add(imp_rva) as *const PeImportDescriptor;
    while (*imp).name != 0 {
        let dll_name = base.add((*imp).name as usize);
        let is_target_dll = ascii_eq_ignore_case_cstr(dll_name, b"KERNEL32.dll\0")
            || ascii_eq_ignore_case_cstr(dll_name, b"api-ms-win-core-file-l1-1-0.dll\0");
        if is_target_dll {
            let orig_rva = if (*imp).original_first_thunk != 0 {
                (*imp).original_first_thunk
            } else {
                (*imp).first_thunk
            } as usize;
            let mut orig_thunk = base.add(orig_rva) as *const u64;
            let mut iat_thunk = base.add((*imp).first_thunk as usize) as *mut u64;

            while *orig_thunk != 0 {
                if (*orig_thunk & (1u64 << 63)) == 0 {
                    let fn_name = base.add((*orig_thunk as u32 as usize) + 2);
                    let replacement: *const c_void = if cstr_eq(fn_name, b"CreateFileA\0") {
                        let _ = ORIG_CREATE_FILE_A.compare_exchange(
                            ptr::null_mut(),
                            *iat_thunk as *mut c_void,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        );
                        hook_create_file_a as *const c_void
                    } else if cstr_eq(fn_name, b"CreateFileW\0") {
                        let _ = ORIG_CREATE_FILE_W.compare_exchange(
                            ptr::null_mut(),
                            *iat_thunk as *mut c_void,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        );
                        hook_create_file_w as *const c_void
                    } else {
                        ptr::null()
                    };

                    if !replacement.is_null() && (*iat_thunk as *const c_void) != replacement {
                        let mut old_prot: u32 = 0;
                        if VirtualProtect(
                            iat_thunk as *const c_void,
                            std::mem::size_of::<u64>(),
                            PAGE_READWRITE,
                            &mut old_prot,
                        ) != 0
                        {
                            *iat_thunk = replacement as u64;
                            let _ = VirtualProtect(
                                iat_thunk as *const c_void,
                                std::mem::size_of::<u64>(),
                                old_prot,
                                &mut old_prot,
                            );
                            patched = true;
                        }
                    }
                }
                orig_thunk = orig_thunk.add(1);
                iat_thunk = iat_thunk.add(1);
            }
        }
        imp = imp.add(1);
    }
    patched
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct LdrDllLoadedNotificationData {
    flags: u32,
    full_dll_name: *const UnicodeString,
    base_dll_name: *const UnicodeString,
    dll_base: *mut c_void,
    size_of_image: u32,
}

type LdrDllNotifCallback =
    unsafe extern "system" fn(u32, *const LdrDllLoadedNotificationData, *mut c_void);
type LdrRegisterDllNotificationFn =
    unsafe extern "system" fn(u32, LdrDllNotifCallback, *mut c_void, *mut *mut c_void) -> i32;

unsafe extern "system" fn on_dll_notification(
    reason: u32,
    data: *const LdrDllLoadedNotificationData,
    _ctx: *mut c_void,
) {
    if reason != 1 || data.is_null() {
        return;
    }
    let base_name = (*data).base_dll_name;
    if base_name.is_null() || (*base_name).buffer.is_null() {
        return;
    }
    let wchar_len = ((*base_name).length as usize) / 2;
    let slice = std::slice::from_raw_parts((*base_name).buffer, wchar_len);
    if wide_slice_eq_ascii_ci(slice, b"ps_base.dll") {
        patch_module_iat((*data).dll_base as HMODULE);
    }
}

unsafe fn install_hooks() {
    let k32 = GetModuleHandleA(b"KERNEL32.dll\0".as_ptr());
    if !k32.is_null() {
        if let Some(f) = GetProcAddress(k32, b"CreateFileA\0".as_ptr()) {
            ORIG_CREATE_FILE_A.store(f as *mut c_void, Ordering::Release);
        }
        if let Some(f) = GetProcAddress(k32, b"CreateFileW\0".as_ptr()) {
            ORIG_CREATE_FILE_W.store(f as *mut c_void, Ordering::Release);
        }
    }

    let ps_base = GetModuleHandleA(b"ps_base.dll\0".as_ptr());
    if !ps_base.is_null() {
        patch_module_iat(ps_base);
    }

    let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
    if !ntdll.is_null() {
        if let Some(reg_ptr) = GetProcAddress(ntdll, b"LdrRegisterDllNotification\0".as_ptr()) {
            let reg: LdrRegisterDllNotificationFn = std::mem::transmute(reg_ptr);
            let mut cookie: *mut c_void = ptr::null_mut();
            if reg(0, on_dll_notification, ptr::null_mut(), &mut cookie) == 0 {
                DLL_NOTIF_COOKIE.store(cookie, Ordering::Release);
            }
        }
    }
}

unsafe fn is_host_vrserver() -> bool {
    let mut buf = [0u16; 512];
    let len = GetModuleFileNameW(ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) as usize;
    if len == 0 || len >= buf.len() {
        return false;
    }
    let path = &buf[..len];
    let start = path
        .iter()
        .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
        .map(|i| i + 1)
        .unwrap_or(0);
    wide_slice_eq_ascii_ci(&path[start..], b"vrserver.exe")
}

#[repr(C)]
struct ServerTrackedDeviceProviderVTable {
    init: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    cleanup: unsafe extern "C" fn(*mut c_void),
    get_interface_versions: unsafe extern "C" fn(*mut c_void) -> *const *const c_char,
    run_frame: unsafe extern "C" fn(*mut c_void),
    should_block_standby_mode: unsafe extern "C" fn(*mut c_void) -> bool,
    enter_standby: unsafe extern "C" fn(*mut c_void),
    leave_standby: unsafe extern "C" fn(*mut c_void),
}

#[repr(C)]
struct ProviderObject {
    vtable: *const ServerTrackedDeviceProviderVTable,
}

unsafe impl Sync for ProviderObject {}

static IFACE_VER_STR: &[u8] = b"IServerTrackedDeviceProvider_004\0";

#[repr(C)]
struct InterfaceVersions([*const c_char; 2]);
unsafe impl Sync for InterfaceVersions {}

static INTERFACE_VERSIONS: InterfaceVersions =
    InterfaceVersions([IFACE_VER_STR.as_ptr() as *const c_char, ptr::null()]);

unsafe extern "C" fn provider_init(_this: *mut c_void, _driver_ctx: *mut c_void) -> c_int {
    if is_host_vrserver() {
        let ps_base = GetModuleHandleA(b"ps_base.dll\0".as_ptr());
        if !ps_base.is_null() {
            patch_module_iat(ps_base);
        }
    }
    VR_INIT_ERROR_HMD_NOT_FOUND
}

unsafe extern "C" fn provider_cleanup(_this: *mut c_void) {}
unsafe extern "C" fn provider_get_interface_versions(_this: *mut c_void) -> *const *const c_char {
    INTERFACE_VERSIONS.0.as_ptr()
}
unsafe extern "C" fn provider_run_frame(_this: *mut c_void) {}
unsafe extern "C" fn provider_should_block_standby(_this: *mut c_void) -> bool {
    false
}
unsafe extern "C" fn provider_enter_standby(_this: *mut c_void) {}
unsafe extern "C" fn provider_leave_standby(_this: *mut c_void) {}

static PROVIDER_VTABLE: ServerTrackedDeviceProviderVTable = ServerTrackedDeviceProviderVTable {
    init: provider_init,
    cleanup: provider_cleanup,
    get_interface_versions: provider_get_interface_versions,
    run_frame: provider_run_frame,
    should_block_standby_mode: provider_should_block_standby,
    enter_standby: provider_enter_standby,
    leave_standby: provider_leave_standby,
};

static mut PROVIDER_INSTANCE: ProviderObject = ProviderObject {
    vtable: &PROVIDER_VTABLE,
};

#[no_mangle]
pub unsafe extern "C" fn HmdDriverFactory(
    interface_name: *const c_char,
    return_code: *mut c_int,
) -> *mut c_void {
    if !interface_name.is_null() && cstr_eq(interface_name as *const u8, IFACE_VER_STR) {
        if !return_code.is_null() {
            *return_code = VR_INIT_ERROR_NONE;
        }
        return ptr::addr_of_mut!(PROVIDER_INSTANCE) as *mut c_void;
    }
    if !return_code.is_null() {
        *return_code = VR_INIT_ERROR_INTERFACE_NOT_FOUND;
    }
    ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(hinst: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        DisableThreadLibraryCalls(hinst);
        if is_host_vrserver() {
            let mut pinned: HMODULE = ptr::null_mut();
            let _ = GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                DllMain as *const u16,
                &mut pinned,
            );
            install_hooks();
        }
    }
    TRUE
}

unsafe fn cstr_eq(mut a: *const u8, b_nul: &[u8]) -> bool {
    for &bc in b_nul {
        if *a != bc {
            return false;
        }
        a = a.add(1);
    }
    true
}

unsafe fn ascii_eq_ignore_case_cstr(mut a: *const u8, b_nul: &[u8]) -> bool {
    for &bc in b_nul {
        if (*a).to_ascii_lowercase() != bc.to_ascii_lowercase() {
            return false;
        }
        a = a.add(1);
    }
    true
}

unsafe fn wide_eq_ignore_case_cstr(mut a: *const u16, b_nul: &[u16]) -> bool {
    for &bc in b_nul {
        let ca = if *a <= 127 {
            (*a as u8).to_ascii_lowercase() as u16
        } else {
            *a
        };
        let cb = if bc <= 127 {
            (bc as u8).to_ascii_lowercase() as u16
        } else {
            bc
        };
        if ca != cb {
            return false;
        }
        a = a.add(1);
    }
    true
}

fn wide_slice_eq_ascii_ci(slice: &[u16], ascii: &[u8]) -> bool {
    if slice.len() != ascii.len() {
        return false;
    }
    slice
        .iter()
        .zip(ascii.iter())
        .all(|(&w, &b)| w <= 127 && (w as u8).eq_ignore_ascii_case(&b))
}
