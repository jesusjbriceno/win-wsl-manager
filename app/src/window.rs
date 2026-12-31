//! The native window: a WebView2 page served from the executable, with no network port. This
//! file is only the Windows glue: the thread that draws the window, its close handling (V5,
//! X9), the keep-awake switch (V4), the end-of-run notification with its tray icon and the
//! taskbar flash (V9b, V9c, X11), the fixed drive list (V2) and the local time (V2). The
//! backup's, the analysis', the install's and the creation preview's state machines and routes
//! live in `backup_ui.rs`, `analysis_ui.rs`, `install_ui.rs` and `create_ui.rs`, tested on any
//! system; they share one busy place, built here (W6, X8).

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::windows::{IconExtWindows, WindowExtWindows};
use tao::window::{Icon, WindowBuilder};
use win_wsl_manager::analysis_ui::App as AnalysisApp;
use win_wsl_manager::backup_ui::{App, Drive, Glue, Request, RunEnd};
use win_wsl_manager::create_ui::{App as CreateApp, Glue as CreateGlue};
use win_wsl_manager::install_ui::{App as InstallApp, Glue as InstallGlue};
use win_wsl_manager::{balloon_text, creation_balloon_text, may_close, Busy, CreationEnding, Notice};
use win_wsl_manager_engine::host::{Host, RealHost};
use wry::http::Response;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

const TITLE: &str = "Win WSL Manager";
/// WebView2 serves the `wwm` scheme from this address, which never leaves the process.
const ORIGIN: &str = "http://wwm.localhost/";
/// The icon's identifier in `windows/app.rc`.
const ICON: u16 = 1;

// The Windows glue, through small declarations like the rest of the program.
#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_bytes_available: *mut u64,
        total_bytes: *mut u64,
        total_free_bytes: *mut u64,
    ) -> i32;
    fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
    fn SetThreadExecutionState(flags: u32) -> u32;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn FlashWindowEx(info: *mut FlashWInfo) -> i32;
    fn GetForegroundWindow() -> *mut std::ffi::c_void;
    fn LoadImageW(
        module: *mut std::ffi::c_void,
        name: *const u16,
        kind: u32,
        width: i32,
        height: i32,
        load: u32,
    ) -> *mut std::ffi::c_void;
}

#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

/// `NOTIFYICONDATAW` up to `dwInfoFlags` (the V2 layout): exactly what `NIM_ADD` with
/// `NIF_ICON | NIF_TIP | NIF_INFO` reads, no fields of later versions.
#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    window: *mut std::ffi::c_void,
    id: u32,
    flags: u32,
    callback_message: u32,
    icon: *mut std::ffi::c_void,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    timeout: u32,
    info_title: [u16; 64],
    info_flags: u32,
}

/// `FLASHWINFO`, for the taskbar button.
#[repr(C)]
struct FlashWInfo {
    cb_size: u32,
    window: *mut std::ffi::c_void,
    flags: u32,
    count: u32,
    timeout: u32,
}

// The layouts are checked at compile time: a silent mismatch here would corrupt the stack of
// whoever calls into Windows (x86_64-pc-windows-gnu).
const _: () = assert!(std::mem::size_of::<NotifyIconDataW>() == 952, "NOTIFYICONDATAW V2 layout");
const _: () = assert!(std::mem::size_of::<FlashWInfo>() == 32, "FLASHWINFO layout");
const _: () = assert!(std::mem::size_of::<SystemTime>() == 16, "SYSTEMTIME layout");

const NIM_ADD: u32 = 0x0;
const NIM_MODIFY: u32 = 0x1;
const NIM_DELETE: u32 = 0x2;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_INFO: u32 = 0x10;
const FLASHW_ALL: u32 = 0x3;
const FLASHW_TIMERNOFG: u32 = 0xC;
const IMAGE_ICON: u32 = 1;
const LR_DEFAULTSIZE: u32 = 0x40;
const LR_SHARED: u32 = 0x8000;

const DRIVE_FIXED: u32 = 3;
const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

/// The local date and time, for the backup folder's name (V2): `2026-02-14-153004`.
fn local_stamp() -> String {
    let mut time = SystemTime { year: 0, month: 0, day_of_week: 0, day: 0, hour: 0, minute: 0, second: 0, milliseconds: 0 };
    // SAFETY: the struct is a valid out-pointer for the call.
    unsafe { GetLocalTime(&mut time) };
    format!(
        "{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    )
}

/// The fixed drives with their free bytes (V2): the only choices the page offers.
fn fixed_drives() -> Vec<Drive> {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for index in 0..26u32 {
        if mask & (1 << index) == 0 {
            continue;
        }
        let letter = (b'A' + index as u8) as char;
        let root = wide(&format!("{letter}:\\"));
        // Only fixed drives: no removable or network media.
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let mut free: u64 = 0;
        let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        if ok != 0 {
            drives.push(Drive { letter: format!("{letter}:"), free });
        }
    }
    drives
}

/// Copies `text` into a fixed wide field, NUL-terminated, cutting the rest.
fn fill(field: &mut [u16], text: &str) {
    for (slot, unit) in field.iter_mut().zip(text.encode_utf16().chain([0])) {
        *slot = unit;
    }
}

/// The embedded icon as a handle for the tray (resource 1 of the executable).
fn icon_handle() -> *mut std::ffi::c_void {
    // SAFETY: GetModuleHandleW(null) is this executable; name 1 is MAKEINTRESOURCE(1), the
    // icon resource compiled in. A shared icon is loaded once and never freed by hand.
    unsafe { LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as *const u16, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED) }
}

/// Adds the tray icon with the balloon, or updates the one already there: two runs may end
/// before the user looks at the window again, and there must never be a second icon (V9b).
fn show_tray_text(window: &Mutex<Option<isize>>, title: &str, body: &str, tray: &Mutex<bool>) {
    // Held during the call: the window may be taking the icon away at this very moment. Both
    // functions lock the icon first and the handle second.
    let mut shown = tray.lock().unwrap_or_else(PoisonError::into_inner);
    // A window that closed meanwhile gets no icon: nobody would take it away.
    let Some(window) = *window.lock().unwrap_or_else(PoisonError::into_inner) else { return };
    let mut data = NotifyIconDataW {
        cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
        window: window as *mut std::ffi::c_void,
        id: 1,
        flags: NIF_ICON | NIF_TIP | NIF_INFO,
        callback_message: 0,
        icon: icon_handle(),
        tip: [0; 128],
        state: 0,
        state_mask: 0,
        info: [0; 256],
        timeout: 0,
        info_title: [0; 64],
        info_flags: 0,
    };
    fill(&mut data.tip, TITLE);
    fill(&mut data.info, body);
    fill(&mut data.info_title, title);
    // SAFETY: `data` is a valid, correctly sized struct for the duration of the call.
    // An icon that cannot be changed is gone (Explorer restarted): it is added again.
    *shown = unsafe {
        (*shown && Shell_NotifyIconW(NIM_MODIFY, &mut data) != 0) || Shell_NotifyIconW(NIM_ADD, &mut data) != 0
    };
}

/// Takes the tray icon away: when the window gets the focus or closes (V9b). A closing window
/// also forgets its handle, so a run that ends later cannot add an icon.
fn remove_tray(window: &Mutex<Option<isize>>, tray: &Mutex<bool>, closing: bool) {
    let mut shown = tray.lock().unwrap_or_else(PoisonError::into_inner);
    let mut handle = window.lock().unwrap_or_else(PoisonError::into_inner);
    let window = if closing { handle.take() } else { *handle };
    if !std::mem::take(&mut *shown) {
        return;
    }
    if let Some(window) = window {
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            window: window as *mut std::ffi::c_void,
            id: 1,
            flags: 0,
            callback_message: 0,
            icon: std::ptr::null_mut(),
            tip: [0; 128],
            state: 0,
            state_mask: 0,
            info: [0; 256],
            timeout: 0,
            info_title: [0; 64],
            info_flags: 0,
        };
        // SAFETY: `data` is a valid struct for the duration of the call.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &mut data) };
    }
}

/// The end-of-run notification path (V9b, X11, L172.1): flash the taskbar while the window
/// is not in front, then show one tray balloon with the text for this ending and language.
/// Never called when the window is already in front.
fn notify_with<E: Send + Sync + 'static>(
    window_handle: Arc<Mutex<Option<isize>>>,
    tray_shown: Arc<Mutex<bool>>,
    text: Arc<dyn Fn(E, &str) -> (&'static str, &'static str) + Send + Sync>,
) -> Arc<dyn Fn(E, &str) + Send + Sync> {
    Arc::new(move |end: E, lang: &str| {
        let Some(window) = *window_handle.lock().unwrap() else { return };
        let handle = window as *mut std::ffi::c_void;
        // SAFETY: `handle` is the live window's; both calls only read it.
        unsafe {
            // In front, the page already shows the result, and no later focus would take the
            // icon away.
            if GetForegroundWindow() == handle {
                return;
            }
            let mut flash = FlashWInfo {
                cb_size: std::mem::size_of::<FlashWInfo>() as u32,
                window: handle,
                flags: FLASHW_ALL | FLASHW_TIMERNOFG,
                count: 0,
                timeout: 0,
            };
            FlashWindowEx(&mut flash);
        }
        let (title, body) = text(end, lang);
        show_tray_text(&window_handle, title, body, &tray_shown);
    })
}

/// The backup's and the install's notification words (V9b, X11).
fn notify_closure(
    window_handle: Arc<Mutex<Option<isize>>>,
    tray_shown: Arc<Mutex<bool>>,
    notice: Notice,
) -> Arc<dyn Fn(RunEnd, &str) + Send + Sync> {
    notify_with(
        window_handle,
        tray_shown,
        Arc::new(move |end: RunEnd, lang: &str| balloon_text(notice, end, lang)),
    )
}

/// The creation's five plain endings, through the same notification path (L172.2).
fn create_notify_closure(
    window_handle: Arc<Mutex<Option<isize>>>,
    tray_shown: Arc<Mutex<bool>>,
) -> Arc<dyn Fn(CreationEnding, &str) + Send + Sync> {
    notify_with(
        window_handle,
        tray_shown,
        Arc::new(|ending: CreationEnding, lang: &str| creation_balloon_text(ending, lang)),
    )
}

/// The glue the backup logic needs from Windows. The window handle travels to the run thread
/// as a plain `isize` behind a mutex — the notification and flash APIs take it from any
/// thread, and the handle is filled once the window exists.
fn glue(window_handle: Arc<Mutex<Option<isize>>>, tray_shown: Arc<Mutex<bool>>) -> Glue {
    Glue {
        drives: Box::new(fixed_drives),
        stamp: Box::new(local_stamp),
        now: Arc::new(std::time::Instant::now),
        path_for: Box::new(|display| PathBuf::from(display)),
        keep_awake: Arc::new(|on| {
            // SAFETY: a single flag argument; the previous state is ignored.
            unsafe {
                SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
            }
        }),
        notify: notify_closure(window_handle, tray_shown, Notice::Backup),
    }
}

pub fn open() -> Result<(), String> {
    // Keep the embedded Linux guest in the release executable despite link-time garbage collection
    // and stripping; the creation part receives it below and the engine sends it over stdin.
    std::hint::black_box(win_wsl_manager::embedded_guest::GUEST);
    let text = |error: &dyn std::fmt::Display| error.to_string();
    let events = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(1000.0, 720.0))
        .with_min_inner_size(LogicalSize::new(420.0, 480.0))
        .with_window_icon(Icon::from_resource(ICON, None).ok())
        .build(&events)
        .map_err(|error| text(&error))?;
    let window_handle = Arc::new(Mutex::new(Some(window.hwnd() as isize)));
    let tray_shown = Arc::new(Mutex::new(false));

    // The folder of the executable may be read-only.
    let data = std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("WinWslManager").join("window"));
    let mut context = WebContext::new(data);
    // One host for every part, and one busy place they share (W6): preparing, running,
    // analysing and previewing are decided under one lock, so two requests at the same
    // moment cannot both start.
    let host: Arc<dyn Host + Send + Sync> = Arc::new(RealHost::default());
    let busy = Busy::shared();
    let app = Arc::new(App::with_busy(
        host.clone(),
        glue(window_handle.clone(), tray_shown.clone()),
        std::env::current_exe().unwrap_or_default(),
        busy.clone(),
    ));
    let analysis_app = Arc::new(AnalysisApp::new(host.clone(), busy.clone()));
    // The install part shares the same busy place (X8) and the same notification mechanism
    // (X11), with its own words.
    let install_app = Arc::new(InstallApp::new(
        host.clone(),
        busy.clone(),
        InstallGlue {
            now: Arc::new(std::time::Instant::now),
            notify: notify_closure(window_handle.clone(), tray_shown.clone(), Notice::Install),
        },
    ));
    // The creation part shares the same host and busy place; it receives the embedded guest
    // bytes and the engine's normal host journal folder, never the WebView data folder.
    // Without that folder creation refuses to start: a temporary one could be emptied, and the
    // application would forget which distro it owns and which run is unfinished.
    let journal = win_wsl_manager_engine::run_cli::default_state(true, |key| std::env::var(key).ok());
    let create_app = Arc::new(CreateApp::new(
        host.clone(),
        busy.clone(),
        CreateGlue { notify: create_notify_closure(window_handle.clone(), tray_shown.clone()) },
        win_wsl_manager::embedded_guest::GUEST.to_vec(),
        journal,
    ));
    let app_for_requests = app.clone();
    let analysis_for_requests = analysis_app.clone();
    let install_for_requests = install_app.clone();
    let create_for_requests = create_app.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_asynchronous_custom_protocol("wwm".into(), move |_, request, responder| {
            let app = app_for_requests.clone();
            let analysis_app = analysis_for_requests.clone();
            let install_app = install_for_requests.clone();
            let create_app = create_for_requests.clone();
            std::thread::spawn(move || {
                let (parts, body) = request.into_parts();
                let header = |name: &str| parts.headers.get(name).and_then(|value| value.to_str().ok());
                let request = Request {
                    method: parts.method.as_str(),
                    path: parts.uri.path(),
                    origin: header("origin"),
                    token: header("x-wwm-token"),
                    body: &body,
                };
                // The analysis, the install and the creation preview answer their own routes;
                // everything else is the backup's and the read-only detection.
                let answer = if parts.uri.path().starts_with("/api/analysis/") {
                    analysis_app.reply(request)
                } else if parts.uri.path().starts_with("/api/install/") {
                    install_app.reply(request)
                } else if parts.uri.path().starts_with("/api/create/") {
                    create_app.reply(request)
                } else {
                    app.reply(request)
                };
                let response = Response::builder()
                    .status(answer.status)
                    .header("Content-Type", answer.content_type)
                    .header("Content-Security-Policy", win_wsl_manager::CONTENT_POLICY)
                    .header("X-Content-Type-Options", "nosniff")
                    .header("Cache-Control", "no-store")
                    .body(Cow::from(answer.body));
                if let Ok(response) = response {
                    responder.respond(response);
                }
            });
        })
        .with_navigation_handler(|url| url.starts_with(ORIGIN) || url.starts_with("wwm://localhost/"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_devtools(cfg!(debug_assertions))
        .with_url("wwm://localhost/")
        .build(&window)
        .map_err(|error| text(&error))?;

    let app_for_close = app.clone();
    let install_for_close = install_app.clone();
    let create_for_close = create_app.clone();
    let handle_for_loop = window_handle.clone();
    let tray_for_loop = tray_shown.clone();
    events.run(move |event, _, flow| {
        // Both live as long as the window.
        let _ = (&view, &context);
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // Signing out or shutting Windows down is not refused, only closing the window.
                // During a run the window refuses to close and the page says to cancel first (V5),
                // while an install's terminal is open it refuses for the same reason (X9), and
                // while a creation runs it refuses too. An analysis never blocks closing: the
                // page's program ends with the window, and whether the Linux side stops at once
                // is not proven; the script the program runs writes nothing itself, but the
                // user's start-up files may.
                if may_close(&app_for_close, &install_for_close, &create_for_close) {
                    remove_tray(&handle_for_loop, &tray_for_loop, true);
                    *flow = ControlFlow::Exit;
                }
            }
            // The tray icon only points back at the window: once it is in front again, the
            // icon goes away (V9b).
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                remove_tray(&handle_for_loop, &tray_for_loop, false);
            }
            // Closing the window, or Windows ending the session, must not leave the icon.
            Event::LoopDestroyed => remove_tray(&handle_for_loop, &tray_for_loop, true),
            _ => {}
        }
    })
}

/// Without WebView2 there is no page to explain what is wrong, so Windows shows the message.
pub fn show_error(detail: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const ICON_ERROR: u32 = 0x10;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let text = wide(&format!(
        "No se pudo abrir la ventana. Comprueba que Microsoft Edge WebView2 está instalado.\n\n\
         The window could not be opened. Check that Microsoft Edge WebView2 is installed.\n\n{detail}"
    ));
    let title = wide(TITLE);
    // SAFETY: both strings are null-terminated and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), ICON_ERROR) };
}
