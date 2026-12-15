use crate::model::Track;
use std::{
    collections::VecDeque,
    fs::File,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::MediaSourceStream,
    meta::{MetadataOptions, MetadataRevision, StandardTagKey},
    probe::Hint,
    units::Time,
};
pub type Frame = [f32; 2];
pub const EXT: &[&str] = &[
    "mp3", "mp2", "wav", "flac", "ogg", "oga", "m4a", "aac", "aif", "aiff", "alac", "mp4", "caf",
];
type Result<T> = std::result::Result<T, String>;
pub struct Source {
    pub reader: Box<dyn FormatReader>,
    pub rate: u32,
    pub id: u32,
    pub length: f64,
    pub title: String,
    pub artist: String,
    pub cover: Vec<u8>,
}
impl Source {
    fn tags(&mut self, m: &MetadataRevision, art: bool) {
        for t in m.tags() {
            match t.std_key {
                Some(StandardTagKey::TrackTitle) => self.title = t.value.to_string(),
                Some(StandardTagKey::Artist) => self.artist = t.value.to_string(),
                _ => (),
            }
        }
        if art {
            if let Some(v) = m.visuals().iter().find(|v| v.data.len() < 12_000_000) {
                self.cover = v.data.to_vec()
            }
        }
    }
    pub fn open(path: &Path, art: bool) -> Result<Self> {
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
            hint.with_extension(ext);
        }
        let stream = MediaSourceStream::new(
            Box::new(File::open(path).map_err(|e| e.to_string())?),
            Default::default(),
        );
        let mut probe = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|e| e.to_string())?;
        let mut reader = probe.format;
        let track = reader.default_track().ok_or("No audio stream")?;
        let rate = track
            .codec_params
            .sample_rate
            .filter(|n| (8000..=384000).contains(n))
            .ok_or("Unsupported sample rate")?;
        let id = track.id;
        let length = track.codec_params.n_frames.unwrap_or(0) as f64 / rate as f64;
        let tags = reader.metadata().current().cloned();
        let mut s = Self {
            reader,
            rate,
            id,
            length,
            title: String::new(),
            artist: String::new(),
            cover: vec![],
        };
        if let Some(m) = probe.metadata.get().and_then(|m| m.current().cloned()) {
            s.tags(&m, art)
        }
        if let Some(m) = tags {
            s.tags(&m, art)
        }
        Ok(s)
    }
}
pub fn inspect(path: PathBuf, root: Option<PathBuf>) -> Option<Track> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !EXT.contains(&ext.as_str()) {
        return None;
    }
    let s = Source::open(&path, false).ok()?;
    let base = path.file_stem()?.to_string_lossy();
    let (title, artist) = base.rsplit_once(" - ").unwrap_or((&base, ""));
    let (title, artist) = if s.title.is_empty() && s.artist.is_empty() {
        (title.to_owned(), artist.to_owned())
    } else {
        (
            if s.title.is_empty() {
                title.to_owned()
            } else {
                s.title
            },
            if s.artist.is_empty() {
                artist.to_owned()
            } else {
                s.artist
            },
        )
    };
    Some(Track {
        title,
        artist,
        path,
        root,
        duration: s.length,
        rotation: true,
        id: crate::model::id(),
        category: String::new(),
    })
}

// Check either channel in 5 ms windows. Two consecutive active windows
// reject isolated clicks. Keep 40 ms before the onset and preserve short gaps.
#[derive(Default)]
pub(crate) struct Intro {
    frames: u64,
    peak: f32,
    previous: Option<u64>,
    first: Option<u64>,
}
impl Intro {
    pub(crate) fn scan(&mut self, rate: u64, audio: &[Frame]) -> Option<u64> {
        let window = (rate / 200).max(1);
        for frame in audio {
            self.peak = self.peak.max(frame[0].abs()).max(frame[1].abs());
            self.frames += 1;
            if self.frames % window != 0 {
                continue;
            }
            if self.peak >= 0.001 {
                let start = self.frames - window;
                self.first.get_or_insert(start);
                if let Some(onset) = self.previous {
                    return Some(Self::cue(rate, onset));
                }
                self.previous = Some(start);
            } else {
                self.previous = None;
            }
            self.peak = 0.;
        }
        None
    }
    fn cue(rate: u64, onset: u64) -> u64 {
        if onset < rate / 2 {
            0
        } else {
            onset.saturating_sub(rate / 25)
        }
    }
    fn finish(&self, rate: u64, oldest: u64) -> Option<u64> {
        self.first
            .filter(|x| *x >= oldest)
            .or_else(|| (self.peak >= 0.001).then_some(self.frames.saturating_sub(rate / 200)))
            .map(|start| Self::cue(rate, start).max(oldest))
    }
}

#[derive(Default)]
pub struct Buffer {
    pub cue_frame: Option<u64>,
    pub frames: VecDeque<Frame>,
    pub start: u64,
    pub eof: bool,
    pub error: Option<String>,
    pub rate: u32,
    pub length: f64,
    pub art: Option<eframe::egui::ColorImage>,
}
impl Buffer {
    pub fn at(&self, pos: f64) -> Option<Frame> {
        if pos < 0.0 {
            return None;
        }
        let i = (pos as u64).checked_sub(self.start)? as usize;
        let a = self.frames.get(i)?;
        let b = self.frames.get(i + 1).unwrap_or(a);
        let t = pos.fract() as f32;
        Some([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])])
    }
    pub fn end(&self) -> u64 {
        self.start + self.frames.len() as u64
    }
}
#[derive(Default)]
pub struct Stream {
    pub peaks: Mutex<crate::waveform::Peaks>,
    pub data: Mutex<Buffer>,
    pub wanted: AtomicU64,
    quit: AtomicBool,
}
impl Stream {
    pub fn new(path: PathBuf) -> Arc<Self> {
        Self::spawn(path, false)
    }
    pub fn queued(path: PathBuf) -> Arc<Self> {
        Self::spawn(path, true)
    }
    fn spawn(path: PathBuf, skip_silence: bool) -> Arc<Self> {
        let stream = Arc::new(Self::default());
        let worker = stream.clone();
        thread::spawn(move || {
            if let Err(e) = worker.run(&path, skip_silence) {
                worker.data.lock().unwrap().error = Some(e)
            }
        });
        stream
    }
    pub fn cancel(&self) {
        self.quit.store(true, Release)
    }
    fn run(&self, path: &Path, skip_silence: bool) -> Result<()> {
        let mut intro = skip_silence.then(Intro::default);
        let mut s = Source::open(path, true)?;
        let rate = s.rate as u64;
        let mut decoder = symphonia::default::get_codecs()
            .make(
                &s.reader.default_track().unwrap().codec_params,
                &DecoderOptions::default(),
            )
            .map_err(|e| e.to_string())?;
        let art = if s.cover.is_empty() {
            None
        } else {
            let mut reader = image::ImageReader::new(std::io::Cursor::new(s.cover))
                .with_guessed_format()
                .ok();
            if let Some(reader) = reader.as_mut() {
                let mut limit = image::Limits::default();
                limit.max_alloc = Some(48 * 1024 * 1024);
                reader.limits(limit);
            }
            reader.and_then(|r| r.decode().ok()).map(|img| {
                let small = img.thumbnail(256, 256).to_rgba8();
                eframe::egui::ColorImage::from_rgba_unmultiplied(
                    [small.width() as _, small.height() as _],
                    &small,
                )
            })
        };
        {
            let mut b = self.data.lock().unwrap();
            b.rate = s.rate;
            b.length = s.length;
            b.art = art;
        }
        let mut frames = Vec::new();
        let mut errors = 0;
        while !self.quit.load(Acquire) {
            let wanted = self.wanted.load(Acquire);
            let mut b = self.data.lock().unwrap();
            if wanted < b.start || wanted > b.end() + rate * 3 || (b.eof && wanted > b.end()) {
                drop(b);
                let target = wanted.saturating_sub(rate / 4);
                let seek = s
                    .reader
                    .seek(
                        SeekMode::Accurate,
                        SeekTo::Time {
                            time: Time::from(target as f64 / rate as f64),
                            track_id: Some(s.id),
                        },
                    )
                    .map_err(|e| format!("Seek failed: {e}"))?;
                decoder.reset();
                b = self.data.lock().unwrap();
                b.frames.clear();
                b.start = seek.actual_ts;
                b.eof = false;
            }
            if b.eof || b.end() > wanted + rate * 14 {
                drop(b);
                thread::sleep(Duration::from_millis(18));
                continue;
            }
            let remove = wanted
                .saturating_sub(rate * 7)
                .saturating_sub(b.start)
                .min(b.frames.len() as u64);
            if remove > rate / 2 {
                b.frames.drain(..remove as usize);
                b.start += remove;
            }
            let (packet_start, oldest) = (b.end(), b.start);
            drop(b);
            let packet = match s.reader.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    let mut b = self.data.lock().unwrap();
                    if b.frames.is_empty() {
                        return Err("No decoded audio".into());
                    }
                    if let Some(scan) = intro.take() {
                        let cue = scan.finish(rate, b.start).ok_or("No audible audio found")?;
                        b.cue_frame = Some(cue);
                        self.wanted.store(cue, Release);
                    }
                    b.eof = true;
                    b.length = b.end() as f64 / rate as f64;
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id() != s.id {
                continue;
            }
            let audio = match decoder.decode(&packet) {
                Ok(a) => a,
                Err(Error::DecodeError(_)) if errors < 8 => {
                    errors += 1;
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            errors = 0;
            let channels = audio.spec().channels.count();
            if channels == 0 {
                return Err("Empty audio stream".into());
            }
            let mut pcm = SampleBuffer::<f32>::new(audio.capacity() as u64, *audio.spec());
            pcm.copy_interleaved_ref(audio);
            frames.clear();
            frames.extend(
                pcm.samples()
                    .chunks_exact(channels)
                    .map(|f| [f[0], f[1.min(channels - 1)]]),
            );
            self.peaks
                .lock()
                .unwrap()
                .append(rate, packet_start, oldest, &frames);
            let cue = intro.as_mut().and_then(|s| s.scan(rate, &frames));
            let mut b = self.data.lock().unwrap();
            b.frames.extend(frames.iter().copied());
            if intro.is_some() {
                // Follow the scan through arbitrarily long intros with the same
                // bounded PCM window. Publish the offset before handing off.
                self.wanted.store(cue.unwrap_or_else(|| b.end()), Release);
                if let Some(cue) = cue {
                    b.cue_frame = Some(cue);
                    intro = None;
                }
            }
        }
        Ok(())
    }
}
