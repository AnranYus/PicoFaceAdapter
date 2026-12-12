#![cfg(windows)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use tokio::runtime::Handle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu,
    TranslateMessage, CW_USEDEFAULT, IDI_APPLICATION, IDYES, MB_DEFBUTTON2, MB_ICONWARNING,
    MB_SETFOREGROUND, MB_YESNO, MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};

use crate::state::DaemonState;

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;
const CMD_OPEN_UI: usize = 1001;
const CMD_TOGGLE_TRACKING: usize = 1002;
const CMD_EXIT: usize = 1003;

static TRAY_STATE: OnceLock<Arc<DaemonState>> = OnceLock::new();
static TRAY_RT: OnceLock<Handle> = OnceLock::new();
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn spawn_tray_thread(state: Arc<DaemonState>) {
    let _ = TRAY_STATE.set(state.clone());
    let _ = TRAY_RT.set(Handle::current());
    let cancel = state.cancel.clone();

    std::thread::Builder::new()
        .name("pico-tray".to_string())
        .spawn(move || unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let class_name = wide("PicoFaceAdapterTrayWnd");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: LoadIconW(ptr::null_mut(), IDI_APPLICATION),
                hCursor: ptr::null_mut(),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);
            TASKBAR_CREATED_MSG.store(
                RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                Ordering::Release,
            );

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }

            add_tray_icon(hwnd);

            let hwnd_raw = hwnd as usize;
            std::thread::spawn(move || {
                while !cancel.is_cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                PostMessageW(hwnd_raw as HWND, WM_CLOSE, 0, 0);
            });

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let nid = tray_icon_data(hwnd);
            Shell_NotifyIconW(NIM_DELETE, &nid);
        })
        .ok();
}

unsafe fn tray_icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid = tray_icon_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
    let tip = "PICO Face Adapter (Running)";
    for (i, ch) in tip.encode_utf16().enumerate().take(nid.szTip.len() - 1) {
        nid.szTip[i] = ch;
    }
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED_MSG.load(Ordering::Acquire);
    if taskbar_created != 0 && msg == taskbar_created {
        add_tray_icon(hwnd);
        return 0;
    }

    match msg {
        WM_TRAY_CALLBACK => {
            let ev = (lparam as u32) & 0xFFFF;
            if ev == WM_LBUTTONDBLCLK {
                launch_frontend();
            } else if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_OPEN_UI => launch_frontend(),
                CMD_TOGGLE_TRACKING => toggle_tracking(),
                CMD_EXIT => {
                    if let Some(st) = TRAY_STATE.get() {
                        if confirm_exit(hwnd, st) {
                            st.cancel.cancel();
                            DestroyWindow(hwnd);
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn toggle_tracking() {
    let (Some(st), Some(rt)) = (TRAY_STATE.get(), TRAY_RT.get()) else {
        return;
    };
    let st = st.clone();
    let enabled = !st.tracking_enabled.load(Ordering::Acquire);
    rt.spawn(async move { st.set_tracking_enabled(enabled).await });
}

unsafe fn confirm_exit(hwnd: HWND, st: &DaemonState) -> bool {
    if !st.metrics.blocking_read().steamvr_connected {
        return true;
    }
    let text = wide(
        "SteamVR is currently connected to PICO Connect through PICO Face Adapter.\n\
         Exiting now will disconnect SteamVR from the headset.\n\n\
         Exit anyway?",
    );
    let caption = wide("PICO Face Adapter");
    MessageBoxW(
        hwnd,
        text.as_ptr(),
        caption.as_ptr(),
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND,
    ) == IDYES
}

unsafe fn show_context_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let open_label = wide("Open Control Panel");
    let tracking_on = TRAY_STATE
        .get()
        .map(|s| s.tracking_enabled.load(Ordering::Acquire))
        .unwrap_or(true);
    let toggle_label = wide(if tracking_on {
        "Pause Tracking"
    } else {
        "Resume Tracking"
    });
    let exit_label = wide("Exit PICO Face Adapter");

    if frontend_exe().is_some() {
        AppendMenuW(menu, MF_STRING, CMD_OPEN_UI, open_label.as_ptr());
    }
    AppendMenuW(menu, MF_STRING, CMD_TOGGLE_TRACKING, toggle_label.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    AppendMenuW(menu, MF_STRING, CMD_EXIT, exit_label.as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        ptr::null::<c_void>() as *const _,
    );
    DestroyMenu(menu);
}

const FRONTEND_EXE_NAME: &str = "PicoFaceAdapter.UI.exe";

fn frontend_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join(FRONTEND_EXE_NAME);
    path.is_file().then_some(path)
}

fn launch_frontend() {
    if let Some(path) = frontend_exe() {
        let _ = Command::new(path).spawn();
    }
}
