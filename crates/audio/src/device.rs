//! Vraie carte son, par cpal (fonctionnalité « device »).

use std::sync::{Arc, Mutex, PoisonError};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, SupportedStreamConfig};

use crate::microphone::{InputFactory, InputSystem, MicSink};
use crate::output::{DeviceInfo, MixSource, OutputFactory, OutputStream, OutputSystem};

/// Fabrique de la sortie système.
pub(crate) fn system_output() -> OutputFactory {
    Box::new(|| Box::new(SystemOutput))
}

struct SystemOutput;

fn default_device() -> Result<(cpal::Device, SupportedStreamConfig, DeviceInfo), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "aucun périphérique de sortie audio".to_owned())?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let name = device
        .description()
        .map_or_else(|_| "sortie audio".to_owned(), |d| d.name().to_owned());
    let info = DeviceInfo {
        id: device
            .id()
            .map_or_else(|_| name.clone(), |id| id.to_string()),
        name,
        sample_rate: config.sample_rate(),
    };
    Ok((device, config, info))
}

impl OutputSystem for SystemOutput {
    fn default_device(&mut self) -> Result<DeviceInfo, String> {
        default_device().map(|(_, _, info)| info)
    }

    fn open(
        &mut self,
        wanted: &DeviceInfo,
        source: MixSource,
    ) -> Result<Box<dyn OutputStream>, String> {
        let (device, config, info) = default_device()?;
        if info != *wanted {
            return Err(format!(
                "« {} » a été remplacé par « {} » pendant l'ouverture",
                wanted.name, info.name
            ));
        }
        match config.sample_format() {
            SampleFormat::F32 => open::<f32>(&device, &config, source),
            SampleFormat::F64 => open::<f64>(&device, &config, source),
            SampleFormat::I32 => open::<i32>(&device, &config, source),
            SampleFormat::I16 => open::<i16>(&device, &config, source),
            SampleFormat::U16 => open::<u16>(&device, &config, source),
            SampleFormat::U8 => open::<u8>(&device, &config, source),
            other => Err(format!(
                "« {} » demande le format {other}, non pris en charge (f32, f64, i32, i16, u16, u8)",
                info.name
            )),
        }
    }
}

struct SystemStream {
    /// Le flux s'arrête quand il est détruit.
    _stream: cpal::Stream,
    failure: Arc<Mutex<Option<String>>>,
}

impl OutputStream for SystemStream {
    fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// `true` si le flux ne rendra plus de son. Les autres erreurs (tampon en retard,
/// priorité refusée, flux déplacé par le système) laissent le son continuer.
fn is_fatal(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable
    )
}

fn open<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    mut source: MixSource,
) -> Result<Box<dyn OutputStream>, String> {
    let channels = config.channels();
    let failure = Arc::new(Mutex::new(None));
    let report = failure.clone();
    let mut mixed: Vec<f32> = Vec::new();
    let stream = device
        .build_output_stream(
            config.config(),
            move |out: &mut [T], _| {
                // N'alloue qu'au premier appel, ou si la carte agrandit son tampon.
                if mixed.len() < out.len() {
                    mixed.resize(out.len(), 0.0);
                }
                let mixed = &mut mixed[..out.len()];
                source.fill(mixed, channels);
                for (to, from) in out.iter_mut().zip(mixed) {
                    *to = T::from_sample(*from);
                }
            },
            move |error| {
                if is_fatal(error.kind()) {
                    *report.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(error.to_string());
                }
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Box::new(SystemStream {
        _stream: stream,
        failure,
    }))
}

/// Micro du système : celui que le joueur a choisi par défaut.
#[must_use]
pub fn system_microphone() -> InputFactory {
    Arc::new(|| Box::new(SystemInput))
}

struct SystemInput;

impl InputSystem for SystemInput {
    fn open(&mut self, sink: MicSink) -> Result<Box<dyn OutputStream>, String> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| "aucun micro branché".to_owned())?;
        let config = device
            .default_input_config()
            .map_err(|e| format!("micro refusé par le système ({e})"))?;
        match config.sample_format() {
            SampleFormat::F32 => record::<f32>(&device, &config, sink),
            SampleFormat::F64 => record::<f64>(&device, &config, sink),
            SampleFormat::I32 => record::<i32>(&device, &config, sink),
            SampleFormat::I16 => record::<i16>(&device, &config, sink),
            SampleFormat::U16 => record::<u16>(&device, &config, sink),
            SampleFormat::U8 => record::<u8>(&device, &config, sink),
            other => Err(format!(
                "le micro donne le format {other}, non pris en charge (f32, f64, i32, i16, u16, u8)"
            )),
        }
    }
}

fn record<T: SizedSample>(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    sink: MicSink,
) -> Result<Box<dyn OutputStream>, String>
where
    f32: FromSample<T>,
{
    let channels = config.channels();
    let failure = Arc::new(Mutex::new(None));
    let report = failure.clone();
    sink.start(config.sample_rate());
    let stream = device
        .build_input_stream(
            config.config(),
            move |heard: &[T], _| {
                sink.push(heard.iter().map(|s| f32::from_sample_(*s)), channels);
            },
            move |error| {
                if is_fatal(error.kind()) {
                    *report.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(error.to_string());
                }
            },
            None,
        )
        .map_err(|e| format!("micro refusé par le système ({e})"))?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Box::new(SystemStream {
        _stream: stream,
        failure,
    }))
}
