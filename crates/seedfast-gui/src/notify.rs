//! Desktop notifications for torrent alerts. Failures are only logged: a
//! missing notification service must never disturb the app.

use fastframe_notifications::{App, Client, Event, Notification};
use fastframe_shell::Waker;
use seedfast_core::alerts::Alert;

use crate::app::app_id;
use crate::instance::{Inbox, Request};

const NOTIFICATION_APP_ID: &str = "io.github.raphael_soares.seedfast";
const APP_NAME: &str = "seedfast";
const LOGO: &[u8] = include_bytes!("../assets/app-icon/seedfast-256.png");
const LOGO_BACKGROUND: [u8; 3] = [0x3f, 0xb2, 0x7f];

#[must_use]
pub fn notification(alert: &Alert) -> (String, String) {
    match alert {
        Alert::Finished { name, .. } => ("Download finished".to_owned(), name.clone()),
        Alert::Stalled { name, minutes, .. } => (
            "Download stalled".to_owned(),
            format!("{name} has made no progress for {minutes} minutes"),
        ),
        Alert::Errored {
            name,
            missing_files: true,
            ..
        } => ("Files missing".to_owned(), name.clone()),
        Alert::Errored { name, .. } => ("Torrent error".to_owned(), name.clone()),
    }
}

/// Shows alerts through the desktop's notification service. A click puts
/// [`Request::Show`] in the inbox.
pub struct Notifier {
    client: Option<Client>,
    inbox: Inbox,
    waker: Waker,
}

impl std::fmt::Debug for Notifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notifier").finish_non_exhaustive()
    }
}

impl Notifier {
    #[must_use]
    pub fn new(inbox: Inbox, waker: Waker) -> Self {
        let entry = app_id();
        let app = App::new(NOTIFICATION_APP_ID, APP_NAME)
            .desktop_entry(entry)
            .icon(entry)
            .logo(LOGO, LOGO_BACKGROUND);
        let client = match Client::new(app) {
            Ok(client) => Some(client),
            Err(err) => {
                log::warn!("cannot start the notification service: {err}");
                None
            }
        };
        Self {
            client,
            inbox,
            waker,
        }
    }

    pub fn show(&self, alert: &Alert) {
        let Some(client) = &self.client else {
            return;
        };
        let (title, body) = notification(alert);
        let inbox = self.inbox.clone();
        let waker = self.waker.clone();
        let shown = client.show_with(
            Notification::new(title).body(body),
            move |event| match event {
                Event::Activated => {
                    inbox.push(Request::Show);
                    waker.wake();
                }
                Event::Failed(err) => log::warn!("notification was not delivered: {err}"),
                _ => {}
            },
        );
        if let Err(err) = shown {
            log::warn!("cannot show the notification: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_to_notification_text() {
        let hash = "abc".to_owned();
        let name = "Big Buck Bunny".to_owned();
        let finished = Alert::Finished {
            hash: hash.clone(),
            name: name.clone(),
        };
        let stalled = Alert::Stalled {
            hash: hash.clone(),
            name: name.clone(),
            minutes: 30,
        };
        let missing = Alert::Errored {
            hash: hash.clone(),
            name: name.clone(),
            missing_files: true,
        };
        let errored = Alert::Errored {
            hash,
            name: name.clone(),
            missing_files: false,
        };

        assert_eq!(
            notification(&finished),
            ("Download finished".into(), name.clone())
        );
        assert_eq!(
            notification(&stalled),
            (
                "Download stalled".into(),
                "Big Buck Bunny has made no progress for 30 minutes".into()
            )
        );
        assert_eq!(
            notification(&missing),
            ("Files missing".into(), name.clone())
        );
        assert_eq!(notification(&errored), ("Torrent error".into(), name));
    }
}
