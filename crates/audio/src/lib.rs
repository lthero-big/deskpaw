//! Built-in and content-pack sound effects. Where built-in clips come from: `sounds/README.md`.
//! Windows and macOS play through the default device.
//! Other targets use silent output so tests need no audio drivers.
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    hash::{BuildHasher, RandomState},
    sync::{mpsc, Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

mod files {
    include!(concat!(env!("OUT_DIR"), "/sounds.rs"));
}

/// Sample rate of every clip. Nothing in them reaches above 8 kHz.
pub const SAMPLE_RATE: u32 = 24_000;
/// Single WAV clip byte limit (256 KiB, covers 4 s of 24 kHz mono PCM16 + header).
pub const MAX_CLIP_BYTES: usize = 256 << 10;
/// Total audio byte budget across one content pack (4 MiB).
pub const MAX_PACK_AUDIO_BYTES: usize = 4 << 20;
pub const MIN_DURATION_SECS: f64 = 0.05;
pub const MAX_DURATION_SECS: f64 = 4.0;
pub const MAX_CLIPS_PER_GROUP: usize = 8;

const SCHEMA_VERSION: u64 = 1;

/// Built-in system sound group ids.
pub const CLICK: &str = "click";
pub const RIGHT_CLICK: &str = "right-click";
pub const SCROLL: &str = "scroll";
pub const FALL: &str = "fall";
pub const PURR: &str = "purr";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundLicense {
    SelfMade,
    Cc0,
    PublicDomain,
}

impl SoundLicense {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "self-made" => Some(Self::SelfMade),
            "cc0" => Some(Self::Cc0),
            "public-domain" => Some(Self::PublicDomain),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SoundSource {
    pub clips: Vec<String>,
    pub license: SoundLicense,
    pub author: String,
    pub origin: String,
    pub verified_on: String,
}

/// Zero-copy wrapper for built-in WAV slices and ref-counted content-pack WAV buffers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClipBytes {
    Static(&'static [u8]),
    Owned(Arc<[u8]>),
}

impl AsRef<[u8]> for ClipBytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Static(b) => b,
            Self::Owned(b) => b,
        }
    }
}

/// One logical sound group (e.g. `"cat"`, `"dog-small"`, `"purr"`, `"click"`).
#[derive(Clone, Debug)]
pub struct SoundGroup {
    pub id: String,
    pub gap_ms: u32,
    pub click: bool,
    pub clips: Vec<ClipBytes>,
    pub sources: Vec<SoundSource>,
}

impl SoundGroup {
    pub fn gap(&self) -> Duration {
        Duration::from_millis(u64::from(self.gap_ms))
    }

    /// Parse and validate one `sounds/*.json` entry and all referenced WAV clips.
    pub fn parse(
        file: &str,
        json: &[u8],
        load_wav: impl FnMut(&str) -> Result<ClipBytes, String>,
    ) -> Result<Self, String> {
        Self::parse_inner(file, json, load_wav, true)
    }

    fn parse_inner(
        file: &str,
        json: &[u8],
        mut load_wav: impl FnMut(&str) -> Result<ClipBytes, String>,
        verify_wav: bool,
    ) -> Result<Self, String> {
        let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json);
        let value: Value = serde_json::from_slice(json)
            .map_err(|e| format!("文件 {file} 不是正确的 JSON（{e}）"))?;
        let Some(map) = value.as_object() else {
            return Err(format!("文件 {file} 最外层应为对象 {{ … }}"));
        };
        match map.get("schema_version").and_then(Value::as_u64) {
            Some(SCHEMA_VERSION) => {}
            Some(v) if v > SCHEMA_VERSION => {
                return Err(format!("文件 {file} 的 schema_version 应为 {SCHEMA_VERSION}，实际是 {v}，请更新软件"));
            }
            Some(v) => return Err(format!("文件 {file} 的 schema_version 应为 {SCHEMA_VERSION}，实际是 {v}")),
            None => return Err(format!("文件 {file} 缺少 schema_version")),
        }

        const ALLOWED: &[&str] = &["schema_version", "id", "gap_ms", "click", "clips", "sources"];
        for key in map.keys() {
            if !ALLOWED.contains(&key.as_str()) {
                return Err(format!("文件 {file} 包含不认识的字段 {key}，请检查拼写或更新软件"));
            }
        }

        let id = map
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| valid_id(s))
            .ok_or_else(|| format!("文件 {file} 的 id 无效（仅限小写 ASCII 字母、数字、-、_）"))?
            .to_owned();

        let gap_ms = match map.get("gap_ms") {
            None | Some(Value::Null) => 4000u32,
            Some(v) => match v.as_u64() {
                Some(n) if (20..=30_000).contains(&n) => n as u32,
                _ => return Err(format!("文件 {file} 的 gap_ms 应为 20..=30000 之间的整数")),
            },
        };

        let click = match map.get("click") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(format!("文件 {file} 的 click 应为 true 或 false")),
        };

        let clip_names_val = map
            .get("clips")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("文件 {file} 缺少 clips 数组"))?;
        if clip_names_val.is_empty() || clip_names_val.len() > MAX_CLIPS_PER_GROUP {
            return Err(format!("文件 {file} 的 clips 数量应为 1..={MAX_CLIPS_PER_GROUP}"));
        }
        let mut clip_names = Vec::with_capacity(clip_names_val.len());
        let mut clip_set = HashSet::new();
        for (i, v) in clip_names_val.iter().enumerate() {
            let Some(name) = v.as_str() else {
                return Err(format!("文件 {file} 的 clips[{i}] 应为文件名字符串"));
            };
            if !valid_wav_filename(name) {
                return Err(format!("文件 {file} 的 clips[{i}] 文件名无效：{name}"));
            }
            if !clip_set.insert(name.to_owned()) {
                return Err(format!("文件 {file} 的 clips 包含重复文件 {name}"));
            }
            clip_names.push(name.to_owned());
        }

        let sources_val = map
            .get("sources")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| format!("文件 {file} 缺少非空 sources 来源记录"))?;
        let mut covered = BTreeSet::new();
        let mut sources = Vec::with_capacity(sources_val.len());
        for (i, item) in sources_val.iter().enumerate() {
            let Some(obj) = item.as_object() else {
                return Err(format!("文件 {file} 的 sources[{i}] 应为对象"));
            };
            const SRC_KEYS: &[&str] = &["clips", "license", "author", "origin", "verified_on"];
            for key in obj.keys() {
                if !SRC_KEYS.contains(&key.as_str()) {
                    return Err(format!("文件 {file} 的 sources[{i}] 包含不认识的字段 {key}"));
                }
            }
            let license_str = obj
                .get("license")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("文件 {file} 的 sources[{i}] 缺少 license"))?;
            let license = SoundLicense::parse(license_str).ok_or_else(|| {
                format!(
                    "文件 {file} 的 sources[{i}].license 仅允许 self-made、cc0 或 public-domain，实际是 {license_str}"
                )
            })?;
            let author = non_empty_str(obj.get("author"))
                .ok_or_else(|| format!("文件 {file} 的 sources[{i}] 缺少 author"))?;
            let origin = non_empty_str(obj.get("origin"))
                .ok_or_else(|| format!("文件 {file} 的 sources[{i}] 缺少 origin"))?;
            let verified_on = non_empty_str(obj.get("verified_on"))
                .filter(|d| valid_date(d))
                .ok_or_else(|| format!("文件 {file} 的 sources[{i}].verified_on 应为 YYYY-MM-DD 日期"))?;
            let src_clips_val = obj
                .get("clips")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| format!("文件 {file} 的 sources[{i}] 缺少非空 clips"))?;
            let mut src_clips = Vec::with_capacity(src_clips_val.len());
            for (j, cv) in src_clips_val.iter().enumerate() {
                let Some(name) = cv.as_str() else {
                    return Err(format!("文件 {file} 的 sources[{i}].clips[{j}] 应为字符串"));
                };
                if !clip_set.contains(name) {
                    return Err(format!("文件 {file} 的 sources[{i}] 引用了不在 clips 中的文件 {name}"));
                }
                covered.insert(name.to_owned());
                src_clips.push(name.to_owned());
            }
            sources.push(SoundSource { clips: src_clips, license, author, origin, verified_on });
        }
        for name in &clip_names {
            if !covered.contains(name) {
                return Err(format!("文件 {file} 的音频 {name} 缺少来源记录（sources）"));
            }
        }

        let mut clips = Vec::with_capacity(clip_names.len());
        for name in &clip_names {
            let bytes = load_wav(name).map_err(|e| format!("文件 {file} 读不到音频 {name}（{e}）"))?;
            if verify_wav {
                validate_wav(bytes.as_ref()).map_err(|e| format!("文件 {file} 的音频 {name} 不符合要求（{e}）"))?;
            }
            clips.push(bytes);
        }

        Ok(SoundGroup { id, gap_ms, click, clips, sources })
    }
}

/// Collection of sound groups (built-in + content pack overlay).
#[derive(Clone, Debug, Default)]
pub struct SoundBank {
    groups: Vec<SoundGroup>,
}

impl SoundBank {
    pub fn builtin() -> &'static SoundBank {
        static ALL: OnceLock<SoundBank> = OnceLock::new();
        ALL.get_or_init(|| {
            let mut bank = SoundBank::default();
            for &(file, json) in files::FILES {
                if !file.ends_with(".json") {
                    continue;
                }
                // Built-in WAVs are verified by unit tests; avoid touching every
                // embedded audio page at startup.
                let group = SoundGroup::parse_inner(
                    file,
                    json,
                    |name| {
                        files::FILES
                            .iter()
                            .find(|(f, _)| *f == name)
                            .map(|(_, data)| ClipBytes::Static(data))
                            .ok_or_else(|| format!("缺少内置音频 {name}"))
                    },
                    false,
                )
                .unwrap_or_else(|e| panic!("{e}"));
                assert!(bank.get(&group.id).is_none(), "重复的内置声音组 {}", group.id);
                bank.groups.push(group);
            }
            bank
        })
    }

    pub fn overlay(&mut self, group: SoundGroup, newer: bool) {
        match self.groups.iter_mut().find(|old| old.id == group.id) {
            Some(old) if newer => *old = group,
            None => self.groups.push(group),
            _ => {}
        }
    }

    pub fn groups(&self) -> &[SoundGroup] {
        &self.groups
    }

    pub fn get(&self, id: &str) -> Option<&SoundGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn is_click(&self, id: &str) -> bool {
        self.get(id).is_some_and(|g| g.click)
    }
}

fn valid_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn valid_wav_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name.ends_with(".wav")
        && !name.starts_with('.')
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn non_empty_str(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| {
        s[r].bytes().all(|c| c.is_ascii_digit()).then(|| s[..].as_bytes())
    };
    if digits(0..4).is_none() || digits(5..7).is_none() || digits(8..10).is_none() {
        return false;
    }
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// Validate a WAV clip against format, sample rate, duration, and single-file size limits.
pub fn validate_wav(wav: &[u8]) -> Result<usize, String> {
    if wav.is_empty() || wav.len() > MAX_CLIP_BYTES {
        return Err(format!("大小应为 1..={MAX_CLIP_BYTES} 字节，实际 {} 字节", wav.len()));
    }
    let mut reader = hound::WavReader::new(wav).map_err(|e| format!("WAV 格式或解码失败：{e}"))?;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    if reader.spec() != spec {
        return Err("WAV 格式或解码失败：expected mono 24 kHz PCM16".into());
    }
    let mut count = 0usize;
    for sample in reader.samples::<i16>() {
        sample.map_err(|e| format!("WAV 格式或解码失败：{e}"))?;
        count += 1;
    }
    let secs = count as f64 / f64::from(SAMPLE_RATE);
    if !(MIN_DURATION_SECS..=MAX_DURATION_SECS).contains(&secs) {
        return Err(format!(
            "时长 {secs:.2} 秒超出允许范围 {MIN_DURATION_SECS:.2}..={MAX_DURATION_SECS:.2} 秒"
        ));
    }
    Ok(count)
}

fn decode(wav: &[u8]) -> hound::Result<Vec<i16>> {
    let mut reader = hound::WavReader::new(wav)?;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    if reader.spec() != spec {
        return Err(hound::Error::FormatError("expected mono 24 kHz PCM16"));
    }
    reader.samples().collect()
}

/// One playback: which version, how fast (which also shifts the pitch) and how loud.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Take {
    index: usize,
    speed: f32,
    gain: f32,
}

/// Decides whether and how each request is played.
struct Picker {
    last: HashMap<String, (Instant, usize)>,
    rng: u64,
}

impl Picker {
    fn new(seed: u64) -> Self {
        Self { last: HashMap::new(), rng: seed | 1 }
    }

    /// Xorshift64.
    fn random(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * ((self.random() >> 40) as f32 / (1u64 << 24) as f32)
    }

    fn pick(&mut self, group: &SoundGroup, at: Instant) -> Option<Take> {
        let count = group.clips.len() as u64;
        if count == 0 {
            return None;
        }
        let last = self.last.get(&group.id).copied();
        if last.is_some_and(|(t, _)| at.saturating_duration_since(t) < group.gap()) {
            return None;
        }
        let index = if count == 1 {
            0
        } else {
            match last {
                // Skip over the previous version.
                Some((_, old)) if (old as u64) < count => {
                    let i = (self.random() % (count - 1)) as usize;
                    i + (i >= old) as usize
                }
                _ => (self.random() % count) as usize,
            }
        };
        self.last.insert(group.id.clone(), (at, index));
        Some(Take { index, speed: self.between(0.95, 1.05), gain: self.between(0.8, 1.) })
    }
}

/// Requests waiting for the audio thread, and clips playing at once.
const LIMIT: usize = 6;

#[derive(Clone)]
pub struct Audio {
    cutoff: Arc<Mutex<Option<Instant>>>,
    tx: mpsc::SyncSender<(String, f32, Instant)>,
    bank: Arc<Mutex<Arc<SoundBank>>>,
}

impl Audio {
    pub fn new() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<(String, f32, Instant)>(LIMIT);
        let bank = Arc::new(Mutex::new(Arc::new(SoundBank::builtin().clone())));
        let shared = bank.clone();
        let cutoff = Arc::new(Mutex::new(None));
        let stopped = cutoff.clone();
        thread::Builder::new().spawn(move || {
            let mut picker = Picker::new(RandomState::new().hash_one(0));
            let mut speaker = Speaker::default();
            loop {
                // Block for good while the device is closed, so silence costs nothing.
                let next = match speaker.close_after() {
                    Some(wait) => rx.recv_timeout(wait),
                    None => rx.recv().map_err(Into::into),
                };
                match next {
                    Ok((id, volume, at)) => {
                        if id.is_empty() || stopped.lock().unwrap().is_some_and(|t| at <= t) {
                            speaker = Speaker::default();
                            continue;
                        }
                        let current = shared.lock().unwrap().clone();
                        if let Some(group) = current.get(&id) {
                            if let Some(take) = picker.pick(group, at) {
                                // 解码失败时仅跳过当前片段，不影响其他声音。
                                if let Some(wav) = group.clips.get(take.index) {
                                    if let Ok(samples) = decode(wav.as_ref()) {
                                        speaker.play(samples, take.speed, volume * take.gain);
                                    }
                                }
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => speaker = Speaker::default(),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })?;
        Ok(Self { tx, bank, cutoff })
    }

    /// Discard pending clips and wake the worker to drop its output stream.
    pub fn stop(&self) {
        let now = Instant::now();
        *self.cutoff.lock().unwrap() = Some(now);
        let _ = self.tx.try_send((String::new(), 0., now));
    }

    /// Hot-reload the active sound bank without restarting.
    pub fn reload(&self, bank: Arc<SoundBank>) {
        *self.bank.lock().unwrap() = bank;
    }

    pub fn is_click(&self, id: &str) -> bool {
        self.bank.lock().unwrap().is_click(id)
    }

    /// Best effort. Drop excess events instead of waiting for a speaker.
    pub fn play(&self, id: &str, volume: f32) {
        if volume.is_finite() && volume > 0.0 && !id.is_empty() {
            let _ = self.tx.try_send((id.to_owned(), volume.min(1.0), Instant::now()));
        }
    }
}

/// The default output device. Opened by the first clip and shared by those that follow, because opening
/// it takes time and closing it cuts off what is still in its buffer. Closed after a short silence,
/// so the next clip finds the current default device.
#[cfg(any(windows, target_os = "macos"))]
#[derive(Default)]
struct Speaker {
    device: Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    /// When each playing clip ends.
    ends: Vec<Instant>,
    /// When to close the device.
    close: Option<Instant>,
}

#[cfg(any(windows, target_os = "macos"))]
impl Speaker {
    const IDLE: Duration = Duration::from_secs(3);

    fn close_after(&self) -> Option<Duration> {
        self.close.map(|at| at.saturating_duration_since(Instant::now()))
    }

    fn play(&mut self, samples: Vec<i16>, speed: f32, volume: f32) {
        let now = Instant::now();
        self.ends.retain(|end| *end > now);
        if self.ends.len() >= LIMIT {
            return;
        }
        if self.device.is_none() {
            self.device = rodio::OutputStream::try_default().ok();
        }
        let Some((_, handle)) = &self.device else { return };
        let Ok(sink) = rodio::Sink::try_new(handle) else {
            // The device is gone. Look for another one next time.
            *self = Self::default();
            return;
        };
        let rate = (SAMPLE_RATE as f32 * speed) as u32;
        let end = Instant::now() + Duration::from_secs_f64(samples.len() as f64 / rate as f64);
        sink.set_volume(volume);
        sink.append(rodio::buffer::SamplesBuffer::new(1, rate, samples));
        sink.detach();
        self.ends.push(end);
        self.close = self.close.max(Some(end + Self::IDLE));
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
#[derive(Default)]
struct Speaker;

#[cfg(not(any(windows, target_os = "macos")))]
impl Speaker {
    fn close_after(&self) -> Option<Duration> {
        None
    }
    fn play(&mut self, _: Vec<i16>, _: f32, _: f32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn max_secs(id: &str) -> f64 {
        match id {
            CLICK | RIGHT_CLICK => 0.12,
            PURR => 3.3,
            _ => 1.2,
        }
    }

    /// Loudest 100 ms of the clip in dBFS.
    fn loudness(pcm: &[i16]) -> f64 {
        let window = (SAMPLE_RATE as usize / 10).min(pcm.len());
        let energy = |s: &[i16]| s.iter().map(|&v| (v as f64 / 32768.).powi(2)).sum::<f64>() / window as f64;
        10. * pcm.windows(window).step_by(240).map(energy).fold(0., f64::max).log10()
    }

    fn make_wav(sample_rate: u32, channels: u16, samples: usize) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
        for i in 0..samples {
            let v = ((i as f32 * 0.05).sin() * 2000.0) as i16;
            writer.write_sample(v).unwrap();
        }
        writer.finalize().unwrap();
        cursor.into_inner()
    }

    #[test]
    fn every_clip_is_short_soft_and_clean() {
        let bank = SoundBank::builtin();
        assert_eq!(bank.groups().len(), 13);
        let mut total = 0;
        for group in bank.groups() {
            assert!((4..=6).contains(&group.clips.len()), "{}", group.id);
            let mut levels = vec![];
            for (i, wav) in group.clips.iter().enumerate() {
                let name = format!("{} {}", group.id, i + 1);
                total += wav.as_ref().len();
                validate_wav(wav.as_ref()).expect(&name);
                let pcm = decode(wav.as_ref()).unwrap();
                let secs = pcm.len() as f64 / SAMPLE_RATE as f64;
                assert!((0.05..=max_secs(&group.id)).contains(&secs), "{name}: {secs:.2} s");
                let level = loudness(&pcm);
                assert!((-30. ..=-19.).contains(&level), "{name}: {level:.1} dB");
                levels.push(level);
                let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
                assert!(peak <= 16384, "{name}: peak {peak}");
                // Silent ends, or it would click.
                let edge = SAMPLE_RATE as usize / 500;
                let ends = pcm[..edge].iter().chain(&pcm[pcm.len() - edge..]);
                assert!(ends.map(|v| v.unsigned_abs()).max().unwrap() <= 32, "{name}: edges");
                let mean = pcm.iter().map(|&v| v as f64).sum::<f64>() / pcm.len() as f64;
                assert!(mean.abs() < 33., "{name}: offset {mean:.1}");
            }
            let range = levels.iter().fold(f64::MIN, |a, &b| a.max(b)) - levels.iter().fold(f64::MAX, |a, &b| a.min(b));
            assert!(range <= 3., "{}: versions differ by {range:.1} dB", group.id);
        }
        // They are part of the program, so this is what the download grows by.
        assert!(total <= 2_000_000, "{total} bytes");
    }

    #[test]
    fn versions_never_repeat_and_vary_slightly() {
        let bank = SoundBank::builtin();
        for group in bank.groups() {
            let mut picker = Picker::new(7);
            let mut at = Instant::now();
            let mut seen = vec![0; group.clips.len()];
            let mut last: Option<Take> = None;
            for _ in 0..500 {
                at += group.gap();
                let take = picker.pick(group, at).unwrap();
                assert!((0.95..=1.05).contains(&take.speed) && (0.8..=1.).contains(&take.gain), "{take:?}");
                if let Some(last) = last {
                    assert_ne!(take.index, last.index, "{}", group.id);
                    assert_ne!((take.speed, take.gain), (last.speed, last.gain));
                }
                seen[take.index] += 1;
                last = Some(take);
            }
            assert!(seen.iter().all(|&n| n > 30), "{} {seen:?}", group.id);
        }
    }

    #[test]
    fn bursts_play_only_the_first() {
        let bank = SoundBank::builtin();
        for group in bank.groups().iter().filter(|g| !g.click) {
            let mut picker = Picker::new(7);
            let start = Instant::now();
            assert!(picker.pick(group, start).is_some());
            // Dropped requests do not push the next one back.
            for ms in (0..group.gap().as_millis() as u64).step_by(100) {
                assert_eq!(picker.pick(group, start + Duration::from_millis(ms)), None, "{} {ms}", group.id);
            }
            assert!(picker.pick(group, start + group.gap()).is_some());
        }
        // Different sounds do not hold each other back.
        let mut picker = Picker::new(7);
        let now = Instant::now();
        assert!(bank.groups().iter().all(|g| picker.pick(g, now).is_some()));
    }

    #[test]
    fn a_purr_ends_before_the_next() {
        let purr = SoundBank::builtin().get(PURR).unwrap();
        for wav in &purr.clips {
            let slowest = decode(wav.as_ref()).unwrap().len() as f64 / SAMPLE_RATE as f64 / 0.95;
            assert!(slowest < purr.gap().as_secs_f64());
        }
    }

    #[test]
    fn full_queue_never_waits() {
        let (tx, rx) = mpsc::sync_channel(1);
        let audio = Audio {
            tx,
            cutoff: Default::default(),
            bank: Arc::new(Mutex::new(Arc::new(SoundBank::builtin().clone()))),
        };
        audio.play("cat", 2.);
        audio.stop();
        audio.play(CLICK, 0.5);
        let (sound, volume, at) = rx.try_recv().unwrap();
        assert!(audio.cutoff.lock().unwrap().is_some_and(|t| at <= t));
        assert_eq!((sound.as_str(), volume), ("cat", 1.));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn validates_wav_format_rate_duration_size_and_sources() {
        let good_wav = make_wav(SAMPLE_RATE, 1, 4800); // 0.2s
        let base_json = serde_json::json!({
            "schema_version": 1,
            "id": "chirp",
            "gap_ms": 2000,
            "clips": ["chirp-1.wav", "chirp-2.wav"],
            "sources": [{
                "clips": ["chirp-1.wav", "chirp-2.wav"],
                "license": "self-made",
                "author": "DeskPaw",
                "origin": "unit test",
                "verified_on": "2027-01-01"
            }]
        });
        let ok = SoundGroup::parse("chirp.json", base_json.to_string().as_bytes(), |_| {
            Ok(ClipBytes::Owned(Arc::from(good_wav.as_slice())))
        });
        assert!(ok.is_ok(), "{ok:?}");

        // 缺少来源记录或不允许的许可
        let mut bad_lic = base_json.clone();
        bad_lic["sources"][0]["license"] = "cc-by".into();
        assert!(SoundGroup::parse("chirp.json", bad_lic.to_string().as_bytes(), |_| {
            Ok(ClipBytes::Owned(Arc::from(good_wav.as_slice())))
        })
        .is_err());

        let mut uncovered = base_json.clone();
        uncovered["sources"][0]["clips"] = serde_json::json!(["chirp-1.wav"]);
        assert!(SoundGroup::parse("chirp.json", uncovered.to_string().as_bytes(), |_| {
            Ok(ClipBytes::Owned(Arc::from(good_wav.as_slice())))
        })
        .is_err());

        // 错误采样率、立体声、过短、过长、过大、损坏字节
        for bad_wav in [
            make_wav(44_100, 1, 8820),
            make_wav(SAMPLE_RATE, 2, 9600),
            make_wav(SAMPLE_RATE, 1, 200),
            make_wav(SAMPLE_RATE, 1, (SAMPLE_RATE as usize) * 5),
            vec![0u8; MAX_CLIP_BYTES + 1],
            b"not a wav".to_vec(),
        ] {
            assert!(validate_wav(&bad_wav).is_err());
        }
    }

    #[test]
    fn decode_failure_does_not_affect_other_sounds() {
        let mut bank = SoundBank::builtin().clone();
        bank.overlay(
            SoundGroup {
                id: "broken".into(),
                gap_ms: 50,
                click: false,
                clips: vec![ClipBytes::Owned(Arc::from(b"corrupt-wav-bytes".as_slice()))],
                sources: vec![],
            },
            true,
        );
        let audio = Audio::new().unwrap();
        audio.reload(Arc::new(bank));
        audio.play("broken", 0.8);
        audio.play("cat", 0.8);
        audio.play("missing-sound", 0.8);
        // 音频线程应继续正常存活并处理后续消息。
        thread::sleep(Duration::from_millis(30));
        audio.play(CLICK, 0.5);
    }
}
