use std::{
    fs,
    io::{Error, ErrorKind, SeekFrom},
    path::{Path, PathBuf},
};

use async_fs::File;
use bevy::asset::{AsyncReadExt, AsyncSeekExt};

use super::{ByteSource, ByteSourceError};

/// Asynchronous local file [`ByteSource`] backed by `async_fs`.
///
/// Opens a fresh file handle per read operation so concurrent range reads do not
/// share a mutable seek cursor or contend on a lock.
pub struct FileSource {
    path: PathBuf,
    size: u64,
}

impl FileSource {
    /// Opens a local file synchronously and caches its byte size.
    ///
    /// Designed to be called directly from Bevy systems before spawning async tasks.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ByteSourceError> {
        let path = path.as_ref().to_path_buf();
        let metadata = fs::metadata(&path)?;
        Ok(Self {
            path,
            size: metadata.len(),
        })
    }
}

impl ByteSource for FileSource {
    async fn read_to_end(&self, offset: u64) -> Result<Vec<u8>, ByteSourceError> {
        if offset > self.size {
            return Err(ByteSourceError::Io(Error::new(
                ErrorKind::UnexpectedEof,
                format!("read_to_end({offset}) out of bounds (size {})", self.size),
            )));
        }

        let mut file = File::open(&self.path).await?;
        file.seek(SeekFrom::Start(offset)).await?;

        let remaining = (self.size - offset) as usize;
        let mut buf = Vec::with_capacity(remaining);
        file.take(remaining as u64).read_to_end(&mut buf).await?;

        if buf.len() != remaining {
            return Err(ByteSourceError::Io(Error::new(
                ErrorKind::UnexpectedEof,
                format!(
                    "unexpected EOF in read_to_end({offset}): expected {remaining} bytes, got {}",
                    buf.len()
                ),
            )));
        }

        Ok(buf)
    }

    async fn read_range(&self, offset: u64, length: u64) -> Result<Vec<u8>, ByteSourceError> {
        let end = offset.checked_add(length).ok_or_else(|| {
            ByteSourceError::Io(Error::new(
                ErrorKind::InvalidInput,
                format!("read_range({offset}, {length}) offset overflow"),
            ))
        })?;

        if end > self.size {
            return Err(ByteSourceError::Io(Error::new(
                ErrorKind::UnexpectedEof,
                format!(
                    "read_range({offset}, {length}) out of bounds (size {})",
                    self.size
                ),
            )));
        }

        let mut file = File::open(&self.path).await?;
        file.seek(SeekFrom::Start(offset)).await?;

        let mut buf = vec![0u8; length as usize];
        file.read_exact(&mut buf).await?;
        Ok(buf)
    }

    async fn size(&self) -> Result<Option<u64>, ByteSourceError> {
        Ok(Some(self.size))
    }
}
