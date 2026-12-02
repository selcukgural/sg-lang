//! How `sg` reads the files of a project (choice 2606): `sg.project`, `sg.lock`, `sg.format`
//! and the files of SG, which come with the project and may have been written by anyone, also
//! as a link. A file is read only when it is a file of the disk, never a pipe, a device or a
//! terminal, which would hold `sg` for ever or give it bytes without end; no further than a
//! limit; and, where a folder is given, only when it lies in that folder or below it, also where
//! a link leads, as a file `embed` takes does (choice 1339).

use std::io::Read;
use std::path::{Path, PathBuf};

/// The most bytes a file of SG may have: a program is read whole, and a file of 16 MB is far
/// more than one written by hand.
pub const SOURCE_LIMIT: u64 = 16 << 20;

/// Why a file was not read.
#[derive(Debug)]
pub enum Unread {
    /// There is no file there.
    Missing,
    /// It is a folder, a pipe, a device or a terminal.
    NotAFile,
    /// It has more than the limit, which is given.
    TooLarge(u64),
    /// It lies outside the folder it was looked for in; where it leads, when that can be found.
    Outside(Option<PathBuf>),
    /// The system could not read it.
    Failed(std::io::Error),
}

impl Unread {
    /// Why, in words that follow "cannot read <path>: ".
    pub fn why(&self) -> String {
        match self {
            Unread::Missing => "there is no such file".to_string(),
            Unread::NotAFile => "it is not a file, but a folder, a pipe or a device".to_string(),
            Unread::TooLarge(limit) => format!("it has more than the {} a file of a project may have here", size(*limit)),
            Unread::Outside(Some(leads)) => format!("a link leads it out of the folder it is read in, to {}", shown(leads)),
            Unread::Outside(None) => "where it leads cannot be found".to_string(),
            Unread::Failed(error) => error.to_string(),
        }
    }
}

/// `limit` bytes as a size is said: `1 MB`, `64 KB`.
pub fn size(limit: u64) -> String {
    match limit {
        _ if limit >= 1 << 20 && limit.is_multiple_of(1 << 20) => format!("{} MB", limit >> 20),
        _ if limit >= 1 << 10 && limit.is_multiple_of(1 << 10) => format!("{} KB", limit >> 10),
        _ => format!("{limit} bytes"),
    }
}

/// A path as the system writes it, without Windows' `\\?\`.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(text)
}

/// The bytes of the file at `path`, at most `limit` of them; with `within`, only when the file
/// lies in that folder or below it, also where a link leads.
pub fn read(path: &Path, limit: u64, within: Option<&Path>) -> Result<Vec<u8>, Unread> {
    let file = match crate::sys::open_regular_path(path) {
        Ok(Some(file)) => file,
        Ok(None) => return Err(Unread::NotAFile),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(Unread::Missing),
        Err(_) if path.is_dir() => return Err(Unread::NotAFile),
        Err(error) => return Err(Unread::Failed(error)),
    };
    if let Some(folder) = within {
        lies_within(folder, path)?;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(Unread::Failed)?;
    if bytes.len() as u64 > limit {
        return Err(Unread::TooLarge(limit));
    }
    Ok(bytes)
}

/// The same as text, which is UTF-8.
pub fn read_text(path: &Path, limit: u64, within: Option<&Path>) -> Result<String, String> {
    let bytes = read(path, limit, within).map_err(|unread| format!("cannot read {}: {}", path.display(), unread.why()))?;
    String::from_utf8(bytes).map_err(|_| format!("cannot read {}: it is not UTF-8", path.display()))
}

/// A file of SG: at most `SOURCE_LIMIT` bytes, in `within` when it is given.
pub fn source(path: &Path, within: Option<&Path>) -> Result<String, String> {
    read_text(path, SOURCE_LIMIT, within)
}

/// Whether `path` lies in `folder` or below it, where every link on the way leads.
pub fn lies_within(folder: &Path, path: &Path) -> Result<(), Unread> {
    let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
    match (std::fs::canonicalize(folder), std::fs::canonicalize(path)) {
        (Ok(folder), Ok(found)) if found.starts_with(&folder) => Ok(()),
        (_, found) => Err(Unread::Outside(found.ok())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sg-reading-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_is_read_up_to_its_limit() {
        let dir = folder("limit");
        std::fs::write(dir.join("a"), "12345").unwrap();
        assert_eq!(read(&dir.join("a"), 5, Some(&dir)).unwrap(), b"12345");
        assert!(matches!(read(&dir.join("a"), 4, None), Err(Unread::TooLarge(4))));
        assert!(matches!(read(&dir.join("b"), 4, None), Err(Unread::Missing)));
        assert!(matches!(read(&dir, 4, None), Err(Unread::NotAFile)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_device_or_a_link_out_is_not_read() {
        let dir = folder("device");
        let out = folder("device-out");
        std::fs::write(out.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink("/dev/zero", dir.join("zero")).unwrap();
        std::os::unix::fs::symlink(out.join("secret"), dir.join("secret")).unwrap();
        assert!(matches!(read(&dir.join("zero"), 1 << 20, None), Err(Unread::NotAFile)));
        assert!(matches!(read(&dir.join("secret"), 16, Some(&dir)), Err(Unread::Outside(Some(_)))));
        assert_eq!(read(&dir.join("secret"), 16, None).unwrap(), b"x");
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn sizes_are_said_as_people_say_them() {
        assert_eq!(size(1 << 20), "1 MB");
        assert_eq!(size(64 << 10), "64 KB");
        assert_eq!(size(100), "100 bytes");
    }
}
