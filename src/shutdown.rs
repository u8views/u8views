//! The end of the process: Ctrl+C (SIGINT) and SIGTERM, which `just stop` and `docker compose stop` send. The HTTP server
//! holds a `Shutdown` and finishes the requests it is at; `GRACE` limits how long the process waits for it.

use std::future::Future;
use std::io;
use std::time::Duration;

use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;

/// `just stop` and docker give up (or kill) after 10 seconds.
pub const GRACE: Duration = Duration::from_secs(8);

/// Tells whoever holds a copy that the process is about to end.
#[derive(Clone)]
pub struct Shutdown(watch::Receiver<bool>);

/// Starts the shutdown. Dropping it starts it too: nobody is left who could ask for it.
pub struct Trigger(watch::Sender<bool>);

pub fn channel() -> (Trigger, Shutdown) {
    let (sender, receiver) = watch::channel(false);
    (Trigger(sender), Shutdown(receiver))
}

impl Trigger {
    pub fn start(&self) {
        self.0.send_replace(true);
    }
}

impl Shutdown {
    /// Returns when the shutdown starts, at once when it already has.
    pub async fn started(&self) {
        let _ = self.0.clone().wait_for(|started| *started).await;
    }
}

/// Catches SIGINT and SIGTERM from the moment of the call; the future ends with the first of them.
pub fn signals() -> io::Result<impl Future<Output = &'static str>> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => "SIGINT",
            _ = terminate.recv() => "SIGTERM",
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn everyone_who_waits_learns_about_the_shutdown() {
        let (trigger, shutdown) = channel();
        let waiting = tokio::spawn({
            let shutdown = shutdown.clone();
            async move { shutdown.started().await }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        trigger.start();
        waiting.await.unwrap();
        // and at once when it has started already
        shutdown.started().await;
    }

    #[tokio::test]
    async fn sigterm_is_caught() {
        let caught = signals().unwrap();
        // to this very process: without the handler it would end the tests
        let sent = std::process::Command::new("sh")
            .args(["-c", &format!("kill -TERM {}", std::process::id())])
            .status()
            .unwrap();
        assert!(sent.success());
        let name = tokio::time::timeout(Duration::from_secs(5), caught).await;
        assert_eq!(name.unwrap(), "SIGTERM");
    }
}
