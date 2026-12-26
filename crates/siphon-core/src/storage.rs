//! Uploaded files, encrypted, in one folder.
//!
//! Keys are random UUIDs sharded by their first two characters (`ab/abcdef01-…`), so the folder
//! never shows a file name.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use siphon_crypto::KeyRing;
use tokio::fs;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("file storage: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Crypto(#[from] siphon_crypto::CryptoError),
    #[error("not a storage key")]
    BadKey,
    #[error("file not found")]
    NotFound,
}

#[derive(Clone)]
pub struct Storage {
    root: PathBuf,
    ring: Arc<KeyRing>,
}

/// Creates a folder that only the account of the server can open.
pub fn private_folder(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

impl Storage {
    /// Uses the folder `root`, which is created when it is missing.
    pub fn open(root: &Path, ring: Arc<KeyRing>) -> io::Result<Self> {
        private_folder(root)?;
        Ok(Self {
            root: root.to_path_buf(),
            ring,
        })
    }

    /// A fresh random key.
    pub fn new_key() -> String {
        let id = Uuid::new_v4().to_string();
        format!("{}/{id}", &id[..2])
    }

    /// Only keys as made by [`Self::new_key`] name a file, so no key leads out of the folder.
    pub fn path(&self, key: &str) -> Result<PathBuf, StorageError> {
        let (shard, id) = key.split_once('/').ok_or(StorageError::BadKey)?;
        let parsed = Uuid::parse_str(id).map_err(|_| StorageError::BadKey)?;
        if parsed.to_string() != id || shard != &id[..2] {
            return Err(StorageError::BadKey);
        }
        Ok(self.root.join(shard).join(id))
    }

    /// Stores `data`. An existing file is replaced in one step: a crash leaves the old or the
    /// new content, never a part.
    pub async fn put(&self, key: &str, data: &[u8]) -> Result<(), StorageError> {
        self.put_sealed(key, &siphon_crypto::encrypt(&self.ring, data)?)
            .await
    }

    /// [`Self::put`] for content that is encrypted already (from a backup).
    pub async fn put_sealed(&self, key: &str, sealed: &[u8]) -> Result<(), StorageError> {
        let path = self.path(key)?;
        let folder = path.parent().ok_or(StorageError::BadKey)?;
        fs::create_dir_all(folder).await?;
        let part = folder.join(format!("{}.part", Uuid::new_v4()));
        let written = async {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.open(&part).await?;
            file.write_all(sealed).await?;
            file.sync_all().await?;
            fs::rename(&part, &path).await
        }
        .await;
        if written.is_err() {
            let _ = fs::remove_file(&part).await;
        }
        Ok(written?)
    }

    pub async fn get(&self, key: &str) -> Result<Vec<u8>, StorageError> {
        match fs::read(self.path(key)?).await {
            Ok(sealed) => Ok(siphon_crypto::decrypt(&self.ring, &sealed)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(StorageError::NotFound),
            Err(e) => Err(e.into()),
        }
    }

    /// Removes a file; a missing one is fine.
    pub async fn delete(&self, key: &str) -> Result<(), StorageError> {
        match fs::remove_file(self.path(key)?).await {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    pub async fn exists(&self, key: &str) -> Result<bool, StorageError> {
        Ok(fs::try_exists(self.path(key)?).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use siphon_crypto::EncryptionKey;

    fn storage(dir: &Path) -> Storage {
        let ring = KeyRing::default().with_key(EncryptionKey::generate("t"), true);
        Storage::open(dir, Arc::new(ring)).unwrap()
    }

    #[tokio::test]
    async fn files_come_back_and_are_encrypted_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let s = storage(&dir.path().join("files"));
        let key = Storage::new_key();
        assert_eq!(key.len(), 39);
        assert!(!s.exists(&key).await.unwrap());
        s.put(&key, b"signed contract").await.unwrap();
        assert!(s.exists(&key).await.unwrap());
        assert_eq!(s.get(&key).await.unwrap(), b"signed contract");

        let raw = std::fs::read(dir.path().join("files").join(&key)).unwrap();
        assert!(siphon_crypto::is_encrypted(&raw));
        assert!(!raw.windows(8).any(|w| w == b"contract"));

        s.put(&key, b"second version").await.unwrap();
        assert_eq!(s.get(&key).await.unwrap(), b"second version");
        let folder = dir.path().join("files").join(&key[..2]);
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);

        s.delete(&key).await.unwrap();
        assert!(matches!(s.get(&key).await, Err(StorageError::NotFound)));
        s.delete(&key).await.unwrap();
    }

    #[tokio::test]
    async fn keys_cannot_leave_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let s = storage(&dir.path().join("files"));
        std::fs::write(dir.path().join("outside"), b"secret").unwrap();
        for key in [
            "../outside",
            "/etc/passwd",
            "ab/../../outside",
            "",
            "ab/x",
            "zz",
        ] {
            assert!(
                matches!(s.get(key).await, Err(StorageError::BadKey)),
                "{key}"
            );
            assert!(
                matches!(s.put(key, b"x").await, Err(StorageError::BadKey)),
                "{key}"
            );
            assert!(
                matches!(s.delete(key).await, Err(StorageError::BadKey)),
                "{key}"
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_the_server_account_can_read_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let s = storage(&dir.path().join("files"));
        let key = Storage::new_key();
        s.put(&key, b"x").await.unwrap();
        let mode =
            |p: std::path::PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.path().join("files").join(&key)), 0o600);
        assert_eq!(mode(dir.path().join("files")), 0o700);
    }
}
