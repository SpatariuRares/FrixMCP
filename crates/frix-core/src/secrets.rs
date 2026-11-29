//! Router Account password from the system keyring (docs/PROJECT.md §7.5, §13.5):
//! on macOS the Keychain search list, on Linux the Secret Service
//! (GNOME Keyring or `KWallet`) via `secret-tool`, and on Windows the Credential Manager.
//! The service is `FrixMCP` and the account is the configured `username`. There is no fallback
//! to files or environment.
//!
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use std::process::{Command, Stdio};

use secrecy::SecretString;

use crate::error::{ConfigError, FrixError};

/// Service name of the Router Account credential.
pub const KEYCHAIN_SERVICE: &str = "FrixMCP";

/// Program that reads the item. Absolute path: no `PATH` through which the program
/// could be replaced.
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
const PROGRAM: &str = "/usr/bin/security";
#[cfg(target_os = "linux")]
const PROGRAM: &str = "/usr/bin/secret-tool";

/// Arguments of [`PROGRAM`] to read the password of `account`.
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn args(account: &str) -> [&str; 6] {
    [
        "find-generic-password",
        "-s",
        KEYCHAIN_SERVICE,
        "-a",
        account,
        "-w",
    ]
}
#[cfg(target_os = "linux")]
fn args(account: &str) -> [&str; 5] {
    ["lookup", "service", KEYCHAIN_SERVICE, "account", account]
}

/// Reads the password of `account` from the keyring. Errors never contain the password.
#[cfg(target_os = "macos")]
pub fn keychain_password(account: &str) -> Result<SecretString, FrixError> {
    password_from_keyring(account, macos::read_password)
}

/// Reads the password of `account` from the keyring. Errors never contain the password.
#[cfg(target_os = "windows")]
pub fn keychain_password(account: &str) -> Result<SecretString, FrixError> {
    password_from_keyring(account, windows::read_password)
}

#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "macos")]
mod macos {
    use std::any::Any;
    use std::sync::Arc;

    use keyring_core::api::{Credential, CredentialApi};
    use keyring_core::{Entry, Error, Result};
    use security_framework::os::macos::passwords::find_generic_password;

    // Security.framework's errSecItemNotFound OSStatus.
    const ITEM_NOT_FOUND: i32 = -25_300;

    pub(super) fn read_password(service: &str, account: &str) -> Result<String> {
        if account.is_empty() {
            return Err(Error::NoEntry);
        }
        Entry::new_with_credential(Arc::new(SearchListCredential {
            service: service.to_owned(),
            account: account.to_owned(),
        }))
        .get_password()
    }

    struct SearchListCredential {
        service: String,
        account: String,
    }

    impl CredentialApi for SearchListCredential {
        fn get_secret(&self) -> Result<Vec<u8>> {
            // A null keychain argument searches the user's list in order, as the old CLI did.
            match find_generic_password(None, &self.service, &self.account) {
                Ok((password, _)) => Ok(password.to_vec()),
                Err(error) if error.code() == ITEM_NOT_FOUND => Err(Error::NoEntry),
                Err(error) => Err(Error::PlatformFailure(Box::new(error))),
            }
        }

        fn set_secret(&self, _: &[u8]) -> Result<()> {
            Err(Error::NotSupportedByStore("read-only credential".into()))
        }

        fn delete_credential(&self) -> Result<()> {
            Err(Error::NotSupportedByStore("read-only credential".into()))
        }

        fn get_credential(&self) -> Result<Option<Arc<Credential>>> {
            self.get_secret().map(|_| None)
        }

        fn get_specifiers(&self) -> Option<(String, String)> {
            Some((self.service.clone(), self.account.clone()))
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn password_from_keyring(
    account: &str,
    read: impl FnOnce(&str, &str) -> keyring_core::Result<String>,
) -> Result<SecretString, FrixError> {
    use keyring_core::Error;

    // Do not retain backend errors: some carry the raw credential bytes.
    let account_name = || account.to_owned();
    let error = match read(KEYCHAIN_SERVICE, account) {
        Ok(password) if !password.is_empty() => return Ok(SecretString::from(password)),
        Ok(_) => ConfigError::PasswordEmpty {
            account: account_name(),
        },
        Err(Error::NoEntry) => ConfigError::PasswordNotFound {
            account: account_name(),
        },
        Err(Error::BadEncoding(_)) if cfg!(target_os = "windows") => {
            ConfigError::PasswordNotUtf16Le {
                account: account_name(),
            }
        }
        Err(Error::BadEncoding(_)) => ConfigError::PasswordNotUtf8 {
            account: account_name(),
        },
        Err(_) => ConfigError::CredentialStoreUnavailable {
            account: account_name(),
        },
    };
    Err(FrixError::Config(error))
}

/// Reads the password of `account` from the keyring. Errors never contain the output.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn keychain_password(account: &str) -> Result<SecretString, FrixError> {
    let output = Command::new(PROGRAM)
        .args(args(account))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| {
            FrixError::Config(ConfigError::KeyringUnavailable {
                program: PROGRAM,
                error: e.to_string(),
            })
        })?;
    password_from_output(output.status.success(), output.stdout, account)
}

/// Parses the output of `security find-generic-password -w` or `secret-tool lookup`:
/// the password, followed by `\n` if present.
#[cfg(any(not(any(target_os = "macos", target_os = "windows")), test))]
fn password_from_output(
    succeeded: bool,
    stdout: Vec<u8>,
    account: &str,
) -> Result<SecretString, FrixError> {
    let not_found = || {
        FrixError::Config(ConfigError::PasswordNotFound {
            account: account.to_owned(),
        })
    };
    if !succeeded {
        return Err(not_found());
    }
    let mut password = String::from_utf8(stdout).map_err(|_| {
        FrixError::Config(ConfigError::PasswordNotUtf8 {
            account: account.to_owned(),
        })
    })?;
    if password.ends_with('\n') {
        password.pop();
    }
    if password.is_empty() {
        return Err(not_found());
    }
    Ok(SecretString::from(password))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use secrecy::ExposeSecret as _;

    use super::*;

    const SECRET: &str = "Zx9-test-secret";

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn native_read_uses_the_configured_identity_and_keeps_the_exact_secret() {
        let raw = " Zx9-test-secret\n";
        let password = password_from_keyring("frixmcp", |service, account| {
            assert_eq!((service, account), ("FrixMCP", "frixmcp"));
            Ok(raw.to_owned())
        })
        .unwrap();
        assert_eq!(password.expose_secret(), raw);
        assert!(!format!("{password:?}").contains(SECRET));
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn native_read_distinguishes_failures_in_both_languages_without_credentials() {
        use crate::language::Language;
        use keyring_core::Error;

        let invalid_bytes = [b"Zx9-test-secret".as_slice(), &[0xff]].concat();
        let invalid_debug = format!("{invalid_bytes:?}");
        let (bad_encoding_en, bad_encoding_it) = if cfg!(target_os = "windows") {
            ("not UTF-16LE text", "non è testo UTF-16LE")
        } else {
            ("not UTF-8 text", "non è testo UTF-8")
        };
        let cases = [
            (Err(Error::NoEntry), "not found", "non trovata"),
            (Ok(String::new()), "is empty", "è vuota"),
            (
                Err(Error::BadEncoding(invalid_bytes)),
                bad_encoding_en,
                bad_encoding_it,
            ),
            (
                Err(Error::NoStorageAccess(std::io::Error::other(SECRET).into())),
                "credential store is unavailable",
                "archivio delle credenziali non è disponibile",
            ),
        ];

        for (result, english, italian) in cases {
            let error = password_from_keyring("frixmcp", |_, _| result).unwrap_err();
            assert_eq!(error.kind(), "config");
            for (language, expected) in [(Language::En, english), (Language::It, italian)] {
                let text = error.localized(language);
                assert!(text.contains(expected), "{text}");
                assert!(text.contains("FrixMCP") && text.contains("frixmcp"));
                assert!(!text.contains(SECRET));
                assert!(!text.contains(&invalid_debug));
            }
            let debug = format!("{error:?}");
            assert!(!debug.contains(SECRET));
            assert!(!debug.contains(&invalid_debug));
        }
    }

    #[test]
    fn strips_only_the_trailing_newline() {
        let password =
            password_from_output(true, format!("{SECRET} \n").into_bytes(), "frixmcp").unwrap();
        assert_eq!(password.expose_secret(), format!("{SECRET} "));
        assert!(!format!("{password:?}").contains(SECRET));
    }

    #[test]
    fn missing_or_empty_item_is_an_error_without_output() {
        for (succeeded, stdout) in [(false, format!("{SECRET}\n")), (true, "\n".to_owned())] {
            let error =
                password_from_output(succeeded, stdout.into_bytes(), "frixmcp").unwrap_err();
            let message = error.to_string();
            assert_eq!(error.kind(), "config");
            assert!(message.contains("frixmcp") && message.contains("FrixMCP"));
            assert!(!message.contains(SECRET));
            assert!(!format!("{error:?}").contains(SECRET));
        }
    }

    #[test]
    fn non_utf8_output_rejected_without_showing_it() {
        let error = password_from_output(true, vec![0xff, 0xfe, b'Q'], "frixmcp").unwrap_err();
        assert_eq!(error.kind(), "config");
        assert!(!format!("{error} {error:?}").contains('Q'));
    }
}
