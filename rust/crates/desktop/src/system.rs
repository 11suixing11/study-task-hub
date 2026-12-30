use study_task_app::Protect;
use study_task_store::StoreError;
use windows::{
    Win32::{
        Foundation::*,
        Security::Cryptography::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};
pub struct Local;
fn transform(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, StoreError> {
    transform_with_entropy(bytes, encrypt, false)
}

fn transform_with_entropy(
    bytes: &[u8],
    encrypt: bool,
    legacy: bool,
) -> Result<Vec<u8>, StoreError> {
    // DPAPI also protects local study banks (2 MiB plaintext plus envelope).
    if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
        return Err(StoreError::Protection);
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    // The .NET Windows app used SHA256("LearningTaskAggregator.links.v1") as DPAPI entropy.
    // It is a public purpose separator, never an encryption key or account credential.
    let legacy_entropy: [u8; 32] = [
        0xdd, 0x8c, 0x1f, 0x79, 0x0e, 0xfa, 0x1d, 0xfd, 0x8f, 0x15, 0x5f, 0xbd, 0x70, 0x07, 0xbe,
        0x5e, 0xcc, 0xbb, 0x13, 0x3b, 0x0a, 0x06, 0xe9, 0x5d, 0xce, 0x77, 0x2d, 0xd4, 0x63, 0x4f,
        0x31, 0x96,
    ];
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: 32,
        pbData: legacy_entropy.as_ptr().cast_mut(),
    };
    let optional_entropy = legacy.then_some(&entropy as *const CRYPT_INTEGER_BLOB);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI owns the output until LocalFree. Do not allow prompts or machine-wide protection.
    unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                optional_entropy,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                optional_entropy,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| StoreError::Protection)?;
        if out.pbData.is_null() {
            return Err(StoreError::Protection);
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(result)
    }
}
impl Local {
    pub(super) fn seal_bank(text: &str) -> Result<Vec<u8>, StoreError> {
        transform(text.as_bytes(), true)
    }
    pub(super) fn open_bank(bytes: &[u8]) -> Result<String, StoreError> {
        String::from_utf8(transform(bytes, false)?).map_err(|_| StoreError::Protection)
    }
}
impl Protect for Local {
    fn seal(&self, address: &str) -> Result<Vec<u8>, StoreError> {
        if address.len() > 65536 {
            return Err(StoreError::Protection);
        }
        transform(address.as_bytes(), true)
    }
    fn open(&self, cipher: &[u8]) -> Result<String, StoreError> {
        if cipher.len() > 65536 {
            return Err(StoreError::Protection);
        }
        let plain =
            transform(cipher, false).or_else(|_| transform_with_entropy(cipher, false, true))?;
        String::from_utf8(plain).map_err(|_| StoreError::Protection)
    }
}
#[derive(Default)]
pub struct Notifier(Option<HWND>);
fn wide<const N: usize>(s: &str) -> [u16; N] {
    let mut buf = [0; N];
    for (v, c) in buf[..N - 1].iter_mut().zip(s.encode_utf16()) {
        *v = c
    }
    if (0xd800..=0xdbff).contains(&buf[N - 2]) {
        buf[N - 2] = 0
    }
    buf
}
impl Notifier {
    pub fn send(&mut self, title: &str, body: &str) -> bool {
        unsafe {
            if self.0.is_none() {
                self.0 = CreateWindowExW(
                    Default::default(),
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .ok();
            }
            let Some(hwnd) = self.0 else { return false };
            let mut data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as _,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP,
                hIcon: LoadIconW(None, IDI_INFORMATION).unwrap_or_default(),
                szTip: wide(title),
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
            data.uFlags = NIF_INFO;
            data.szInfoTitle = wide(title);
            data.szInfo = wide(body);
            data.dwInfoFlags = NIIF_INFO;
            Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
        }
    }
}
impl Drop for Notifier {
    fn drop(&mut self) {
        if let Some(hwnd) = self.0.take() {
            unsafe {
                let data = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as _,
                    hWnd: hwnd,
                    uID: 1,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

/// Windows DPAPI is bound to the current user and needs no file key.
pub fn initialize(_database: &std::path::Path) -> Result<(), StoreError> {
    Ok(())
}

#[cfg(test)]
mod legacy_link_tests {
    use super::*;

    #[test]
    fn opens_synthetic_legacy_and_preview_dpapi_links() {
        let url = "https://pintia.cn/problem-sets/93/exam/overview";
        let legacy = transform_with_entropy(url.as_bytes(), true, true).unwrap();
        assert!(transform(&legacy, false).is_err());
        assert_eq!(Local.open(&legacy).unwrap(), url);
        let preview = Local.seal(url).unwrap();
        assert_eq!(Local.open(&preview).unwrap(), url);
        assert!(Local.open(b"invalid-ciphertext").is_err());
    }

    #[test]
    fn legacy_link_entropy_is_not_accepted_for_bank_or_model_payloads() {
        let sealed = transform_with_entropy(b"synthetic bank", true, true).unwrap();
        assert!(Local::open_bank(&sealed).is_err());
    }
}
