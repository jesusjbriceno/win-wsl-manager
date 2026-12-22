use std::process::ExitCode;

use win_wsl_manager_engine::detect;

const HELP: &str = "win-wsl-manager-engine 0.1.0 — read-only Windows/WSL/development tool inventory
English / Español

Usage / Uso:
  win-wsl-manager-engine detect   Probe host and print JSON. / Sondea el host e imprime JSON.
  win-wsl-manager-engine --help   Show this help. / Muestra esta ayuda.

Safety / Seguridad:
  Read-only fixed probes only: no installs, writes, elevation, stopping/starting
  distros, or executing discovered tools. / Solo lectura con sondas fijas: sin
  instalaciones, escrituras, elevación, arranque de distros ni ejecución de
  herramientas detectadas.

Limits / Límites:
  Windows interop uses fixed /mnt/c paths; WSL output is decoded as UTF-16LE.
  Per-user installs, personal paths, configs and secrets are not inspected.
  La interoperabilidad usa rutas fijas /mnt/c; la salida de WSL se decodifica
  como UTF-16LE. No se inspeccionan instalaciones por usuario, rutas personales,
  configuraciones ni secretos.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [arg] if arg == "--help" || arg == "-h" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        [arg] if arg == "detect" => {
            println!("{}", detect().to_json());
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}
