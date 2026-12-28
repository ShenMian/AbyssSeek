use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

use cpal::{
    Error as CpalError, ErrorKind, FromSample, Sample, SampleFormat, SampleRate, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

pub const RECORD_SAMPLE_RATE: u32 = 16_000;
pub const MAX_RECORD_SECONDS: u64 = 120;
pub const TTS_SAMPLE_RATE: u32 = 24_000;
const TTS_PREFETCH_SAMPLES: usize = 2_400;
#[cfg(test)]
const FFT_SIZE: usize = 1024;
#[cfg(test)]
const SPECTRUM_LOW_HZ: f32 = 100.0;
#[cfg(test)]
const SPECTRUM_HIGH_HZ: f32 = 4_000.0;
#[cfg(test)]
const SPECTRUM_DB_FLOOR: f32 = -80.0;
#[cfg(test)]
const SPECTRUM_DB_CEIL: f32 = -25.0;
#[cfg(test)]
const SPECTRUM_TILT_PER_OCTAVE: f32 = 4.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    NoDevice,
    PermissionDenied,
    Failed(String),
}

impl AudioError {
    fn from_cpal(error: CpalError) -> Self {
        match error.kind() {
            ErrorKind::PermissionDenied => Self::PermissionDenied,
            ErrorKind::DeviceNotAvailable
            | ErrorKind::HostUnavailable
            | ErrorKind::UnsupportedOperation => Self::NoDevice,
            _ => Self::Failed(error.to_string()),
        }
    }
}

struct RecorderShared {
    samples: Mutex<Vec<f32>>,
    sample_count: AtomicUsize,
    sample_rate: SampleRate,
    limit_reached: AtomicBool,
    error: Mutex<Option<String>>,
}

fn error_logger(shared: Arc<RecorderShared>) -> impl FnMut(CpalError) + Send + 'static {
    move |error| {
        log::warn!("microphone stream error: {error}");
        if error.kind() == ErrorKind::Xrun {
            return;
        }
        if let Ok(mut slot) = shared.error.lock() {
            *slot = Some(error.to_string());
        }
    }
}

fn append_input<T>(data: &[T], channels: usize, shared: &RecorderShared)
where
    T: Sample,
    f32: FromSample<T>,
{
    let channels = channels.max(1);
    let max_samples = shared.sample_rate as usize * MAX_RECORD_SECONDS as usize;
    let mut samples = shared.samples.lock().unwrap_or_else(|error| error.into_inner());
    if samples.len() >= max_samples {
        shared.limit_reached.store(true, Ordering::Relaxed);
        return;
    }
    for frame in data.chunks(channels) {
        if samples.len() >= max_samples {
            break;
        }
        let mut sum = 0.0f32;
        for &sample in frame {
            let value: f32 = f32::from_sample(sample);
            sum += value;
        }
        samples.push(sum / frame.len() as f32);
    }
    shared.sample_count.store(samples.len(), Ordering::Relaxed);
    if samples.len() >= max_samples {
        shared.limit_reached.store(true, Ordering::Relaxed);
    }
}

fn create_input_stream() -> Result<(cpal::Stream, Arc<RecorderShared>), AudioError> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or(AudioError::NoDevice)?;
    let supported = device
        .default_input_config()
        .map_err(AudioError::from_cpal)?;
    let sample_format = supported.sample_format();
    let channels = supported.channels() as usize;
    let sample_rate = supported.sample_rate();
    let config: StreamConfig = supported.into();
    let shared = Arc::new(RecorderShared {
        samples: Mutex::new(Vec::with_capacity(sample_rate as usize * 10)),
        sample_count: AtomicUsize::new(0),
        sample_rate,
        limit_reached: AtomicBool::new(false),
        error: Mutex::new(None),
    });

    macro_rules! build_input {
        ($ty:ty) => {{
            let callback_shared = shared.clone();
            device.build_input_stream::<$ty, _, _>(
                config.clone(),
                move |data: &[$ty], _: &cpal::InputCallbackInfo| {
                    append_input(data, channels, &callback_shared);
                },
                error_logger(shared.clone()),
                None,
            )
        }};
    }

    let stream = match sample_format {
        SampleFormat::I8 => build_input!(i8),
        SampleFormat::I16 => build_input!(i16),
        SampleFormat::I24 => build_input!(cpal::I24),
        SampleFormat::I32 => build_input!(i32),
        SampleFormat::I64 => build_input!(i64),
        SampleFormat::U8 => build_input!(u8),
        SampleFormat::U16 => build_input!(u16),
        SampleFormat::U24 => build_input!(cpal::U24),
        SampleFormat::U32 => build_input!(u32),
        SampleFormat::U64 => build_input!(u64),
        SampleFormat::F32 => build_input!(f32),
        SampleFormat::F64 => build_input!(f64),
        other => {
            return Err(AudioError::Failed(format!(
                "unsupported microphone sample format: {other}"
            )));
        }
    }
    .map_err(AudioError::from_cpal)?;
    stream.play().map_err(AudioError::from_cpal)?;
    Ok((stream, shared))
}

pub struct RecorderHandle {
    shared: Arc<RecorderShared>,
    stop: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl RecorderHandle {
    pub fn start() -> Result<Self, AudioError> {
        let (ready_tx, ready_rx) =
            mpsc::sync_channel::<Result<Arc<RecorderShared>, AudioError>>(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let join = thread::Builder::new()
            .name("abyssseek-recorder".to_owned())
            .spawn(move || match create_input_stream() {
                Ok((stream, shared)) => {
                    let _ = ready_tx.send(Ok(shared));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|error| AudioError::Failed(error.to_string()))?;
        match ready_rx.recv() {
            Ok(Ok(shared)) => Ok(Self {
                shared,
                stop: Some(stop_tx),
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(_) => {
                let _ = join.join();
                Err(AudioError::Failed("recording thread ended".to_owned()))
            }
        }
    }

    fn shutdown(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }

    /// Stops capture, releases the microphone and returns the recorded audio.
    pub fn stop(mut self) -> Option<RecordedAudio> {
        self.shutdown();
        let samples = {
            let mut samples = self
                .shared
                .samples
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            std::mem::take(&mut *samples)
        };
        self.shared.sample_count.store(0, Ordering::Relaxed);
        if samples.is_empty() {
            None
        } else {
            Some(RecordedAudio {
                samples,
                sample_rate: self.shared.sample_rate,
            })
        }
    }

    /// Abandons the recording and releases the microphone.
    pub fn cancel(mut self) {
        self.shutdown();
    }

    pub fn elapsed_seconds(&self) -> u64 {
        let len = self.shared.sample_count.load(Ordering::Relaxed);
        len as u64 / self.shared.sample_rate.max(1) as u64
    }

    pub fn limit_reached(&self) -> bool {
        self.shared.limit_reached.load(Ordering::Relaxed)
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().ok().and_then(|slot| slot.clone())
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct RecordedAudio {
    samples: Vec<f32>,
    sample_rate: SampleRate,
}

impl RecordedAudio {
    pub fn into_wav(self) -> Vec<u8> {
        let mut samples = if self.sample_rate == RECORD_SAMPLE_RATE {
            self.samples
        } else {
            resample(&self.samples, self.sample_rate, RECORD_SAMPLE_RATE)
        };
        let max_samples = MAX_RECORD_SECONDS as usize * RECORD_SAMPLE_RATE as usize;
        samples.truncate(max_samples);
        encode_wav_pcm16(&samples, RECORD_SAMPLE_RATE)
    }
}

pub fn resample(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    if from_rate == to_rate || from_rate == 0 || to_rate == 0 {
        return samples.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_len = ((samples.len() as f64) / ratio).floor() as usize;
    let mut output = Vec::with_capacity(out_len);
    for index in 0..out_len {
        let position = index as f64 * ratio;
        let base = position.floor() as usize;
        let fraction = (position - base as f64) as f32;
        let first = samples[base.min(samples.len() - 1)];
        let second = samples.get(base + 1).copied().unwrap_or(first);
        output.push(first + (second - first) * fraction);
    }
    output
}

pub fn encode_wav_pcm16(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut output = Vec::with_capacity(44 + data_len as usize);
    output.extend_from_slice(b"RIFF");
    output.extend_from_slice(&(36 + data_len).to_le_bytes());
    output.extend_from_slice(b"WAVE");
    output.extend_from_slice(b"fmt ");
    output.extend_from_slice(&16u32.to_le_bytes());
    output.extend_from_slice(&1u16.to_le_bytes());
    output.extend_from_slice(&1u16.to_le_bytes());
    output.extend_from_slice(&sample_rate.to_le_bytes());
    output.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    output.extend_from_slice(&2u16.to_le_bytes());
    output.extend_from_slice(&16u16.to_le_bytes());
    output.extend_from_slice(b"data");
    output.extend_from_slice(&data_len.to_le_bytes());
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let value = if clamped < 0.0 {
            clamped * 0x8000 as f32
        } else {
            clamped * 0x7fff as f32
        };
        output.extend_from_slice(&(value as i16).to_le_bytes());
    }
    output
}

/// Computes log-spaced spectrum bar levels (0..1) from the latest samples.
#[cfg(test)]
use std::f32::consts::PI;

#[cfg(test)]
pub fn compute_spectrum(samples: &[f32], sample_rate: SampleRate, bars: usize) -> Vec<f32> {
    if bars == 0 {
        return Vec::new();
    }
    let sample_rate = sample_rate.max(1);
    let mut re = vec![0.0f32; FFT_SIZE];
    let mut im = vec![0.0f32; FFT_SIZE];
    let available = samples.len().min(FFT_SIZE);
    let offset = FFT_SIZE - available;
    let source_start = samples.len() - available;
    for index in 0..available {
        let window = 0.5
            * (1.0
                - (2.0 * PI * index as f32 / (available.max(2) - 1) as f32).cos());
        re[offset + index] = samples[source_start + index] * window;
    }
    fft(&mut re, &mut im);

    let half = FFT_SIZE / 2;
    let mut magnitudes = vec![0.0f32; half + 1];
    let normalization = 4.0 / FFT_SIZE as f32;
    for bin in 0..=half {
        let magnitude = (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() * normalization;
        magnitudes[bin] = 20.0 * magnitude.max(1e-9).log10();
    }

    let bin_width = sample_rate as f32 / FFT_SIZE as f32;
    let ratio = SPECTRUM_HIGH_HZ / SPECTRUM_LOW_HZ;
    let mut targets = vec![0.0f32; bars];
    for (index, target) in targets.iter_mut().enumerate() {
        let low = SPECTRUM_LOW_HZ * ratio.powf(index as f32 / bars as f32);
        let high = SPECTRUM_LOW_HZ * ratio.powf((index + 1) as f32 / bars as f32);
        let from = ((low / bin_width).floor() as usize).min(half);
        let to = ((high / bin_width).ceil() as usize)
            .max(from + 1)
            .min(half + 1);
        let peak = if to - from <= 1 {
            let center = (low * high).sqrt() / bin_width;
            let base = center.floor() as usize;
            let base = base.min(half.saturating_sub(1));
            let weight = center - base as f32;
            magnitudes[base] * (1.0 - weight) + magnitudes[(base + 1).min(half)] * weight
        } else {
            magnitudes[from..to]
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let tilt = SPECTRUM_TILT_PER_OCTAVE
            * ratio.log2()
            * (index as f32 / bars as f32);
        let db = peak + tilt;
        *target = ((db - SPECTRUM_DB_FLOOR) / (SPECTRUM_DB_CEIL - SPECTRUM_DB_FLOOR))
            .clamp(0.0, 1.0);
    }
    let mut smoothed = vec![0.0f32; bars];
    for index in 0..bars {
        let previous = targets[index.saturating_sub(1)];
        let next = targets[(index + 1).min(bars - 1)];
        smoothed[index] = (previous + targets[index] * 2.0 + next) / 4.0;
    }
    smoothed
}

#[cfg(test)]
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut length = 2usize;
    while length <= n {
        let angle = -2.0 * PI / length as f32;
        let (w_re, w_im) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(length) {
            let mut cur_re = 1.0f32;
            let mut cur_im = 0.0f32;
            let half = length / 2;
            for index in 0..half {
                let even = start + index;
                let odd = even + half;
                let odd_re = re[odd] * cur_re - im[odd] * cur_im;
                let odd_im = re[odd] * cur_im + im[odd] * cur_re;
                re[odd] = re[even] - odd_re;
                im[odd] = im[even] - odd_im;
                re[even] += odd_re;
                im[even] += odd_im;
                let next_re = cur_re * w_re - cur_im * w_im;
                let next_im = cur_re * w_im + cur_im * w_re;
                cur_re = next_re;
                cur_im = next_im;
            }
        }
        length <<= 1;
    }
}

struct PlayerQueue {
    samples: VecDeque<i16>,
    position: f64,
    started: bool,
    stream_done: bool,
    finished: bool,
    remainder: Option<u8>,
}

impl PlayerQueue {
    fn new() -> Self {
        Self {
            samples: VecDeque::new(),
            position: 0.0,
            started: false,
            stream_done: false,
            finished: false,
            remainder: None,
        }
    }

    fn push_pcm(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut start = 0usize;
        if let Some(pending) = self.remainder.take() {
            let value = i16::from_le_bytes([pending, bytes[0]]);
            self.samples.push_back(value);
            start = 1;
        }
        while start + 1 < bytes.len() {
            let value = i16::from_le_bytes([bytes[start], bytes[start + 1]]);
            self.samples.push_back(value);
            start += 2;
        }
        if start < bytes.len() {
            self.remainder = Some(bytes[start]);
        }
    }

    fn finish(&mut self) {
        self.stream_done = true;
        self.remainder = None;
    }

    fn next_sample(&mut self, output_rate: SampleRate) -> f32 {
        if self.finished {
            return 0.0;
        }
        if !self.started {
            if !self.stream_done && self.samples.len() < TTS_PREFETCH_SAMPLES {
                return 0.0;
            }
            self.started = true;
        }
        if self.samples.is_empty() {
            if self.stream_done {
                self.finished = true;
            }
            return 0.0;
        }
        let base = self.position.floor() as usize;
        let fraction = (self.position - base as f64) as f32;
        let first = self.samples.get(base).copied().unwrap_or(0) as f32 / 32768.0;
        let second = self
            .samples
            .get(base + 1)
            .or_else(|| self.samples.get(base))
            .copied()
            .unwrap_or(0) as f32
            / 32768.0;
        let value = first + (second - first) * fraction;
        self.position += TTS_SAMPLE_RATE as f64 / output_rate.max(1) as f64;
        let advance = self.position.floor() as usize;
        if advance > 0 {
            let count = advance.min(self.samples.len());
            for _ in 0..count {
                self.samples.pop_front();
            }
            self.position -= advance as f64;
        }
        value
    }
}

struct PlayerShared {
    output_rate: SampleRate,
    queue: Mutex<PlayerQueue>,
    finished: AtomicBool,
}

fn fill_output<T>(output: &mut [T], channels: usize, shared: &PlayerShared)
where
    T: Sample + FromSample<f32>,
{
    let channels = channels.max(1);
    let mut queue = shared
        .queue
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for frame in output.chunks_mut(channels) {
        let value = queue.next_sample(shared.output_rate);
        let sample = T::from_sample(value);
        for slot in frame.iter_mut() {
            *slot = sample;
        }
    }
    if queue.finished {
        shared.finished.store(true, Ordering::SeqCst);
    }
}

fn create_output_stream() -> Result<(cpal::Stream, Arc<PlayerShared>), AudioError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
    let supported = device
        .default_output_config()
        .map_err(AudioError::from_cpal)?;
    let sample_format = supported.sample_format();
    let output_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    let config: StreamConfig = supported.into();
    let shared = Arc::new(PlayerShared {
        output_rate,
        queue: Mutex::new(PlayerQueue::new()),
        finished: AtomicBool::new(false),
    });

    macro_rules! build_output {
        ($ty:ty) => {{
            let callback_shared = shared.clone();
            let error_shared = shared.clone();
            device.build_output_stream::<$ty, _, _>(
                config.clone(),
                move |data: &mut [$ty], _: &cpal::OutputCallbackInfo| {
                    fill_output(data, channels, &callback_shared);
                },
                move |error: CpalError| {
                    log::warn!("speaker stream error: {error}");
                    error_shared.finished.store(true, Ordering::SeqCst);
                },
                None,
            )
        }};
    }

    let stream = match sample_format {
        SampleFormat::I8 => build_output!(i8),
        SampleFormat::I16 => build_output!(i16),
        SampleFormat::I24 => build_output!(cpal::I24),
        SampleFormat::I32 => build_output!(i32),
        SampleFormat::I64 => build_output!(i64),
        SampleFormat::U8 => build_output!(u8),
        SampleFormat::U16 => build_output!(u16),
        SampleFormat::U24 => build_output!(cpal::U24),
        SampleFormat::U32 => build_output!(u32),
        SampleFormat::U64 => build_output!(u64),
        SampleFormat::F32 => build_output!(f32),
        SampleFormat::F64 => build_output!(f64),
        other => {
            return Err(AudioError::Failed(format!(
                "unsupported speaker sample format: {other}"
            )));
        }
    }
    .map_err(AudioError::from_cpal)?;
    stream.play().map_err(AudioError::from_cpal)?;
    Ok((stream, shared))
}

pub struct PcmPlayer {
    shared: Arc<PlayerShared>,
    stop: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl PcmPlayer {
    pub fn start() -> Result<Self, AudioError> {
        let (ready_tx, ready_rx) =
            mpsc::sync_channel::<Result<Arc<PlayerShared>, AudioError>>(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let join = thread::Builder::new()
            .name("abyssseek-tts".to_owned())
            .spawn(move || match create_output_stream() {
                Ok((stream, shared)) => {
                    if ready_tx.send(Ok(shared)).is_ok() {
                        let _ = stop_rx.recv();
                    }
                    drop(stream);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|error| AudioError::Failed(error.to_string()))?;
        match ready_rx.recv() {
            Ok(Ok(shared)) => Ok(Self {
                shared,
                stop: Some(stop_tx),
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(_) => {
                let _ = join.join();
                Err(AudioError::Failed("playback thread ended".to_owned()))
            }
        }
    }

    pub fn push_pcm(&self, bytes: &[u8]) {
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        queue.push_pcm(bytes);
    }

    pub fn finish(&self) {
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        queue.finish();
    }

    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Ordering::SeqCst)
    }
}

impl Drop for PcmPlayer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f32, amplitude: f32, sample_rate: u32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|index| {
                amplitude
                    * (2.0 * PI * frequency * index as f32 / sample_rate as f32).sin()
            })
            .collect()
    }

    #[test]
    fn encodes_16khz_mono_pcm_wav() {
        let wav = encode_wav_pcm16(&[0.0, 0.5, -0.5, 1.0, -1.0], 16_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 16_000);
        assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16);
        assert_eq!(wav.len(), 44 + 5 * 2);
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 10);
        assert_eq!(i16::from_le_bytes([wav[44], wav[45]]), 0);
        assert!(i16::from_le_bytes([wav[46], wav[47]]) > 16_000);
        assert!(i16::from_le_bytes([wav[48], wav[49]]) < -16_000);
    }

    #[test]
    fn resamples_native_rate_to_16khz() {
        let input: Vec<f32> = (0..48_000).map(|index| index as f32).collect();
        let output = resample(&input, 48_000, 16_000);
        assert_eq!(output.len(), 16_000);
        assert_eq!(output[0], 0.0);
        assert_eq!(output[1], 3.0);
        assert_eq!(output[100], 300.0);
        let audio = RecordedAudio {
            samples: input,
            sample_rate: 48_000,
        };
        let wav = audio.into_wav();
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 32_000);
    }

    #[test]
    fn spectrum_peaks_near_input_frequency() {
        let tone = sine(440.0, 0.5, 16_000, FFT_SIZE);
        let bars = compute_spectrum(&tone, 16_000, 24);
        assert_eq!(bars.len(), 24);
        let (peak_index, peak) = bars
            .iter()
            .copied()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert!(peak > 0.25, "peak {peak}");
        assert!((8..=12).contains(&peak_index), "peak bar {peak_index}");
        let silence = compute_spectrum(&vec![0.0; FFT_SIZE], 16_000, 24);
        assert!(silence.iter().all(|level| *level < 0.01));
    }

    #[test]
    fn player_handles_pcm_chunks_and_resampling() {
        let mut queue = PlayerQueue::new();
        let samples = [1.0f32, 0.5, -0.5];
        let mut bytes = Vec::new();
        for sample in samples {
            bytes.extend_from_slice(&((sample * 32767.0) as i16).to_le_bytes());
        }
        queue.push_pcm(&bytes[..1]);
        queue.push_pcm(&bytes[1..4]);
        queue.push_pcm(&bytes[4..]);
        queue.finish();
        let output: Vec<f32> = (0..4)
            .map(|_| queue.next_sample(24_000))
            .collect();
        assert!((output[0] - 1.0).abs() < 0.001);
        assert!((output[1] - 0.5).abs() < 0.001);
        assert!((output[2] + 0.5).abs() < 0.001);
        assert_eq!(output[3], 0.0);
        assert!(queue.finished);
    }

    #[test]
    fn player_waits_for_prefetch_or_end_of_stream() {
        let mut queue = PlayerQueue::new();
        queue.push_pcm(&[0x00, 0x40]);
        assert_eq!(queue.next_sample(24_000), 0.0);
        assert!(!queue.started);
        queue.finish();
        assert!(queue.next_sample(24_000) > 0.4);
        assert!(queue.started);
    }

    #[test]
    fn resamples_handles_empty_equal_and_upsampling() {
        assert!(resample(&[], 48_000, 16_000).is_empty());
        assert_eq!(resample(&[0.25, -0.5], 16_000, 16_000), vec![0.25, -0.5]);
        assert_eq!(resample(&[0.25, -0.5], 0, 16_000), vec![0.25, -0.5]);
        assert_eq!(resample(&[0.25, -0.5], 16_000, 0), vec![0.25, -0.5]);
        assert_eq!(resample(&[0.0, 1.0], 8_000, 16_000), vec![0.0, 0.5, 1.0, 1.0]);
    }

    #[test]
    fn encodes_wav_clamping_and_empty_audio() {
        let empty = encode_wav_pcm16(&[], 16_000);
        assert_eq!(empty.len(), 44);
        assert_eq!(u32::from_le_bytes([empty[40], empty[41], empty[42], empty[43]]), 0);
        let wav = encode_wav_pcm16(&[-2.0, 2.0, -1.0, 1.0], 16_000);
        assert_eq!(wav.len(), 44 + 4 * 2);
        let samples: Vec<i16> = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        assert_eq!(samples, vec![-32768, 32767, -32768, 32767]);
    }

    #[test]
    fn recorded_audio_truncates_to_max_duration() {
        let extra = 100;
        let audio = RecordedAudio {
            samples: vec![0.1; RECORD_SAMPLE_RATE as usize * MAX_RECORD_SECONDS as usize + extra],
            sample_rate: RECORD_SAMPLE_RATE,
        };
        let wav = audio.into_wav();
        let expected_samples = RECORD_SAMPLE_RATE as usize * MAX_RECORD_SECONDS as usize;
        assert_eq!(
            u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize,
            expected_samples * 2
        );
        assert_eq!(wav.len(), 44 + expected_samples * 2);
    }

    #[test]
    fn spectrum_handles_zero_bars_and_silent_input() {
        let tone = sine(440.0, 0.5, 16_000, 256);
        assert!(compute_spectrum(&tone, 16_000, 0).is_empty());
        let empty = compute_spectrum(&[], 16_000, 8);
        assert_eq!(empty.len(), 8);
        assert!(empty.iter().all(|level| *level == 0.0));
        let low_rate = compute_spectrum(&tone, 0, 4);
        assert_eq!(low_rate.len(), 4);
    }

    #[test]
    fn append_input_averages_channels_and_enforces_limit() {
        let shared = RecorderShared {
            samples: Mutex::new(Vec::new()),
            sample_count: AtomicUsize::new(0),
            sample_rate: 1,
            limit_reached: AtomicBool::new(false),
            error: Mutex::new(None),
        };
        append_input(&[0.0f32, 1.0, 0.5, 0.5], 2, &shared);
        let samples = shared.samples.lock().unwrap().clone();
        assert_eq!(samples, vec![0.5, 0.5]);
        assert!(!shared.limit_reached.load(Ordering::Relaxed));

        let frames = vec![1.0f32; MAX_RECORD_SECONDS as usize + 10];
        append_input(&frames, 0, &shared);
        let samples = shared.samples.lock().unwrap();
        assert_eq!(samples.len(), MAX_RECORD_SECONDS as usize);
        assert!(shared.limit_reached.load(Ordering::Relaxed));
    }

    #[test]
    fn player_queue_handles_remainder_finish_and_empty_frames() {
        let mut queue = PlayerQueue::new();
        queue.push_pcm(&[]);
        assert!(queue.samples.is_empty());
        queue.push_pcm(&[0x01]);
        assert_eq!(queue.remainder, Some(0x01));
        queue.push_pcm(&[0x40]);
        assert_eq!(queue.remainder, None);
        assert_eq!(queue.samples.len(), 1);
        queue.finish();
        assert!(queue.stream_done);

        let mut empty = PlayerQueue::new();
        empty.finish();
        assert_eq!(empty.next_sample(24_000), 0.0);
        assert!(empty.finished);
        assert_eq!(empty.next_sample(24_000), 0.0);

        let mut pending = PlayerQueue::new();
        pending.push_pcm(&[0x7f]);
        pending.finish();
        assert_eq!(pending.remainder, None);
        assert_eq!(pending.next_sample(24_000), 0.0);
        assert!(pending.finished);
    }

    #[test]
    fn fill_output_duplicates_channels_and_marks_finished() {
        let shared = PlayerShared {
            output_rate: 24_000,
            queue: Mutex::new(PlayerQueue::new()),
            finished: AtomicBool::new(false),
        };
        {
            let mut queue = shared.queue.lock().unwrap();
            queue.push_pcm(&[0x00, 0x40, 0x00, 0x20]);
            queue.finish();
        }
        let mut output = [0.0f32; 4];
        fill_output(&mut output, 2, &shared);
        assert!((output[0] - 0.5).abs() < 0.001);
        assert_eq!(output[0], output[1]);
        assert!((output[2] - 0.25).abs() < 0.001);
        assert_eq!(output[2], output[3]);
        assert!(!shared.finished.load(Ordering::SeqCst));

        let mut silence = [1.0f32; 2];
        fill_output(&mut silence, 2, &shared);
        assert_eq!(silence, [0.0, 0.0]);
        assert!(shared.finished.load(Ordering::SeqCst));
    }
}
