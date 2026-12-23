use std::path::Path;
use std::process::ExitCode;

use win_wsl_manager_engine::guest;

const USAGE: &str = "wwm-guest 0.1.0 — apply the managed /etc/wsl.conf block inside this distro
Usage / Uso:
  wwm-guest <distro>   The name must match WSL_DISTRO_NAME. Answers one line:
                       kept | applied <run-id> | review | error <code>
                       El nombre debe coincidir con WSL_DISTRO_NAME. Responde una línea.
";

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> =
        std::env::args_os().skip(1).map(|arg| arg.into_string()).collect();
    let Ok(args) = args else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    match args.as_slice() {
        [distro] => {
            let env = std::env::var("WSL_DISTRO_NAME").ok();
            let answer = guest::run(distro, env.as_deref(), Path::new("/"), Path::new(guest::GUEST_STATE));
            println!("{}", answer.line());
            ExitCode::from(answer.exit_code())
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
