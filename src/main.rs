fn main() {
    let listener = match std::net::TcpListener::bind("127.0.0.1:4173") {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("No se pudo iniciar el servidor local en 127.0.0.1:4173: {error}");
            std::process::exit(1);
        }
    };
    println!("Win WSL Manager — demo del instalador: http://127.0.0.1:4173/");
    println!("Simulación local: no modifica archivos ni ejecuta comandos.");
    if let Err(error) = win_wsl_manager_demo::serve(listener) {
        eprintln!("Error del servidor local: {error}");
        std::process::exit(1);
    }
}
