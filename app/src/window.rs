//! The native window: a WebView2 page served from the executable, with no network port. This
//! file is only the Windows glue: the thread that draws the window, its close handling (V5),
//! the keep-awake switch (V4), the fixed drive list (V2) and the local time (V2). The backup's
//! state machine and routes live in `backup_ui.rs`, tested on any system.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::windows::IconExtWindows;
use tao::window::{Icon, WindowBuilder};
use win_wsl_manager::backup_ui::{App, Drive, Glue, Request};
use win_wsl_manager_engine::host::RealHost;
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
    fn SetThreadExecutionState(flags: u32) -> u32;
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

/// The glue the backup logic needs from Windows.
fn glue() -> Glue {
    Glue {
        drives: Box::new(fixed_drives),
        stamp: Box::new(local_stamp),
        path_for: Box::new(|display| PathBuf::from(display)),
        keep_awake: Arc::new(|on| {
            // SAFETY: a single flag argument; the previous state is ignored.
            unsafe {
                SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
            }
        }),
    }
}

pub fn open() -> Result<(), String> {
    let text = |error: &dyn std::fmt::Display| error.to_string();
    let events = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(1000.0, 720.0))
        .with_min_inner_size(LogicalSize::new(420.0, 480.0))
        .with_window_icon(Icon::from_resource(ICON, None).ok())
        .build(&events)
        .map_err(|error| text(&error))?;

    // The folder of the executable may be read-only.
    let data = std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("WinWslManager").join("window"));
    let mut context = WebContext::new(data);
    let app = Arc::new(App::new(Arc::new(RealHost::default()), glue()));
    let app_for_requests = app.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_asynchronous_custom_protocol("wwm".into(), move |_, request, responder| {
            let app = app_for_requests.clone();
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
                let answer = app.reply(request);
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
    events.run(move |event, _, flow| {
        // Both live as long as the window.
        let _ = (&view, &context);
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            // Signing out or shutting Windows down is not refused, only closing the window.
            // During a run the window refuses to close and the page says to cancel first (V5).
            if app_for_close.request_close() {
                *flow = ControlFlow::Exit;
            }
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
