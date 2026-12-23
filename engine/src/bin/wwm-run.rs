use std::io::{self, Write};
use std::process::ExitCode;

use win_wsl_manager_engine::host::RealHost;
use win_wsl_manager_engine::run_cli::{default_state, run, HELP};

/// The guest program travels next to this one.
fn guest() -> io::Result<Vec<u8>> {
    std::fs::read(std::env::current_exe()?.with_file_name("wwm-guest"))
}

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> =
        std::env::args_os().skip(1).map(|arg| arg.into_string()).collect();
    let Ok(args) = args else {
        eprint!("{HELP}");
        return ExitCode::from(2);
    };
    let Some(state) = default_state(cfg!(windows), |key| std::env::var(key).ok()) else {
        eprintln!("no-state-directory: the user has no home directory");
        return ExitCode::from(1);
    };
    let mut out = io::stdout();
    let code = run(&args, &RealHost::default(), &state, &guest, &mut out, &mut io::stderr());
    let _ = out.flush();
    ExitCode::from(code.unwrap_or(1))
}
