//! SMTP, always encrypted.

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};
use tidy_core::schedule::{EmailSettings, Encryption};

use crate::NotifyError;

pub trait Mailer {
    fn send(
        &self,
        email: &EmailSettings,
        password: &str,
        subject: &str,
        body: &str,
    ) -> Result<(), NotifyError>;
}

pub struct Smtp;

fn mailbox(address: &str) -> Result<Mailbox, NotifyError> {
    address
        .parse()
        .map_err(|_| NotifyError::Address(address.to_string()))
}

fn message(email: &EmailSettings, subject: &str, body: &str) -> Result<Message, NotifyError> {
    Message::builder()
        .from(mailbox(&email.from)?)
        .to(mailbox(&email.to)?)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())
        .map_err(|e| NotifyError::Send(e.to_string()))
}

impl Mailer for Smtp {
    fn send(
        &self,
        email: &EmailSettings,
        password: &str,
        subject: &str,
        body: &str,
    ) -> Result<(), NotifyError> {
        let message = message(email, subject, body)?;
        // Both of these refuse to go on without encryption.
        let relay = match email.encryption {
            Encryption::Tls => SmtpTransport::relay(&email.host),
            Encryption::StartTls => SmtpTransport::starttls_relay(&email.host),
        };
        let sending = |e: lettre::transport::smtp::Error| NotifyError::Send(e.to_string());
        relay
            .map_err(sending)?
            .port(email.port)
            .credentials(Credentials::new(
                email.username.clone(),
                password.to_string(),
            ))
            .timeout(Some(Duration::from_secs(30)))
            .build()
            .send(&message)
            .map(|_| ())
            .map_err(sending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    fn email(port: u16) -> EmailSettings {
        EmailSettings {
            enabled: true,
            host: "127.0.0.1".into(),
            port,
            encryption: Encryption::StartTls,
            username: "me".into(),
            from: "me@example.com".into(),
            to: "you@example.com".into(),
        }
    }

    #[test]
    fn a_bad_address_is_named() {
        let mut e = email(25);
        e.to = "nobody@".into();
        let err = message(&e, "s", "b").unwrap_err();
        assert!(err.to_string().contains("nobody@"));
    }

    #[test]
    fn the_password_is_never_sent_without_encryption() {
        // A pretend mail server on this machine that offers no encryption.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut out = stream.try_clone().unwrap();
            let mut heard = String::new();
            out.write_all(b"220 test\r\n").unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                heard.push_str(&line);
                heard.push('\n');
                let reply: &[u8] = if line.starts_with("EHLO") {
                    b"250-test\r\n250 AUTH PLAIN LOGIN\r\n"
                } else {
                    b"221 bye\r\n"
                };
                if out.write_all(reply).is_err() || line.starts_with("QUIT") {
                    break;
                }
            }
            heard
        });
        let result = Smtp.send(&email(port), "hunter2", "s", "b");
        assert!(result.is_err());
        let heard = server.join().unwrap();
        assert!(heard.starts_with("EHLO"));
        assert!(!heard.contains("AUTH"), "{heard}");
    }
}
