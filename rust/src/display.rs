use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

pub struct HardwareAcceleration {
    software_mode: PathBuf,
}

impl HardwareAcceleration {
    pub fn new(data: &Path) -> Self {
        Self { software_mode: data.join("software-rendering") }
    }

    pub fn enabled(&self) -> bool {
        !fs::symlink_metadata(&self.software_mode).is_ok_and(|entry| entry.is_file())
    }

    pub fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        if enabled {
            return match fs::remove_file(&self.software_mode) {
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }

        let result = fs::File::options().write(true).create_new(true).open(&self.software_mode);
        match result {
            Err(error) if error.kind() == ErrorKind::AlreadyExists && !self.enabled() => Ok(()),
            result => result.map(drop),
        }
    }
}
