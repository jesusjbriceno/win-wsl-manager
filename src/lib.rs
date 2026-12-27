use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLES_CSS: &str = include_str!("../web/styles.css");
const APP_JS: &str = include_str!("../web/app.js");
const APP_ICON_SVG: &[u8] = include_bytes!("../web/assets/app-icon.svg");
const AVATAR_BYTE_PNG: &[u8] = include_bytes!("../web/assets/avatar-byte.png");
const AVATAR_KERNEL_PNG: &[u8] = include_bytes!("../web/assets/avatar-kernel.png");
const AVATAR_TUXY_PNG: &[u8] = include_bytes!("../web/assets/avatar-tuxy.png");
const AVATAR_ORLA_PNG: &[u8] = include_bytes!("../web/assets/avatar-orla.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "es" => Some(Lang::Es),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistroId {
    Ubuntu,
    Debian,
    Fedora,
}

impl DistroId {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "ubuntu" => Some(DistroId::Ubuntu),
            "debian" => Some(DistroId::Debian),
            "fedora" => Some(DistroId::Fedora),
            _ => None,
        }
    }

    fn info(self) -> DistroInfo {
        match self {
            DistroId::Ubuntu => DistroInfo {
                id: "ubuntu",
                label: "Ubuntu 24.04 LTS",
                wsl: "Ubuntu-24.04",
            },
            DistroId::Debian => DistroInfo {
                id: "debian",
                label: "Debian 12 Bookworm",
                wsl: "Debian",
            },
            DistroId::Fedora => DistroInfo {
                id: "fedora",
                label: "Fedora 41",
                wsl: "FedoraLinux-41",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DistroInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub wsl: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub stack: bool,
    pub terminal: bool,
    pub dotfiles: bool,
    pub containers: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            stack: true,
            terminal: true,
            dotfiles: true,
            containers: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanRequest {
    pub lang: Lang,
    pub distro: DistroId,
    pub prefs: Prefs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanItem {
    pub id: &'static str,
    pub title: String,
    pub sub: &'static str,
    pub tag: String,
    pub mins: u8,
    pub cmd: String,
    pub done: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub lang: Lang,
    pub distro: DistroInfo,
    pub total_mins: u16,
    pub items: Vec<PlanItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy)]
struct ItemCopy {
    id: &'static str,
    title: &'static str,
    sub: &'static str,
    tag: &'static str,
    mins: u8,
    cmd: &'static str,
    done: &'static str,
}

const ES_ITEMS: [ItemCopy; 8] = [
    ItemCopy {
        id: "wsl",
        title: "WSL2 + {distro}",
        sub: "Componente base · permisos de administrador (simulados)",
        tag: "WSL2",
        mins: 2,
        cmd: "» wsl --install -d {wsl}",
        done: "✓ WSL2 y {distro} listos (simulado)",
    },
    ItemCopy {
        id: "fonts",
        title: "Fuentes, temas e iconos",
        sub: "Cascadia Code · Nerd Font · iconos del sistema",
        tag: "Winget",
        mins: 1,
        cmd: "» winget install CascadiaCode.Font",
        done: "✓ Fuentes, temas e iconos aplicados",
    },
    ItemCopy {
        id: "terminal",
        title: "Terminal Ghostty + Gentle Shell",
        sub: "Perfil, atajos y tema sincronizados",
        tag: "Winget",
        mins: 1,
        cmd: "» winget install Ghostty.Terminal",
        done: "✓ Ghostty + Gentle Shell configurados",
    },
    ItemCopy {
        id: "cli",
        title: "Gestores de paquetes y herramientas CLI",
        sub: "git · curl · jq · fzf · ripgrep · NVM",
        tag: "APT",
        mins: 1,
        cmd: "» apt install git curl jq fzf ripgrep",
        done: "✓ Herramientas CLI y gestores listos",
    },
    ItemCopy {
        id: "stack",
        title: "Neovim, LSP y Treesitter",
        sub: "lua_ls · pyright · ts_ls · formateadores",
        tag: "Mason",
        mins: 2,
        cmd: "» mason ensure lua_ls pyright ts_ls",
        done: "✓ Neovim, LSP y Treesitter listos",
    },
    ItemCopy {
        id: "dotfiles",
        title: "Dotfiles del perfil DevTop",
        sub: "Bash, alias, PATH y funciones del shell",
        tag: "chezmoi",
        mins: 1,
        cmd: "» chezmoi apply ~/.dotfiles/devtop",
        done: "✓ Dotfiles del perfil aplicados",
    },
    ItemCopy {
        id: "containers",
        title: "Contenedores y bases de datos",
        sub: "Docker Engine · PostgreSQL 16",
        tag: "APT",
        mins: 2,
        cmd: "» apt install docker.io postgresql",
        done: "✓ Docker y PostgreSQL listos",
    },
    ItemCopy {
        id: "report",
        title: "Validación e informe del entorno",
        sub: "Comprobaciones posteriores y lanzadores",
        tag: "{verify}",
        mins: 1,
        cmd: "» wwm report --verify",
        done: "✓ Informe del entorno generado",
    },
];

const EN_ITEMS: [ItemCopy; 8] = [
    ItemCopy {
        id: "wsl",
        title: "WSL2 + {distro}",
        sub: "Base component · admin permissions (simulated)",
        tag: "WSL2",
        mins: 2,
        cmd: "» wsl --install -d {wsl}",
        done: "✓ WSL2 and {distro} ready (simulated)",
    },
    ItemCopy {
        id: "fonts",
        title: "Fonts, themes and icons",
        sub: "Cascadia Code · Nerd Font · system icons",
        tag: "Winget",
        mins: 1,
        cmd: "» winget install CascadiaCode.Font",
        done: "✓ Fonts, themes and icons applied",
    },
    ItemCopy {
        id: "terminal",
        title: "Ghostty + Gentle Shell terminal",
        sub: "Profile, shortcuts and theme synced",
        tag: "Winget",
        mins: 1,
        cmd: "» winget install Ghostty.Terminal",
        done: "✓ Ghostty + Gentle Shell configured",
    },
    ItemCopy {
        id: "cli",
        title: "Package managers and CLI tools",
        sub: "git · curl · jq · fzf · ripgrep · NVM",
        tag: "APT",
        mins: 1,
        cmd: "» apt install git curl jq fzf ripgrep",
        done: "✓ CLI tools and package managers ready",
    },
    ItemCopy {
        id: "stack",
        title: "Neovim, LSP and Treesitter",
        sub: "lua_ls · pyright · ts_ls · formatters",
        tag: "Mason",
        mins: 2,
        cmd: "» mason ensure lua_ls pyright ts_ls",
        done: "✓ Neovim, LSP and Treesitter ready",
    },
    ItemCopy {
        id: "dotfiles",
        title: "DevTop profile dotfiles",
        sub: "Bash, aliases, PATH and shell functions",
        tag: "chezmoi",
        mins: 1,
        cmd: "» chezmoi apply ~/.dotfiles/devtop",
        done: "✓ Profile dotfiles applied",
    },
    ItemCopy {
        id: "containers",
        title: "Containers and databases",
        sub: "Docker Engine · PostgreSQL 16",
        tag: "APT",
        mins: 2,
        cmd: "» apt install docker.io postgresql",
        done: "✓ Docker and PostgreSQL ready",
    },
    ItemCopy {
        id: "report",
        title: "Environment validation and report",
        sub: "Post-checks and shortcuts",
        tag: "{verify}",
        mins: 1,
        cmd: "» wwm report --verify",
        done: "✓ Environment report generated",
    },
];

pub fn build_plan(request: PlanRequest) -> Plan {
    let distro = request.distro.info();
    let items_copy = match request.lang {
        Lang::Es => &ES_ITEMS,
        Lang::En => &EN_ITEMS,
    };
    let verify_tag = match request.lang {
        Lang::Es => "Verificación",
        Lang::En => "Verification",
    };
    let mut items = Vec::new();
    let mut total_mins = 0u16;

    for copy in items_copy {
        let enabled = match copy.id {
            "wsl" | "fonts" | "cli" | "report" => true,
            "terminal" => request.prefs.terminal,
            "stack" => request.prefs.stack,
            "dotfiles" => request.prefs.dotfiles,
            "containers" => request.prefs.containers,
            _ => false,
        };
        if !enabled {
            continue;
        }
        let title = copy.title.replace("{distro}", distro.label);
        let tag = copy.tag.replace("{verify}", verify_tag);
        let cmd = copy
            .cmd
            .replace("{wsl}", distro.wsl)
            .replace("{distro}", distro.label);
        let done = copy
            .done
            .replace("{wsl}", distro.wsl)
            .replace("{distro}", distro.label);
        total_mins += u16::from(copy.mins);
        items.push(PlanItem {
            id: copy.id,
            title,
            sub: copy.sub,
            tag,
            mins: copy.mins,
            cmd,
            done,
        });
    }

    Plan {
        lang: request.lang,
        distro,
        total_mins,
        items,
    }
}

pub fn parse_plan_query(query: &str) -> Result<PlanRequest, &'static str> {
    let mut request = PlanRequest {
        lang: Lang::Es,
        distro: DistroId::Ubuntu,
        prefs: Prefs::default(),
    };
    if query.is_empty() {
        return Ok(request);
    }

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(raw_value)?;
        match key {
            "distro" => {
                request.distro = DistroId::parse(&value).ok_or("unknown_distro")?;
            }
            "lang" => {
                request.lang = Lang::parse(&value).ok_or("unknown_lang")?;
            }
            "prefs" => {
                let mut prefs = Prefs {
                    stack: false,
                    terminal: false,
                    dotfiles: false,
                    containers: false,
                };
                if !value.is_empty() {
                    for pref in value.split(',') {
                        match pref {
                            "stack" => prefs.stack = true,
                            "terminal" => prefs.terminal = true,
                            "dotfiles" => prefs.dotfiles = true,
                            "containers" => prefs.containers = true,
                            "" => {}
                            _ => return Err("unknown_pref"),
                        }
                    }
                }
                request.prefs = prefs;
            }
            _ => {}
        }
    }

    Ok(request)
}

fn percent_decode(value: &str) -> Result<String, &'static str> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                if index + 2 >= bytes.len() {
                    return Err("bad_query");
                }
                let high = hex_value(bytes[index + 1]).ok_or("bad_query")?;
                let low = hex_value(bytes[index + 2]).ok_or("bad_query")?;
                decoded.push(high * 16 + low);
                index += 3;
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).map_err(|_| "bad_query")
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn plan_json(request: PlanRequest) -> String {
    let plan = build_plan(request);
    let mut out = String::new();
    out.push_str("{\"lang\":");
    push_json_string(&mut out, plan.lang.code());
    out.push_str(",\"distro\":{\"id\":");
    push_json_string(&mut out, plan.distro.id);
    out.push_str(",\"label\":");
    push_json_string(&mut out, plan.distro.label);
    out.push_str(",\"wsl\":");
    push_json_string(&mut out, plan.distro.wsl);
    out.push_str("},\"total_mins\":");
    out.push_str(&plan.total_mins.to_string());
    out.push_str(",\"items\":[");
    for (index, item) in plan.items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        push_json_string(&mut out, item.id);
        out.push_str(",\"title\":");
        push_json_string(&mut out, &item.title);
        out.push_str(",\"sub\":");
        push_json_string(&mut out, item.sub);
        out.push_str(",\"tag\":");
        push_json_string(&mut out, &item.tag);
        out.push_str(",\"mins\":");
        out.push_str(&item.mins.to_string());
        out.push_str(",\"cmd\":");
        push_json_string(&mut out, &item.cmd);
        out.push_str(",\"done\":");
        push_json_string(&mut out, &item.done);
        out.push('}');
    }
    out.push_str("]}");
    out
}

fn response(status: u16, content_type: &'static str, body: &[u8]) -> HttpResponse {
    HttpResponse {
        status,
        content_type,
        body: body.to_vec(),
    }
}

fn text_response(status: u16, content_type: &'static str, body: &str) -> HttpResponse {
    response(status, content_type, body.as_bytes())
}

pub fn response_for(method: &str, target: &str) -> HttpResponse {
    if method != "GET" {
        return text_response(405, "text/plain; charset=utf-8", "Method not allowed");
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    match path {
        "/" => text_response(200, "text/html; charset=utf-8", INDEX_HTML),
        "/styles.css" => text_response(200, "text/css; charset=utf-8", STYLES_CSS),
        "/app.js" => text_response(200, "text/javascript; charset=utf-8", APP_JS),
        "/assets/app-icon.svg" => response(200, "image/svg+xml", APP_ICON_SVG),
        "/assets/avatar-byte.png" => response(200, "image/png", AVATAR_BYTE_PNG),
        "/assets/avatar-kernel.png" => response(200, "image/png", AVATAR_KERNEL_PNG),
        "/assets/avatar-tuxy.png" => response(200, "image/png", AVATAR_TUXY_PNG),
        "/assets/avatar-orla.png" => response(200, "image/png", AVATAR_ORLA_PNG),
        "/api/plan" => match parse_plan_query(query) {
            Ok(request) => {
                text_response(200, "application/json; charset=utf-8", &plan_json(request))
            }
            Err(code) => text_response(
                400,
                "application/json; charset=utf-8",
                &format!("{{\"error\":\"{code}\"}}"),
            ),
        },
        _ => text_response(404, "text/plain; charset=utf-8", "Not found"),
    }
}

pub fn serve(listener: TcpListener) -> io::Result<()> {
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                std::thread::spawn(move || handle_connection(stream));
            }
            Err(_) => continue,
        }
    }
    Ok(())
}

fn handle_connection(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.windows(4).any(|window| window == b"\r\n\r\n") || buffer.len() >= 8192 {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    if buffer.is_empty() {
        return;
    }
    let line_end = buffer
        .windows(2)
        .position(|window| window == b"\r\n")
        .or_else(|| buffer.iter().position(|&byte| byte == b'\n'))
        .unwrap_or(buffer.len());
    let line = String::from_utf8_lossy(&buffer[..line_end]);
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let reply = if method.is_empty() || target.is_empty() {
        text_response(400, "text/plain; charset=utf-8", "Bad request")
    } else {
        response_for(method, target)
    };
    let _ = write_response(&mut stream, &reply);
}

fn write_response(stream: &mut TcpStream, reply: &HttpResponse) -> io::Result<()> {
    let reason = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; img-src 'self'; style-src 'self'; script-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        reply.status,
        reason,
        reply.content_type,
        reply.body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&reply.body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs_with_all_off() -> Prefs {
        Prefs {
            stack: false,
            terminal: false,
            dotfiles: false,
            containers: false,
        }
    }

    fn default_request() -> PlanRequest {
        PlanRequest {
            lang: Lang::Es,
            distro: DistroId::Ubuntu,
            prefs: Prefs::default(),
        }
    }

    fn ids(plan: &Plan) -> Vec<&'static str> {
        plan.items.iter().map(|item| item.id).collect()
    }

    #[test]
    fn default_plan_matches_artboard_order_and_total() {
        let plan = build_plan(default_request());

        assert_eq!(
            ids(&plan),
            vec!["wsl", "fonts", "terminal", "cli", "stack", "dotfiles", "report"]
        );
        assert_eq!(
            plan.items.iter().map(|item| item.mins).collect::<Vec<_>>(),
            vec![2, 1, 1, 1, 2, 1, 1]
        );
        assert_eq!(plan.total_mins, 9);
        assert_eq!(plan.distro.label, "Ubuntu 24.04 LTS");
        assert_eq!(plan.distro.wsl, "Ubuntu-24.04");
        assert_eq!(plan.items[0].title, "WSL2 + Ubuntu 24.04 LTS");
        assert_eq!(
            plan.items[0].sub,
            "Componente base · permisos de administrador (simulados)"
        );
        assert_eq!(plan.items[0].tag, "WSL2");
        assert_eq!(plan.items[0].cmd, "» wsl --install -d Ubuntu-24.04");
        assert_eq!(
            plan.items[0].done,
            "✓ WSL2 y Ubuntu 24.04 LTS listos (simulado)"
        );
        assert_eq!(plan.items[3].tag, "APT");
        assert_eq!(plan.items[4].title, "Neovim, LSP y Treesitter");
        assert_eq!(plan.items[6].tag, "Verificación");
        assert_eq!(plan.items[6].title, "Validación e informe del entorno");
        assert_eq!(plan.items[6].cmd, "» wwm report --verify");
    }

    #[test]
    fn containers_pref_adds_item_and_minutes() {
        let request = PlanRequest {
            prefs: Prefs {
                containers: true,
                ..Prefs::default()
            },
            ..default_request()
        };
        let plan = build_plan(request);

        assert_eq!(
            ids(&plan),
            vec![
                "wsl", "fonts", "terminal", "cli", "stack", "dotfiles", "containers", "report"
            ]
        );
        assert_eq!(plan.total_mins, 11);
        let containers = plan
            .items
            .iter()
            .find(|item| item.id == "containers")
            .expect("containers item present");
        assert_eq!(containers.title, "Contenedores y bases de datos");
        assert_eq!(containers.tag, "APT");
        assert_eq!(containers.mins, 2);
        assert_eq!(containers.cmd, "» apt install docker.io postgresql");
        assert_eq!(containers.done, "✓ Docker y PostgreSQL listos");
    }

    #[test]
    fn all_optional_prefs_off_keeps_base_only_in_english() {
        let plan = build_plan(PlanRequest {
            lang: Lang::En,
            distro: DistroId::Fedora,
            prefs: prefs_with_all_off(),
        });

        assert_eq!(ids(&plan), vec!["wsl", "fonts", "cli", "report"]);
        assert_eq!(plan.total_mins, 5);
        assert_eq!(plan.distro.label, "Fedora 41");
        assert_eq!(plan.distro.wsl, "FedoraLinux-41");
        assert_eq!(plan.items[0].title, "WSL2 + Fedora 41");
        assert_eq!(
            plan.items[0].sub,
            "Base component · admin permissions (simulated)"
        );
        assert_eq!(plan.items[0].cmd, "» wsl --install -d FedoraLinux-41");
        assert_eq!(
            plan.items[0].done,
            "✓ WSL2 and Fedora 41 ready (simulated)"
        );
        assert_eq!(
            plan.items[1].sub,
            "Cascadia Code · Nerd Font · system icons"
        );
        assert_eq!(plan.items[2].title, "Package managers and CLI tools");
        assert_eq!(plan.items[3].tag, "Verification");
        assert_eq!(plan.items[3].title, "Environment validation and report");
    }

    #[test]
    fn debian_distro_uses_wsl_name() {
        let plan = build_plan(PlanRequest {
            lang: Lang::Es,
            distro: DistroId::Debian,
            prefs: Prefs::default(),
        });

        assert_eq!(plan.distro.label, "Debian 12 Bookworm");
        assert_eq!(plan.distro.wsl, "Debian");
        assert_eq!(plan.items[0].cmd, "» wsl --install -d Debian");
        assert_eq!(
            plan.items[0].done,
            "✓ WSL2 y Debian 12 Bookworm listos (simulado)"
        );
        assert!(plan
            .items
            .iter()
            .any(|item| item.title == "Terminal Ghostty + Gentle Shell"));
    }

    #[test]
    fn query_parser_defaults_and_overrides() {
        let defaults = parse_plan_query("").expect("empty query parses");
        assert_eq!(defaults, default_request());

        let parsed = parse_plan_query("distro=fedora&prefs=terminal,containers&lang=en")
            .expect("valid query parses");
        assert_eq!(parsed.lang, Lang::En);
        assert_eq!(parsed.distro, DistroId::Fedora);
        assert_eq!(
            parsed.prefs,
            Prefs {
                stack: false,
                terminal: true,
                dotfiles: false,
                containers: true,
            }
        );

        let none = parse_plan_query("prefs=&lang=es&distro=debian").expect("empty prefs");
        assert_eq!(none.prefs, prefs_with_all_off());
        assert_eq!(none.distro, DistroId::Debian);

        let encoded =
            parse_plan_query("prefs=stack%2Ccontainers&lang=en&distro=ubuntu").expect("encoded");
        assert!(encoded.prefs.stack && encoded.prefs.containers);
        assert!(!encoded.prefs.terminal && !encoded.prefs.dotfiles);

        assert_eq!(parse_plan_query("distro=arch"), Err("unknown_distro"));
        assert_eq!(parse_plan_query("prefs=stack,unknown"), Err("unknown_pref"));
        assert_eq!(parse_plan_query("lang=fr"), Err("unknown_lang"));
    }

    #[test]
    fn api_plan_route_returns_json() {
        let response = response_for(
            "GET",
            "/api/plan?distro=debian&prefs=stack,containers&lang=en",
        );
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "application/json; charset=utf-8");
        let body = String::from_utf8(response.body).expect("UTF-8 JSON");
        assert!(body.contains("\"lang\":\"en\""));
        assert!(body.contains(
            "\"distro\":{\"id\":\"debian\",\"label\":\"Debian 12 Bookworm\",\"wsl\":\"Debian\"}"
        ));
        assert!(body.contains("\"total_mins\":9"));
        assert!(body.contains("\"id\":\"wsl\""));
        assert!(body.contains("\"title\":\"WSL2 + Debian 12 Bookworm\""));
        assert!(body.contains("\"id\":\"stack\""));
        assert!(body.contains("\"id\":\"containers\""));
        assert!(!body.contains("\"id\":\"terminal\""));
        assert!(body.ends_with('}'));

        let invalid = response_for("GET", "/api/plan?distro=arch");
        assert_eq!(invalid.status, 400);
        assert_eq!(invalid.content_type, "application/json; charset=utf-8");
        assert_eq!(
            String::from_utf8(invalid.body).expect("UTF-8"),
            "{\"error\":\"unknown_distro\"}"
        );
    }

    #[test]
    fn static_routes_serve_allowlisted_embedded_assets() {
        let index = response_for("GET", "/");
        assert_eq!(index.status, 200);
        assert_eq!(index.content_type, "text/html; charset=utf-8");
        let html = String::from_utf8(index.body).expect("UTF-8 HTML");
        assert!(html.contains("Win WSL Manager"));
        assert!(html.contains("/assets/app-icon.svg"));
        assert!(html.contains("/styles.css"));
        assert!(html.contains("/app.js"));
        assert!(!html.contains("design/installer"));
        assert!(!html.contains("data:image/png"));

        let css = response_for("GET", "/styles.css");
        assert_eq!(css.status, 200);
        assert_eq!(css.content_type, "text/css; charset=utf-8");
        assert!(!css.body.is_empty());

        let js = response_for("GET", "/app.js");
        assert_eq!(js.status, 200);
        assert_eq!(js.content_type, "text/javascript; charset=utf-8");
        let script = String::from_utf8(js.body).expect("UTF-8 JS");
        assert!(script.contains("/assets/avatar-"));
        assert!(!script.contains("design/installer"));

        let icon = response_for("GET", "/assets/app-icon.svg");
        assert_eq!(icon.status, 200);
        assert_eq!(icon.content_type, "image/svg+xml");
        assert!(!icon.body.is_empty());

        for avatar in ["byte", "kernel", "tuxy", "orla"] {
            let route = format!("/assets/avatar-{avatar}.png");
            let png = response_for("GET", &route);
            assert_eq!(png.status, 200, "{route} should be embedded");
            assert_eq!(png.content_type, "image/png");
            assert_eq!(&png.body[..4], b"\x89PNG");
            assert!(png.body.len() > 1000);
        }

        assert_eq!(response_for("GET", "/Cargo.toml").status, 404);
        assert_eq!(response_for("GET", "/assets/../Cargo.toml").status, 404);
        assert_eq!(response_for("GET", "/index.html").status, 404);
        assert_eq!(response_for("POST", "/").status, 405);
        assert_eq!(response_for("HEAD", "/").status, 405);
    }

    #[test]
    fn server_serves_http_over_loopback() {
        use std::net::{TcpListener, TcpStream};
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let addr = listener.local_addr().expect("local addr");
        thread::spawn(move || {
            let _ = serve(listener);
        });

        let mut stream = TcpStream::connect(addr).expect("connect to test server");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set read timeout");
        stream
            .write_all(
                b"GET /api/plan?distro=ubuntu&prefs=stack%2Cterminal%2Cdotfiles&lang=en HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            )
            .expect("write request");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).expect("read response");
        let text = String::from_utf8(raw).expect("UTF-8 response");
        assert!(
            text.starts_with("HTTP/1.1 200 OK\r\n"),
            "status line: {text}"
        );
        assert!(text.contains("Content-Type: application/json; charset=utf-8\r\n"));
        assert!(text.contains("X-Content-Type-Options: nosniff\r\n"));
        assert!(text.contains("\"total_mins\":9"));
        assert!(text.contains("\"id\":\"stack\""));

        let body_start = text.find("\r\n\r\n").expect("headers end") + 4;
        let body = &text[body_start..];
        let content_length_header = text
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("content-length:"))
            .expect("content-length present");
        let expected_len: usize = content_length_header
            .split(':')
            .nth(1)
            .expect("length value")
            .trim()
            .parse()
            .expect("numeric length");
        assert_eq!(body.len(), expected_len);
    }
}
