use crate::{
    audio::*,
    dock::{Command, Dock},
    media,
    model::*,
};
use chrono::Local;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui::{Context, Rect, TextureHandle};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::PathBuf,
    sync::{atomic::Ordering, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Copy, PartialEq)]
pub enum Target {
    #[default]
    Library,
    Queue(usize),
    Deck(usize),
}
pub struct Preview {
    pub tracks: Vec<Track>,
    pub duplicates: usize,
    pub errors: usize,
    pub target: Target,
    pub reverse: bool,
    pub search: String,
}
pub enum Notice {
    #[cfg(windows)]
    Transport(bool),
    #[cfg(windows)]
    Update(Result<Option<String>, String>),
    #[cfg(windows)]
    Installer(Result<PathBuf, String>),
    Scan(Preview),
    Info(String),
    Restore(Profile, HashSet<String>),
    Published,
}
#[derive(Default)]
pub struct View {
    pub wave: crate::waveform::Waveform,
    pub track: Option<Track>,
    pub cover: Option<TextureHandle>,
    pub pos: f64,
    pub duration: f64,
    pub playing: bool,
    pub ready: bool,
    pub failed: bool,
    pub speed: f64,
    pub trim: f32,
    pub angle: Option<f32>,
    pub scratch: f64,
    pending: Option<Pending>,
    rotation_failures: usize,
    pub fading: Option<Fade>,
    end_ms: Option<i64>,
    cue_start: f64,
    // A preloaded song still belongs to the queue until playback begins.
    pub reserved: bool,
    retiring: bool,
    revealed: Option<Instant>,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Take,
    Auto,
    Preload,
}
struct Pending {
    id: String,
    dest: usize,
    mode: Mode,
    cue: f64,
    source: Option<Arc<media::Stream>>,
    queued: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(src) = &self.source {
            src.cancel();
        }
    }
}
// Stop markers have an arrival time but no automatic restart time.
#[cfg(test)]
pub fn queue_starts(profile: &Profile, view: &mut View, now_ms: i64) -> Vec<Option<i64>> {
    queue_starts_with_cue(profile, view, None, now_ms)
}
pub fn queue_starts_with_cue(
    profile: &Profile,
    view: &mut View,
    standby: Option<&View>,
    now_ms: i64,
) -> Vec<Option<i64>> {
    let mut end = view.estimated_end(now_ms);
    let mut length = view.playout_length();
    let standby = standby.filter(|v| v.track.is_some() && !v.playing && !v.failed && !v.retiring);
    if let Some(cue) =
        standby.filter(|v| !v.reserved && profile.queue.first().is_some_and(|k| !k.is_empty()))
    {
        let fade = (profile.settings.fade as f64)
            .min(length * 0.49)
            .min(cue.remaining() * 0.49);
        length = cue.remaining();
        end = end.filter(|_| length > 0.).map(|ms| {
            (ms - (fade * 1000.).round() as i64).max(now_ms) + (length * 1000.).round() as i64
        });
    }
    let mut starts = Vec::with_capacity(profile.queue.len());
    for key in &profile.queue {
        let track = profile.tracks.get(key);
        let skip = view
            .pending
            .as_ref()
            .filter(|p| starts.is_empty() && p.queued && &p.id == key)
            .map_or(0., |p| p.cue);
        let next = if let Some(cue) = standby.filter(|v| v.reserved && starts.is_empty()) {
            cue.remaining()
        } else {
            track.map_or(0., |t| (t.duration - skip).max(0.))
        };
        let fade = if key.is_empty() {
            0.
        } else {
            (profile.settings.fade as f64)
                .min(length * 0.49)
                .min(if next > 0. {
                    next * 0.49
                } else {
                    f64::INFINITY
                })
        };
        let start = end.map(|ms| (ms - (fade * 1000.).round() as i64).max(now_ms));
        starts.push(start);
        end = if next > 0. {
            start.map(|ms| ms + (next * 1000.).round() as i64)
        } else {
            None
        };
        length = next;
    }
    starts
}
impl View {
    pub fn empty() -> Self {
        Self {
            speed: 1.,
            ..Default::default()
        }
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.fading.is_some()
    }
    pub fn fade_opacity(&self) -> f32 {
        if let Some(f) = self.fading.filter(|f| !f.incoming) {
            return f.level;
        }
        self.revealed
            .map_or(1., |t| (t.elapsed().as_secs_f32() / 0.32).min(1.))
    }
    pub fn preparing(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.mode == Mode::Take)
    }
    fn playout_length(&self) -> f64 {
        (self.duration - self.cue_start.min(self.pos)).max(0.) / self.speed.max(0.01)
    }
    fn remaining(&self) -> f64 {
        (self.duration - self.pos).max(0.) / self.speed.max(0.01)
    }
    // A stable absolute end time prevents the audio block clock and the UI
    // clock from rounding in opposite directions at a second boundary.
    pub fn estimated_end(&mut self, now_ms: i64) -> Option<i64> {
        if !self.playing {
            // Preview the queue as if Play were pressed now. Never anchor a
            // paused estimate, even when playback resumes within one frame.
            self.end_ms = None;
            if self.track.is_none() || self.failed {
                return Some(now_ms);
            }
        }
        if self.duration <= 0. || self.speed <= 0. {
            self.end_ms = None;
            return None;
        }
        let predicted =
            now_ms + (((self.duration - self.pos).max(0.) / self.speed) * 1000.).round() as i64;
        if !self.playing {
            return Some(predicted);
        }
        if self.end_ms.is_none_or(|end| end.abs_diff(predicted) > 150) {
            self.end_ms = Some(predicted);
        }
        self.end_ms
    }
}

#[derive(Default, Clone, PartialEq)]
pub enum Panel {
    #[default]
    None,
    Settings,
    Processor,
    Output,
    Schedule,
    Edit,
    Import,
    Restore,
    Remove,
    Eject(usize, String),
    Close,
    Category,
}
// Time belongs to the whole queue so the pointer can move between rows.
#[derive(Default)]
pub struct QueueHover(Option<f64>);
impl QueueHover {
    pub fn reset(&mut self) {
        self.0 = None;
    }
    pub fn insertion_enabled(&mut self, now: f64, seconds: f32, reorder: bool) -> bool {
        reorder || now - *self.0.get_or_insert(now) >= seconds as f64
    }
}
pub struct Studio {
    #[cfg(windows)]
    pub media: Option<crate::media_keys::WindowsMedia>,
    #[cfg(windows)]
    media_last: Option<crate::media_keys::Playback>,
    #[cfg(windows)]
    pub update: Option<String>,
    #[cfg(windows)]
    pub fetching: bool,
    pub data: Profile,
    pub db: Database,
    pub mixer: Arc<Mutex<Mixer>>,
    pub output: Option<Output>,
    pub devices: Vec<String>,
    pub device: String,
    pub views: [View; 2],
    pub active: usize,
    pub balance: f32,
    pub peaks: [f32; 3],
    pub status: String,
    pub tab: usize,
    pub query: String,
    pub selected: HashSet<String>,
    pub selected_q: BTreeSet<usize>,
    pub folder: Option<PathBuf>,
    pub category: String,
    pub new_cat: String,
    pub edit: Track,
    pub event: Event,
    pub event_index: Option<usize>,
    pub song_query: String,
    pub preview: Option<Preview>,
    pub restore: Option<Profile>,
    pub missing: HashSet<String>,
    pub panel: Panel,
    pub tx: Sender<Notice>,
    rx: Receiver<Notice>,
    pub scanning: bool,
    pub dock: Dock,
    pub dock_status: Value,
    pub port: String,
    pub share: bool,
    pub enabled: bool,
    pub close_action: String,
    pub tray: Option<crate::tray::Tray>,
    pub activation: crate::tray::Activation,
    pub quitting: bool,
    pub hidden: bool,
    pub dirty: bool,
    pub sync: bool,
    pub last_save: Instant,
    pub last_min: i64,
    pub last_donate: Instant,
    pub donate: bool,
    pub deck_rects: [Rect; 2],
    pub queue_rect: Rect,
    pub over: Option<(usize, Rect)>,
    pub queue_hover: QueueHover,
    pub dragging: Option<(Vec<String>, Vec<usize>)>,
    pub toast_at: Instant,
    pub presets: Vec<(String, Processor)>,
    pub listed: Vec<String>,
    pub filter_key: String,
    pub invalid: bool,
    pub pending_remove: Vec<String>,
    pub updating: bool,
    pub last_click: Option<String>,
    pub last_q: Option<usize>,
    pub history_filter: String,
}
impl Studio {
    pub fn new(db: Database, data: Profile, tray: Option<crate::tray::Tray>, dir: PathBuf) -> Self {
        let mut mix = Mixer::default();
        mix.config = data.settings.mix(0.);
        let mixer = Arc::new(Mutex::new(mix));
        let device = data.settings.device.clone();
        let mut status = "Ready for playout".to_string();
        let output = Output::open(mixer.clone(), &device)
            .map_err(|e| status = e)
            .ok();
        let activation = crate::tray::Activation::new(&dir);
        let dock = Dock::attach(dir, tray.is_some());
        let v = dock.execute(Command::Status).unwrap();
        let enabled = v["enabled"] == true;
        let share = v["shared"] == true;
        let port = if v["port"] == 0 {
            String::new()
        } else {
            v["port"].to_string()
        };
        let close_action = v["closeAction"].as_str().unwrap_or("ask").to_string();
        if let Some(e) = v["error"].as_str() {
            status = e.into()
        }
        let (tx, rx) = unbounded();
        let mut app = Self {
            #[cfg(windows)]
            media: None,
            #[cfg(windows)]
            media_last: None,
            #[cfg(windows)]
            update: None,
            #[cfg(windows)]
            fetching: false,
            data,
            db,
            mixer,
            output,
            devices: vec![],
            device,
            views: std::array::from_fn(|_| View {
                speed: 1.,
                ..Default::default()
            }),
            active: 0,
            balance: 0.,
            peaks: [0.; 3],
            status,
            tab: 0,
            query: String::new(),
            selected: Default::default(),
            selected_q: Default::default(),
            folder: None,
            category: String::new(),
            new_cat: String::new(),
            edit: Track::default(),
            event: Event::default(),
            event_index: None,
            song_query: String::new(),
            preview: None,
            restore: None,
            missing: HashSet::new(),
            panel: Panel::None,
            tx,
            rx,
            scanning: false,
            dock,
            dock_status: v,
            port,
            share,
            enabled,
            close_action,
            tray,
            activation,
            quitting: false,
            hidden: false,
            dirty: false,
            sync: true,
            last_save: Instant::now(),
            last_min: 0,
            last_donate: Instant::now(),
            donate: false,
            deck_rects: [Rect::NOTHING; 2],
            queue_rect: Rect::NOTHING,
            over: None,
            queue_hover: QueueHover::default(),
            dragging: None,
            toast_at: Instant::now(),
            presets: presets(),
            listed: vec![],
            filter_key: String::new(),
            invalid: true,
            pending_remove: vec![],
            updating: false,
            last_click: None,
            last_q: None,
            history_filter: String::new(),
        };
        app.publish();
        #[cfg(windows)]
        if app.data.settings.check_updates {
            app.check_update()
        }
        app
    }
    #[cfg(windows)]
    pub fn check_update(&mut self) {
        if self.fetching {
            return;
        }
        self.fetching = true;
        let tx = self.tx.clone();
        self.note("Checking GitHub Releases…");
        thread::spawn(move || {
            let _ = tx.send(Notice::Update(
                crate::updates::check().map_err(|e| e.to_string()),
            ));
        });
    }
    pub fn note(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.toast_at = Instant::now()
    }
    pub fn log(&mut self, s: impl Into<String>) {
        let now = Local::now();
        let s = s.into();
        self.data.history.insert(
            0,
            format!(
                "{} {}   {}",
                date(now, &self.data.settings),
                clock(now, &self.data.settings),
                s
            ),
        );
        self.data.history.truncate(10000);
        self.dirty = true;
    }
    pub fn changed(&mut self) {
        self.dirty = true;
        self.invalid = true;
        self.sync = true;
    }
    pub fn save(&mut self) {
        if self.dirty {
            if let Err(e) = self.db.save(&self.data) {
                self.note(format!("Could not save profile: {e}"))
            } else {
                self.dirty = false
            }
        }
        self.last_save = Instant::now();
        self.publish();
    }
    pub fn publish(&mut self) {
        if self.updating || !self.sync {
            return;
        }
        self.sync = false;
        if self.dock_status["enabled"] != true || self.dock_status["shared"] != true {
            return;
        }
        self.updating = true;
        let dock = self.dock.clone();
        let snapshot = self.data.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = dock.execute(Command::Publish { snapshot });
            let _ = tx.send(Notice::Published);
        });
    }
    pub fn link(&mut self, paths: Vec<PathBuf>, target: Target) {
        if paths.is_empty() {
            return;
        }
        if self.scanning {
            self.note("An import is already running");
            return;
        }
        self.scanning = true;
        self.status = "Reading audio tags…".into();
        let tx = self.tx.clone();
        let existing: std::collections::HashMap<_, _> = self
            .data
            .tracks
            .values()
            .map(|t| (t.path.clone(), t.clone()))
            .collect();
        thread::spawn(move || {
            let mut seen = HashSet::new();
            let mut preview = Preview {
                tracks: vec![],
                duplicates: 0,
                errors: 0,
                target,
                reverse: false,
                search: String::new(),
            };
            for path in paths {
                let root = if path.is_dir() {
                    fs::canonicalize(&path).ok()
                } else {
                    None
                };
                for item in walkdir::WalkDir::new(&path).sort_by_file_name() {
                    let Ok(entry) = item else {
                        preview.errors += 1;
                        continue;
                    };
                    if !entry.file_type().is_file()
                        || !media::EXT.contains(
                            &entry
                                .path()
                                .extension()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_lowercase()
                                .as_str(),
                        )
                    {
                        continue;
                    }
                    let Ok(path) = entry.path().canonicalize() else {
                        preview.errors += 1;
                        continue;
                    };
                    if !seen.insert(path.clone()) {
                        preview.duplicates += 1;
                        continue;
                    }
                    if let Some(t) = existing.get(&path) {
                        preview.duplicates += 1;
                        if target != Target::Library {
                            preview.tracks.push(t.clone())
                        }
                        continue;
                    }
                    if let Some(t) = media::inspect(path, root.clone()) {
                        preview.tracks.push(t)
                    } else {
                        preview.errors += 1
                    }
                }
            }
            let _ = tx.send(Notice::Scan(preview));
        });
    }
    pub fn accept(&mut self, preview: Preview) {
        let mut ids = vec![];
        for mut t in preview.tracks {
            if preview.reverse {
                std::mem::swap(&mut t.title, &mut t.artist)
            }
            if let Some(root) = &t.root {
                self.data.folders.entry(root.clone()).or_insert_with(id);
            }
            ids.push(t.id.clone());
            self.data.tracks.entry(t.id.clone()).or_insert(t);
        }
        self.changed();
        self.note(format!(
            "{} tracks ready • {} already linked • {} unreadable",
            ids.len(),
            preview.duplicates,
            preview.errors
        ));
        self.place(ids, vec![], preview.target);
    }
    pub fn place(&mut self, mut ids: Vec<String>, mut from: Vec<usize>, target: Target) {
        if ids.is_empty() || target == Target::Library {
            return;
        }
        from.sort_unstable();
        let mut at = match target {
            Target::Queue(n) => n,
            _ => 0,
        };
        if let Target::Deck(i) = target {
            if ids[0].is_empty() {
                return;
            }
            self.cue(i, &ids.remove(0));
            if !self.views[1 - i].playing {
                self.active = i;
            }
        }
        let before = from.iter().filter(|n| **n < at).count();
        for &n in from.iter().rev() {
            if n < self.data.queue.len() {
                self.data.queue.remove(n);
            }
        }
        at = at.saturating_sub(before).min(self.data.queue.len());
        self.data.queue.splice(at..at, ids);
        self.selected.clear();
        self.selected_q.clear();
        self.last_q = None;
        self.dirty = true;
    }
    pub fn cue(&mut self, i: usize, k: &str) {
        let Some(t) = self.data.tracks.get(k).cloned() else {
            return;
        };
        if self.views[i].playing {
            self.record(i, "Replaced")
        }
        self.log(format!(
            "Deck {}   Cued   {} — {}",
            letter(i),
            t.title,
            t.artist
        ));
        self.views[1 - i].pending = None;
        let stream = media::Stream::new(t.path.clone());
        self.mixer.lock().unwrap().decks[i].load(stream, t.duration);
        self.views[i] = View {
            duration: t.duration,
            speed: 1.,
            track: Some(t),
            ..Default::default()
        };
    }
    pub fn record(&mut self, i: usize, event: &str) {
        let v = &self.views[i];
        if let Some(t) = &v.track {
            self.log(format!(
                "Deck {}   {}   {} — {}   {} / {}",
                letter(i),
                event,
                t.title,
                t.artist,
                tc(v.pos),
                tc(v.duration)
            ))
        }
    }
    fn unload(&mut self, i: usize) {
        self.mixer.lock().unwrap().decks[i].eject();
        self.views[i] = View::empty();
    }
    pub fn request_eject(&mut self, i: usize) {
        let v = &self.views[i];
        if let Some(t) = &v.track {
            if v.playing {
                self.panel = Panel::Eject(i, t.id.clone());
            } else {
                self.eject(i);
            }
        }
    }
    pub fn eject(&mut self, i: usize) {
        self.record(i, "Ejected");
        if self.views[1 - i]
            .pending
            .as_ref()
            .is_some_and(|p| p.dest == i)
        {
            self.views[1 - i].pending = None;
        }
        self.unload(i);
        if self.views[1 - i].track.is_some() {
            self.active = 1 - i;
        }
    }
    fn pop_front(&mut self) {
        self.data.queue.remove(0);
        self.selected_q.clear();
        self.last_q = None;
        self.dirty = true;
    }
    fn consume_reservation(&mut self, i: usize) {
        if self.views[i].reserved {
            if self.views[i]
                .track
                .as_ref()
                .is_some_and(|t| self.data.queue.first() == Some(&t.id))
            {
                self.pop_front();
            }
            self.views[i].reserved = false;
        }
    }
    pub fn play(&mut self, i: usize) {
        if self.output.is_none() {
            self.note("Select a working device in Output");
            return;
        }
        self.views[i].pending = None;
        self.views[1 - i].pending = None;
        if self.views[i].track.is_none() {
            self.next(i, false);
            return;
        }
        if self.views[i].failed {
            let id = self.views[i].track.as_ref().unwrap().id.clone();
            self.cue(i, &id);
        }
        self.consume_reservation(i);
        self.views[i].retiring = false;
        let mut mix = self.mixer.lock().unwrap();
        let d = &mut mix.decks[i];
        let event = if d.playing {
            d.pause();
            "Paused"
        } else {
            d.play(0.);
            self.active = i;
            "Play"
        };
        self.views[i].playing = d.playing;
        drop(mix);
        self.active = self.program_index();
        self.record(i, event);
    }
    pub fn stop(&mut self, i: usize) {
        self.record(i, "Stopped");
        let start = if self.views[i].reserved {
            self.views[i].cue_start
        } else {
            0.
        };
        {
            let mut mix = self.mixer.lock().unwrap();
            mix.decks[i].stop();
            mix.decks[i].seek(start);
        }
        self.views[i].playing = false;
        self.views[i].pos = start;
        self.views[i].retiring = false;
        self.views[i].pending = None;
        self.views[i].fading = None;
        self.active = self.program_index();
    }
    pub fn next(&mut self, i: usize, take: bool) {
        self.views[i].rotation_failures = 0;
        if let Some(pending) = &mut self.views[i].pending {
            pending.mode = Mode::Take;
            return;
        }
        if take && !self.views[i].playing && self.views[i].reserved {
            self.play(i);
            return;
        }
        self.prepare(i, take && self.views[i].playing, Mode::Take);
    }
    fn prepare(&mut self, i: usize, alternate: bool, mode: Mode) {
        if self.output.is_none() {
            self.note("No audio output");
            return;
        }
        if self.views.iter().any(View::busy) && mode != Mode::Preload {
            return;
        }
        let queued = !self.data.queue.is_empty();
        let dest = if alternate { 1 - i } else { i };
        let stop = self.data.queue.first().is_some_and(String::is_empty);
        if mode == Mode::Preload {
            if !queued || stop || self.views[dest].track.is_some() {
                return;
            }
        } else if alternate && !stop && self.views[dest].track.is_some() && !self.views[dest].failed
        {
            if !self.views[dest].ready {
                if mode == Mode::Take {
                    self.note("Standby deck is still loading");
                }
                return;
            }
            let was_reserved = self.views[dest].reserved;
            self.consume_reservation(dest);
            self.handoff(i);
            self.record(
                dest,
                if was_reserved {
                    "Play from queue"
                } else {
                    "Take cue"
                },
            );
            return;
        }
        let key = if let Some(first) = self.data.queue.first() {
            if first.is_empty() {
                // A stop is a hard automation boundary, never crossfade past it.
                self.data.queue.remove(0);
                self.selected_q.clear();
                self.last_q = None;
                self.stop(i);
                if self.data.queue.first().is_some_and(|s| !s.is_empty()) {
                    let id = self.data.queue.remove(0);
                    self.cue(i, &id);
                    self.active = i;
                    self.log("Stop marker • Next track cued");
                } else {
                    self.log("Stop marker");
                }
                return;
            }
            first.clone()
        } else if self.data.settings.rotation {
            let mut items = self
                .data
                .tracks
                .values()
                .filter(|t| t.rotation)
                .collect::<Vec<_>>();
            items.sort_by_key(|t| &t.title);
            if mode == Mode::Auto && self.views[i].rotation_failures >= items.len() {
                return;
            }
            if items.is_empty() {
                self.note("No tracks in rotation");
                return;
            }
            items[self.data.rotation_cursor % items.len()].id.clone()
        } else {
            self.note("Queue is empty");
            return;
        };
        let Some(track) = self.data.tracks.get(&key) else {
            if queued {
                self.data.queue.remove(0);
                self.dirty = true;
                self.selected_q.clear();
            }
            self.note("Skipped a missing queue entry");
            return;
        };
        self.views[i].pending = Some(Pending {
            id: key,
            queued,
            mode,
            cue: 0.,
            dest,
            source: Some(media::Stream::queued(track.path.clone())),
        });
    }
    pub fn program_index(&self) -> usize {
        let other = 1 - self.active;
        if !self.views[self.active].playing && self.views[other].playing {
            other
        } else {
            self.active
        }
    }
    fn handoff(&mut self, i: usize) {
        let dest = 1 - i;
        if self.views[i].playing {
            self.record(i, "Fade out");
        }
        let mut mix = self.mixer.lock().unwrap();
        mix.handoff(i, self.data.settings.fade);
        self.views[i].retiring = true;
        self.views[i].fading = mix.decks[i].fade_state();
        self.views[dest].fading = mix.decks[dest].fade_state();
        self.views[dest].playing = true;
        self.views[dest].angle = None;
        self.views[dest].revealed = None;
        self.balance = 0.;
        self.active = dest;
    }
    fn poll_transition(&mut self, i: usize) {
        let Some(mut pending) = self.views[i].pending.take() else {
            return;
        };
        let dest = pending.dest;
        if (pending.mode == Mode::Auto && !self.data.settings.auto)
            || (pending.queued && self.data.queue.first() != Some(&pending.id))
            || (!pending.queued && (!self.data.queue.is_empty() || !self.data.settings.rotation))
        {
            return;
        }
        let Some(track) = self.data.tracks.get(&pending.id) else {
            return;
        };
        let (error, ready, duration) = {
            let b = pending.source.as_ref().unwrap().data.lock().unwrap();
            let ready = b.cue_frame.is_some_and(|cue| {
                pending.cue = cue as f64 / b.rate as f64;
                b.end() > cue && (b.eof || b.end() - cue >= (b.rate / 8) as u64)
            });
            (
                b.error.clone(),
                ready,
                if b.length > 0. {
                    b.length
                } else {
                    track.duration
                },
            )
        };
        let v = &self.views[i];
        let overlap = self.data.settings.fade;
        // A very short program track may have ended during the scan.
        if pending.mode == Mode::Preload && !v.playing && self.data.settings.auto {
            pending.mode = Mode::Auto;
        }
        let wait = pending.mode == Mode::Auto
            && v.playing
            && (v.duration <= 0.
                || v.remaining()
                    > (overlap as f64)
                        .min(v.playout_length() * 0.49)
                        .min(if duration > 0. {
                            (duration - pending.cue).max(0.) * 0.49
                        } else {
                            f64::INFINITY
                        }));
        if error.is_none() && (!ready || wait) {
            self.views[i].pending = Some(pending);
            return;
        }
        let track = track.clone();
        let preload = pending.mode == Mode::Preload;
        if pending.queued {
            if !preload || error.is_some() {
                self.pop_front();
            }
        } else {
            self.data.rotation_cursor = self.data.rotation_cursor.wrapping_add(1);
        }
        self.dirty = true;
        if let Some(error) = error {
            let message = format!("Skipped {} • {error}", track.title);
            self.log(message.clone());
            self.note(message);
            if !pending.queued {
                self.views[i].rotation_failures += 1;
            }
            // Skip a failed item without firing a subsequent stop marker early.
            let before_stop = self.data.queue.first().is_some_and(String::is_empty)
                && pending.mode == Mode::Auto
                && self.views[i].playing;
            if !before_stop
                && (!self.data.queue.is_empty()
                    || (self.data.settings.rotation
                        && self.views[i].rotation_failures
                            < self.data.tracks.values().filter(|t| t.rotation).count()))
            {
                self.prepare(i, dest != i, pending.mode);
            }
            return;
        }
        let source = pending.source.take().unwrap();
        let cue = pending.cue;
        {
            let mut mixer = self.mixer.lock().unwrap();
            let deck = &mut mixer.decks[dest];
            deck.load(source, duration);
            deck.seek(cue);
            if dest == i {
                deck.play(0.);
            }
        }
        self.views[i].rotation_failures = 0;
        self.views[dest] = View {
            track: Some(track),
            duration,
            pos: cue,
            cue_start: cue,
            playing: !preload,
            ready: true,
            reserved: preload,
            revealed: preload.then(Instant::now),
            speed: 1.,
            ..Default::default()
        };
        if preload {
            self.record(dest, "Cued from queue");
        } else if dest != i {
            self.handoff(i);
        } else {
            self.active = dest;
        }
        if cue > 0. {
            self.log(format!(
                "Deck {}   Skipped {:.2} s of leading silence",
                letter(dest),
                cue
            ));
        }
        if !preload {
            self.record(dest, "Play from queue");
        }
    }
    pub fn run_events(&mut self) {
        let now = Local::now();
        let minute = now.timestamp() / 60;
        if minute == self.last_min {
            return;
        }
        self.last_min = minute;
        if !self.data.settings.scheduler {
            return;
        }
        let mut due = vec![];
        for event in &mut self.data.events {
            if event.due(now) {
                due.push(event.track.clone());
                event.last = now.date_naive().to_string();
            }
        }
        if !due.is_empty() {
            self.log(format!("Scheduled insert • {} tracks", due.len()));
            self.data.queue.splice(..0, due);
            self.selected_q.clear();
        }
    }
    pub fn tick(&mut self, ctx: &Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                #[cfg(windows)]
                Notice::Transport(play) => {
                    if self.views[self.active].playing != play {
                        self.play(self.active)
                    }
                }
                #[cfg(windows)]
                Notice::Update(result) => {
                    self.fetching = false;
                    match result {
                        Ok(Some(t)) => {
                            self.note(format!("Station Pilot {t} is available in Settings"));
                            self.update = Some(t)
                        }
                        Ok(None) => self.note("Station Pilot is up to date"),
                        Err(e) => self.note(e),
                    }
                }
                #[cfg(windows)]
                Notice::Installer(result) => {
                    self.fetching = false;
                    match result {
                        Ok(path) if !self.views.iter().any(|v| v.playing || v.busy()) => {
                            self.save();
                            let root = std::env::var_os("SystemRoot").map(PathBuf::from);
                            if let Some(root) = root {
                                match std::process::Command::new(root.join("System32/msiexec.exe"))
                                    .arg("/i")
                                    .arg(path)
                                    .args(["/passive", "/norestart", "PILOTUPDATE=1"])
                                    .spawn()
                                {
                                    Ok(_) => {
                                        self.quitting = true;
                                        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close)
                                    }
                                    Err(e) => self.note(e.to_string()),
                                }
                            }
                        }
                        Ok(_) => {
                            self.note("Playback resumed. Update cancelled to protect playout.")
                        }
                        Err(e) => self.note(e),
                    }
                }
                Notice::Scan(preview) => {
                    self.scanning = false;
                    if preview.tracks.is_empty() {
                        self.note(format!(
                            "No new tracks • {} duplicates • {} unreadable",
                            preview.duplicates, preview.errors
                        ))
                    } else if preview.target == Target::Library {
                        self.preview = Some(preview);
                        self.panel = Panel::Import
                    } else {
                        self.accept(preview)
                    }
                }
                Notice::Restore(profile, missing) => {
                    self.missing = missing;
                    self.restore = Some(profile);
                    self.panel = Panel::Restore
                }
                Notice::Info(s) => self.note(s),
                Notice::Published => {
                    self.updating = false;
                }
            }
        }
        if self
            .output
            .as_ref()
            .is_some_and(|o| o.error.load(Ordering::Acquire))
        {
            self.output = None;
            for i in 0..2 {
                self.views[i].pending = None;
                self.mixer.lock().unwrap().decks[i].pause();
            }
            self.note("Audio device disconnected. Reconnect in Output.")
        }
        self.run_events();
        let mut refill = false;
        let mut finished = [false; 2];
        for i in 0..2 {
            // Reordering or a scheduled insert invalidates only automatic cues.
            if self.views[i].reserved
                && self.views[i].track.as_ref().map(|t| &t.id) != self.data.queue.first()
            {
                self.unload(i);
                refill = true;
            }
            if self.views[i]
                .pending
                .as_ref()
                .is_some_and(|p| p.mode == Mode::Preload && self.data.queue.first() != Some(&p.id))
            {
                refill = true;
            }
            self.poll_transition(i);
        }
        for i in 0..2 {
            let (src, ended) = {
                let mut m = self.mixer.lock().unwrap();
                m.config = self.data.settings.mix(self.balance);
                self.peaks = m.peaks;
                let d = &mut m.decks[i];
                let v = &mut self.views[i];
                v.fading = d.fade_state();
                v.pos = d.pos;
                v.playing = d.playing;
                d.speed = v.speed;
                d.trim = v.trim;
                (
                    d.source.clone(),
                    d.ended && !v.failed && v.track.is_some() && d.pos > 0.,
                )
            };
            // Audio may finish between UI frames, even with zero overlap.
            // Never rewind the outgoing title into a new standby cue.
            if self.views[i].retiring && !self.views[i].playing {
                self.unload(i);
                refill = true;
                continue;
            }
            let Some(src) = src else { continue };
            let (error, art) = {
                let mut b = src.data.lock().unwrap();
                let v = &mut self.views[i];
                v.ready = !b.frames.is_empty();
                if b.length > 0. {
                    v.duration = b.length;
                }
                (b.error.take(), b.art.take())
            };
            if let Some(err) = error {
                self.views[i].failed = true;
                self.views[i].pending = None;
                self.record(i, "Read failed");
                self.mixer.lock().unwrap().decks[i].pause();
                self.note(format!("Deck {} • {err}", letter(i)));
                continue;
            }
            if let Some(art) = art {
                self.views[i].cover =
                    Some(ctx.load_texture(format!("art-{i}"), art, Default::default()));
            }
            if ended {
                finished[i] = true;
                self.record(i, "Finished");
                self.mixer.lock().unwrap().decks[i].stop();
                if self.views[1 - i].playing {
                    self.active = 1 - i
                }
            }
        }
        let i = self.active;
        let other = 1 - i;
        let v = &self.views[i];
        let standby = &self.views[other];
        let has_cue = standby.track.is_some() && !standby.failed;
        let at_stop = self.data.queue.first().is_some_and(String::is_empty);
        let mut lead = (self.data.settings.fade as f64).min(v.playout_length() * 0.49);
        if !has_cue {
            lead += 6.;
        } else if standby.duration > 0. {
            lead = lead.min(standby.remaining() * 0.49);
        }
        let can_prepare = v.playing
            && (v.rotation_failures == 0 || !self.data.queue.is_empty() || has_cue)
            && v.duration > 0.
            && v.remaining() <= lead
            && !at_stop;
        if self.data.settings.auto
            && !standby.playing
            && !self.views.iter().any(View::busy)
            && (finished[i] || can_prepare)
            && (has_cue || !self.data.queue.is_empty() || self.data.settings.rotation)
        {
            self.prepare(i, true, Mode::Auto)
        } else if refill
            && !has_cue
            && !at_stop
            && !self.data.queue.is_empty()
            && v.playing
            && v.pending.is_none()
        {
            self.prepare(i, true, Mode::Preload)
        }
        #[cfg(windows)]
        if let Some(media) = &self.media {
            let v = &self.views[self.active];
            let playback = v.track.as_ref().map(|t| crate::media_keys::Playback {
                title: t.title.clone(),
                artist: t.artist.clone(),
                playing: v.playing,
            });
            if playback != self.media_last {
                let _ = media.publish(playback.clone());
                self.media_last = playback;
            }
        }
        if self.last_save.elapsed() > Duration::from_millis(650) {
            self.save()
        }
        if self.last_donate.elapsed() > Duration::from_secs(7200) {
            self.last_donate = Instant::now();
            self.donate = true
        }
    }
}
pub fn letter(i: usize) -> &'static str {
    if i == 0 {
        "A"
    } else {
        "B"
    }
}
pub fn tc(s: f64) -> String {
    let n = s.max(0.) as u64;
    format!("{}:{:02}", n / 60, n % 60)
}
