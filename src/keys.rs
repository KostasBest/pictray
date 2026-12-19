//! The upload key, kept in the Windows Credential Manager. It never touches a file or the log.

use crate::engine::KeyStore;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
};
use windows_core::{HSTRING, PWSTR};

pub struct CredentialManager {
    target: String,
}

impl CredentialManager {
    pub fn new(target: &str) -> Self {
        CredentialManager {
            target: target.into(),
        }
    }
}

impl KeyStore for CredentialManager {
    fn get(&self) -> Option<String> {
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            CredReadW(
                &HSTRING::from(&self.target),
                CRED_TYPE_GENERIC,
                None,
                &raw mut found,
            )
            .ok()?;
            let c = &*found;
            let secret = if c.CredentialBlob.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
            };
            let key = String::from_utf8(secret.to_vec()).ok();
            CredFree(found.cast());
            key.filter(|k| !k.is_empty())
        }
    }

    fn set(&self, key: &str) -> Result<(), String> {
        let mut target: Vec<u16> = self.target.encode_utf16().chain([0]).collect();
        let mut user: Vec<u16> = "Pictray".encode_utf16().chain([0]).collect();
        let mut secret = key.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            UserName: PWSTR(user.as_mut_ptr()),
            CredentialBlob: secret.as_mut_ptr(),
            CredentialBlobSize: secret.len() as u32,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        unsafe { CredWriteW(&raw const credential, 0) }.map_err(|e| e.message())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Credentials::CredDeleteW;

    #[test]
    fn stores_and_finds_a_key() {
        let target = format!("Pictray test {}", std::process::id());
        let store = CredentialManager::new(&target);
        assert_eq!(store.get(), None);
        store.set("made-up key").unwrap();
        store.set("second made-up key").unwrap();
        assert_eq!(store.get().as_deref(), Some("second made-up key"));
        unsafe { CredDeleteW(&HSTRING::from(&target), CRED_TYPE_GENERIC, None) }.unwrap();
        assert_eq!(store.get(), None);
    }
}
