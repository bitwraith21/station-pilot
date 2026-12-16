#![cfg_attr(windows, windows_subsystem = "windows")]
mod audio;
mod dock;
mod graphics;
mod media;
#[cfg(windows)]
mod media_keys;
mod model;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod updates;
mod waveform;
include!("assets.rs");
use std::path::PathBuf;
fn pick(folder: bool) -> Vec<PathBuf> {
    let dialog = rfd::FileDialog::new();
    if folder {
        dialog.pick_folder().into_iter().collect()
    } else {
        dialog
            .add_filter("Audio", media::EXT)
            .pick_files()
            .unwrap_or_default()
    }
}
mod studio;
mod theme;
mod tray;
mod ui;
use std::fs;
fn icon() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../icon.png")).unwrap()
}
fn run() -> Result<(), String> {
    let dir = model::base().join("Native");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("session.lock"))
        .map_err(|e| e.to_string())?;
    if let Err(err) = fs2::FileExt::try_lock_exclusive(&lock) {
        if err.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
            return tray::request_open(&dir)
                .map_err(|e| format!("Could not reopen Station Pilot. {e}"));
        }
        return Err(err.to_string());
    }
    if !dir.join("DockSettings.json").exists() {
        // Copy only the legacy dock configuration and its opaque grants, never the web profile.
        let old = model::base();
        if let Ok(bytes) = fs::read(old.join("DockSettings.json")) {
            if let Ok(entries) = fs::read_dir(old.join("ObsMusicLinks")) {
                let dest = dir.join("ObsMusicLinks");
                fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
                for entry in entries.flatten() {
                    let key = entry.file_name().to_string_lossy().into_owned();
                    if key.len() == 32
                        && key.bytes().all(|b| b.is_ascii_hexdigit())
                        && entry.file_type().is_ok_and(|t| t.is_file())
                        && !dest.join(&key).exists()
                    {
                        fs::copy(entry.path(), dest.join(key)).map_err(|e| e.to_string())?;
                    }
                }
            }
            fs::write(dir.join("DockSettings.json"), bytes).map_err(|e| e.to_string())?;
        }
    }
    let (db, mut profile) = model::Database::open(&dir)?;
    let mode = graphics::Mode::begin(
        &dir,
        profile.settings.hardware_acceleration,
        std::env::args_os().any(|arg| arg == "--reset-graphics"),
    );
    let initialized = std::rc::Rc::new(std::cell::Cell::new(false));
    let ready = initialized.clone();
    #[cfg(target_os = "linux")]
    let original_software = std::env::var_os("LIBGL_ALWAYS_SOFTWARE");
    #[cfg(target_os = "linux")]
    if mode == graphics::Mode::Software {
        std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    }
    let opts = eframe::NativeOptions {
        hardware_acceleration: mode.acceleration(),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1330., 850.])
            .with_min_inner_size([1000., 655.])
            .with_icon(icon()),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    let opts = tray::linux_window(opts);
    let result = eframe::run_native(
        "Station Pilot",
        opts,
        Box::new(move |cc| {
            ready.set(true);
            let saved = mode.ready(&dir, &db, &mut profile);
            theme::install(&cc.egui_ctx, profile.settings.theme);
            let tray = tray::Tray::start(&cc.egui_ctx);
            let mut app = studio::Studio::new(db, profile, tray, dir);
            if mode == graphics::Mode::Recover {
                let message = saved.err().unwrap_or_else(|| {
                    "Restored automatic graphics. Software rendering needs OpenGL 2.0 or newer."
                        .into()
                });
                app.note(format!("{}  {}", message, app.status));
            }
            #[cfg(windows)]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};

                if let Ok(handle) = cc.window_handle() {
                    if let RawWindowHandle::Win32(h) = handle.as_raw() {
                        if let Some(tray) = &mut app.tray {
                            tray.window = Some(h.hwnd);
                        }
                        app.media = media_keys::WindowsMedia::attach(
                            app.tx.clone(),
                            windows::Win32::Foundation::HWND(h.hwnd.get() as _),
                        )
                        .ok();
                    }
                }
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(err) = result {
        if !mode.retry(initialized.get(), &err) {
            return Err(err.to_string());
        }
        // winit cannot reliably create a second event loop in this process.
        // Release the single-instance lock before the clean graphics retry.
        drop(lock);
        let mut retry =
            std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        #[cfg(target_os = "linux")]
        if let Some(value) = original_software {
            retry.env("LIBGL_ALWAYS_SOFTWARE", value);
        } else {
            retry.env_remove("LIBGL_ALWAYS_SOFTWARE");
        }
        retry.arg("--reset-graphics").spawn().map_err(|e|
            format!("{err}\nCould not restart with automatic graphics. {e}\nReopen Station Pilot to retry."))?;
    }
    Ok(())
}
fn main() {
    if let Err(err) = run() {
        eprintln!("{err}");
        rfd::MessageDialog::new()
            .set_title("Station Pilot")
            .set_description(&err)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
