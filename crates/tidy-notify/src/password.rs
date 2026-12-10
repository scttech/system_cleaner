//! The mail password, kept by the operating system's keychain.

use tidy_core::schedule::EmailSettings;

use crate::NotifyError;

const SERVICE: &str = "Tidy email reports";

pub trait Passwords {
    fn get(&self, email: &EmailSettings) -> Result<Option<String>, NotifyError>;
    fn set(&self, email: &EmailSettings, password: &str) -> Result<(), NotifyError>;
    fn forget(&self, email: &EmailSettings) -> Result<(), NotifyError>;
}

pub struct Keychain;

/// A password is saved for one account on one server. If the settings are later pointed at
/// a different server, the old password is not sent to it.
fn account(email: &EmailSettings) -> String {
    format!(
        "{} on {}:{}",
        email.username,
        email.host.to_lowercase(),
        email.port
    )
}

fn entry(email: &EmailSettings) -> Result<keyring::Entry, NotifyError> {
    keyring::Entry::new(SERVICE, &account(email)).map_err(keychain_error)
}

fn keychain_error(e: keyring::Error) -> NotifyError {
    NotifyError::Keychain(e.to_string())
}

impl Passwords for Keychain {
    fn get(&self, email: &EmailSettings) -> Result<Option<String>, NotifyError> {
        match entry(email)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn set(&self, email: &EmailSettings, password: &str) -> Result<(), NotifyError> {
        entry(email)?.set_password(password).map_err(keychain_error)
    }

    fn forget(&self, email: &EmailSettings) -> Result<(), NotifyError> {
        match entry(email)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_belongs_to_one_server() {
        let mut email = EmailSettings {
            host: "SMTP.example.com".into(),
            username: "me".into(),
            ..Default::default()
        };
        let first = account(&email);
        assert_eq!(first, "me on smtp.example.com:465");
        email.host = "elsewhere.example.net".into();
        assert_ne!(account(&email), first);
    }
}
