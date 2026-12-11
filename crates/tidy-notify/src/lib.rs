//! Runs a scheduled scan and, if the person has turned it on, emails them what it found.
//!
//! This is the only part of Tidy that uses the network, and it only talks to the mail
//! server the person typed in. The connection is encrypted unless they chose "None". The
//! password is kept in the system keychain, never in a Tidy file.
//!
//! A scheduled run only scans: nothing in this crate can remove anything.

mod mail;
mod password;

use tidy_core::datadir::DataDir;
use tidy_core::issues;
use tidy_core::safety::Policy;
use tidy_core::schedule::{self, EmailSettings, EmailStatus, Format, LastScan, ScanSummary};
use tidy_core::settings::{Settings, SettingsStore};
use tidy_core::targets::{self, Locations};

pub use mail::{Content, Mailer, Smtp};
pub use password::{Keychain, Passwords};

#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("fill in {0} first")]
    Missing(&'static str),
    #[error("enter the password for your mail account")]
    NoPassword,
    #[error("the system keychain could not be used: {0}")]
    Keychain(String),
    #[error("\"{0}\" is not a valid email address")]
    Address(String),
    #[error("the message could not be sent: {0}")]
    Send(String),
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("{0}")]
    Data(String),
    #[error("could not locate your user folders")]
    NoLocations,
    #[error(transparent)]
    Scan(#[from] tidy_core::scan::ScanError),
    #[error("the result could not be saved: {0}")]
    Save(#[from] std::io::Error),
}

/// Sends one message. `typed` is a password the person has just entered; without it, the
/// saved one is used.
fn send(
    email: &EmailSettings,
    typed: Option<&str>,
    content: &Content,
    passwords: &dyn Passwords,
    mailer: &dyn Mailer,
) -> Result<(), NotifyError> {
    if let Some(what) = email.missing() {
        return Err(NotifyError::Missing(what));
    }
    let password = match typed.filter(|p| !p.is_empty()) {
        _ if !email.signs_in() => String::new(),
        Some(p) => p.to_string(),
        None => passwords.get(email)?.ok_or(NotifyError::NoPassword)?,
    };
    mailer.send(email, &password, content)
}

/// A message that proves the settings work. Only ever sent because the person asked.
pub fn send_test(email: &EmailSettings, typed: Option<&str>) -> Result<(), NotifyError> {
    const WORKS: &str = "Email reports from Tidy are set up correctly.";
    let content = Content {
        subject: "Tidy test email".into(),
        text: format!("{WORKS}\n"),
        html: (email.format == Format::Html)
            .then(|| format!("<!DOCTYPE html><html><body><p><b>{WORKS}</b></p></body></html>")),
    };
    send(email, typed, &content, &Keychain, &Smtp)
}

/// Emails the report if the settings ask for it, and records how that went.
fn deliver(
    summary: &mut ScanSummary,
    settings: &Settings,
    passwords: &dyn Passwords,
    mailer: &dyn Mailer,
) {
    let s = &settings.schedule;
    let enough_space = !summary.found.is_empty() && summary.total_bytes >= s.email_min_bytes;
    if !s.email.enabled || !(enough_space || summary.needs_attention()) {
        return;
    }
    let (subject, text) = schedule::report_text(summary);
    let content = Content {
        subject,
        text,
        html: (s.email.format == Format::Html).then(|| schedule::report_html(summary)),
    };
    summary.email = match send(&s.email, None, &content, passwords, mailer) {
        Ok(()) => EmailStatus::Sent,
        Err(e) => {
            tracing::warn!("could not email the scan report: {e}");
            EmailStatus::Failed {
                reason: e.to_string(),
            }
        }
    };
}

/// What the operating system's scheduler runs: scan with the person's settings, email the
/// result if they asked for that, and remember it for the app to show.
pub fn scheduled_scan(allow_email: bool) -> Result<ScanSummary, RunError> {
    let data = DataDir::system().map_err(|e| RunError::Data(e.to_string()))?;
    data.available()
        .map_err(|e| RunError::Data(e.to_string()))?;
    let settings = SettingsStore::open_default()
        .map_err(|e| RunError::Data(e.to_string()))?
        .load();
    let loc = Locations::detect().ok_or(RunError::NoLocations)?;
    let mut targets = targets::builtin(&loc);
    settings.advanced.apply_to_targets(&mut targets);

    let mut summary = schedule::run_scan(&targets, &Policy::for_current_os(), &settings)?;
    summary.issues = issues::on_this_computer(&settings);
    if allow_email {
        deliver(&mut summary, &settings, &Keychain, &Smtp);
    }
    if let Some(store) = LastScan::open_default() {
        store.save(&summary)?;
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tidy_core::schedule::Found;

    struct Saved(Option<&'static str>);
    impl Passwords for Saved {
        fn get(&self, _: &EmailSettings) -> Result<Option<String>, NotifyError> {
            Ok(self.0.map(String::from))
        }
        fn set(&self, _: &EmailSettings, _: &str) -> Result<(), NotifyError> {
            unreachable!()
        }
        fn forget(&self, _: &EmailSettings) -> Result<(), NotifyError> {
            unreachable!()
        }
    }

    /// Records what would have been sent. No test sends real mail.
    #[derive(Default)]
    struct Outbox(RefCell<Vec<(String, Content)>>);
    impl Mailer for Outbox {
        fn send(
            &self,
            _: &EmailSettings,
            password: &str,
            content: &Content,
        ) -> Result<(), NotifyError> {
            self.0.borrow_mut().push((password.into(), content.clone()));
            Ok(())
        }
    }

    fn settings(enabled: bool) -> Settings {
        let mut s = Settings::new();
        s.schedule.email_min_bytes = 1000;
        s.schedule.email = EmailSettings {
            enabled,
            host: "smtp.example.com".into(),
            username: "me@example.com".into(),
            from: "me@example.com".into(),
            to: "me@example.com".into(),
            ..Default::default()
        };
        s
    }

    fn found(bytes: u64) -> ScanSummary {
        ScanSummary {
            ts: "2026-01-02T03:04:05Z".into(),
            total_bytes: bytes,
            found: vec![Found {
                label: "Caches".into(),
                bytes,
                items: 1,
            }],
            issues: Vec::new(),
            email: EmailStatus::NotSent,
        }
    }

    fn run(settings: &Settings, bytes: u64, saved: Option<&'static str>) -> (EmailStatus, usize) {
        let outbox = Outbox::default();
        let mut s = found(bytes);
        deliver(&mut s, settings, &Saved(saved), &outbox);
        let sent = outbox.0.borrow().len();
        (s.email, sent)
    }

    #[test]
    fn a_report_is_sent_when_turned_on() {
        assert_eq!(
            run(&settings(true), 5000, Some("pw")),
            (EmailStatus::Sent, 1)
        );
    }

    #[test]
    fn nothing_is_sent_when_off_or_too_little_was_found() {
        assert_eq!(
            run(&settings(false), 5000, Some("pw")),
            (EmailStatus::NotSent, 0)
        );
        assert_eq!(
            run(&settings(true), 10, Some("pw")),
            (EmailStatus::NotSent, 0)
        );
    }

    #[test]
    fn a_problem_is_reported_even_with_little_to_clean_unless_it_is_harmless() {
        for (minor, expected) in [(false, 1), (true, 0)] {
            let outbox = Outbox::default();
            let mut s = found(10);
            s.issues = vec![issues::Issue {
                title: "t".into(),
                details: Vec::new(),
                advice: "a".into(),
                minor,
            }];
            deliver(&mut s, &settings(true), &Saved(Some("pw")), &outbox);
            assert_eq!(outbox.0.borrow().len(), expected);
        }
    }

    #[test]
    fn html_is_sent_only_when_chosen() {
        for (format, html) in [(Format::Plain, false), (Format::Html, true)] {
            let outbox = Outbox::default();
            let mut settings = settings(true);
            settings.schedule.email.format = format;
            deliver(&mut found(5000), &settings, &Saved(Some("pw")), &outbox);
            let sent = outbox.0.borrow();
            assert_eq!(sent[0].1.html.is_some(), html);
            assert!(sent[0].1.text.contains("Caches"));
        }
    }

    #[test]
    fn a_missing_password_is_recorded_not_ignored() {
        let (status, sent) = run(&settings(true), 5000, None);
        assert!(matches!(status, EmailStatus::Failed { reason } if reason.contains("password")));
        assert_eq!(sent, 0);
    }

    #[test]
    fn a_typed_password_is_used_instead_of_the_saved_one() {
        let outbox = Outbox::default();
        let email = settings(true).schedule.email;
        let content = Content::default();
        send(&email, Some("new"), &content, &Saved(Some("old")), &outbox).unwrap();
        assert_eq!(outbox.0.borrow()[0].0, "new");
    }
}
