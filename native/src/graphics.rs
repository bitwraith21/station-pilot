//! A bad software driver must not keep the user out of Settings.
use crate::model::{Database, Profile};
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Auto,
    Software,
    Recover,
}

const MARKER: &str = "software-renderer.pending";

impl Mode {
    pub fn begin(dir: &Path, prefer_gpu: bool, reset: bool) -> Self {
        if prefer_gpu {
            return Self::Auto;
        }
        if reset || cfg!(target_os = "macos") {
            return Self::Recover;
        }
        // The session lock is held. A stale marker means the driver crashed or
        // exited before the app creator ran. Never retry that mode in a loop.
        match fs::File::create_new(dir.join(MARKER)) {
            Ok(_) => Self::Software,
            Err(_) => Self::Recover,
        }
    }

    pub fn acceleration(self) -> eframe::HardwareAcceleration {
        // On Linux let Mesa select a software OpenGL driver without also
        // restricting the window system to non-accelerated pixel formats.
        if cfg!(windows) && self == Self::Software {
            eframe::HardwareAcceleration::Off
        } else {
            eframe::HardwareAcceleration::Preferred
        }
    }

    pub fn ready(self, dir: &Path, db: &Database, profile: &mut Profile) -> Result<(), String> {
        if self == Self::Recover {
            profile.settings.hardware_acceleration = true;
            // Only change the failed preference, preserving the rest of the
            // stored JSON, including fields from other builds.
            db.0.execute(
                "UPDATE profile SET data=json_set(data,'$.settings.hardwareAcceleration',json('true')) WHERE id=1",
                [],
            ).map_err(|e| format!("Could not save automatic graphics mode. {e}"))?;
        }
        let _ = fs::remove_file(dir.join(MARKER));
        Ok(())
    }

    pub fn retry(self, initialized: bool, err: &eframe::Error) -> bool {
        self == Self::Software
            && !initialized
            && matches!(
                err,
                eframe::Error::OpenGL(_)
                    | eframe::Error::Glutin(_)
                    | eframe::Error::NoGlutinConfigs(..)
            )
    }
}
