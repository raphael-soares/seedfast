//! One running seedfast window process per user, and what later launches ask
//! of it.

use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use fastframe_instance::{Claim, Slot};
use fastframe_shell::Waker;

const SLOT: &str = "seedfast";
const REPLY: &str = "ok";
const ADD: &str = "add ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Show,
    ReloadThemes,
    /// A magnet link or the absolute path of a `.torrent` to add.
    Add(String),
}

impl Request {
    /// The request a later launch sent, if it is one this version knows.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "show" => Some(Self::Show),
            "reload-themes" => Some(Self::ReloadThemes),
            _ => {
                let target = text.strip_prefix(ADD)?;
                is_addable(target).then(|| Self::Add(target.to_owned()))
            }
        }
    }

    /// The message that carries this request to the running copy.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Show => "show".to_owned(),
            Self::ReloadThemes => "reload-themes".to_owned(),
            Self::Add(target) => format!("{ADD}{target}"),
        }
    }
}

/// A magnet link, or a path that names one file wherever the sender ran.
#[must_use]
pub fn is_addable(target: &str) -> bool {
    target.starts_with("magnet:?") || Path::new(target).is_absolute()
}

/// Requests waiting for the app, filled from other threads.
#[derive(Debug, Clone, Default)]
pub struct Inbox {
    queue: Arc<Mutex<VecDeque<Request>>>,
}

impl Inbox {
    pub fn push(&self, request: Request) {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(request);
    }

    pub fn drain(&self) -> Vec<Request> {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }
}

/// Becomes the running copy, or hands `request` to the one already running.
/// While the claim lives, later requests land in `inbox` and wake the app.
#[must_use]
pub fn claim(request: &Request, inbox: &Inbox, waker: &Waker) -> Claim {
    claim_on(&Slot::new(SLOT), &request.message(), inbox, waker)
}

fn claim_on(slot: &Slot, message: &str, inbox: &Inbox, waker: &Waker) -> Claim {
    let inbox = inbox.clone();
    let waker = waker.clone();
    slot.claim(message, move |text| {
        let request = Request::parse(text)?;
        inbox.push(request);
        waker.wake();
        Some(REPLY.to_owned())
    })
}

/// `seedfast-gui reload-themes`: asks the running copy to reread its themes.
///
/// # Errors
/// `NotFound` or `ConnectionRefused` when no copy is running.
pub fn ask_to_reload_themes() -> io::Result<()> {
    Slot::new(SLOT)
        .send(&Request::ReloadThemes.message())
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAGNET: &str = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";

    #[test]
    fn add_message_round_trips() {
        for target in [MAGNET, "/home/ada/Downloads/Big Buck Bunny.torrent"] {
            let request = Request::Add(target.to_owned());

            assert_eq!(Request::parse(&request.message()), Some(request));
        }
    }

    #[test]
    fn relative_path_is_ignored() {
        assert_eq!(Request::parse("add Downloads/x.torrent"), None);
        assert_eq!(Request::parse("add "), None);
        assert_eq!(Request::parse("add magnet:"), None);
    }

    #[test]
    fn unknown_verbs_are_declined() {
        assert_eq!(Request::parse("show"), Some(Request::Show));
        assert_eq!(Request::parse("reload-themes"), Some(Request::ReloadThemes));
        assert_eq!(Request::parse("quit"), None);
    }

    #[test]
    fn running_copy_queues_what_a_later_launch_sends_and_declines_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Slot::at(dir.path(), "seedfast-test");
        let inbox = Inbox::default();
        let first = claim_on(&slot, "show", &inbox, &Waker::default());
        assert!(matches!(first, Claim::First(_)));

        let reply = slot.send(&format!("add {MAGNET}")).unwrap();
        let declined = slot.send("quit");

        assert_eq!(reply, REPLY);
        assert_eq!(
            declined.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(inbox.drain(), [Request::Add(MAGNET.to_owned())]);
    }
}
