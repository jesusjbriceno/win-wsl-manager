use std::cell::RefCell;
use std::time::Duration;

use win_wsl_manager::{reply, CONTENT_POLICY};
use win_wsl_manager_engine::host::{Host, Registered};
use win_wsl_manager_engine::{CommandOutput, SystemProbe, POWERSHELL_EXE, WSL_EXE};

/// A Windows with one distro. Any command that could change something fails the test.
#[derive(Default)]
struct Windows {
    commands: RefCell<Vec<String>>,
}

impl SystemProbe for Windows {
    fn os(&self) -> String {
        "windows".into()
    }
    fn env_var(&self, _: &str) -> Option<String> {
        None
    }
    fn file_exists(&self, _: &str) -> Result<bool, String> {
        Ok(true)
    }
    fn read_text_bounded(&self, path: &str, _: usize) -> Result<String, String> {
        panic!("reads {path}")
    }
    fn run_bounded(&self, program: &str, args: &[&str], _: Duration, _: usize) -> Result<CommandOutput, String> {
        let text = match (program, args) {
            (POWERSHELL_EXE, _) => "product_name=Windows 10 Pro\nbuild=26200.1\n",
            (WSL_EXE, ["--version"]) => "WSL version: 3.0.5.0\n",
            (WSL_EXE, ["--list", "--verbose"]) => "  NAME  STATE  VERSION\n* <b>x</b>  Stopped  2\n",
            _ => panic!("runs {program} {args:?}"),
        };
        self.commands.borrow_mut().push(program.to_string());
        Ok(CommandOutput {
            exit_code: Some(0),
            stdout: text.into(),
            stderr: Vec::new(),
            timed_out: false,
            truncated: false,
        })
    }
}

impl Host for Windows {
    fn registered(&self) -> Result<Vec<Registered>, String> {
        Ok(Vec::new())
    }
    fn run_attached(&self, args: &[String]) -> Result<CommandOutput, String> {
        panic!("runs {args:?}")
    }
    fn run_read_only(&self, args: &[String], _: Duration) -> Result<CommandOutput, String> {
        panic!("runs {args:?}")
    }
    fn run_stdin(&self, args: &[String], _: &[u8], _: Duration) -> Result<CommandOutput, String> {
        panic!("runs {args:?}")
    }
}

#[test]
fn the_page_and_its_files_run_nothing() {
    let host = Windows::default();
    for (path, kind) in [
        ("/", "text/html; charset=utf-8"),
        ("/styles.css", "text/css; charset=utf-8"),
        ("/app.js", "text/javascript; charset=utf-8"),
        ("/app-icon.svg", "image/svg+xml"),
    ] {
        let answer = reply(&host, "GET", path);
        assert_eq!((answer.status, answer.content_type), (200, kind), "{path}");
        assert!(!answer.body.is_empty());
    }
    assert!(host.commands.borrow().is_empty());
}

#[test]
fn the_inventory_only_runs_queries() {
    let host = Windows::default();
    let answer = reply(&host, "GET", "/api/inventory");
    assert_eq!((answer.status, answer.content_type), (200, "application/json; charset=utf-8"));
    let json = String::from_utf8(answer.body).unwrap();
    for needle in ["\"build\":\"26200.1\"", "\"version\":{\"status\":\"present\",\"value\":\"3.0.5.0\"}", "\"is_default\":true"] {
        assert!(json.contains(needle), "{needle}\n{json}");
    }
    assert_eq!(host.commands.borrow().len(), 3);
}

#[test]
fn anything_else_is_refused() {
    let host = Windows::default();
    for path in ["/../Cargo.toml", "/api", "/api/inventory/", ""] {
        assert_eq!(reply(&host, "GET", path).status, 404, "{path}");
    }
    for method in ["POST", "PUT", "DELETE", "get"] {
        assert_eq!(reply(&host, method, "/api/inventory").status, 405, "{method}");
    }
    assert!(host.commands.borrow().is_empty());
}

/// The policy forbids inline code, so the page must not depend on any.
#[test]
fn the_page_has_no_inline_code() {
    let page = include_str!("../ui/index.html");
    assert!(!CONTENT_POLICY.contains("unsafe"));
    assert!(!page.contains("style=") && !page.contains("<style") && !page.contains(" on"), "inline code");
    assert_eq!(page.matches("<script").count(), page.matches("<script src=").count());
    let script = include_str!("../ui/app.js");
    assert!(!script.contains("innerHTML"), "names of distros must never become HTML");
}
