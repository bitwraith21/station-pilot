use eframe::egui::Context;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    Open = 1,
    Quit = 2,
}

// Coalesce repeated clicks. Once Quit is requested a delayed Open must not cancel it.
#[derive(Default)]
struct Pending(AtomicU8);
impl Pending {
    fn send(&self, action: Action, ctx: &Context) {
        self.0.fetch_max(action as u8, Ordering::Release);
        ctx.request_repaint();
    }
    fn take(&self) -> Option<Action> {
        match self.0.swap(0, Ordering::Acquire) {
            1 => Some(Action::Open),
            2 => Some(Action::Quit),
            _ => None,
        }
    }
}

pub struct Tray {
    pending: Arc<Pending>,
    #[cfg(windows)]
    timer: Option<HiddenTimer>,
    #[cfg(windows)]
    pub window: Option<std::num::NonZeroIsize>,
    #[cfg(not(target_os = "linux"))]
    _icon: TrayIcon,
    #[cfg(target_os = "linux")]
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Tray {
    pub fn start(ctx: &Context) -> Option<Self> {
        let pending = Arc::new(Pending::default());
        let events = pending.clone();
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.as_ref() {
            "show" => events.send(Action::Open, &wake),
            "quit" => events.send(Action::Quit, &wake),
            _ => {}
        }));
        #[cfg(windows)]
        {
            use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
            let events = pending.clone();
            let wake = ctx.clone();
            TrayIconEvent::set_event_handler(Some(move |event| {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    events.send(Action::Open, &wake);
                }
            }));
        }
        #[cfg(not(target_os = "linux"))]
        return Some(Self {
            pending,
            #[cfg(windows)]
            timer: None,
            #[cfg(windows)]
            window: None,
            _icon: build_icon()?,
        });

        // AppIndicator needs a continuously running GTK loop, including when the
        // compositor has stopped drawing the main window. Own all GTK objects here.
        #[cfg(target_os = "linux")]
        {
            let (ready, started) = std::sync::mpsc::sync_channel(1);
            let theme_ctx = ctx.clone();
            let worker = std::thread::Builder::new()
                .name("station-tray".into())
                .spawn(move || {
                    if gtk::init().is_err() {
                        return;
                    }
                    crate::theme::watch_linux(theme_ctx);
                    let Some(_icon) = build_icon() else {
                        return;
                    };
                    if ready.send(()).is_ok() {
                        gtk::main();
                    }
                })
                .ok()?;
            started.recv_timeout(Duration::from_secs(3)).ok()?;
            Some(Self {
                pending,
                worker: Some(worker),
            })
        }
    }

    pub fn take(&self) -> Option<Action> {
        self.pending.take()
    }
}

// winit requests an internal paint, which Windows can suppress for hidden
// windows. Drive the same frame loop in the tray so the scheduler, transport
// and menu commands still run. WM_TIMER coalesces if the UI thread is busy.
#[cfg(windows)]
struct HiddenTimer(isize);
#[cfg(windows)]
impl HiddenTimer {
    const ID: usize = 0x53504c54;
    unsafe extern "system" fn wake(hwnd: isize, _: u32, _: usize, _: u32) {
        // SAFETY: Windows passes the window that owns this UI-thread timer.
        unsafe {
            PostMessageW(hwnd, 0x000f /* WM_PAINT */, 0, 0);
        }
    }
}
#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn SetTimer(
        hwnd: isize,
        id: usize,
        ms: u32,
        callback: unsafe extern "system" fn(isize, u32, usize, u32),
    ) -> usize;
    fn KillTimer(hwnd: isize, id: usize) -> i32;
    fn PostMessageW(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> i32;
}
#[cfg(windows)]
impl Tray {
    pub fn start_timer(&mut self) -> bool {
        let Some(window) = self.window else {
            return false;
        };
        let hwnd = window.get();
        if self.timer.is_none() {
            // SAFETY: called by the window owner on its thread. The callback is static.
            if unsafe { SetTimer(hwnd, HiddenTimer::ID, 100, HiddenTimer::wake) } == 0 {
                return false;
            }
            self.timer = Some(HiddenTimer(hwnd));
        }
        true
    }
    pub fn stop_timer(&mut self) {
        self.timer = None;
    }
}
#[cfg(windows)]
impl Drop for HiddenTimer {
    fn drop(&mut self) {
        // SAFETY: the timer belongs to this window and is removed on its UI thread.
        unsafe {
            KillTimer(self.0, Self::ID);
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Tray {
    fn drop(&mut self) {
        gtk::glib::idle_add_once(gtk::main_quit);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn build_icon() -> Option<TrayIcon> {
    let ico = crate::icon();
    let image = Icon::from_rgba(ico.rgba, ico.width, ico.height).ok()?;
    let menu = Menu::new();
    let show = MenuItem::with_id("show", "Open Station Pilot", true, None);
    let quit = MenuItem::with_id("quit", "Quit Station Pilot", true, None);
    menu.append_items(&[&show, &quit]).ok()?;
    let builder = TrayIconBuilder::new()
        .with_icon(image)
        .with_menu(Box::new(menu))
        .with_menu_on_right_click(true)
        .with_tooltip("Station Pilot");
    #[cfg(windows)]
    let builder = builder.with_menu_on_left_click(false);
    builder.build().ok()
}

// A second launch wakes the existing session even on desktops without a tray host.
// No listening port or user-supplied command is involved.
const OPEN: &str = "open-window.request";
pub fn request_open(dir: &Path) -> io::Result<()> {
    match fs::File::create_new(dir.join(OPEN)) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}
pub struct Activation {
    path: PathBuf,
    next: Instant,
}
impl Activation {
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(OPEN),
            next: Instant::now(),
        }
    }
    pub fn take(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next {
            return false;
        }
        self.next = now + Duration::from_millis(400);
        self.path.exists() && fs::remove_file(&self.path).is_ok()
    }
}

#[cfg(target_os = "linux")]
thread_local! {
    static X11: Option<(x11rb::rust_connection::RustConnection, usize)> =
        std::env::var_os("DISPLAY").and_then(|_| x11rb::connect(None).ok());
}

#[cfg(target_os = "linux")]
pub fn linux_window(mut opts: eframe::NativeOptions) -> eframe::NativeOptions {
    // winit cannot hide, unminimize or focus native Wayland windows. Use
    // XWayland when available and preserve native Wayland on Wayland-only hosts.
    if X11.with(Option::is_some) {
        opts.event_loop_builder = Some(Box::new(|event_loop| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            event_loop.with_x11();
        }));
    } else {
        opts.viewport = opts.viewport.with_app_id("station-pilot-native");
    }
    opts
}

#[cfg(target_os = "linux")]
pub fn wayland_only() -> bool {
    X11.with(Option::is_none)
}

// X11 reports physical root coordinates. Avoid GTK calls on the rendering thread.
#[cfg(target_os = "linux")]
pub fn cursor() -> Option<eframe::egui::Pos2> {
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
    X11.with(|x| {
        let (connection, screen) = x.as_ref()?;
        let root = connection.setup().roots.get(*screen)?.root;
        let pointer = connection.query_pointer(root).ok()?.reply().ok()?;
        Some(eframe::egui::pos2(
            pointer.root_x as f32,
            pointer.root_y as f32,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_wins_over_repeated_open_and_wakes_gui() {
        let ctx = Context::default();
        let pending = Pending::default();
        pending.send(Action::Open, &ctx);
        pending.send(Action::Quit, &ctx);
        pending.send(Action::Open, &ctx);
        assert_eq!(pending.take(), Some(Action::Quit));
        assert_eq!(pending.take(), None);
    }

    #[test]
    fn relaunches_coalesce_without_starting_another_player() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let mut activation = Activation::new(&dir);
        request_open(&dir).unwrap();
        request_open(&dir).unwrap();
        assert!(activation.take());
        assert!(!dir.join(OPEN).exists());
        fs::remove_dir(dir).unwrap();
    }
}
