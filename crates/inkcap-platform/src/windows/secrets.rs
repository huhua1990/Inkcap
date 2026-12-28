use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

use crate::PlatformError;

fn target_name_utf16(provider_id: &str) -> Vec<u16> {
    format!("Inkcap/ai/{provider_id}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

pub fn get_api_key(provider_id: &str) -> Result<Option<String>, PlatformError> {
    let target = target_name_utf16(provider_id);
    let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        if let Err(e) = CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred_ptr) {
            if e.code() == ERROR_NOT_FOUND.to_hresult() {
                return Ok(None);
            }
            return Err(PlatformError::SecretStore(format!("CredReadW failed: {e}")));
        }
        if cred_ptr.is_null() {
            return Ok(None);
        }
        let cred = &*cred_ptr;
        let out = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            None
        } else {
            let slice =
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
            Some(String::from_utf8_lossy(slice).into_owned())
        };
        CredFree(cred_ptr as *const _);
        Ok(out)
    }
}

pub fn set_api_key(provider_id: &str, key: &str) -> Result<(), PlatformError> {
    let mut target = target_name_utf16(provider_id);
    let mut user = "Inkcap".encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let mut blob = key.as_bytes().to_vec();

    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..Default::default()
    };

    unsafe {
        CredWriteW(&cred, 0)
            .map_err(|e| PlatformError::SecretStore(format!("CredWriteW failed: {e}")))?;
    }
    Ok(())
}

pub fn delete_api_key(provider_id: &str) -> Result<(), PlatformError> {
    let target = target_name_utf16(provider_id);
    unsafe {
        if let Err(e) = CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) {
            if e.code() == ERROR_NOT_FOUND.to_hresult() {
                return Ok(());
            }
            return Err(PlatformError::SecretStore(format!("CredDeleteW failed: {e}")));
        }
    }
    Ok(())
}
