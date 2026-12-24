//! Обработка звука: 10-полосный эквалайзер, предусилитель, ширина стерео, эффект Хааса
//! и скорость. Всё считается на лету, поверх уже декодированного звука, и ничего не
//! пишет на диск.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// Центральные частоты полос, Гц.
pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
pub const BAND_RANGE_DB: f32 = 12.0;
pub const MAX_HAAS_MS: f32 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub struct EffectSettings {
    pub enabled: bool,
    /// Общее усиление, дБ (−12…+12).
    pub preamp_db: f32,
    /// Усиление полос, дБ (−12…+12).
    pub bands_db: [f32; 10],
    /// Ширина стерео: 0 — моно, 1 — как есть, 2 — вдвое шире.
    pub width: f32,
    /// Задержка правого канала, мс; 0 — выключено.
    pub haas_ms: f32,
    /// Скорость воспроизведения (0.5…2.0). Высота звука меняется вместе со скоростью.
    pub speed: f32,
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self { enabled: true, preamp_db: 0.0, bands_db: [0.0; 10], width: 1.0, haas_ms: 0.0, speed: 1.0 }
    }
}

impl EffectSettings {
    /// Приводит значения к допустимым.
    pub fn clamped(mut self) -> Self {
        let fix = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo.max(0.0).min(hi) };
        self.preamp_db = fix(self.preamp_db, -BAND_RANGE_DB, BAND_RANGE_DB);
        for band in &mut self.bands_db {
            *band = fix(*band, -BAND_RANGE_DB, BAND_RANGE_DB);
        }
        self.width = if self.width.is_finite() { self.width.clamp(0.0, 2.0) } else { 1.0 };
        self.haas_ms = fix(self.haas_ms, 0.0, MAX_HAAS_MS);
        self.speed = if self.speed.is_finite() { self.speed.clamp(0.5, 2.0) } else { 1.0 };
        self
    }

    /// Звук проходит без изменений?
    pub fn is_flat(&self) -> bool {
        !self.enabled
            || (self.preamp_db.abs() < 0.05
                && self.bands_db.iter().all(|b| b.abs() < 0.05)
                && (self.width - 1.0).abs() < 0.02
                && self.haas_ms < 0.5)
    }
}

/// Готовые наборы полос.
pub const PRESETS: [(&str, [f32; 10]); 8] = [
    ("Выкл", [0.0; 10]),
    ("Бас", [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Голос", [-3.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.5, 1.0, -0.5, -1.5]),
    ("Рок", [4.0, 3.0, 1.5, -1.0, -2.0, -0.5, 2.0, 3.5, 4.0, 4.0]),
    ("Поп", [-1.5, -0.5, 1.0, 2.5, 3.5, 2.5, 1.0, -0.5, -1.0, -1.5]),
    ("Классика", [3.0, 2.5, 2.0, 1.0, -0.5, -0.5, 0.0, 1.5, 2.5, 3.0]),
    ("Ночь", [-4.0, -3.0, -1.5, 0.0, 1.0, 1.0, 0.5, -1.0, -2.5, -4.0]),
    ("Яркий верх", [-2.0, -1.5, -1.0, 0.0, 0.0, 0.5, 2.0, 4.0, 5.5, 6.0]),
];

/// Название набора, если полосы совпадают с одним из готовых.
pub fn preset_name(bands: &[f32; 10]) -> Option<&'static str> {
    PRESETS
        .iter()
        .find(|(_, values)| values.iter().zip(bands).all(|(a, b)| (a - b).abs() < 0.05))
        .map(|(name, _)| *name)
}

/// Общие настройки: интерфейс их меняет, звук подхватывает.
pub struct Effects {
    settings: Mutex<EffectSettings>,
    version: AtomicU32,
}

impl Effects {
    pub fn new(settings: EffectSettings) -> Arc<Self> {
        Arc::new(Self { settings: Mutex::new(settings.clamped()), version: AtomicU32::new(1) })
    }

    pub fn get(&self) -> EffectSettings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, settings: EffectSettings) {
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings.clamped();
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn speed(&self) -> f32 {
        self.get().speed
    }

    /// Оборачивает источник звука.
    pub fn wrap<S: Source>(self: &Arc<Self>, source: S) -> Processed<S> {
        Processed::new(source, self.clone())
    }
}

/// Звено фильтра второго порядка (peaking EQ из «Audio EQ Cookbook»).
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn peaking(freq: f32, gain_db: f32, rate: f32) -> Self {
        let q = 1.2;
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * PI * (freq / rate).min(0.49);
        let alpha = w.sin() / (2.0 * q);
        let (b0, b1, b2) = (1.0 + alpha * a, -2.0 * w.cos(), 1.0 - alpha * a);
        let (a0, a1, a2) = (1.0 + alpha / a, -2.0 * w.cos(), 1.0 - alpha / a);
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

const MAX_CHANNELS: usize = 8;
/// Как часто (в кадрах) проверять, не изменились ли настройки.
const CHECK_EVERY: u32 = 256;

pub struct Processed<S: Source> {
    inner: S,
    shared: Arc<Effects>,
    seen: u32,
    settings: EffectSettings,
    active: bool,
    filters: Vec<[Biquad; 10]>,
    rate: u32,
    preamp: f32,
    delay: Vec<f32>,
    delay_pos: usize,
    delay_len: usize,
    countdown: u32,
    /// Второй канал уже посчитанного кадра.
    pending: Option<f32>,
    channel: usize,
}

impl<S: Source> Processed<S> {
    fn new(inner: S, shared: Arc<Effects>) -> Self {
        let mut this = Self {
            inner,
            shared,
            seen: 0,
            settings: EffectSettings::default(),
            active: false,
            filters: vec![[Biquad::default(); 10]; MAX_CHANNELS],
            rate: 0,
            preamp: 1.0,
            delay: vec![0.0; (MAX_HAAS_MS / 1000.0 * 192_000.0) as usize + 8],
            delay_pos: 0,
            delay_len: 0,
            countdown: 0,
            pending: None,
            channel: 0,
        };
        this.refresh();
        this
    }

    fn refresh(&mut self) {
        let version = self.shared.version.load(Ordering::Acquire);
        let rate = self.inner.sample_rate().get();
        if version == self.seen && rate == self.rate {
            return;
        }
        self.seen = version;
        self.rate = rate;
        self.settings = self.shared.get();
        self.active = !self.settings.is_flat();
        self.preamp = 10f32.powf(self.settings.preamp_db / 20.0);
        for channel in &mut self.filters {
            for (band, filter) in channel.iter_mut().enumerate() {
                let old = *filter;
                *filter = Biquad::peaking(BANDS[band], self.settings.bands_db[band], rate as f32);
                // Память фильтра сохраняем, чтобы при движении ползунка не щёлкало.
                filter.z1 = old.z1;
                filter.z2 = old.z2;
            }
        }
        self.delay_len = ((self.settings.haas_ms / 1000.0) * rate as f32) as usize;
        self.delay_len = self.delay_len.min(self.delay.len() - 1);
    }

    #[inline]
    fn equalize(&mut self, channel: usize, mut x: f32) -> f32 {
        x *= self.preamp;
        let bands = &self.settings.bands_db;
        let filters = &mut self.filters[channel];
        for (i, filter) in filters.iter_mut().enumerate() {
            if bands[i].abs() >= 0.05 {
                x = filter.run(x);
            }
        }
        x
    }

    fn reset_state(&mut self) {
        for channel in &mut self.filters {
            for filter in channel {
                filter.z1 = 0.0;
                filter.z2 = 0.0;
            }
        }
        self.delay.iter_mut().for_each(|s| *s = 0.0);
        self.pending = None;
        self.channel = 0;
    }
}

/// Мягкое ограничение: не даёт усиленному звуку трещать.
#[inline]
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        x.signum() * (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh())
    }
}

impl<S: Source> Iterator for Processed<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        if let Some(sample) = self.pending.take() {
            return Some(sample);
        }
        if self.countdown == 0 {
            self.refresh();
            self.countdown = CHECK_EVERY;
        }
        self.countdown -= 1;
        if !self.active {
            return self.inner.next();
        }
        let channels = usize::from(self.inner.channels().get());
        if channels == 2 {
            let left = self.inner.next()?;
            let right = self.inner.next().unwrap_or(left);
            let (mut left, mut right) = (self.equalize(0, left), self.equalize(1, right));
            // Ширина: средний и боковой сигналы.
            if (self.settings.width - 1.0).abs() > 0.02 {
                let (mid, side) = ((left + right) * 0.5, (left - right) * 0.5 * self.settings.width);
                (left, right) = (mid + side, mid - side);
            }
            if self.delay_len > 0 {
                let len = self.delay.len();
                self.delay[self.delay_pos] = right;
                let read = (self.delay_pos + len - self.delay_len) % len;
                right = self.delay[read];
                self.delay_pos = (self.delay_pos + 1) % len;
            }
            self.pending = Some(soft_clip(right));
            return Some(soft_clip(left));
        }
        let sample = self.inner.next()?;
        let channel = self.channel;
        self.channel = (self.channel + 1) % channels.max(1);
        if channel < MAX_CHANNELS {
            Some(soft_clip(self.equalize(channel, sample)))
        } else {
            Some(sample)
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<S: Source> Source for Processed<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let result = self.inner.try_seek(pos);
        self.reset_state();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    fn sine(freq: f32, rate: u32, seconds: f32) -> Vec<f32> {
        let frames = (rate as f32 * seconds) as usize;
        (0..frames)
            .flat_map(|i| {
                let v = 0.2 * (2.0 * PI * freq * i as f32 / rate as f32).sin();
                [v, v]
            })
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn run(settings: EffectSettings, input: &[f32]) -> Vec<f32> {
        let effects = Effects::new(settings);
        let source = SamplesBuffer::new(NonZero::new(2).unwrap(), NonZero::new(44_100).unwrap(), input.to_vec());
        effects.wrap(source).collect()
    }

    #[test]
    fn flat_settings_pass_through() {
        let input = sine(1000.0, 44_100, 0.2);
        let output = run(EffectSettings::default(), &input);
        assert_eq!(input, output);
    }

    #[test]
    fn band_boost_and_cut_change_level_near_the_band() {
        let input = sine(1000.0, 44_100, 0.5);
        let mut boost = EffectSettings::default();
        boost.bands_db[5] = 9.0;
        let louder = run(boost, &input);
        let mut cut = EffectSettings::default();
        cut.bands_db[5] = -9.0;
        let quieter = run(cut, &input);
        let base = rms(&input[8000..]);
        let up = 20.0 * (rms(&louder[8000..]) / base).log10();
        let down = 20.0 * (rms(&quieter[8000..]) / base).log10();
        assert!((up - 9.0).abs() < 1.0, "усиление {up} дБ");
        assert!((down + 9.0).abs() < 1.0, "ослабление {down} дБ");
        // Далёкая частота почти не затронута.
        let far = sine(60.0, 44_100, 0.5);
        let mut boost = EffectSettings::default();
        boost.bands_db[9] = 9.0;
        let same = run(boost, &far);
        let change = 20.0 * (rms(&same[8000..]) / rms(&far[8000..])).log10();
        assert!(change.abs() < 0.5, "изменение {change} дБ");
    }

    #[test]
    fn width_zero_makes_mono_and_haas_delays_right_channel() {
        let left_only: Vec<f32> = (0..2000).flat_map(|i| [(i as f32 * 0.05).sin() * 0.3, 0.0]).collect();
        let mono = run(EffectSettings { width: 0.0, ..EffectSettings::default() }, &left_only);
        assert!(mono.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-5));

        let impulse: Vec<f32> = (0..2000).flat_map(|i| if i == 10 { [0.5, 0.5] } else { [0.0, 0.0] }).collect();
        let delayed = run(EffectSettings { haas_ms: 10.0, ..EffectSettings::default() }, &impulse);
        let peak = |channel: usize| delayed.chunks(2).position(|f| f[channel].abs() > 0.4).unwrap();
        assert_eq!(peak(0), 10);
        assert!((peak(1) as i32 - 10 - 441).abs() <= 1, "задержка {}", peak(1) - 10);
    }

    #[test]
    fn loud_boost_is_limited() {
        let loud: Vec<f32> = sine(100.0, 44_100, 0.3).iter().map(|s| s * 4.0).collect();
        let s = EffectSettings { preamp_db: 12.0, ..EffectSettings::default() };
        assert!(run(s, &loud).iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn presets_are_recognised_and_settings_are_clamped() {
        assert_eq!(preset_name(&PRESETS[1].1), Some("Бас"));
        assert_eq!(preset_name(&[1.0; 10]), None);
        let wild = EffectSettings { preamp_db: 99.0, width: f32::NAN, speed: 9.0, haas_ms: -4.0, ..EffectSettings::default() }.clamped();
        assert_eq!((wild.preamp_db, wild.width, wild.speed, wild.haas_ms), (12.0, 1.0, 2.0, 0.0));
    }
}
