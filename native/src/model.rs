use crate::{audio::*, dock};
use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
pub fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub fn base() -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("StationPilot/Data");
    #[cfg(target_os = "macos")]
    return PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/Station Pilot/data");
    #[cfg(target_os = "linux")]
    return std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/share"))
        .join("station-pilot/data");
}
pub fn clock(t: chrono::DateTime<Local>, settings: &Settings) -> String {
    let format = if settings.time_format == "12h" {
        "%I:%M:%S %p"
    } else {
        "%H:%M:%S"
    };
    t.format(format).to_string()
}
pub fn date(t: chrono::DateTime<Local>, settings: &Settings) -> String {
    t.format(match settings.date_format.as_str() {
        "dmy" => "%d/%m/%Y",
        "mdy" => "%m/%d/%Y",
        _ => "%Y-%m-%d",
    })
    .to_string()
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AppTheme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: AppTheme,
    pub auto: bool,
    pub scheduler: bool,
    pub output: String,
    pub gain: f32,
    pub fade: f32,
    pub queue_hold: f32,
    pub rotation: bool,
    pub key_lock: bool,
    pub artwork: bool,
    pub rotate_artwork: bool,
    pub show_waveforms: bool,
    pub show_clock_date: bool,
    pub date_format: String,
    pub time_format: String,
    pub processor: Processor,
    pub limiter: Limiter,
    pub device: String,
    pub check_updates: bool,
    pub hardware_acceleration: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: AppTheme::Dark,
            auto: true,
            scheduler: false,
            output: "stereo".into(),
            gain: 65.,
            fade: 2.,
            queue_hold: 1.5,
            rotation: false,
            key_lock: true,
            artwork: true,
            rotate_artwork: true,
            show_waveforms: true,
            show_clock_date: false,
            date_format: "iso".into(),
            time_format: "24h".into(),
            processor: presets()[0].1,
            limiter: Mix::default().limit,
            device: String::new(),
            check_updates: false,
            hardware_acceleration: true,
        }
    }
}
impl Settings {
    pub fn mix(&self, balance: f32) -> Mix {
        Mix {
            gain: self.gain / 100.,
            mono: self.output == "mono",
            proc: self.processor,
            limit: self.limiter,
            key: self.key_lock,
            balance,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !(1.0..=2.0).contains(&self.queue_hold)
            || ((self.queue_hold * 10.).round() - self.queue_hold * 10.).abs() > 0.001
        {
            return Err(
                "Queue hold must be between 1.0 and 2.0 seconds in 0.1 second steps".into(),
            );
        }
        let p = self.processor;
        let l = self.limiter;
        for (v, min, max, step) in [
            (self.gain, 0., 100., 1.),
            (self.fade, 0., 12., 0.5),
            (p.highpass, 20., 200., 1.),
            (p.low, -12., 12., 0.5),
            (p.mid, -12., 12., 0.5),
            (p.high, -12., 12., 0.5),
            (p.threshold, -60., 0., 1.),
            (p.ratio, 1., 20., 0.1),
            (p.attack, 1., 250., 1.),
            (p.release, 20., 1000., 1.),
            (p.makeup, -12., 12., 0.5),
            (l.ceiling, -12., -0.5, 0.5),
            (l.release, 20., 500., 5.),
        ] {
            if !(min..=max).contains(&v) || ((v / step).round() - v / step).abs() > 0.001 {
                return Err("Out-of-range audio setting".into());
            }
        }
        if !matches!(self.output.as_str(), "stereo" | "mono")
            || !matches!(self.time_format.as_str(), "system" | "12h" | "24h")
            || !matches!(self.date_format.as_str(), "system" | "iso" | "dmy" | "mdy")
        {
            return Err("Unsupported settings format".into());
        }
        Ok(())
    }
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
pub struct Track {
    pub id: String,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub category: String,
    pub rotation: bool,
    pub duration: f64,
    pub root: Option<PathBuf>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Event {
    pub track: String,
    pub repeat: usize,
    pub date: String,
    pub time: String,
    pub last: String,
}
pub const REPEATS: [&str; 5] = ["Once", "Daily", "Weekly", "Monthly", "Yearly"];
impl Event {
    pub fn due(&self, now: chrono::DateTime<Local>) -> bool {
        let today = now.date_naive();
        let Ok(d) = chrono::NaiveDate::parse_from_str(&self.date, "%Y-%m-%d") else {
            return false;
        };
        if self.last == today.to_string()
            || today < d
            || self.time != now.format("%H:%M").to_string()
        {
            return false;
        }
        match self.repeat {
            0 => today == d,
            1 => true,
            2 => today.weekday() == d.weekday(),
            3 => today.day() == d.day(),
            4 => today.month() == d.month() && today.day() == d.day(),
            _ => false,
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub settings: Settings,
    pub tracks: BTreeMap<String, Track>,
    pub queue: Vec<String>,
    pub events: Vec<Event>,
    pub categories: BTreeSet<String>,
    pub folders: BTreeMap<PathBuf, String>,
    pub history: Vec<String>,
    pub rotation_cursor: usize,
}
pub struct Database(pub rusqlite::Connection);
impl Database {
    pub fn open(dir: &Path) -> Result<(Self, Profile), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let db =
            rusqlite::Connection::open(dir.join("studio.sqlite")).map_err(|e| e.to_string())?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS profile(id INTEGER PRIMARY KEY, data TEXT NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        let p = match db.query_row("SELECT data FROM profile WHERE id=1", [], |r| {
            r.get::<_, String>(0)
        }) {
            Ok(v) => serde_json::from_str(&v).map_err(|e| format!("Profile unreadable: {e}"))?,
            Err(rusqlite::Error::QueryReturnedNoRows) => Profile::default(),
            Err(e) => return Err(e.to_string()),
        };
        Ok((Self(db), p))
    }
    pub fn save(&self, p: &Profile) -> Result<(), String> {
        let value = serde_json::to_string(p).map_err(|e| e.to_string())?;
        self.0
            .execute(
                "INSERT OR REPLACE INTO profile(id,data) VALUES(1,?)",
                [value],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
fn bookmark(key: &str) -> Value {
    if cfg!(windows) {
        json!({"nativeKey":key})
    } else {
        json!({"nativeLink":{"key":key,"parts":[]}})
    }
}
fn text(s: &Value) -> String {
    s.as_str().unwrap_or("").to_string()
}
fn old_path(dir: &Path, source: &Value) -> Option<PathBuf> {
    let key = source["nativeKey"]
        .as_str()
        .or(source["nativeLink"]["key"].as_str())?;
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    dock::desktop_path(&dir.join("MusicLinks").join(key)).ok()
}
pub fn legacy(data: &Value, dir: &Path) -> Result<Profile, String> {
    if data["app"] != "station-pilot" || !matches!(data["version"].as_u64(), Some(1 | 2 | 3)) {
        return Err("Select a Station Pilot JSON backup".into());
    }
    let mut p: Profile = if data["version"] == 3 {
        serde_json::from_value(data["native"].clone()).map_err(|e| e.to_string())?
    } else {
        let mut p = Profile {
            settings: serde_json::from_value(data["settings"].clone())
                .map_err(|e| e.to_string())?,
            ..Default::default()
        };
        let mut roots = BTreeMap::new();
        let lib = &data["library"];
        for f in lib["folders"].as_array().into_iter().flatten() {
            let root = old_path(dir, f)
                .unwrap_or_else(|| PathBuf::from(format!("Missing/{}", text(&f["name"]))));
            roots.insert(text(&f["id"]), root.clone());
            p.folders.insert(root, id());
        }
        for file in lib["files"].as_array().into_iter().flatten() {
            let source = &file["source"];
            let root = roots.get(&text(&source["folderId"])).cloned();
            let path = if let Some(dir) = &root {
                let mut path = dir.clone();
                for part in source["path"].as_array().into_iter().flatten() {
                    let part = text(part);
                    if part.is_empty()
                        || part.contains(['/', '\\', ':'])
                        || matches!(part.as_str(), "." | "..")
                    {
                        return Err("Invalid folder path".into());
                    }
                    path.push(part);
                }
                path
            } else {
                old_path(dir, source).unwrap_or_else(|| {
                    PathBuf::from(format!("Missing/{}", text(&file["fileName"])))
                })
            };
            let t = Track {
                id: text(&file["id"]),
                title: text(&file["title"]),
                artist: text(&file["artist"]),
                path,
                root,
                duration: file["duration"].as_f64().unwrap_or(0.),
                category: text(&file["category"]),
                rotation: file["rotation"].as_bool().unwrap_or(true),
            };
            p.tracks.insert(t.id.clone(), t);
        }
        for category in lib["categories"].as_array().into_iter().flatten() {
            p.categories.insert(text(category));
        }
        p
    };
    p.settings.validate()?;
    if p.tracks.iter().any(|(k, t)| {
        k.is_empty()
            || k != &t.id
            || k.len() > 128
            || t.title.chars().count() > 1024
            || t.artist.chars().count() > 1024
            || t.category.chars().count() > 80
            || !(0.0..=864000.).contains(&t.duration)
    }) || p.events.iter().any(|e| e.repeat >= 5)
        || p.categories
            .iter()
            .any(|c| c.trim().is_empty() || c.chars().count() > 80)
    {
        return Err("Invalid library data".into());
    }
    p.queue.retain(|k| k.is_empty() || p.tracks.contains_key(k));
    p.events.retain(|e| p.tracks.contains_key(&e.track));
    for key in p.folders.values_mut() {
        *key = id()
    }
    Ok(p)
}
impl Profile {
    pub fn backup(&self) -> Value {
        json!({"app":"station-pilot","version":3,"native":self})
    }
    pub fn snapshot(&self, paths: &mut BTreeMap<String, PathBuf>) -> Value {
        let mut folders = vec![];
        let mut files = vec![];
        let mut dirs: BTreeMap<&PathBuf, BTreeSet<Vec<String>>> = BTreeMap::new();
        for track in self.tracks.values() {
            let Some(name) = track.path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let metadata = fs::metadata(&track.path).ok();
            let mut source = None;
            if let Some(root) = &track.root {
                if let (Ok(relative), Some(key)) =
                    (track.path.strip_prefix(root), self.folders.get(root))
                {
                    let parts: Vec<_> = relative
                        .iter()
                        .map(|s| s.to_string_lossy().into_owned())
                        .collect();
                    if !parts.is_empty() && parts.len() <= 128 {
                        for i in 1..parts.len() {
                            dirs.entry(root).or_default().insert(parts[..i].to_vec());
                        }
                        source = Some(json!({"folderId":key,"path":parts}));
                    }
                }
            }
            let source = source.unwrap_or_else(|| {
                let key = if track.id.len() == 32 && track.id.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    track.id.clone()
                } else {
                    id()
                };
                paths.insert(key.clone(), track.path.clone());
                bookmark(&key)
            });
            files.push(json!({"id":track.id,"fileName":name,"artist":track.artist,"title":track.title,"category":track.category,"rotation":track.rotation,"duration":track.duration,"size":metadata.as_ref().map(|m|m.len()).unwrap_or(0),"modified":metadata.as_ref().and_then(|m|m.modified().ok()).and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t|t.as_millis() as u64).unwrap_or(0),"source":source,"namesEdited":true,"missing":metadata.is_none()}));
        }
        for (path, key) in &self.folders {
            paths.insert(key.clone(), path.clone());
            let mut f = bookmark(key);
            f["name"] = path
                .file_name()
                .unwrap_or_else(|| std::ffi::OsStr::new("Music"))
                .to_string_lossy()
                .into_owned()
                .into();
            f["id"] = key.clone().into();
            f["missing"] = (!path.is_dir()).into();
            f["directories"] = json!(dirs.remove(path).unwrap_or_default());
            folders.push(f);
        }
        let mut settings = json!(self.settings);
        settings["sinkId"] = "".into();
        settings.as_object_mut().unwrap().remove("device");
        json!({"platform":if cfg!(windows){"windows"}else{"unix"},"settings":settings,"library":{"folders":folders,"files":files,"categories":self.categories}})
    }
}
