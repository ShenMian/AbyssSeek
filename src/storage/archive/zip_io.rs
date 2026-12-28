use std::collections::HashSet;
use std::io::{Cursor, Read};

use serde_json::Value;
use zip::{CompressionMethod, ZipArchive};

use super::BackupError;

// ---------------------------------------------------------------------------
// ZIP reading
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(super) struct ArchiveEntry {
    pub(super) index: usize,
    pub(super) path: String,
    pub(super) offset: u64,
}

fn is_zip(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..4] == [0x50, 0x4b, 0x03, 0x04]
}

pub(super) fn validate_entry_path(path: &str) -> Result<(), BackupError> {
    if path.is_empty()
        || path.contains('\\')
        || path.contains('\0')
        || path.as_bytes().get(1) == Some(&b':')
    {
        return Err(BackupError::Incomplete);
    }
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    if trimmed.is_empty()
        || trimmed
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(BackupError::Incomplete);
    }
    Ok(())
}

fn validate_extra(extra: &[u8]) -> Result<(), BackupError> {
    let mut offset = 0;
    while offset < extra.len() {
        if offset + 4 > extra.len() {
            return Err(BackupError::Incomplete);
        }
        let id = u16::from_le_bytes([extra[offset], extra[offset + 1]]);
        let size = u16::from_le_bytes([extra[offset + 2], extra[offset + 3]]) as usize;
        if id == 1 {
            // ZIP64 extended information is not part of the v3 format.
            return Err(BackupError::Incomplete);
        }
        offset += 4 + size;
        if offset > extra.len() {
            return Err(BackupError::Incomplete);
        }
    }
    Ok(())
}

pub(super) struct ZipContents<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    pub(super) entries: Vec<ArchiveEntry>,
}

pub(super) fn open_zip(bytes: &[u8]) -> Result<ZipContents<'_>, BackupError> {
    if !is_zip(bytes) {
        return Err(BackupError::Unrecognized);
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| BackupError::Incomplete)?;
    let count = archive.len();
    let mut entries = Vec::new();
    let mut paths = HashSet::new();
    for index in 0..count {
        let file = archive.by_index(index).map_err(|_| BackupError::Incomplete)?;
        let raw_name = file.name_raw().to_vec();
        let name = std::str::from_utf8(&raw_name).map_err(|_| BackupError::Incomplete)?;
        validate_entry_path(name)?;
        if file.encrypted() {
            return Err(BackupError::Incomplete);
        }
        if !matches!(
            file.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(BackupError::Incomplete);
        }
        if let Some(extra) = file.extra_data() {
            validate_extra(&extra)?;
        }
        if file.size() == u32::MAX as u64 || file.compressed_size() == u32::MAX as u64 {
            return Err(BackupError::Incomplete);
        }
        let is_dir = file.is_dir() || name.ends_with('/');
        let identity = name.strip_suffix('/').unwrap_or(name).to_owned();
        if !paths.insert(identity) || (is_dir && file.size() != 0) {
            return Err(BackupError::Incomplete);
        }
        if !is_dir {
            entries.push(ArchiveEntry {
                index,
                path: name.to_owned(),
                offset: file.header_start(),
            });
        }
    }
    entries.sort_by_key(|entry| entry.offset);
    Ok(ZipContents { archive, entries })
}

pub(super) fn read_entry_json(contents: &mut ZipContents, entry: &ArchiveEntry) -> Result<Value, BackupError> {
    let mut file = contents
        .archive
        .by_index(entry.index)
        .map_err(|_| BackupError::Incomplete)?;
    let mut bytes = Vec::with_capacity(file.size().min(64 * 1024) as usize);
    file.read_to_end(&mut bytes)
        .map_err(|_| BackupError::Incomplete)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| BackupError::InvalidJson)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text).map_err(|_| BackupError::InvalidJson)
}

pub(super) fn read_entry_bytes(contents: &mut ZipContents, entry: &ArchiveEntry) -> Result<Vec<u8>, BackupError> {
    let mut file = contents
        .archive
        .by_index(entry.index)
        .map_err(|_| BackupError::Incomplete)?;
    let mut bytes = Vec::with_capacity(file.size().min(64 * 1024) as usize);
    file.read_to_end(&mut bytes)
        .map_err(|_| BackupError::Incomplete)?;
    Ok(bytes)
}

