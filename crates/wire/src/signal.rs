//! The system's own request to stop the program: SIGTERM and SIGINT on Unix, Ctrl+C and the
//! closing of the console window on Windows. It lives here because the network stack is what
//! can wait for them without `unsafe`.

use crate::error::WireError;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
mod system {
    use crate::io::race;
    use tokio::signal::unix::{Signal, SignalKind, signal};

    pub(super) struct Signals {
        term: Signal,
        int: Signal,
    }

    impl Signals {
        /// Takes the signals over: from here on they no longer end the process by themselves.
        pub(super) fn take() -> std::io::Result<Self> {
            Ok(Self {
                term: signal(SignalKind::terminate())?,
                int: signal(SignalKind::interrupt())?,
            })
        }

        pub(super) async fn next(&mut self) {
            let _ = race(self.term.recv(), self.int.recv()).await;
        }
    }
}

#[cfg(windows)]
mod system {
    use crate::io::race;
    use tokio::signal::windows::{CtrlC, CtrlClose, ctrl_c, ctrl_close};

    pub(super) struct Signals {
        c: CtrlC,
        close: CtrlClose,
    }

    impl Signals {
        pub(super) fn take() -> std::io::Result<Self> {
            Ok(Self {
                c: ctrl_c()?,
                close: ctrl_close()?,
            })
        }

        pub(super) async fn next(&mut self) {
            let _ = race(self.c.recv(), self.close.recv()).await;
        }
    }
}

/// Sets `stop` once the system asks the program to stop. The signals are taken over before this
/// returns, so one that comes right after is not lost. A thread of its own waits for them.
pub fn stop_on_signal(stop: Arc<AtomicBool>) -> Result<(), WireError> {
    let failed = |e: std::io::Error| WireError::Internal(format!("stop signals: {e}"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(failed)?;
    let mut signals = {
        let _in = runtime.enter();
        system::Signals::take().map_err(failed)?
    };
    std::thread::Builder::new()
        .name("wire-signals".into())
        .spawn(move || {
            runtime.block_on(signals.next());
            stop.store(true, Ordering::SeqCst);
        })
        .map(|_| ())
        .map_err(failed)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_stop_signal_sets_the_flag() {
        let stop = Arc::new(AtomicBool::new(false));
        stop_on_signal(Arc::clone(&stop)).unwrap();
        assert!(!stop.load(Ordering::SeqCst));
        let kill = format!("kill -TERM {}", std::process::id());
        let sent = std::process::Command::new("sh")
            .args(["-c", &kill])
            .status()
            .unwrap();
        assert!(sent.success());
        assert!(crate::testutil::until(Duration::from_secs(5), || stop.load(Ordering::SeqCst)));
    }
}
