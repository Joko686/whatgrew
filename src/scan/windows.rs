//! Lists folders with `NtQueryDirectoryFileEx`, which returns sizes,
//! attributes and file ids in bulk, so that few files have to be opened.
//!
//! What such a listing says about a file was found out by experiment on NTFS:
//! * The allocated size is right for compressed and sparse files.
//! * It is 0 for files packed by `compact /exe` or CompactOS, whose data is in
//!   another stream. Nothing else in the entry gives them away.
//! * It is a copy that NTFS refreshes when a handle is closed or the file is
//!   flushed. A file that a program keeps open can have grown by any amount
//!   since then, and further hard links keep the size they last saw.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_DIRECTORY_FILE, FILE_INFORMATION_CLASS, FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_NO_RECALL,
    FILE_OPEN_REPARSE_POINT, FILE_STAT_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
    FileFullDirectoryInformation, FileIdBothDirectoryInformation, FileIdExtdDirectoryInformation,
    FileStatInformation, NtOpenFile, NtQueryDirectoryFileEx, NtQueryInformationByName,
};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS, OBJ_CASE_INSENSITIVE,
    RtlNtStatusToDosError, STATUS_DELETE_PENDING, STATUS_FILE_DELETED, STATUS_INVALID_INFO_CLASS,
    STATUS_INVALID_PARAMETER, STATUS_NO_MORE_FILES, STATUS_NO_SUCH_FILE, STATUS_NOT_IMPLEMENTED,
    STATUS_NOT_SUPPORTED, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    ExtendedFileIdType, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_128, FILE_ID_DESCRIPTOR,
    FILE_ID_DESCRIPTOR_0, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileIdInfo,
    FileStandardInfo, GetDiskFreeSpaceExW, GetFileInformationByHandleEx,
    GetVolumeInformationByHandleW, OpenFileById, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};
use windows_sys::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows_sys::Win32::System::SystemServices::{
    FILE_SUPPORTS_HARD_LINKS, IO_REPARSE_TAG_MOUNT_POINT,
};

use super::hardlinks::FileId;
use super::walk::{Enter, Folder, Found, SubFolder};
use crate::model::{DiskSpace, Flags, LARGE_FILE, Name, Usage};

/// Set in the tag of reparse points that stand for another path: symbolic
/// links, junctions, mounted volumes. All others are ordinary files and
/// folders that some driver handles, such as cloud and deduplicated files.
const NAME_SURROGATE: u32 = 0x2000_0000;

/// Reading the content of such a file may download it.
const RECALL: u32 =
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_OFFLINE;

/// Leaves out entries that exist only in the cloud, instead of asking the
/// cloud provider to fetch them.
const SL_RETURN_ON_DISK_ENTRIES_ONLY: u32 = 8;

const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

pub struct Dir(OwnedHandle);

/// Opens the root and returns it with the path that the kernel knows it by.
pub fn open_root(root: &Path) -> io::Result<(Dir, OsString)> {
    let text = root.as_os_str().to_string_lossy();
    let mut path = OsString::from(r"\??\");
    // Taken literally, a path has no length limit and may contain names such
    // as `aux` or `x.`, which other programs cannot even open.
    let skip = if text.starts_with(r"\\?\") {
        4
    } else if text.starts_with(r"\\") {
        path.push(r"UNC\");
        2
    } else {
        0
    };
    let wide: Vec<u16> = root.as_os_str().encode_wide().skip(skip).collect();
    path.push(OsString::from_wide(&wide));
    // The root was resolved by the caller. If it still is a reparse point then
    // it is a mounted volume, and its content is what the user asked for.
    let access = FILE_LIST_DIRECTORY | SYNCHRONIZE;
    let dir = nt_open(None, &wide_of(&path), access, FILE_DIRECTORY_FILE)?;
    Ok((Dir(dir), path))
}

/// Opens a subfolder. If it was replaced by a link since it was listed, the
/// link itself is opened, which has no content.
pub fn open(parent: &Folder, name: &OsStr, mount: bool) -> io::Result<Dir> {
    let options = FILE_DIRECTORY_FILE | if mount { 0 } else { FILE_OPEN_REPARSE_POINT };
    let access = FILE_LIST_DIRECTORY | SYNCHRONIZE;
    match &parent.dir {
        Some(dir) => nt_open(Some(&dir.0), &wide_of(name), access, options),
        None => nt_open(None, &wide_of(&join(&parent.path, name)), access, options),
    }
    .map(Dir)
}

pub fn join(folder: &OsStr, name: &OsStr) -> OsString {
    let mut path = OsString::with_capacity(folder.len() + 1 + name.len());
    path.push(folder);
    if !folder.as_encoded_bytes().ends_with(b"\\") {
        path.push("\\");
    }
    path.push(name);
    path
}

pub fn disk_space(root: &Path, _: &Dir) -> Option<DiskSpace> {
    let mut path = wide_of(root.as_os_str());
    path.extend([u16::from(b'\\'), 0]);
    let (mut total, mut free) = (0, 0);
    // SAFETY: `path` ends with a zero, the pointers are valid for writes.
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), null_mut(), &mut total, &mut free) };
    (ok != 0).then_some(DiskSpace { total, free })
}

pub struct Volume {
    serial: u64,
    /// The folder that the volume was entered at.
    pub top: Option<FileId>,
    /// File systems without hard links may reuse or make up file ids.
    has_hard_links: bool,
    handle: Option<OwnedHandle>,
}

impl Volume {
    pub fn of(dir: &Dir) -> Volume {
        let info = query::<FILE_ID_INFO>(&dir.0, FileIdInfo).ok();
        let serial = info.map_or(0, |i| i.VolumeSerialNumber);
        let mut features = 0;
        // SAFETY: the handle is open, unwanted results may be null.
        let known = unsafe {
            GetVolumeInformationByHandleW(
                dir.0.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &mut features,
                null_mut(),
                0,
            )
        };
        Volume {
            serial,
            top: info.and_then(|i| file_id(serial, &i.FileId.Identifier)),
            has_hard_links: known != 0 && features & FILE_SUPPORTS_HARD_LINKS != 0,
            handle: dir.0.try_clone().ok(),
        }
    }

    /// Asks for the current size of a file on this volume.
    pub fn exact(&self, id: FileId) -> Option<Usage> {
        let mut identifier = [0; 16];
        identifier[..8].copy_from_slice(&id.1.to_le_bytes());
        identifier[8..].copy_from_slice(&(id.0 ^ self.serial).to_le_bytes());
        let id = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: ExtendedFileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 {
                ExtendedFileId: FILE_ID_128 { Identifier: identifier },
            },
        };
        let volume = self.handle.as_ref()?.as_raw_handle();
        // SAFETY: the handle is open and `id` is complete for its type.
        let file = unsafe {
            OpenFileById(
                volume,
                &id,
                FILE_READ_ATTRIBUTES,
                SHARE_ALL,
                null(),
                FILE_FLAG_BACKUP_SEMANTICS
                    | FILE_FLAG_OPEN_REPARSE_POINT
                    | FILE_FLAG_OPEN_NO_RECALL,
            )
        };
        if file == INVALID_HANDLE_VALUE {
            return None;
        }
        // SAFETY: the call succeeded, so the handle is valid and ours.
        size_by_handle(&unsafe { OwnedHandle::from_raw_handle(file) }).ok().map(|(usage, _)| usage)
    }
}

/// Combines a 128-bit id with the volume. NTFS leaves the upper half at zero.
/// On ReFS, xor keeps ids distinct within a volume, and a clash across two
/// volumes would need related random serial numbers.
fn file_id(serial: u64, id: &[u8]) -> Option<FileId> {
    let low = u64_at(id, 0)?;
    let high = u64_at(id, 8).unwrap_or(0);
    // Both values mean "no id" on some network drives.
    (low != 0 && low != u64::MAX).then_some((serial ^ high, low))
}

/// Where the fields that differ between the listing formats are.
struct Layout {
    class: FILE_INFORMATION_CLASS,
    tag: usize,
    id: std::ops::Range<usize>,
    name: usize,
}

/// From best to most widely supported. FAT drives and old network servers
/// only know the later ones.
const LAYOUTS: [Layout; 3] = [
    Layout { class: FileIdExtdDirectoryInformation, tag: 68, id: 72..88, name: 88 },
    Layout { class: FileIdBothDirectoryInformation, tag: 64, id: 96..104, name: 104 },
    Layout { class: FileFullDirectoryInformation, tag: 64, id: 0..0, name: 68 },
];

/// The kernel wants the entries aligned. Network drives refuse larger buffers.
#[repr(C, align(8))]
struct Buffer([u8; 64 * 1024]);

/// Lists folders of one volume, reusing its buffers.
pub struct Lister {
    buffer: Box<Buffer>,
    layout: usize,
    wide: Vec<u16>,
    name: Vec<u8>,
}

impl Lister {
    pub fn new() -> Self {
        Lister {
            buffer: Box::new(Buffer([0; 64 * 1024])),
            layout: 0,
            wide: Vec::new(),
            name: Vec::new(),
        }
    }

    pub fn list(
        &mut self,
        dir: &mut Dir,
        volume: &Volume,
        cross: bool,
        found: &mut Found,
    ) -> io::Result<()> {
        let mut started = false;
        loop {
            match self.fill(dir) {
                0.. => {}
                STATUS_NO_MORE_FILES | STATUS_NO_SUCH_FILE => return Ok(()),
                STATUS_INVALID_INFO_CLASS
                | STATUS_INVALID_PARAMETER
                | STATUS_NOT_IMPLEMENTED
                | STATUS_NOT_SUPPORTED
                    if !started && self.layout + 1 < LAYOUTS.len() =>
                {
                    self.layout += 1;
                    continue;
                }
                status => return Err(error(status)),
            }
            started = true;
            let mut at = 0;
            loop {
                let Some(next) = self.entry(dir, volume, cross, at, found) else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                if next == 0 {
                    break;
                }
                at += next;
            }
        }
    }

    fn fill(&mut self, dir: &Dir) -> NTSTATUS {
        let mut io_status = IO_STATUS_BLOCK::default();
        // SAFETY: the handle is open and synchronous, so the buffer is no
        // longer in use when the call returns.
        unsafe {
            NtQueryDirectoryFileEx(
                dir.0.as_raw_handle(),
                null_mut(),
                None,
                null(),
                &mut io_status,
                self.buffer.0.as_mut_ptr().cast(),
                self.buffer.0.len() as u32,
                LAYOUTS[self.layout].class,
                SL_RETURN_ON_DISK_ENTRIES_ONLY,
                null(),
            )
        }
    }

    /// Reads the entry at `at` and returns the distance to the next one, or
    /// 0 for the last. `None` means that the entry makes no sense.
    fn entry(
        &mut self,
        dir: &Dir,
        volume: &Volume,
        cross: bool,
        at: usize,
        found: &mut Found,
    ) -> Option<usize> {
        let layout = &LAYOUTS[self.layout];
        let entry = self.buffer.0.get(at..)?;
        let next = u32_at(entry, 0)? as usize;
        let name_len = u32_at(entry, 60)? as usize;
        let name = entry.get(layout.name..)?.get(..name_len)?;
        self.wide.clear();
        self.wide.extend(name.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit)));
        const DOT: u16 = b'.' as u16;
        if matches!(self.wide[..], [] | [DOT] | [DOT, DOT]) {
            return Some(next);
        }

        let attributes = u32_at(entry, 56)?;
        let is_reparse = attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        let tag = if is_reparse { u32_at(entry, layout.tag)? } else { 0 };
        let mut id = file_id(volume.serial, entry.get(layout.id.clone())?);
        let is_link = tag & NAME_SURROGATE != 0;

        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            let mut enter = Enter::Yes;
            if is_link {
                if tag != IO_REPARSE_TAG_MOUNT_POINT || !is_mounted_volume(dir, &self.wide) {
                    found.stats.links += 1;
                    return Some(next);
                }
                enter = if cross { Enter::Mount } else { Enter::No(Flags::OTHER_FS) };
                found.stats.links += u64::from(!cross);
            }
            let name = OsString::from_wide(&self.wide);
            found.folders.push(SubFolder { label: Name::from_os(&name), name, id, enter });
            return Some(next);
        }
        if is_link {
            found.stats.links += 1;
            return Some(next);
        }

        let mut usage = Usage { logical: u64_at(entry, 40)?, alloc: u64_at(entry, 48)?, files: 1 };
        let recall = attributes & RECALL != 0;
        if recall && usage.alloc == 0 && usage.logical > 0 {
            found.stats.cloud_only += 1;
        }
        let packed = usage.alloc == 0
            && usage.logical > 0
            && !is_reparse
            && attributes & FILE_ATTRIBUTE_SPARSE_FILE == 0;
        // Files that are empty in the listing are often just being written.
        let maybe_stale = usage.logical.max(usage.alloc) >= LARGE_FILE || usage.logical == 0;
        if !recall && (packed || maybe_stale && !is_reparse) {
            match current_size(dir, &self.wide) {
                Ok((exact, links)) => {
                    usage = exact;
                    id = id.filter(|_| links > 1);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(next),
                Err(_) if packed => found.flags.insert(Flags::INCOMPLETE),
                // What the listing says is still the best answer.
                Err(_) => {}
            }
        }
        self.name.clear();
        encode(&self.wide, &mut self.name);
        found.file(&self.name, id.filter(|_| volume.has_hard_links), usage);
        Some(next)
    }
}

/// The bytes that [`Name::from_wide`] gives, without an allocation for the
/// most common names.
fn encode(wide: &[u16], out: &mut Vec<u8>) {
    if wide.iter().all(|&u| u < 0x80) {
        out.extend(wide.iter().map(|&u| u as u8));
    } else {
        out.extend_from_slice(Name::from_wide(wide.iter().copied()).as_bytes());
    }
}

/// Volumes mounted in a folder and junctions share a tag. The target of a
/// mounted volume is the top of a volume, given by its unique name.
fn is_mounted_volume(dir: &Dir, name: &[u16]) -> bool {
    let options = FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT;
    let access = FILE_READ_ATTRIBUTES | SYNCHRONIZE;
    let Ok(link) = nt_open(Some(&dir.0), name, access, options) else { return false };
    let mut data = [0u8; 16 * 1024];
    let mut len = 0;
    // SAFETY: the handle is open and synchronous, `data` is valid for writes.
    let ok = unsafe {
        DeviceIoControl(
            link.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            null(),
            0,
            data.as_mut_ptr().cast(),
            data.len() as u32,
            &mut len,
            null_mut(),
        )
    };
    // Tag, data length, reserved, then offset and length of the target.
    let field = |at| u16::from_le_bytes([data[at], data[at + 1]]) as usize;
    let target = data.get(16 + field(8)..).and_then(|d| d.get(..field(10)));
    let Some(target) = target.filter(|_| ok != 0) else { return false };
    let target: Vec<u16> =
        target.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let target = String::from_utf16_lossy(&target);
    let inside = target.strip_prefix(r"\??\Volume{").and_then(|t| t.split_once('}'));
    inside.is_some_and(|(_, below)| matches!(below, "" | "\\"))
}

/// Asks for the size of a file and its number of links, not trusting the copy
/// in the folder. The first way needs no handle and is several times faster,
/// but not every file system supports it.
fn current_size(dir: &Dir, name: &[u16]) -> io::Result<(Usage, u32)> {
    let mut info = FILE_STAT_INFORMATION::default();
    let mut io_status = IO_STATUS_BLOCK::default();
    let status = with_attributes(Some(&dir.0), name, |attributes| {
        // SAFETY: `attributes` is valid during the call, `info` is the struct
        // that belongs to the class.
        unsafe {
            NtQueryInformationByName(
                attributes,
                &mut io_status,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                FileStatInformation,
            )
        }
    })?;
    if status >= 0 {
        return Ok((usage(info.AllocationSize, info.EndOfFile), info.NumberOfLinks));
    }
    let error = error(status);
    if error.kind() == io::ErrorKind::NotFound {
        return Err(error);
    }
    size_by_handle(&nt_open(Some(&dir.0), name, FILE_READ_ATTRIBUTES, FILE_OPEN_REPARSE_POINT)?)
}

fn size_by_handle(file: &OwnedHandle) -> io::Result<(Usage, u32)> {
    let info = query::<FILE_STANDARD_INFO>(file, FileStandardInfo)?;
    Ok((usage(info.AllocationSize, info.EndOfFile), info.NumberOfLinks))
}

fn usage(alloc: i64, logical: i64) -> Usage {
    let positive = |n: i64| u64::try_from(n).unwrap_or(0);
    Usage { alloc: positive(alloc), logical: positive(logical), files: 1 }
}

/// `T` must be the plain struct that belongs to `class`.
fn query<T: Default>(file: &OwnedHandle, class: i32) -> io::Result<T> {
    let mut info = T::default();
    let out: *mut c_void = (&raw mut info).cast();
    // SAFETY: the handle is open, `out` is valid for writes of the given size,
    // and all structs used here are integers for which any bytes are valid.
    let ok = unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle(), class, out, size_of::<T>() as u32)
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(info) }
}

/// Opens a file or folder by its path below `parent`, or by its full path,
/// without recalling content from the cloud.
fn nt_open(
    parent: Option<&OwnedHandle>,
    path: &[u16],
    access: u32,
    options: u32,
) -> io::Result<OwnedHandle> {
    let sync = if access & SYNCHRONIZE == 0 { 0 } else { FILE_SYNCHRONOUS_IO_NONALERT };
    // The kernel rejects this flag for folders, which have no content anyway.
    let no_recall = if options & FILE_DIRECTORY_FILE == 0 { FILE_OPEN_NO_RECALL } else { 0 };
    let options = options | sync | no_recall | FILE_OPEN_FOR_BACKUP_INTENT;
    let mut handle: HANDLE = null_mut();
    let mut io_status = IO_STATUS_BLOCK::default();
    let status = with_attributes(parent, path, |attributes| {
        // SAFETY: all pointers are valid during the call.
        unsafe { NtOpenFile(&mut handle, access, attributes, &mut io_status, SHARE_ALL, options) }
    })?;
    if status < 0 {
        return Err(error(status));
    }
    // SAFETY: the call succeeded, so the handle is valid and ours.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Passes a path to the kernel, relative to `parent` if there is one.
fn with_attributes(
    parent: Option<&OwnedHandle>,
    path: &[u16],
    call: impl FnOnce(&OBJECT_ATTRIBUTES) -> NTSTATUS,
) -> io::Result<NTSTATUS> {
    let too_long = |_| io::Error::from(io::ErrorKind::InvalidFilename);
    let bytes = u16::try_from(size_of_val(path)).map_err(too_long)?;
    let name =
        UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: path.as_ptr().cast_mut() };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.map_or(null_mut(), |p| p.as_raw_handle()),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    Ok(call(&attributes))
}

fn error(status: NTSTATUS) -> io::Error {
    let code = match status {
        // Would otherwise become "access denied".
        STATUS_DELETE_PENDING | STATUS_FILE_DELETED => ERROR_FILE_NOT_FOUND,
        // SAFETY: a pure conversion.
        _ => unsafe { RtlNtStatusToDosError(status) },
    };
    io::Error::from_raw_os_error(code as i32)
}

fn wide_of(text: &OsStr) -> Vec<u16> {
    text.encode_wide().collect()
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NTFS answers in all formats, so those for other file systems can be
    /// checked without one.
    #[test]
    fn all_layouts_say_the_same() {
        let temp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(temp.path()).unwrap();
        for (name, len) in [("a", 5_000), ("ü🦀", 3), ("large", LARGE_FILE as usize)] {
            std::fs::write(root.join(name), vec![1; len]).unwrap();
            std::fs::create_dir(root.join(format!("{name} folder"))).unwrap();
        }
        std::fs::hard_link(root.join("a"), root.join("b")).unwrap();

        let list = |layout| {
            let (mut dir, _) = open_root(&root).unwrap();
            let volume = Volume::of(&dir);
            let mut found = Found::default();
            let mut lister = Lister { layout, ..Lister::new() };
            lister.list(&mut dir, &volume, false, &mut found).unwrap();
            assert_eq!(lister.layout, layout);
            let folders: Vec<_> = found.folders.iter().map(|f| (f.name.clone(), f.id)).collect();
            let mut tree = crate::model::TreeBuilder::new();
            let links = found.candidates.count(&mut tree, |_| None);
            (found.seen, folders, links)
        };
        let best = list(0);
        assert_eq!((best.0.files, best.1.len(), best.2), (4, 3, 1));
        assert_eq!(list(1), best);
        // The last one has no ids to recognize links with.
        let (seen, folders, links) = list(2);
        assert_eq!((seen, links), (best.0, 0));
        assert!(folders.iter().zip(&best.1).all(|(a, b)| a.0 == b.0 && a.1.is_none()));
    }

    #[test]
    fn short_entries_and_missing_ids() {
        assert_eq!(u32_at(&[0; 7], 4), None);
        assert_eq!(u64_at(&[0; 7], 0), None);
        assert_eq!(file_id(1, &[]), None);
        assert_eq!(file_id(1, &[0; 16]), None);
        assert_eq!(file_id(1, &[0xFF; 8]), None);
        assert_eq!(file_id(1, &[2, 0, 0, 0, 0, 0, 0, 0]), Some((1, 2)));
    }
}
