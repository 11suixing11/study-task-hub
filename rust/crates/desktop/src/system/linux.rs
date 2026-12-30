//! LinuxDataProtector v1: version, 96-bit nonce, 128-bit tag, AES-256-GCM ciphertext.
use gio::glib::{Variant, variant::ToVariant};
use openssl::{
    rand::rand_bytes,
    symm::{Cipher, decrypt_aead, encrypt_aead},
};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
};
use study_task_app::Protect;
use study_task_store::StoreError::{self, Protection};
use zeroize::Zeroizing;

pub struct Local;
type Key = Zeroizing<[u8; 32]>;
static ACTIVE: Mutex<Option<(PathBuf, Key)>> = Mutex::new(None);
const HEADER: usize = 29;
const LINK: usize = 65536;
const BANK: usize = 4 * 1024 * 1024;

fn random_key() -> Result<Key, StoreError> {
    let mut key = Zeroizing::new([0u8; 32]);
    rand_bytes(&mut key[..]).map_err(|_| Protection)?;
    Ok(key)
}

fn private_file(path: &Path, lock: bool) -> io::Result<File> {
    // O_NONBLOCK keeps an unexpected FIFO from hanging startup.
    let file = OpenOptions::new()
        .read(true)
        .write(lock)
        .create(lock)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .mode(0o600)
        .open(path)?;
    let meta = file.metadata()?;
    // SAFETY: geteuid has no arguments or memory effects.
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.mode() & 0o7777 != 0o600
        || meta.uid() != unsafe { libc::geteuid() }
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

fn absent(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

fn load_key(db: &Path) -> Result<Key, StoreError> {
    let dir =
        study_webview_linux::private_dir(db.parent().ok_or(Protection)?).map_err(|_| Protection)?;
    let guard = private_file(&dir.join(".protection.lock"), true).map_err(|_| Protection)?;
    guard.try_lock().map_err(|_| Protection)?;
    let path = dir.join("protection.key");
    if absent(&path) {
        // Also protect the legacy database when the preview file has another name.
        if !absent(db) || !absent(&dir.join("tasks.db")) || !absent(&dir.join("preview.db")) {
            return Err(Protection);
        }
        let key = random_key()?;
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| Protection)?;
        temp.write_all(&key[..]).map_err(|_| Protection)?;
        temp.as_file().sync_all().map_err(|_| Protection)?;
        temp.persist_noclobber(&path).map_err(|_| Protection)?;
        File::open(&dir)
            .and_then(|f| f.sync_all())
            .map_err(|_| Protection)?;
    }
    let mut file = private_file(&path, false).map_err(|_| Protection)?;
    if file.metadata().map_err(|_| Protection)?.len() != 32 {
        return Err(Protection);
    }
    let mut key = Zeroizing::new([0; 32]);
    file.read_exact(&mut key[..]).map_err(|_| Protection)?;
    Ok(key)
}

/// Call before Repository::open, passing the database file path. Local is a unit
/// struct, so changing databases while workers may hold it is forbidden.
pub fn initialize(path: &Path) -> Result<(), StoreError> {
    let mut active = ACTIVE.lock().map_err(|_| Protection)?;
    let memory = path == Path::new(":memory:");
    let db = if memory {
        path.to_owned()
    } else {
        std::path::absolute(path).map_err(|_| Protection)?
    };
    if let Some((current, key)) = active.as_ref() {
        if *current != db
            || (!memory
                && (absent(&db.with_file_name("protection.key")) || **key != *load_key(&db)?))
        {
            return Err(Protection);
        }
        return Ok(());
    }
    let key = if memory {
        random_key()?
    } else {
        load_key(&db)?
    };
    *active = Some((db, key));
    Ok(())
}

fn active_key() -> Result<Key, StoreError> {
    ACTIVE
        .lock()
        .map_err(|_| Protection)?
        .as_ref()
        .map(|(_, key)| key.clone())
        .ok_or(Protection)
}

fn seal(key: &Key, text: &str, cap: usize) -> Result<Vec<u8>, StoreError> {
    if text.is_empty() || text.len() > cap {
        return Err(Protection);
    }
    let mut out = vec![0; HEADER];
    out[0] = 1;
    let (prefix, tag) = out.split_at_mut(13);
    let nonce = &mut prefix[1..];
    rand_bytes(nonce).map_err(|_| Protection)?;
    let body = encrypt_aead(
        Cipher::aes_256_gcm(),
        &key[..],
        Some(nonce),
        &[],
        text.as_bytes(),
        tag,
    )
    .map_err(|_| Protection)?;
    out.extend_from_slice(&body);
    Ok(out)
}

fn open(key: &Key, bytes: &[u8], cap: usize) -> Result<String, StoreError> {
    if !(HEADER + 1..=cap + HEADER).contains(&bytes.len()) || bytes[0] != 1 {
        return Err(Protection);
    }
    let plain = decrypt_aead(
        Cipher::aes_256_gcm(),
        &key[..],
        Some(&bytes[1..13]),
        &[],
        &bytes[HEADER..],
        &bytes[13..HEADER],
    )
    .map_err(|_| Protection)?;
    String::from_utf8(plain).map_err(|_| Protection)
}

impl Local {
    pub(crate) fn seal_bank(text: &str) -> Result<Vec<u8>, StoreError> {
        seal(&active_key()?, text, BANK)
    }
    pub(crate) fn open_bank(bytes: &[u8]) -> Result<String, StoreError> {
        open(&active_key()?, bytes, BANK)
    }
}

impl Protect for Local {
    fn seal(&self, address: &str) -> Result<Vec<u8>, StoreError> {
        seal(&active_key()?, address, LINK)
    }
    fn open(&self, bytes: &[u8]) -> Result<String, StoreError> {
        open(&active_key()?, bytes, LINK)
    }
}

#[derive(Default)]
pub struct Notifier;

impl Notifier {
    pub fn send(&mut self, title: &str, body: &str) -> bool {
        if title.contains('\0') || body.contains('\0') {
            return false;
        }
        let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return false;
        };
        const SERVICE: &str = "org.freedesktop.Notifications";
        let title: String = title.chars().take(128).collect();
        let body: String = body.chars().take(512).collect();
        let text = gio::glib::markup_escape_text(&body);
        let args = (
            "Study Task Hub",
            0u32,
            "",
            title,
            text.as_str(),
            Vec::<String>::new(),
            HashMap::<String, Variant>::new(),
            -1i32,
        )
            .to_variant();
        bus.call_sync(
            Some(SERVICE),
            "/org/freedesktop/Notifications",
            SERVICE,
            "Notify",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|reply| reply.get::<(u32,)>())
        .is_some_and(|(id,)| id != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn private() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[test]
    #[ignore = "initialization owns the process-wide unit Local"]
    fn linux_initialize_before_repository_and_reopen() {
        let dir = private();
        let db = dir.path().join("preview.db");
        initialize(&db).unwrap();
        let _repo = study_task_store::Repository::open(&db).unwrap();
        let sealed = Local.seal("https://example.invalid/").unwrap();
        let bank = Local::seal_bank("synthetic fixture").unwrap();
        initialize(&db).unwrap();
        assert!(Local.open(&sealed).unwrap() == "https://example.invalid/");
        assert!(Local::open_bank(&bank).unwrap() == "synthetic fixture");
        assert!(initialize(&dir.path().join("different.db")).is_err());
        fs::remove_file(dir.path().join("protection.key")).unwrap();
        assert!(initialize(&db).is_err());
        assert!(absent(&dir.path().join("protection.key")));
    }

    #[test]
    fn linux_key_generation_reopen_and_tamper_rejection() {
        let dir = private();
        let db = dir.path().join("preview.db");
        let key = load_key(&db).unwrap();
        let path = dir.path().join("protection.key");
        let meta = fs::symlink_metadata(&path).unwrap();
        assert_eq!((meta.len(), meta.mode() & 0o777), (32, 0o600));
        let value = "本地演示".repeat(1024);
        let mut cipher = seal(&key, &value, LINK).unwrap();
        assert!(cipher[0] == 1 && cipher.len() == HEADER + value.len());
        assert!(cipher != seal(&key, &value, LINK).unwrap());
        let _repo = study_task_store::Repository::open(&db).unwrap();
        assert!(open(&load_key(&db).unwrap(), &cipher, LINK).unwrap() == value);
        assert!(open(&random_key().unwrap(), &cipher, LINK).is_err());
        for i in [0, 1, 13, 29, cipher.len() - 1] {
            cipher[i] ^= 1;
            assert!(open(&key, &cipher, LINK).is_err());
            cipher[i] ^= 1;
        }
        assert!(open(&key, &cipher[..HEADER], LINK).is_err());
        assert!(seal(&key, &"x".repeat(LINK + 1), LINK).is_err());
        let bank = "x".repeat(2 * 1024 * 1024);
        assert!(open(&key, &seal(&key, &bank, BANK).unwrap(), BANK).unwrap() == bank);
        fs::remove_file(path).unwrap();
        assert!(load_key(&db).is_err());
    }

    #[test]
    fn linux_missing_unsafe_and_linked_keys_are_refused() {
        let dir = private();
        let db = dir.path().join("preview.db");
        let legacy = dir.path().join("tasks.db");
        let file = dir.path().join("protection.key");
        File::create(&legacy).unwrap();
        assert!(load_key(&db).is_err() && absent(&file));
        fs::remove_file(&legacy).unwrap();
        load_key(&db).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load_key(&db).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::hard_link(&file, dir.path().join("copy")).unwrap();
        assert!(load_key(&db).is_err());
        fs::remove_file(&file).unwrap();
        symlink(dir.path().join("copy"), &file).unwrap();
        assert!(load_key(&db).is_err());
        symlink(dir.path(), dir.path().join("link")).unwrap();
        assert!(load_key(&dir.path().join("link/tasks.db")).is_err());
        fs::remove_file(&file).unwrap();
        private_file(&file, true).unwrap();
        assert!(load_key(&db).is_err());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(load_key(&db).is_err());
    }

    #[test]
    #[ignore = "use dbus-run-session, no real notification service"]
    fn linux_private_bus_notification_acknowledgement() {
        const NAME: &str = "org.freedesktop.Notifications";
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
        let flags = gio::DBusCallFlags::NONE;
        let dbus = |method, args: Variant| {
            bus.call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                method,
                Some(&args),
                None,
                flags,
                1000,
                gio::Cancellable::NONE,
            )
            .unwrap()
        };
        assert_eq!(
            dbus("RequestName", (NAME, 4u32).to_variant()).get::<(u32,)>(),
            Some((1,))
        );
        let node = gio::DBusNodeInfo::for_xml(
            r#"<node><interface name="org.freedesktop.Notifications">
          <method name="Notify"><arg type="s"/><arg type="u"/><arg type="s"/><arg type="s"/>
          <arg type="s"/><arg type="as"/><arg type="a{sv}"/><arg type="i"/>
          <arg type="u" direction="out"/></method></interface></node>"#,
        )
        .unwrap();
        let reg = bus
            .register_object(
                "/org/freedesktop/Notifications",
                &node.lookup_interface(NAME).unwrap(),
                |_, _, _, _, method, args, call| {
                    let valid =
                        method == "Notify" && args.child_value(4).str() == Some("&lt;demo&gt;");
                    call.return_value(Some(&(u32::from(valid),).to_variant()));
                },
                |_, _, _, _, _| 0u32.to_variant(),
                |_, _, _, _, _, _| false,
            )
            .unwrap();
        let work = std::thread::spawn(|| {
            let mut notifier = Notifier;
            assert!(notifier.send("测试", "<demo>"));
            assert!(!notifier.send("测试", "no acknowledgement"));
        });
        while !work.is_finished() {
            gio::glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        work.join().unwrap();
        bus.unregister_object(reg).unwrap();
        dbus("ReleaseName", (NAME,).to_variant());
    }
}
