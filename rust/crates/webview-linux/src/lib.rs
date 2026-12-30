//! Private, single-flight pipe protocol. Only static error codes cross on failure.
//! No sockets, page messages, credentials on argv, or browser debugging endpoints.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

pub const MAX_JSON: usize = 4 * 1024 * 1024;
pub const MAX_STUDY: usize = 512 * 1024;
const MAX_FRAME: usize = MAX_JSON + 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purpose {
    Metadata,
    Classroom,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub source: String,
    pub generation: u64,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Begin {
        profile: PathBuf,
        platform: String,
        purpose: Purpose,
    },
    Clear,
    Login,
    Get(String),
    List {
        url: String,
        mode: String,
    },
    Open(Option<String>),
    Snapshot,
    Execute {
        document: Document,
        op: String,
        script: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fault {
    Init,
    Profile,
    Cancel,
    Changed,
    Hidden,
    Blocked,
    Login,
    Denied,
    Rate,
    Network,
    Invalid,
    Size,
    Script,
}

pub type Reply = Result<Value, Fault>;

pub fn read_frame<T: DeserializeOwned>(mut input: impl Read) -> io::Result<T> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let n = u32::from_be_bytes(header) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

pub fn write_frame(mut output: impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| io::ErrorKind::InvalidData)?;
    if bytes.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.write_all(&(bytes.len() as u32).to_be_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

/// Create missing ancestors privately. Never follow a symlink into another profile.
/// The caller controls whether the root itself may already exist with other modes.
#[cfg(target_os = "linux")]
pub fn private_dir(path: &std::path::Path) -> io::Result<PathBuf> {
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, MetadataExt},
        path::Component,
    };
    let mut dir = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        if matches!(part, Component::ParentDir) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        dir.push(part);
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        if !dir.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let meta = dir.symlink_metadata()?;
    // SAFETY: geteuid has no arguments or memory effects.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o7777 != 0o700 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncation_and_oversize_before_allocating() {
        for header in [0u32, 2, MAX_FRAME as u32 + 1, u32::MAX] {
            assert!(read_frame::<Request>(header.to_be_bytes().as_slice()).is_err());
        }
        let mut output = vec![];
        assert!(write_frame(&mut output, &"a".repeat(MAX_FRAME)).is_err());
        assert!(output.is_empty());
        write_frame(&mut output, &Request::Snapshot).unwrap();
        assert!(matches!(read_frame(&output[..]), Ok(Request::Snapshot)));
    }
}
