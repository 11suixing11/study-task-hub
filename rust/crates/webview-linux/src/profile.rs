use std::{
    fs::{File, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use study_webview_linux::{Fault, Purpose, private_dir};
use webkit2gtk::*;

pub struct Profile {
    pub context: WebContext,
    pub manager: WebsiteDataManager,
    _guard: Option<File>,
}

impl Profile {
    pub fn open(base: &Path, platform: &str, purpose: Purpose) -> Result<Self, Fault> {
        if platform == "demo" {
            return Ok(Self::new(WebsiteDataManager::new_ephemeral(), None));
        }
        // The worker can pre-create its leaf with the desktop umask. Keep all
        // browser-owned files in a new private subtree, separate even if a caller
        // accidentally supplies the same base path for two platforms or purposes.
        let scope = if purpose == Purpose::Metadata {
            "sync"
        } else {
            "study"
        };
        let root = private_dir(&base.join(format!("webkit-{scope}-{platform}")))
            .map_err(|_| Fault::Profile)?;
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(root.join(".lock"))
            .map_err(|_| Fault::Profile)?;
        let meta = guard.metadata().map_err(|_| Fault::Profile)?;
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o7777 != 0o600 {
            return Err(Fault::Profile);
        }
        guard.try_lock().map_err(|_| Fault::Profile)?;
        let data = private_dir(&root.join("data")).map_err(|_| Fault::Profile)?;
        let cache = private_dir(&root.join("cache")).map_err(|_| Fault::Profile)?;
        let cookie_path = data.join("cookies.sqlite");
        match cookie_path.symlink_metadata() {
            Ok(m) if m.is_file() && m.nlink() == 1 && m.mode() & 0o7777 == 0o600 => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(Fault::Profile),
        }
        let data = data.to_str().ok_or(Fault::Profile)?;
        let cache = cache.to_str().ok_or(Fault::Profile)?;
        let manager = WebsiteDataManager::builder()
            .base_data_directory(data)
            .base_cache_directory(cache)
            .build();
        if manager.base_data_directory().as_deref() != Some(data)
            || manager.base_cache_directory().as_deref() != Some(cache)
        {
            return Err(Fault::Profile);
        }
        manager
            .cookie_manager()
            .ok_or(Fault::Profile)?
            .set_persistent_storage(
                cookie_path.to_str().ok_or(Fault::Profile)?,
                CookiePersistentStorage::Sqlite,
            );
        Ok(Self::new(manager, Some(guard)))
    }

    fn new(manager: WebsiteDataManager, guard: Option<File>) -> Self {
        let context = WebContext::with_website_data_manager(&manager);
        context.connect_download_started(|_, download| download.cancel());
        Self {
            context,
            manager,
            _guard: guard,
        }
    }
}
