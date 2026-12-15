use crate::media::{Frame, Stream};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering::*},
    Arc, Mutex,
};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Processor {
    pub enabled: bool,
    pub highpass: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub threshold: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
    pub makeup: f32,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Limiter {
    pub ceiling: f32,
    pub release: f32,
}
pub fn presets() -> Vec<(String, Processor)> {
    let data: serde_json::Value = serde_json::from_str(include_str!("presets.json")).unwrap();
    let mut out = vec![(
        "Bypass".into(),
        serde_json::from_value(data[0].clone()).unwrap(),
    )];
    for (name, params) in data[1].as_object().unwrap() {
        let mut p = data[0].clone();
        p["enabled"] = true.into();
        for (key, val) in params.as_object().unwrap() {
            p[key] = val.clone();
        }
        out.push((name.clone(), serde_json::from_value(p).unwrap()));
    }
    out
}
#[derive(Clone, Copy)]
pub struct Mix {
    pub gain: f32,
    pub mono: bool,
    pub proc: Processor,
    pub limit: Limiter,
    pub key: bool,
    pub balance: f32,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            gain: 0.65,
            mono: false,
            proc: presets()[0].1,
            limit: Limiter {
                ceiling: -3.,
                release: 90.,
            },
            key: true,
            balance: 0.,
        }
    }
}
#[derive(Default)]
pub struct Deck {
    pub source: Option<Arc<Stream>>,
    pub pos: f64,
    pub duration: f64,
    pub playing: bool,
    pub ended: bool,
    pub speed: f64,
    pub trim: f32,
    pub scratch: Option<f64>,
    velocity: f64,
    level: f32,
    target: f32,
    step: f32,
    phase: f64,
    stop_after_fade: bool,
    fade_in: bool,
}
#[derive(Clone, Copy)]
pub struct Fade {
    pub incoming: bool,
    pub level: f32,
}
impl Deck {
    pub fn fade_state(&self) -> Option<Fade> {
        (self.playing && (self.stop_after_fade || (self.fade_in && self.level < self.target)))
            .then_some(Fade {
                incoming: !self.stop_after_fade,
                level: self.level,
            })
    }
    pub fn eject(&mut self) {
        if let Some(src) = self.source.take() {
            src.cancel();
        }
        *self = Self::default();
    }
    pub fn load(&mut self, source: Arc<Stream>, length: f64) {
        self.eject();
        *self = Self {
            source: Some(source),
            duration: length,
            speed: 1.,
            ..Default::default()
        };
    }
    pub fn seek(&mut self, seconds: f64) {
        self.pos = seconds.max(0.);
        self.ended = false;
        self.phase = 0.;
    }
    pub fn play(&mut self, fade: f32) {
        if self.ended {
            self.seek(0.)
        }
        self.playing = true;
        self.target = 1.;
        self.fade_in = fade > 0.;
        self.step = 1. / fade.max(0.005);
        self.stop_after_fade = false;
    }
    pub fn fade(&mut self, seconds: f32) {
        self.target = 0.;
        self.step = self.level.max(0.0001) / seconds.max(0.005);
        self.stop_after_fade = true
    }
    pub fn pause(&mut self) {
        self.playing = false;
        self.level = 0.;
        self.stop_after_fade = false;
    }
    pub fn stop(&mut self) {
        self.pause();
        self.seek(0.);
        self.scratch = None
    }
    fn render(&mut self, frames: &mut [Frame], rate: f64, key: bool, weight: f32) {
        let Some(src) = &self.source else { return };
        if !self.playing && self.scratch.is_none() {
            if let Ok(b) = src.data.lock() {
                src.wanted.store((self.pos * b.rate as f64) as u64, Release);
            }
            return;
        }
        let Ok(buf) = src.data.lock() else { return };
        if buf.rate == 0 {
            return;
        }
        let sr = buf.rate as f64;
        if buf.length > 0. {
            self.duration = buf.length;
        }
        let mut pos = self.pos * sr;
        let gain = db(self.trim) * weight;
        for sample in frames {
            let movement = if let Some(target) = self.scratch {
                let delta = ((target - pos / sr) * 90.).clamp(-5., 5.);
                self.velocity += (delta - self.velocity) * (1. - (-550. / rate).exp());
                self.velocity
            } else {
                self.speed
            };
            let Some(mut f) = buf.at(pos) else {
                if buf.eof && pos >= buf.end() as f64 && self.scratch.is_none() {
                    self.playing = false;
                    self.ended = true;
                    self.level = 0.;
                }
                break;
            };
            if self.scratch.is_none() && key && (movement - 1.).abs() > 0.0001 {
                // Two overlapping grains advance at source pitch while the anchor follows the requested tempo.
                let shift = (1. - movement) * sr * 0.064;
                let alt = (self.phase + 0.5).fract();
                let w = (1. - (self.phase * std::f64::consts::TAU).cos()) as f32 * 0.5;
                let a = buf.at(pos + (self.phase - 0.5) * shift).unwrap_or(f);
                let b = buf.at(pos + (alt - 0.5) * shift).unwrap_or(f);
                for c in 0..2 {
                    f[c] = a[c] * w + b[c] * (1. - w);
                }
                self.phase = (self.phase + 1. / (rate * 0.064)).fract();
            }
            let level = if self.scratch.is_some() {
                (self.velocity.abs() * 10.).min(1.) as f32
            } else {
                let step = self.step / rate as f32;
                self.level += (self.target - self.level).clamp(-step, step);
                if self.stop_after_fade && self.level <= 0. {
                    self.playing = false;
                    self.stop_after_fade = false;
                    pos = 0.;
                    break;
                }
                self.level
            };
            for c in 0..2 {
                sample[c] += f[c] * gain * level
            }
            pos = (pos + movement * sr / rate).max(0.);
        }
        self.pos = pos / sr;
        src.wanted.store(pos as u64, Release);
    }
}
fn db(v: f32) -> f32 {
    10f32.powf(v / 20.)
}
#[derive(Default)]
struct Filter {
    dc: Frame,
    lo: Frame,
    mid: Frame,
    compress: f32,
    limit: f32,
}
#[derive(Default)]
pub struct Mixer {
    pub decks: [Deck; 2],
    pub config: Mix,
    pub peaks: [f32; 3],
    dsp: Filter,
    pub tone: usize,
    output_generation: u64,
}
impl Mixer {
    // Install both envelopes under the same mixer lock. No hidden third player.
    pub fn handoff(&mut self, from: usize, overlap: f32) {
        let incoming = &self.decks[1 - from];
        let duration = incoming.duration;
        let cue = incoming.pos;
        let speed = incoming.speed.max(0.01);
        let old = &mut self.decks[from];
        let mut fade = if old.playing { overlap } else { 0. };
        if duration > 0. {
            fade = fade.min(((duration - cue).max(0.) / speed * 0.49) as f32);
        }
        if old.duration > 0. {
            fade = fade.min(((old.duration - old.pos).max(0.) / old.speed.max(0.01)) as f32);
        }
        // Fold the manual crossfader into the outgoing level so a hard left
        // or right setting can't mute the incoming deck or cause a gain jump.
        let weight = if from == 0 {
            1. - self.config.balance.max(0.)
        } else {
            1. + self.config.balance.min(0.)
        };
        let incoming_weight = if from == 0 {
            1. + self.config.balance.min(0.)
        } else {
            1. - self.config.balance.max(0.)
        };
        self.config.balance = 0.;
        if old.playing {
            old.level *= weight;
            old.scratch = None;
            old.fade(fade);
        } else {
            old.stop();
        }
        let dest = &mut self.decks[1 - from];
        dest.scratch = None;
        dest.level *= incoming_weight;
        dest.play(fade);
    }

    pub fn render(&mut self, frames: &mut [Frame], rate: f32) {
        frames.fill([0.; 2]);
        let cfg = self.config;
        let weights = [1. - cfg.balance.max(0.), 1. + cfg.balance.min(0.)];
        for (deck, weight) in self.decks.iter_mut().zip(weights) {
            deck.render(frames, rate as _, cfg.key, weight);
        }
        let p = cfg.proc;
        let coef = |f: f32| 1. - (-std::f32::consts::TAU * f / rate).exp();
        let (hp, low, high) = (coef(p.highpass), coef(220.), coef(3700.));
        let (gl, gm, gh) = (db(p.low), db(p.mid), db(p.high));
        let coeff = |ms: f32| 1. - (-1000. / (ms * rate)).exp();
        let (att, rel, limrel) = (coeff(p.attack), coeff(p.release), coeff(cfg.limit.release));
        let (ceiling, makeup) = (db(cfg.limit.ceiling), db(p.makeup));
        let d = &mut self.dsp;
        let decay = (-6. * frames.len() as f32 / rate).exp();
        for peak in &mut self.peaks {
            *peak *= decay
        }
        for f in frames {
            if self.tone > 0 {
                let t = self.tone as f32 / rate;
                *f = [0.08 * (t * std::f32::consts::TAU * 440.).sin() * (t * 100.).min(1.); 2];
                self.tone -= 1
            }
            if cfg.mono {
                *f = [(f[0] + f[1]) * 0.5; 2]
            }
            if p.enabled {
                for c in 0..2 {
                    d.dc[c] += hp * (f[c] - d.dc[c]);
                    let x = f[c] - d.dc[c];
                    d.lo[c] += low * (x - d.lo[c]);
                    d.mid[c] += high * (x - d.mid[c]);
                    f[c] = d.lo[c] * gl + (d.mid[c] - d.lo[c]) * gm + (x - d.mid[c]) * gh;
                }
                let over =
                    (20. * f[0].abs().max(f[1].abs()).max(1e-8).log10() - p.threshold).max(0.);
                let reduction = over * (1. - 1. / p.ratio);
                d.compress +=
                    (reduction - d.compress) * if reduction > d.compress { att } else { rel };
                let comp = db(-d.compress) * makeup;
                f[0] *= comp;
                f[1] *= comp;
            }
            let peak = f[0].abs().max(f[1].abs()) * cfg.gain;
            let cut = 1. - (ceiling / peak.max(1e-8)).min(1.);
            d.limit = (d.limit * (1. - limrel)).max(cut);
            self.peaks[2] = self.peaks[2].max(d.limit);
            for c in 0..2 {
                f[c] = (f[c] * cfg.gain * (1. - d.limit)).clamp(-ceiling, ceiling);
                self.peaks[c] = self.peaks[c].max(f[c].abs())
            }
        }
    }
}
pub fn devices() -> Vec<String> {
    cpal::default_host()
        .output_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| d.name().ok())
        .collect()
}
pub struct Output {
    _stream: cpal::Stream,
    pub error: Arc<AtomicBool>,
    pub rate: u32,
    pub name: String,
}
impl Output {
    pub fn open(mixer: Arc<Mutex<Mixer>>, name: &str) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = if name.is_empty() {
            host.default_output_device()
        } else {
            host.output_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.name().ok().as_deref() == Some(name))
        }
        .ok_or("Output unavailable. Choose another device in Output.")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let config = supported.config();
        #[cfg(target_os = "linux")]
        let config = cpal::StreamConfig {
            buffer_size: cpal::BufferSize::Fixed(1024),
            ..config
        };
        let error = Arc::new(AtomicBool::new(false));
        macro_rules! stream {
            ($t:ty) => {{
                let stream = build::<$t>(&device, &config, mixer.clone(), error.clone());
                #[cfg(target_os = "linux")]
                let stream = stream.or_else(|_| {
                    build::<$t>(&device, &supported.config(), mixer.clone(), error.clone())
                });
                stream?
            }};
        }
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => stream!(f32),
            cpal::SampleFormat::I16 => stream!(i16),
            cpal::SampleFormat::U16 => stream!(u16),
            cpal::SampleFormat::I32 => stream!(i32),
            cpal::SampleFormat::F64 => stream!(f64),
            _ => return Err("Unsupported device sample format".into()),
        };
        Ok(Self {
            name: device.name().unwrap_or_else(|_| name.to_owned()),
            _stream: stream,
            error,
            rate: config.sample_rate.0,
        })
    }
}
fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    mixer: Arc<Mutex<Mixer>>,
    error: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let n = config.channels as usize;
    let rate = config.sample_rate.0 as f32;
    // Keep filesystem, UI and decoder locks out of the device callback.
    const FRAMES: usize = 128;
    let capacity = if cfg!(target_os = "linux") && config.buffer_size == cpal::BufferSize::Default {
        64
    } else {
        16
    };
    let (tx, rx) = crossbeam_channel::bounded::<[Frame; FRAMES]>(capacity);
    let mut current = [[0.; 2]; FRAMES];
    let mut pos = FRAMES;
    let stream = dev
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                for d in out.chunks_exact_mut(n) {
                    if pos == FRAMES {
                        if let Ok(next) = rx.try_recv() {
                            current = next;
                            pos = 0;
                        } else {
                            d.fill(T::from_sample(0.0));
                            continue;
                        }
                    }
                    let f = current[pos];
                    pos += 1;
                    for (c, v) in d.iter_mut().enumerate() {
                        *v = T::from_sample(if n == 1 {
                            (f[0] + f[1]) * 0.5
                        } else {
                            f.get(c).copied().unwrap_or(0.)
                        })
                    }
                }
            },
            move |_| error.store(true, Release),
            None,
        )
        .map_err(|e| e.to_string())?;
    // Start the replacement before retiring the current output. A failed
    // open or play leaves its producer and the playout clock untouched.
    stream.play().map_err(|e| e.to_string())?;
    let generation = {
        let mut state = mixer.lock().map_err(|_| "Audio mixer unavailable")?;
        state.output_generation = state.output_generation.wrapping_add(1);
        state.output_generation
    };
    std::thread::spawn(move || {
        let mut block = [[0.; 2]; FRAMES];
        loop {
            let Ok(mut m) = mixer.lock() else { return };
            if m.output_generation != generation {
                return;
            }
            m.render(&mut block, rate);
            drop(m);
            if tx.send(block).is_err() {
                return;
            }
        }
    });
    Ok(stream)
}
