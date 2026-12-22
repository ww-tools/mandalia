//! The mandalia window: a native window with its own name on the taskbar, in
//! place of a tab in a browser. In this version it shows setup. The pages are
//! the ones the setup program serves on the loopback address; the window
//! shows those and nothing else.
#![windows_subsystem = "windows"]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use setup::host::{Host, open_in_browser};
use setup::model::State;
use setup::steps::Tables;
use setup::wizard::{self, Wizard};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

const NAME: &str = "mandalia";

/// Where an address the page asks for may be shown.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// Our own pages: shown in the window.
    Window,
    /// A page on the web, such as a vendor's terms: handed to the browser.
    Browser,
    /// Anything else is not opened at all.
    Nowhere,
}

fn place(url: &str, port: u16) -> Place {
    let home = format!("http://127.0.0.1:{port}");
    let ours = url
        .strip_prefix(&home)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']));
    if ours {
        Place::Window
    } else if url.starts_with("https://") {
        Place::Browser
    } else {
        Place::Nowhere
    }
}

/// How the window was asked to start.
#[derive(Debug, Default, PartialEq, Eq)]
struct Start {
    /// A test root: everything is written inside it.
    root: Option<String>,
    /// Carry on after a restart, keeping what the steps already found.
    resume: bool,
}

fn start_options(mut args: impl Iterator<Item = String>) -> Result<Start, String> {
    let mut start = Start::default();
    while let Some(arg) = args.next() {
        match (arg.as_str(), start.root.is_none()) {
            ("--root", true) => match args.next() {
                Some(dir) => start.root = Some(dir),
                None => return Err("--root needs a folder".to_string()),
            },
            ("--resume", _) => start.resume = true,
            (_, _) => {
                return Err(format!(
                    "The {NAME} window takes no options except --root DIR. Commands are run with the {NAME} program in a terminal."
                ));
            }
        }
    }
    Ok(start)
}

struct Session {
    wizard: Arc<Wizard>,
    port: u16,
    url: String,
    data: PathBuf,
}

/// Starts setup behind the window, exactly as the command line starts it
/// behind a browser.
fn begin(start: Start) -> Result<Session, String> {
    let host = Host::for_root(start.root)?;
    // Until setup has installed something, the web view keeps its files beside
    // the running program, so looking at the first page changes nothing.
    let data = if host.manifest_path().is_file() {
        host.webview_dir()
    } else {
        beside_program()
    };
    let tables = Tables::load()?;
    let mut state = State::load(&host)
        .map_err(|e| format!("saved progress cannot be read: {e}"))?
        .unwrap_or_default();
    if !start.resume {
        state.reset_results();
    }
    let (server, port) = wizard::bind()?;
    let wizard = Wizard::new(host, tables, state)?;
    let url = wizard.fresh_url(port)?;
    let serving = Arc::clone(&wizard);
    std::thread::spawn(move || serving.serve(&server, port));
    Ok(Session {
        wizard,
        port,
        url,
        data,
    })
}

/// A folder for the web view's files beside the running program. Started
/// from the one-file download, that is the folder it removes when it ends.
fn beside_program() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("webview")))
        .unwrap_or_else(|| std::env::temp_dir().join("mandalia-webview"))
}

/// A page for a problem that stops setup from starting at all.
fn problem_page(message: &str) -> String {
    let safe = message
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{NAME}</title>\
         <body style=\"font: 16px system-ui, sans-serif; margin: 3rem; max-width: 40rem\">\
         <h1 style=\"font-size: 1.4rem\">{NAME} could not start</h1><p>{safe}</p>\
         <p>Nothing was changed on this computer.</p></body>"
    )
}

fn main() -> ExitCode {
    let started = start_options(std::env::args().skip(1)).and_then(begin);
    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let built = WindowBuilder::new()
        .with_title(NAME)
        .with_inner_size(LogicalSize::new(1040.0, 800.0))
        .with_min_inner_size(LogicalSize::new(720.0, 560.0))
        .build(&event_loop);
    let Ok(window) = built else {
        return ExitCode::FAILURE;
    };

    let data = match &started {
        Ok(session) => session.data.clone(),
        Err(_) => beside_program(),
    };
    let mut context = WebContext::new(Some(data));
    let builder = match &started {
        Ok(session) => {
            let port = session.port;
            let titles = event_loop.create_proxy();
            WebViewBuilder::new_with_web_context(&mut context)
                .with_url(&session.url)
                .with_navigation_handler(move |url| match place(&url, port) {
                    Place::Window => true,
                    Place::Browser => {
                        let _ = open_in_browser(&url);
                        false
                    }
                    Place::Nowhere => false,
                })
                .with_new_window_req_handler(move |url, _| {
                    if place(&url, port) == Place::Browser {
                        let _ = open_in_browser(&url);
                    }
                    NewWindowResponse::Deny
                })
                .with_document_title_changed_handler(move |title| {
                    let _ = titles.send_event(title);
                })
        }
        Err(message) => {
            WebViewBuilder::new_with_web_context(&mut context).with_html(problem_page(message))
        }
    };

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let webview = builder.build(&window);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => return ExitCode::FAILURE,
        }
    };
    let Ok(webview) = webview else {
        return ExitCode::FAILURE;
    };

    let wizard = started.ok().map(|session| session.wizard);
    let mut closing = false;
    event_loop.run(move |event, _, control_flow| {
        // The web view and its files live as long as the window does.
        let _keep = (&webview, &context);
        if let Event::UserEvent(title) = &event {
            window.set_title(title);
        }
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = &event
        {
            closing = true;
            window.set_visible(false);
        }
        // A step that is running finishes before the program ends.
        let busy = wizard.as_ref().is_some_and(|wizard| wizard.busy());
        *control_flow = if !closing {
            ControlFlow::Wait
        } else if busy {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(200))
        } else {
            ControlFlow::Exit
        };
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_shows_only_its_own_pages() {
        assert_eq!(place("http://127.0.0.1:5000", 5000), Place::Window);
        assert_eq!(place("http://127.0.0.1:5000/?t=abc", 5000), Place::Window);
        assert_eq!(
            place("http://127.0.0.1:5000/api/state", 5000),
            Place::Window
        );
        // Another port, another host, and the tricks that dress one up as ours.
        assert_eq!(place("http://127.0.0.1:50001/", 5000), Place::Nowhere);
        assert_eq!(
            place("http://127.0.0.1:5000@example.com/", 5000),
            Place::Nowhere
        );
        assert_eq!(
            place("http://127.0.0.1:5000.example.com/", 5000),
            Place::Nowhere
        );
        assert_eq!(place("http://localhost:5000/", 5000), Place::Nowhere);
        assert_eq!(place("http://example.com/", 5000), Place::Nowhere);
        assert_eq!(place("file:///C:/Windows/win.ini", 5000), Place::Nowhere);
        assert_eq!(place("javascript:alert(1)", 5000), Place::Nowhere);
    }

    #[test]
    fn a_page_on_the_web_goes_to_the_browser() {
        assert_eq!(place("https://example.com/terms", 5000), Place::Browser);
        assert_eq!(place("https://127.0.0.1:5000/", 5000), Place::Browser);
    }

    #[test]
    fn the_window_takes_a_test_root_and_resume_and_nothing_else() {
        let args = |list: &[&str]| start_options(list.iter().map(|arg| (*arg).to_string()));
        assert_eq!(args(&[]), Ok(Start::default()));
        let both = Start {
            root: Some("x".to_string()),
            resume: true,
        };
        assert_eq!(args(&["--root", "x", "--resume"]), Ok(both));
        assert!(args(&["--root"]).is_err());
        assert!(args(&["--root", "x", "y"]).is_err());
        assert!(args(&["--root", "x", "--root", "y"]).is_err());
        assert!(args(&["doctor"]).is_err());
    }

    #[test]
    fn a_problem_is_shown_as_text() {
        let page = problem_page("<script>x</script> & more");
        assert!(page.contains("&lt;script&gt;x&lt;/script&gt; &amp; more"));
        assert!(!page.contains("<script>"));
    }
}
