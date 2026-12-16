use super::{audio::*, media::*, model::*};
use chrono::{Local, TimeZone};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

fn temp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("station-pilot-test-{}", id()));
    fs::create_dir(&dir).unwrap();
    dir
}
#[test]
fn theme_survives_restart_backup_and_dock_sharing() {
    let dir = temp();
    let (db, mut profile) = Database::open(&dir).unwrap();
    assert_eq!(profile.settings.theme, AppTheme::Dark);
    profile.settings.theme = AppTheme::Light;
    db.save(&profile).unwrap();
    drop(db);
    let (db, loaded) = Database::open(&dir).unwrap();
    assert_eq!(loaded.settings.theme, AppTheme::Light);
    let mut backup = loaded.backup();
    assert_eq!(
        legacy(&backup, &dir).unwrap().settings.theme,
        AppTheme::Light
    );
    assert_eq!(
        loaded.snapshot(&mut Default::default())["settings"]["theme"],
        "light"
    );
    backup["native"]["settings"]["theme"] = json!("system");
    let restored = legacy(&backup, &dir).unwrap();
    assert_eq!(restored.settings.theme, AppTheme::System);
    assert_eq!(
        restored.snapshot(&mut Default::default())["settings"]["theme"],
        "system"
    );
    backup["native"]["settings"]
        .as_object_mut()
        .unwrap()
        .remove("theme");
    assert_eq!(
        legacy(&backup, &dir).unwrap().settings.theme,
        AppTheme::Dark
    );
    drop(db);
    fs::remove_dir_all(dir).unwrap();
}
fn pcm(value: f32) -> Arc<Stream> {
    let stream = Arc::new(Stream::default());
    {
        let mut b = stream.data.lock().unwrap();
        b.frames = vec![[value, value]; 48000].into();
        b.rate = 48000;
        b.length = 1.;
        b.eof = true
    }
    stream
}
#[test]
fn cue_is_silent_and_replace_cancels_play() {
    let mut m = Mixer::default();
    let mut block = [[1.; 2]; 1024];
    m.decks[0].load(pcm(0.5), 1.);
    m.render(&mut block, 48000.);
    assert_eq!(block[1023], [0.; 2]);
    assert_eq!(m.decks[0].pos, 0.);
    m.decks[0].play(0.);
    m.render(&mut block, 48000.);
    assert!(block[1023][0] > 0.2);
    m.decks[0].load(pcm(0.4), 1.);
    m.render(&mut block, 48000.);
    assert_eq!(block[1023], [0.; 2]);
    assert!(!m.decks[0].playing);
}
#[test]
fn dual_deck_limit_trim_and_crossfade() {
    let mut m = Mixer::default();
    let mut buf = [[0.; 2]; 1024];
    for d in &mut m.decks {
        d.load(pcm(0.9), 1.);
        d.play(0.)
    }
    m.render(&mut buf, 48000.);
    assert!(buf.iter().flatten().all(|x| x.abs() <= 0.708));
    assert!(m.peaks[2] > 0.1);
    m.decks[0].fade(0.01);
    m.decks[1].trim = -12.;
    m.render(&mut buf, 48000.);
    assert!(!m.decks[0].playing);
    assert!(m.decks[1].playing);
    assert!(buf[1023][0] < 0.15 && buf[1023][0] > 0.01);
}
#[test]
fn scratch_and_resample() {
    let mut m = Mixer::default();
    let d = &mut m.decks[0];
    d.load(pcm(0.5), 1.);
    d.seek(0.4);
    d.scratch = Some(0.2);
    let mut buf = [[0.; 2]; 1024];
    m.render(&mut buf, 44100.);
    assert!(m.decks[0].pos < 0.4 && buf[512][0] > 0.01);
    m.decks[0].scratch = None;
    m.decks[0].stop();
    m.decks[0].speed = 1.1;
    m.decks[0].play(0.);
    m.render(&mut buf, 44100.);
    assert!((m.decks[0].pos - 1024. * 1.1 / 44100.).abs() < 1e-6);
}
#[test]
fn all_twenty_presets_are_valid() {
    let list = presets();
    assert_eq!(list.len(), 21);
    for (_, p) in list {
        Settings {
            processor: p,
            ..Settings::default()
        }
        .validate()
        .unwrap()
    }
}
#[test]
fn queue_hold_requires_continuous_hover_and_reorders_immediately() {
    use super::studio::QueueHover;
    let mut hover = QueueHover::default();
    for delay in [1., 1.5, 2.] {
        assert!(!hover.insertion_enabled(2., delay, false));
        assert!(!hover.insertion_enabled(2. + delay as f64 - 0.01, delay, false));
        assert!(hover.insertion_enabled(2. + delay as f64, delay, false));
        assert!(hover.insertion_enabled(6., delay, false));
        hover.reset();
        assert!(!hover.insertion_enabled(7., delay, false));
        hover.reset();
        assert!(hover.insertion_enabled(8., delay, true));
    }
}

#[test]
fn queue_hold_defaults_and_validation() {
    let s: Settings = serde_json::from_value(json!({})).unwrap();
    assert_eq!(s.queue_hold, 1.5);
    for tenths in 10..=20 {
        let s: Settings = serde_json::from_value(json!({"queueHold":tenths as f32/10.})).unwrap();
        s.validate().unwrap();
    }
    for invalid in [0., 0.9, 1.55, 2.1] {
        let s = Settings {
            queue_hold: invalid,
            ..Default::default()
        };
        assert!(s.validate().is_err());
    }
}

#[test]
fn backup_and_legacy_import() {
    let dir = temp();
    let key = id();
    let path = dir.join("track.wav");
    fs::create_dir(dir.join("MusicLinks")).unwrap();
    let mut bytes = super::dock::path_bytes(&path);
    if cfg!(windows) {
        bytes.insert(0, 0);
    }
    fs::write(dir.join("MusicLinks").join(&key), bytes).unwrap();
    let legacy_json = json!({"app":"station-pilot","version":2,"settings":Settings::default(),"library":{"files":[{"id":"demo","title":"Test","artist":"Band","fileName":"track.wav","source":{"nativeKey":key,"nativeLink":{"key":key,"parts":[]}}}],"folders":[],"categories":["test"]}});
    let mut p = legacy(&legacy_json, &dir).unwrap();
    assert_eq!(p.tracks["demo"].path, path);
    p.queue.push("demo".into());
    p.settings.queue_hold = 1.7;
    let restored = legacy(&p.backup(), &dir).unwrap();
    assert_eq!(restored.settings.queue_hold, 1.7);
    assert_eq!(restored.queue, p.queue);
    let (db, _) = Database::open(&dir).unwrap();
    db.save(&p).unwrap();
    drop(db);
    let (db, p2) = Database::open(&dir).unwrap();
    assert_eq!(p2.queue, p.queue);
    assert_eq!(p2.settings.queue_hold, 1.7);
    drop(db);
    fs::remove_dir_all(dir).unwrap()
}
#[test]
fn recurring_events_fire_once_per_day() {
    let now = Local
        .with_ymd_and_hms(2026, 12, 14, 11, 30, 0)
        .single()
        .unwrap();
    for (r, date) in [
        (0, "2026-12-14"),
        (1, "2026-01-01"),
        (2, "2026-12-07"),
        (3, "2026-11-14"),
        (4, "2025-12-14"),
    ] {
        let mut event = Event {
            repeat: r,
            date: date.into(),
            time: "11:30".into(),
            ..Default::default()
        };
        assert!(event.due(now));
        event.last = "2026-12-14".into();
        assert!(!event.due(now));
    }
}
#[test]
fn real_wav_has_a_bounded_decode_window_and_can_seek() {
    let dir = temp();
    let path = dir.join("Song - Artist.wav");
    let len = 40u32 * 16000;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + len).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend([1, 0, 1, 0]);
    data.extend(8000u32.to_le_bytes());
    data.extend(16000u32.to_le_bytes());
    data.extend([2, 0, 16, 0]);
    data.extend(b"data");
    data.extend(len.to_le_bytes());
    data.resize(len as usize + 44, 32);
    fs::write(&path, data).unwrap();
    let t = inspect(path.clone(), None).unwrap();
    assert_eq!(t.title, "Song");
    assert_eq!(t.artist, "Artist");
    assert_eq!(t.duration, 40.);
    let src = Stream::new(path);
    let start = Instant::now();
    for pos in [0, 31 * 8000, 0] {
        src.wanted.store(pos, std::sync::atomic::Ordering::Release);
        loop {
            let b = src.data.lock().unwrap();
            assert!(b.error.is_none(), "{:?}", b.error);
            assert!(b.frames.len() < 23 * 8000);
            if b.at(pos as f64).is_some() {
                break;
            }
            drop(b);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    src.cancel();
    std::thread::sleep(Duration::from_millis(55));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shared_dock_snapshot_uses_opaque_links_and_relative_paths() {
    let mut p = Profile::default();
    let root = PathBuf::from("StationMusic");
    let key = id();
    p.folders.insert(root.clone(), key.clone());
    let t = Track {
        id: id(),
        title: "Example".into(),
        root: Some(root.clone()),
        path: root.join("Albums").join("Song.flac"),
        ..Default::default()
    };
    p.tracks.insert(t.id.clone(), t);
    let mut paths = std::collections::BTreeMap::new();
    let v = p.snapshot(&mut paths);
    assert_eq!(paths.get(&key), Some(&root));
    assert_eq!(
        v["library"]["files"][0]["source"]["path"],
        json!(["Albums", "Song.flac"])
    );
    assert_eq!(v["settings"]["sinkId"], "");
    assert!(v["settings"].get("device").is_none());
}
#[test]
fn damaged_settings_and_traversal_are_rejected() {
    let mut profile = Profile::default();
    profile.settings.gain = 1000.;
    assert!(legacy(&profile.backup(), std::path::Path::new(".")).is_err());
    let bad = json!({"app":"station-pilot","version":2,"settings":Settings::default(),"library":{"folders":[{"id":"test","name":"demo"}],"files":[{"id":"demo","source":{"folderId":"test","path":["..","example.wav"]}}]}});
    assert!(legacy(&bad, std::path::Path::new(".")).is_err());
}

#[test]
fn graphics_recovery_preserves_library_and_unknown_settings() {
    use super::graphics::Mode;
    let dir = temp();
    let (db, _) = Database::open(&dir).unwrap();
    let mut original = json!({
        "settings":{"hardwareAcceleration":false,"gain":32.0,"other":"preserve"},
        "queue":["song"],"folders":{"music":"Artist"},"extra":42
    });
    db.0.execute("INSERT INTO profile VALUES(1,?)", [original.to_string()])
        .unwrap();
    let mut profile: Profile = serde_json::from_value(original.clone()).unwrap();
    let mode = Mode::begin(&dir, profile.settings.hardware_acceleration, true);
    assert_eq!(mode, Mode::Recover);
    mode.ready(&dir, &db, &mut profile).unwrap();
    assert!(profile.settings.hardware_acceleration);
    let actual: String =
        db.0.query_row("SELECT data FROM profile WHERE id=1", [], |r| r.get(0))
            .unwrap();
    original["settings"]["hardwareAcceleration"] = json!(true);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&actual).unwrap(),
        original
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn interrupted_software_start_recovers_on_next_launch() {
    use super::graphics::Mode;
    let dir = temp();
    let (db, mut p) = Database::open(&dir).unwrap();
    p.settings.hardware_acceleration = false;
    db.save(&p).unwrap();
    assert_eq!(Mode::begin(&dir, false, false), Mode::Software);
    let retry = Mode::begin(&dir, false, false);
    assert_eq!(retry, Mode::Recover);
    retry.ready(&dir, &db, &mut p).unwrap();
    assert_eq!(
        Mode::begin(&dir, p.settings.hardware_acceleration, false),
        Mode::Auto
    );
    let software = Mode::begin(&dir, false, false);
    assert_eq!(software, Mode::Software);
    p.settings.hardware_acceleration = false;
    software.ready(&dir, &db, &mut p).unwrap();
    assert!(!p.settings.hardware_acceleration);
    assert_eq!(Mode::begin(&dir, false, false), Mode::Software);
}

#[test]
fn queue_times_are_stable_across_second_boundaries_and_follow_seeks() {
    use super::studio::{queue_starts, View};
    let mut v = View::empty();
    v.duration = 208.25;
    v.playing = true;
    let mut p = Profile::default();
    p.settings.fade = 2.;
    p.queue = vec!["a".into(), "b".into(), String::new(), "a".into()];
    for (name, duration) in [("a", 295.6), ("b", 231.2)] {
        p.tracks.insert(
            name.into(),
            Track {
                duration,
                ..Default::default()
            },
        );
    }
    for frame in 0..180 {
        let ms = frame * 17;
        v.pos = 33.1 + ((ms / 23) * 23) as f64 / 1000.;
        let starts = queue_starts(&p, &mut v, 850 + ms);
        assert_eq!(starts, vec![Some(174000), Some(467600), Some(698800), None]);
    }
    v.pos = 180.25;
    v.speed = 1.12;
    assert_eq!(queue_starts(&p, &mut v, 4000)[0], Some(27000));
    v.playing = false;
    v.track = Some(Track::default());
    assert_eq!(queue_starts(&p, &mut v, 5000)[0], Some(28000));
    assert_eq!(queue_starts(&p, &mut v, 6000)[0], Some(29000));
    v.playing = true;
    assert_eq!(queue_starts(&p, &mut v, 9000)[0], Some(32000));
}

#[test]
fn consecutive_takes_alternate_real_decks_and_preserve_incoming_position() {
    let mut mix = Mixer::default();
    mix.config.proc.enabled = false;
    mix.config.gain = 1.;
    mix.decks[0].load(pcm(0.2), 1.);
    mix.decks[0].play(0.);
    mix.render(&mut [[0.; 2]; 512], 48000.);
    for from in [0, 1, 0] {
        let dest = 1 - from;
        let (a, b) = if from == 0 { (0.2, 0.6) } else { (0.6, 0.2) };
        mix.config.balance = if from == 0 { -1. } else { 1. };
        let next = pcm(b);
        mix.decks[dest].load(next.clone(), 1.);
        mix.decks[dest].seek(0.1);
        mix.handoff(from, 0.1);
        assert!(Arc::ptr_eq(mix.decks[dest].source.as_ref().unwrap(), &next));
        assert_eq!(mix.config.balance, 0.);
        assert_eq!(mix.decks[dest].pos, 0.1);
        let mut block = [[0.; 2]; 2400];
        mix.render(&mut block, 48000.);
        assert!((block[0][0] - a).abs() < 0.001);
        assert!((block[2399][0] - 0.4).abs() < 0.001);
        for i in 0..2 {
            let fade = mix.decks[i].fade_state().unwrap();
            assert_eq!(fade.incoming, i == dest);
            assert!((fade.level - 0.5).abs() < 0.001);
        }
        mix.render(&mut block, 48000.);
        assert!((block[2399][0] - b).abs() < 0.001);
        mix.render(&mut [[0.; 2]; 128], 48000.);
        assert!(!mix.decks[from].playing);
        assert_eq!(mix.decks[from].pos, 0.);
        assert!(mix.decks[dest].playing);
        assert!(mix.decks[dest].fade_state().is_none());
    }
}

#[test]
fn stopping_outgoing_deck_does_not_stop_incoming_song() {
    let mut m = Mixer::default();
    m.decks[1].load(pcm(0.15), 1.);
    m.decks[1].play(0.);
    let mut block = [[0.; 2]; 512];
    m.render(&mut block, 48000.);
    m.decks[0].load(pcm(0.3), 1.);
    m.handoff(1, 0.2);
    m.render(&mut block, 48000.);
    m.decks[1].stop();
    m.render(&mut block, 48000.);
    assert!(m.decks[0].playing && !m.decks[1].playing);
    assert!(block.last().unwrap()[0] > 0.);
}

#[test]
fn eject_releases_the_source_and_leaves_the_other_deck_running() {
    let mut mix = Mixer::default();
    for d in &mut mix.decks {
        d.load(pcm(0.15), 1.);
        d.play(0.);
    }
    mix.render(&mut [[0.; 2]; 512], 48000.);
    mix.decks[0].eject();
    let mut block = [[0.; 2]; 512];
    mix.render(&mut block, 48000.);
    assert!(mix.decks[0].source.is_none());
    assert!(!mix.decks[0].playing);
    assert_eq!(mix.decks[0].pos, 0.);
    assert!(mix.decks[1].playing && block[511][0] > 0.);
}
#[test]
fn manual_standby_adds_time_but_preloaded_queue_head_counts_only_once() {
    use super::studio::{queue_starts_with_cue, View};
    let mut p = Profile::default();
    p.settings.fade = 2.;
    p.queue = vec!["a".into(), "a".into()];
    p.tracks.insert(
        "a".into(),
        Track {
            duration: 40.,
            ..Default::default()
        },
    );
    let mut program = View::empty();
    program.duration = 60.;
    program.playing = true;
    let mut other = View::empty();
    other.track = Some(Track::default());
    other.duration = 40.;
    other.pos = 10.;
    assert_eq!(
        queue_starts_with_cue(&p, &mut program, Some(&other), 0),
        vec![Some(86000), Some(124000)]
    );
    other.reserved = true;
    assert_eq!(
        queue_starts_with_cue(&p, &mut program, Some(&other), 0),
        vec![Some(58000), Some(86000)]
    );
}

#[test]
fn intro_detects_either_channel_and_ignores_clicks_and_short_gaps() {
    let mut scan = Intro::default();
    let mut audio = vec![[0.0001, 0.]; 48000];
    audio[80][1] = 1.;
    audio.extend([[0., -0.004]; 1000]);
    assert_eq!(
        audio.chunks(113).find_map(|part| scan.scan(48000, part)),
        Some(46080)
    );
    let mut scan = Intro::default();
    assert_eq!(scan.scan(48000, &[[0.; 2]; 12000]), None);
    assert_eq!(scan.scan(48000, &[[0.1, 0.]; 480]), Some(0));
}

#[test]
fn queue_scans_past_decode_window_and_rejects_silent_tracks() {
    let dir = temp();
    for silent in [false, true] {
        let path = dir.join(format!("{silent}.wav"));
        let mut wav = b"RIFF".to_vec();
        let len = 22u32 * 16000;
        wav.extend((36 + len).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(len.to_le_bytes());
        wav.resize(44 + len as usize, 0);
        if !silent {
            wav[44 + 20 * 16000..].fill(32);
        }
        fs::write(&path, wav).unwrap();
        let stream = Stream::queued(path);
        let start = Instant::now();
        loop {
            let b = stream.data.lock().unwrap();
            if b.error.is_some() {
                assert!(silent && b.error.as_ref().unwrap().contains("No audible"));
                break;
            }
            if b.eof {
                assert!(!silent);
                assert_eq!(b.cue_frame, Some(159680));
                assert!(b.frames.len() < 16 * 8000);
                assert!(b.at(160000.).unwrap()[0] > 0.1);
                break;
            }
            drop(b);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        stream.cancel();
    }
    std::thread::sleep(Duration::from_millis(60));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn idle_queue_follows_clock_then_anchors_on_play() {
    use super::studio::{queue_starts, View};
    let mut v = View::empty();
    let mut p = Profile::default();
    p.settings.fade = 2.;
    for (id, duration) in [("Anak", 238.), ("Another Day", 323.), ("Everything", 393.)] {
        p.tracks.insert(
            id.into(),
            Track {
                duration,
                ..Default::default()
            },
        );
        p.queue.push(id.into());
    }
    for now in [100, 1100, 2300] {
        assert_eq!(
            queue_starts(&p, &mut v, now),
            vec![Some(now), Some(now + 236000), Some(now + 557000)]
        );
    }
    let id = p.queue.remove(0);
    v.track = Some(p.tracks[&id].clone());
    v.duration = 238.;
    assert_eq!(
        queue_starts(&p, &mut v, 3000),
        vec![Some(239000), Some(560000)]
    );
    v.playing = true;
    for elapsed in [0, 850, 1000, 3800] {
        v.pos = elapsed as f64 / 1000.;
        assert_eq!(
            queue_starts(&p, &mut v, 3000 + elapsed),
            vec![Some(239000), Some(560000)]
        );
    }
}

#[test]
fn idle_estimates_respect_stop_and_unknown_duration() {
    use super::studio::{queue_starts, View};
    let mut v = View::empty();
    let mut p = Profile::default();
    p.tracks.insert(
        "intro".into(),
        Track {
            duration: 10.,
            ..Default::default()
        },
    );
    p.tracks.insert("unknown".into(), Track::default());
    p.queue = vec!["intro".into(), String::new(), "intro".into()];
    assert_eq!(
        queue_starts(&p, &mut v, 1000),
        vec![Some(1000), Some(11000), None]
    );
    p.queue = vec!["unknown".into(), "intro".into()];
    assert_eq!(queue_starts(&p, &mut v, 1000), vec![Some(1000), None]);
    v.track = Some(Track::default());
    v.duration = 30.;
    v.pos = 29.9;
    p.settings.fade = 2.;
    assert_eq!(queue_starts(&p, &mut v, 1000)[0], Some(1000));
}
