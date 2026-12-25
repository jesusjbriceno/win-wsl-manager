#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    if let Err(error) = window::open() {
        window::show_error(&error);
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Win WSL Manager runs on Windows. / Win WSL Manager funciona en Windows.");
    std::process::exit(1);
}
