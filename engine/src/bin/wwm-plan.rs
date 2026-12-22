use std::process::ExitCode;

use win_wsl_manager_engine::detect;
use win_wsl_manager_engine::plan::Catalog;

const HELP: &str = "wwm-plan 0.1.0 — read-only dry-run profile planner
English / Español

Usage / Uso:
  wwm-plan --profile <name>   Resolve a built-in profile and print a dry-run JSON plan.
                              Resuelve un perfil integrado e imprime un plan JSON dry-run.
  wwm-plan --help             Show this help. / Muestra esta ayuda.

Profiles / Perfiles:
  wsl-base   WSL2 and base Linux tools. / WSL2 y herramientas base de Linux.
  cli        wsl-base plus CLI tools. / wsl-base más herramientas CLI.
  devtop     cli plus representative terminal/editor modules; unsupported modules
             stay explicit. / cli más módulos representativos de terminal/editor;
             los módulos no soportados quedan explícitos.

Safety / Seguridad:
  Read-only dry-run planning over the existing inventory: prints JSON only, writes
  nothing, executes no commands, installs nothing and reads no secrets. Unknown,
  unsupported or unresolved entries stay pending/blocked.
  Solo lectura: planificación dry-run sobre el inventario existente; solo imprime
  JSON, no escribe, no ejecuta comandos, no instala y no lee secretos. Las entradas
  desconocidas, no soportadas o sin resolver quedan pendientes/bloqueadas.
";

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> =
        std::env::args_os().skip(1).map(|arg| arg.into_string()).collect();
    let Ok(args) = args else {
        eprint!("{HELP}");
        return ExitCode::from(2);
    };
    match args.as_slice() {
        [arg] if arg == "--help" || arg == "-h" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        [flag, profile] if flag == "--profile" => {
            let catalog = Catalog::builtin();
            if catalog.resolve_order(profile).is_err() {
                eprint!("{HELP}");
                return ExitCode::from(2);
            }
            let inventory = detect();
            match catalog.plan(profile, &inventory) {
                Ok(plan) => {
                    println!("{}", plan.to_json());
                    ExitCode::SUCCESS
                }
                Err(_) => {
                    eprint!("{HELP}");
                    ExitCode::from(2)
                }
            }
        }
        _ => {
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}
