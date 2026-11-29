#[cfg(target_os = "windows")]
use std::collections::HashMap;

#[cfg(target_os = "windows")]
use keyring_core::{Entry, Error, Result, api::CredentialStoreApi};

#[cfg(target_os = "windows")]
pub(super) fn read_password(service: &str, account: &str) -> Result<String> {
    credential(service, account)?.get_password()
}

#[cfg(target_os = "windows")]
fn credential(service: &str, account: &str) -> Result<Entry> {
    let target = target_name(service, account).ok_or(Error::NoEntry)?;
    // The store uses this explicit target unchanged and reads CRED_TYPE_GENERIC.
    let modifiers = HashMap::from([("target", target.as_str())]);
    windows_native_keyring_store::Store::new()?.build(service, account, Some(&modifiers))
}

fn target_name(service: &str, account: &str) -> Option<String> {
    // Win32 reads a NUL-terminated target; reject an account that could alias another.
    (!account.is_empty() && !account.contains('\0')).then(|| format!("{service}/{account}"))
}

#[cfg(test)]
mod tests {
    use super::target_name;

    #[cfg(target_os = "windows")]
    #[test]
    #[allow(clippy::expect_used)]
    fn native_entry_uses_the_documented_target_without_accessing_the_store() {
        // Building an entry does not read or write anything in Credential Manager.
        let entry = super::credential("FrixMCP", "frixmcp").expect("build Windows entry");
        assert!(format!("{entry:?}").contains("FrixMCP/frixmcp"));
    }

    #[test]
    fn windows_generic_credential_targets_are_service_scoped_and_per_account() {
        assert_eq!(
            target_name("FrixMCP", "frixmcp").as_deref(),
            Some("FrixMCP/frixmcp")
        );
        assert_eq!(
            target_name("FrixMCP", "guest.router").as_deref(),
            Some("FrixMCP/guest.router")
        );
    }

    #[test]
    fn windows_generic_credential_target_does_not_match_empty_or_truncated_accounts() {
        assert_eq!(target_name("FrixMCP", ""), None);
        assert_eq!(target_name("FrixMCP", "frixmcp\0other"), None);
    }
}
