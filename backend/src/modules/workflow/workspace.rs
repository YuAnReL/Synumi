use cap_fs_ext::MetadataExt;
use cap_std::{
    ambient_authority,
    fs::{Dir, File, OpenOptions},
};
use std::{
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

pub(super) struct Workspace {
    path: PathBuf,
    dir: Dir,
}

impl Workspace {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: path.into(),
            dir: Dir::open_ambient_dir(path, ambient_authority())?,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn relative_path<'a>(&self, path: &'a str) -> io::Result<&'a Path> {
        let path = Path::new(path);
        let relative = if path.is_absolute() {
            path.strip_prefix(&self.path).unwrap_or(path)
        } else {
            path
        };
        if relative.has_root() || matches!(relative.components().next(), Some(Component::Prefix(_)))
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Path is outside the run workspace",
            ));
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            if relative
                .as_os_str()
                .encode_wide()
                .any(|unit| unit == u16::from(b':'))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Expected a workspace file path",
                ));
            }
        }
        Ok(relative)
    }

    pub fn read(&self, path: &str, limit: usize) -> io::Result<Vec<u8>> {
        let file = self.dir.open(self.relative_path(path)?)?;
        check_file(&file)?;
        read_limited(file, limit)
    }

    pub fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let mut file = self.dir.open_with(
            self.relative_path(path)?,
            OpenOptions::new().write(true).create(true),
        )?;
        check_file(&file)?;
        file.set_len(0)?;
        file.write_all(bytes)
    }
}

fn check_file(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("Expected a regular file"));
    }
    if metadata.nlink() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Files with multiple hard links are outside the workspace policy",
        ));
    }
    Ok(())
}

pub fn read_workspace_file(workspace: &Path, path: &str, limit: usize) -> io::Result<Vec<u8>> {
    Workspace::open(workspace)?.read(path, limit)
}

pub(super) fn read_limited(file: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("File exceeds the size limit"));
    }
    Ok(bytes)
}
