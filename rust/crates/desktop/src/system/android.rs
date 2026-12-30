use std::path::Path;
use study_task_android_bridge as bridge;
use study_task_app::Protect;
use study_task_store::StoreError;

pub struct Local;

pub fn initialize(path: &Path) -> Result<(), StoreError> {
    if path == Path::new(":memory:") {
        return Ok(());
    }
    if Some(path) != bridge::database() || path.is_symlink() {
        return Err(StoreError::Protection);
    }
    Ok(())
}

fn transform(bytes: &[u8], purpose: i32, seal: bool) -> Result<Vec<u8>, StoreError> {
    // AES-GCM envelope: version + purpose + 12-byte IV + 16-byte tag.
    let limit = if purpose == 1 { 65536 } else { 4 * 1024 * 1024 };
    let overhead = if seal { 0 } else { 30 };
    if bytes.len() <= overhead || bytes.len() > limit + overhead {
        return Err(StoreError::Protection);
    }
    bridge::protect(purpose, seal, bytes).map_err(|_| StoreError::Protection)
}

impl Local {
    pub(crate) fn seal_bank(text: &str) -> Result<Vec<u8>, StoreError> {
        transform(text.as_bytes(), 2, true)
    }
    pub(crate) fn open_bank(bytes: &[u8]) -> Result<String, StoreError> {
        String::from_utf8(transform(bytes, 2, false)?).map_err(|_| StoreError::Protection)
    }
}

impl Protect for Local {
    fn seal(&self, address: &str) -> Result<Vec<u8>, StoreError> {
        transform(address.as_bytes(), 1, true)
    }
    fn open(&self, bytes: &[u8]) -> Result<String, StoreError> {
        String::from_utf8(transform(bytes, 1, false)?).map_err(|_| StoreError::Protection)
    }
}

#[derive(Default)]
pub struct Notifier;
impl Notifier {
    pub fn send(&mut self, title: &str, body: &str) -> bool {
        bridge::notify(title, body)
    }
}
