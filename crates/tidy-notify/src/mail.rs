//! SMTP. Encrypted unless the person chose otherwise.

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};
use tidy_core::schedule::{EmailSettings, Encryption};

use crate::NotifyError;

/// A message to send.
#[derive(Debug, Clone, Default)]
pub struct Content {
    pub subject: String,
    pub text: String,
    /// Sent along with the text, for mail readers that show it.
    pub html: Option<String>,
}

pub trait Mailer {
    fn send(
        &self,
        email: &EmailSettings,
        password: &str,
        content: &Content,
    ) -> Result<(), NotifyError>;
}

pub struct Smtp;

/// The port on which a server expects encryption from the first byte.
const TLS_PORT: u16 = 465;

fn mailbox(address: &str) -> Result<Mailbox, NotifyError> {
    address
        .parse()
        .map_err(|_| NotifyError::Address(address.to_string()))
}

fn message(email: &EmailSettings, content: &Content) -> Result<Message, NotifyError> {
    let builder = Message::builder()
        .from(mailbox(&email.from)?)
        .to(mailbox(&email.to)?)
        .subject(&content.subject);
    match &content.html {
        Some(html) => builder.multipart(MultiPart::alternative_plain_html(
            content.text.clone(),
            html.clone(),
        )),
        None => builder
            .header(ContentType::TEXT_PLAIN)
            .body(content.text.clone()),
    }
    .map_err(|e| NotifyError::Send(e.to_string()))
}

impl Mailer for Smtp {
    fn send(
        &self,
        email: &EmailSettings,
        password: &str,
        content: &Content,
    ) -> Result<(), NotifyError> {
        let message = message(email, content)?;
        let sending = |e: lettre::transport::smtp::Error| NotifyError::Send(e.to_string());
        // `relay` and `starttls_relay` refuse to go on without encryption.
        let tls = || SmtpTransport::relay(&email.host);
        let start_tls = || SmtpTransport::starttls_relay(&email.host);
        let mut server = match email.encryption {
            Encryption::Tls => tls().map_err(sending)?,
            Encryption::StartTls => start_tls().map_err(sending)?,
            // Never falls back to no encryption, or anyone in between could force it to.
            Encryption::Auto if email.port == TLS_PORT => tls().map_err(sending)?,
            Encryption::Auto => start_tls().map_err(sending)?,
            Encryption::None => SmtpTransport::builder_dangerous(&email.host),
        };
        if email.signs_in() {
            server = server.credentials(Credentials::new(
                email.username.clone(),
                password.to_string(),
            ));
        }
        server
            .port(email.port)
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
            ..Default::default()
        }
    }

    fn content(text: &str) -> Content {
        Content {
            subject: "s".into(),
            text: text.into(),
            html: None,
        }
    }

    #[test]
    fn html_goes_with_a_plain_copy() {
        let with_html = Content {
            html: Some("<p>formatted</p>".into()),
            ..content("plain words")
        };
        let sent = String::from_utf8(message(&email(25), &with_html).unwrap().formatted()).unwrap();
        assert!(sent.contains("multipart/alternative"), "{sent}");
        assert!(sent.contains("text/plain") && sent.contains("text/html"));
        assert!(sent.contains("plain words") && sent.contains("<p>formatted</p>"));

        let sent = message(&email(25), &content("plain words")).unwrap();
        let sent = String::from_utf8(sent.formatted()).unwrap();
        assert!(!sent.contains("text/html"));
    }

    #[test]
    fn a_bad_address_is_named() {
        let mut e = email(25);
        e.to = "nobody@".into();
        let err = message(&e, &content("b")).unwrap_err();
        assert!(err.to_string().contains("nobody@"));
    }

    /// A pretend mail server on this machine that offers no encryption. Returns its port
    /// and, once the client leaves, everything the client said.
    fn plain_server() -> (u16, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut out = stream.try_clone().unwrap();
            let mut heard = String::new();
            let mut in_message = false;
            out.write_all(b"220 test\r\n").unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                heard.push_str(&line);
                heard.push('\n');
                let reply: &[u8] = if in_message {
                    if line != "." {
                        continue;
                    }
                    in_message = false;
                    b"250 ok\r\n"
                } else if line.starts_with("EHLO") {
                    b"250-test\r\n250 AUTH PLAIN LOGIN\r\n"
                } else if line.starts_with("AUTH") {
                    b"235 ok\r\n"
                } else if line.starts_with("DATA") {
                    in_message = true;
                    b"354 go on\r\n"
                } else if line.starts_with("QUIT") {
                    b"221 bye\r\n"
                } else {
                    b"250 ok\r\n"
                };
                if out.write_all(reply).is_err() || line.starts_with("QUIT") {
                    break;
                }
            }
            heard
        });
        (port, server)
    }

    #[test]
    fn the_password_is_never_sent_unencrypted_unless_that_was_chosen() {
        for encryption in [Encryption::StartTls, Encryption::Auto] {
            let (port, server) = plain_server();
            let settings = EmailSettings {
                encryption,
                ..email(port)
            };
            assert!(Smtp.send(&settings, "hunter2", &content("b")).is_err());
            let heard = server.join().unwrap();
            assert!(heard.starts_with("EHLO"));
            assert!(!heard.contains("AUTH"), "{encryption:?}: {heard}");
        }
    }

    #[test]
    fn with_no_encryption_chosen_the_message_is_sent_as_it_is() {
        let (port, server) = plain_server();
        let settings = EmailSettings {
            encryption: Encryption::None,
            ..email(port)
        };
        Smtp.send(&settings, "hunter2", &content("the report"))
            .unwrap();
        let heard = server.join().unwrap();
        assert!(heard.contains("AUTH"), "{heard}");
        assert!(heard.contains("the report"), "{heard}");
    }

    #[test]
    fn a_server_without_a_sign_in_is_not_given_one() {
        let (port, server) = plain_server();
        let settings = EmailSettings {
            encryption: Encryption::None,
            username: String::new(),
            ..email(port)
        };
        assert_eq!(settings.missing(), None);
        Smtp.send(&settings, "", &content("b")).unwrap();
        let heard = server.join().unwrap();
        assert!(!heard.contains("AUTH"), "{heard}");
    }

    #[test]
    fn an_encrypted_server_needs_a_user_name() {
        let settings = EmailSettings {
            username: String::new(),
            ..email(587)
        };
        assert_eq!(settings.missing(), Some("the user name"));
    }
}
