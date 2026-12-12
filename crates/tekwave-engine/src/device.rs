//! Sound cards, through cpal. WASAPI shared mode on Windows (cpal's ASIO feature stays off),
//! ALSA on Linux, CoreAudio on macOS. cpal streams are not Send on every platform, so each one
//! lives on its own small thread that owns it until it is closed.
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use tekwave_dsp::mixer::MixGraph;

use crate::playback::{graph_queues, GraphTx, PlaybackCore};
use crate::record::{new_take_path, ring, FinishedTake, InputCore, TakeWriter};
use crate::shared::{Meters, Shared};

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub channels: u16,
    pub sample_rate: u32,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceList {
    pub host: String,
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// True when the card runs at another rate than the project (TekWave converts live).
    pub converting: bool,
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "Unknown device".into())
}

/// Every input and output device, without opening any of them.
pub fn list_devices() -> DeviceList {
    let host = cpal::default_host();
    let mut list = DeviceList { host: format!("{:?}", host.id()), ..Default::default() };
    let def_in = host.default_input_device().map(|d| device_name(&d));
    let def_out = host.default_output_device().map(|d| device_name(&d));
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            if let Ok(c) = d.default_input_config() {
                let name = device_name(&d);
                list.inputs.push(DeviceInfo { is_default: Some(&name) == def_in.as_ref(), name, channels: c.channels(), sample_rate: c.sample_rate() });
            }
        }
    }
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            if let Ok(c) = d.default_output_config() {
                let name = device_name(&d);
                list.outputs.push(DeviceInfo { is_default: Some(&name) == def_out.as_ref(), name, channels: c.channels(), sample_rate: c.sample_rate() });
            }
        }
    }
    list
}

fn find_device(input: bool, name: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    if let Some(n) = name {
        let devs = if input { host.input_devices().ok().map(|d| d.collect::<Vec<_>>()) } else { host.output_devices().ok().map(|d| d.collect::<Vec<_>>()) };
        if let Some(d) = devs.into_iter().flatten().find(|d| device_name(d) == n) {
            return Some(d);
        }
    }
    if input { host.default_input_device() } else { host.default_output_device() }
}

/// Use the project rate when the card supports it, else the card's own default.
fn pick_config(dev: &cpal::Device, input: bool, rate: u32) -> Result<cpal::SupportedStreamConfig, String> {
    let def = if input { dev.default_input_config() } else { dev.default_output_config() }.map_err(|e| format!("The sound device would not say how it works: {e}"))?;
    let ranges: Vec<cpal::SupportedStreamConfigRange> = if input {
        dev.supported_input_configs().map(|r| r.collect()).unwrap_or_default()
    } else {
        dev.supported_output_configs().map(|r| r.collect()).unwrap_or_default()
    };
    let better = ranges
        .into_iter()
        .filter(|r| r.channels() == def.channels() && r.sample_format() == def.sample_format())
        .find_map(|r| r.try_with_sample_rate(rate));
    Ok(better.unwrap_or(def))
}

/// A stream kept alive on its own thread until the sender is dropped.
struct StreamHolder {
    close: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for StreamHolder {
    fn drop(&mut self) {
        self.close.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn hold<F>(build: F) -> Result<StreamHolder, String>
where
    F: FnOnce() -> Result<cpal::Stream, String> + Send + 'static,
{
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let (close_tx, close_rx) = mpsc::channel::<()>();
    let thread = std::thread::Builder::new()
        .name("tekwave-audio-stream".into())
        .spawn(move || match build() {
            Ok(stream) => {
                let _ = ready_tx.send(stream.play().map_err(|e| format!("The sound device would not start: {e}")));
                let _ = close_rx.recv();
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(StreamHolder { close: Some(close_tx), thread: Some(thread) }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => Err("The sound device thread stopped unexpectedly.".into()),
    }
}

fn build_output<T>(dev: cpal::Device, cfg: cpal::StreamConfig, mut core: PlaybackCore) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let ch = cfg.channels as usize;
    let mut scratch = vec![0.0f32; 16384 * ch.max(1)];
    dev.build_output_stream::<T, _, _>(
        cfg,
        move |data: &mut [T], _| {
            let mut done = 0;
            while done < data.len() {
                let n = (data.len() - done).min(scratch.len() / ch * ch);
                let buf = &mut scratch[..n];
                core.fill(buf, ch);
                for (o, s) in data[done..done + n].iter_mut().zip(buf.iter()) {
                    *o = T::from_sample(*s);
                }
                done += n;
            }
        },
        |_err| {},
        None,
    )
    .map_err(|e| format!("Could not open the sound output: {e}"))
}

fn build_input<T>(dev: cpal::Device, cfg: cpal::StreamConfig, mut core: InputCore) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    let mut scratch = vec![0.0f32; 16384 * ch.max(1)];
    dev.build_input_stream::<T, _, _>(
        cfg,
        move |data: &[T], _| {
            for part in data.chunks(scratch.len() / ch * ch) {
                let buf = &mut scratch[..part.len()];
                for (o, s) in buf.iter_mut().zip(part) {
                    *o = s.to_sample::<f32>();
                }
                core.push(buf, ch);
            }
        },
        |_err| {},
        None,
    )
    .map_err(|e| format!("Could not open the sound input: {e}"))
}

struct Recording {
    _stream: StreamHolder,
    writer: TakeWriter,
}

/// The control side: owns the streams and talks to the callbacks through queues and atomics.
pub struct Engine {
    pub shared: Arc<Shared>,
    project_rate: u32,
    graph_tx: Option<GraphTx>,
    retired_rx: Option<rtrb::Consumer<Box<MixGraph>>>,
    pending: Option<Box<MixGraph>>,
    output: Option<(StreamHolder, OutputInfo)>,
    recording: Option<Recording>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new(48000)
    }
}

impl Engine {
    pub fn new(project_rate: u32) -> Engine {
        Engine { shared: Arc::new(Shared::new()), project_rate, graph_tx: None, retired_rx: None, pending: None, output: None, recording: None }
    }

    pub fn output_info(&self) -> Option<&OutputInfo> {
        self.output.as_ref().map(|o| &o.1)
    }

    /// Open (or reopen) the output device. None = the system default.
    pub fn open_output(&mut self, name: Option<&str>, project_rate: u32) -> Result<OutputInfo, String> {
        self.close_output();
        self.project_rate = project_rate;
        let dev = find_device(false, name).ok_or("No sound output device was found.")?;
        let sup = pick_config(&dev, false, project_rate)?;
        let fmt = sup.sample_format();
        let cfg: cpal::StreamConfig = sup.config();
        let info = OutputInfo { name: device_name(&dev), sample_rate: cfg.sample_rate, channels: cfg.channels, converting: cfg.sample_rate != project_rate };
        let ((tx, retired_rx), (retired_tx, rx)) = graph_queues();
        let core = PlaybackCore::new(self.shared.clone(), rx, retired_tx, project_rate, cfg.sample_rate);
        let holder = hold(move || match fmt {
            SampleFormat::F32 => build_output::<f32>(dev, cfg, core),
            SampleFormat::I16 => build_output::<i16>(dev, cfg, core),
            SampleFormat::I32 => build_output::<i32>(dev, cfg, core),
            SampleFormat::U16 => build_output::<u16>(dev, cfg, core),
            other => Err(format!("This sound device uses a sample format TekWave does not support yet ({other:?}).")),
        })?;
        self.graph_tx = Some(tx);
        self.retired_rx = Some(retired_rx);
        self.output = Some((holder, info.clone()));
        if let Some(g) = self.pending.take() {
            self.send_graph(g);
        }
        Ok(info)
    }

    pub fn close_output(&mut self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        self.output = None;
        self.graph_tx = None;
        self.retired_rx = None;
    }

    /// Hand a new mix to the callback (after any edit). Old mixes are freed here, not in the callback.
    pub fn set_graph(&mut self, g: MixGraph) {
        self.shared.stop_at.store(g.length, Ordering::Relaxed);
        self.send_graph(Box::new(g));
    }

    fn send_graph(&mut self, g: Box<MixGraph>) {
        if let Some(rx) = self.retired_rx.as_mut() {
            while let Ok(old) = rx.pop() {
                drop(old);
            }
        }
        match self.graph_tx.as_mut() {
            Some(tx) => {
                if let Err(rtrb::PushError::Full(g)) = tx.push(g) {
                    self.pending = Some(g);
                }
            }
            None => self.pending = Some(g),
        }
    }

    pub fn play(&self) {
        self.shared.playing.store(true, Ordering::Relaxed);
    }
    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
    }
    pub fn stop(&self) {
        self.pause();
        let back = if self.shared.loop_on.load(Ordering::Relaxed) { self.shared.loop_start.load(Ordering::Relaxed) } else { 0 };
        self.shared.seek(back);
    }
    pub fn seek(&self, frame: u64) {
        self.shared.seek(frame);
    }
    pub fn set_loop(&self, on: bool, start: u64, end: u64) {
        self.shared.loop_start.store(start.min(end), Ordering::Relaxed);
        self.shared.loop_end.store(end.max(start), Ordering::Relaxed);
        self.shared.loop_on.store(on && end > start, Ordering::Relaxed);
    }
    pub fn position(&self) -> u64 {
        self.shared.position.load(Ordering::Relaxed)
    }
    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
    pub fn meters(&self) -> Meters {
        self.shared.take_meters()
    }

    /// Start recording from an input device into project_dir/recordings/, at the playhead.
    /// Playback runs at the same time so you can record along with the other tracks.
    pub fn start_recording(&mut self, input: Option<&str>, project_dir: &Path, channels: u16) -> Result<std::path::PathBuf, String> {
        if self.recording.is_some() {
            return Err("Already recording.".into());
        }
        let dev = find_device(true, input).ok_or("No microphone or input device was found.")?;
        let sup = pick_config(&dev, true, self.project_rate)?;
        let fmt = sup.sample_format();
        let cfg: cpal::StreamConfig = sup.config();
        let take_ch = channels.clamp(1, 2).min(cfg.channels.max(1));
        let (tx, rx) = ring(cfg.sample_rate, take_ch);
        let path = new_take_path(project_dir).map_err(|e| format!("Could not create the recordings folder: {e}"))?;
        let start_pos = self.position();
        let writer = TakeWriter::start(path.clone(), rx, cfg.sample_rate, take_ch, start_pos)?;
        let core = InputCore::new(tx, self.shared.clone(), take_ch as usize);
        self.shared.rec_frames.store(0, Ordering::Relaxed);
        self.shared.rec_dropped.store(0, Ordering::Relaxed);
        self.shared.recording.store(true, Ordering::Relaxed);
        let stream = hold(move || match fmt {
            SampleFormat::F32 => build_input::<f32>(dev, cfg, core),
            SampleFormat::I16 => build_input::<i16>(dev, cfg, core),
            SampleFormat::I32 => build_input::<i32>(dev, cfg, core),
            SampleFormat::U16 => build_input::<u16>(dev, cfg, core),
            other => Err(format!("This input uses a sample format TekWave does not support yet ({other:?}).")),
        });
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                self.shared.recording.store(false, Ordering::Relaxed);
                let _ = writer.finish();
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
        };
        self.recording = Some(Recording { _stream: stream, writer });
        self.play();
        Ok(path)
    }

    /// Stop recording (and playback). Returns the finished take, still in recordings/.
    pub fn stop_recording(&mut self) -> Result<FinishedTake, String> {
        let rec = self.recording.take().ok_or("Not recording.")?;
        self.shared.recording.store(false, Ordering::Relaxed);
        self.pause();
        let Recording { _stream, writer } = rec;
        drop(_stream);
        writer.finish()
    }

    /// Input level only (no recording): keeps an input stream open for the meter.
    pub fn recorded_frames(&self) -> u64 {
        self.shared.rec_frames.load(Ordering::Relaxed)
    }
}
