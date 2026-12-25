//! The native window: a WebView2 page served from the executable, with no network port.

use std::borrow::Cow;
use std::path::PathBuf;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::windows::IconExtWindows;
use tao::window::{Icon, WindowBuilder};
use win_wsl_manager::{reply, CONTENT_POLICY};
use win_wsl_manager_engine::host::RealHost;
use wry::http::Response;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

const TITLE: &str = "Win WSL Manager";
/// WebView2 serves the `wwm` scheme from this address, which never leaves the process.
const ORIGIN: &str = "http://wwm.localhost/";
/// The icon's identifier in `windows/app.rc`.
const ICON: u16 = 1;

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
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_asynchronous_custom_protocol("wwm".into(), |_, request, responder| {
            std::thread::spawn(move || {
                let answer = reply(&RealHost::default(), request.method().as_str(), request.uri().path());
                let response = Response::builder()
                    .status(answer.status)
                    .header("Content-Type", answer.content_type)
                    .header("Content-Security-Policy", CONTENT_POLICY)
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

    events.run(move |event, _, flow| {
        // Both live as long as the window.
        let _ = (&view, &context);
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *flow = ControlFlow::Exit;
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
