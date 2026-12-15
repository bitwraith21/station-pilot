//! Short, track-aligned peak history. Only the decoder and UI share this lock.
use std::{collections::VecDeque, sync::Mutex};

#[derive(Default)]
pub struct Peaks {
    bins: VecDeque<f32>,
    first: u64,
    end: u64,
    bin_seconds: f64,
    revision: u64,
}

impl Peaks {
    pub fn append(&mut self, rate: u64, start: u64, oldest: u64, frames: &[[f32; 2]]) {
        if frames.is_empty() || rate == 0 {
            return;
        }
        let size = (rate / 500).max(1);
        let seconds = size as f64 / rate as f64;
        if self.end != start || seconds != self.bin_seconds {
            self.bins.clear();
            self.first = start / size;
            self.bin_seconds = seconds;
        }
        let skip = (oldest / size)
            .saturating_sub(self.first)
            .min(self.bins.len() as u64);
        self.bins.drain(..skip as usize);
        self.first += skip;
        self.end = start;
        // Packet boundaries can split a bin. Finish that same bin on the next packet.
        let mut rest = frames;
        while !rest.is_empty() {
            let index = self.end / size;
            let count = rest.len().min((size - self.end % size) as usize);
            let peak = rest[..count]
                .iter()
                .fold(0f32, |p, f| p.max(f[0].abs()).max(f[1].abs()));
            if index == self.first + self.bins.len() as u64 {
                self.bins.push_back(peak);
            } else if let Some(last) = self.bins.back_mut() {
                *last = last.max(peak);
            }
            rest = &rest[count..];
            self.end += count as u64;
        }
        self.revision += 1;
    }
}

#[derive(Default)]
pub struct Waveform {
    revision: u64,
    group: u64,
    first: u64,
    seconds: f64,
    bars: Vec<f32>,
    last_time: Option<f64>,
    cursor: f64,
}

impl Waveform {
    // Aggregate at a fixed scale for this window width, independent of playback.
    // If decoding is busy, translate the previous strip for one more frame.
    pub fn refresh(&mut self, source: &Mutex<Peaks>, seconds_per_pixel: f64) {
        let Ok(p) = source.try_lock() else { return };
        if p.bins.is_empty() {
            return;
        }
        let group = (seconds_per_pixel * 1.5 / p.bin_seconds).round().max(1.) as u64;
        if (p.revision, group) == (self.revision, self.group) {
            return;
        }
        self.group = group;
        self.revision = p.revision;
        self.first = p.first / group;
        self.seconds = p.bin_seconds * group as f64;
        self.bars.clear();
        let mut bins = p.bins.iter().copied();
        let mut count = group - p.first % group;
        while bins.len() != 0 {
            self.bars
                .push(bins.by_ref().take(count as usize).fold(0f32, f32::max));
            count = group;
        }
    }

    // The audio thread reports whole blocks. Interpolate for display only, with
    // a hard bound on extrapolation and immediate jumps for seeks or scratching.
    pub fn position(&mut self, now: f64, raw: f64, speed: f64, running: bool) -> f64 {
        let dt = self.last_time.map_or(0., |t| now - t);
        self.last_time = running.then_some(now);
        let predicted = self.cursor + dt * speed;
        self.cursor = if running && dt > 0. && dt < 0.1 && (predicted - raw).abs() < 0.08 {
            let corrected = predicted + (raw - predicted) * (dt * 8.).min(1.);
            corrected.max(self.cursor).clamp(raw - 0.025, raw + 0.025)
        } else {
            raw
        };
        self.cursor
    }

    pub fn visible(&self, center: f64, span: f64) -> impl Iterator<Item = (f64, f32)> + '_ {
        let step = self.seconds.max(0.000001);
        let origin = center / step - self.first as f64 - 0.5;
        let radius = span / (2. * step);
        let start = ((origin - radius).floor() as usize).min(self.bars.len());
        let end = ((origin + radius + 1.).ceil() as usize).min(self.bars.len());
        self.bars[start..end]
            .iter()
            .enumerate()
            .map(move |(j, &a)| ((start as f64 + j as f64 - origin) * step, a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_stereo_peaks_survive_packet_boundaries_and_scroll() {
        let mut audio = vec![[0.; 2]; 48000];
        audio[3333][0] = -0.75;
        audio[32001][1] = 1.;
        let mut peaks = Peaks::default();
        for (i, part) in audio.chunks(253).enumerate() {
            peaks.append(48000, (i * 253) as u64, 0, part);
        }
        let mut wave = Waveform::default();
        let source = Mutex::new(peaks);
        wave.refresh(&source, 12. / 1400.);
        let base: Vec<_> = wave.visible(0., 12.).filter(|v| v.1 > 0.).collect();
        assert_eq!(base.len(), 2);
        assert_eq!((base[0].1, base[1].1), (0.75, 1.));
        for i in 1..101 {
            let dt = i as f64 / 60.;
            let moved: Vec<_> = wave.visible(dt, 12.).filter(|v| v.1 > 0.).collect();
            assert_eq!(moved.len(), 2);
            for (before, after) in base.iter().zip(moved) {
                assert_eq!(before.1, after.1);
                assert!((before.0 - after.0 - dt).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn busy_decoder_keeps_previous_strip() {
        let source = Mutex::new(Peaks::default());
        source
            .lock()
            .unwrap()
            .append(44100, 0, 0, &[[0.5, 0.1]; 512]);
        let mut wave = Waveform::default();
        wave.refresh(&source, 0.01);
        let _busy = source.lock().unwrap();
        wave.refresh(&source, 0.01);
        assert_eq!(wave.visible(0., 12.).next().unwrap().1, 0.5);
    }

    #[test]
    fn peak_history_follows_buffer_eviction_and_seek() {
        let mut peaks = Peaks::default();
        for i in 0..80 {
            peaks.append(
                1000,
                i * 1000,
                (i * 1000).saturating_sub(7000),
                &[[0.5, 0.1]; 1000],
            );
            assert!(peaks.bins.len() <= 4000);
        }
        peaks.append(1000, 151, 151, &[[0.2, 0.3]; 5]);
        assert_eq!(peaks.first, 75);
        assert_eq!(peaks.bins.len(), 3);
        assert!(peaks.bins.iter().all(|v| *v == 0.3));
    }

    #[test]
    fn block_clock_scrolls_smoothly_and_snaps_to_transport() {
        let mut w = Waveform::default();
        let mut last = 0.;
        for i in 0..120 {
            let t = i as f64 / 60.;
            let raw = (t * 40.).floor() / 40.;
            let pos = w.position(t, raw, 1., true);
            if i > 0 {
                assert!((0.012..0.021).contains(&(pos - last)));
            }
            assert!((pos - raw).abs() <= 0.02501);
            last = pos;
        }
        assert_eq!(w.position(2., 60., 1., true), 60.);
        assert_eq!(w.position(2.01, 59.99, 1., false), 59.99);
        assert_eq!(w.position(2.02, 0., 1., true), 0.);
        for i in 1..100 {
            assert!(w.position(2.02 + i as f64 / 60., 0., 1., true) <= 0.025);
        }
    }
}
