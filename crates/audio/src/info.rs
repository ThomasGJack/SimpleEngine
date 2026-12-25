use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use kira::sound::FromFileError;
use kira::sound::static_sound::StaticSoundData;
#[cfg(not(target_arch = "wasm32"))]
use kira::sound::streaming::StreamingSoundData;
use serde::Serialize;

use crate::AudioError;

/// Son lu et décodé, prêt à être confié à un moteur audio ([`crate::AudioEngine::keep`]).
pub struct DecodedSound {
    pub(crate) path: std::path::PathBuf,
    pub(crate) data: StaticSoundData,
}

/// Lit et décode un son, sur n'importe quel fil : l'écran de chargement prépare ainsi ceux de la
/// scène.
///
/// # Errors
/// [`AudioError::Load`] si le fichier est absent ou n'est pas un .ogg/.wav valide.
pub fn decode_sound(path: impl Into<std::path::PathBuf>) -> Result<DecodedSound, AudioError> {
    let path = path.into();
    let data = load_sound(&path)?;
    Ok(DecodedSound { path, data })
}

/// Son entier en mémoire.
pub(crate) fn load_sound(path: &Path) -> Result<StaticSoundData, AudioError> {
    // La durée d'un son à zéro échantillon par seconde n'existe pas : `kira` s'arrête net.
    open_sound(path, |p| {
        read_static(p).inspect(|sound| {
            let _ = sound.duration();
        })
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn read_static(path: &Path) -> Result<StaticSoundData, FromFileError> {
    StaticSoundData::from_file(path)
}

/// Un navigateur n'a pas de disque : le fichier manque toujours, et le moteur le dit.
#[cfg(target_arch = "wasm32")]
fn read_static(path: &Path) -> Result<StaticSoundData, FromFileError> {
    StaticSoundData::from_cursor(std::io::Cursor::new(std::fs::read(path)?))
}

/// `kira` ne lit pas au fur et à mesure dans un navigateur : tout le son d'un coup.
#[cfg(target_arch = "wasm32")]
pub(crate) fn stream_sound(path: &Path) -> Result<StaticSoundData, AudioError> {
    load_sound(path)
}

/// Son lu au fur et à mesure.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stream_sound(path: &Path) -> Result<StreamingSoundData<FromFileError>, AudioError> {
    open_sound(path, |p| {
        StreamingSoundData::from_file(p).inspect(|sound| {
            let _ = sound.duration();
        })
    })
}

/// Ouvre un son. Les lecteurs s'arrêtent net sur certains en-têtes abîmés : c'est une erreur de
/// lecture comme une autre.
fn open_sound<T>(
    path: &Path,
    read: impl FnOnce(&Path) -> Result<T, FromFileError>,
) -> Result<T, AudioError> {
    let reason = match catch_unwind(AssertUnwindSafe(|| read(path))) {
        Ok(Ok(sound)) => return Ok(sound),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "en-tête abîmé".to_owned(),
    };
    Err(AudioError::Load {
        path: path.to_path_buf(),
        reason,
    })
}

/// Résumé d'un fichier son, pour qu'une IA vérifie un asset sans l'écouter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SoundInfo {
    /// Durée en secondes.
    pub duration_secs: f64,
    /// Fréquence d'échantillonnage (Hz).
    pub sample_rate: u32,
    /// Crête (0 à 1) : proche de 0 = silencieux, 1 = saturé.
    pub peak: f32,
    /// Niveau moyen (RMS, 0 à 1).
    pub rms: f32,
}

/// Décode un son (.ogg, .wav) et mesure sa durée et son niveau.
///
/// # Errors
/// [`AudioError::Load`] si le fichier est absent ou illisible.
pub fn sound_info(path: impl AsRef<Path>) -> Result<SoundInfo, AudioError> {
    let path = path.as_ref();
    let data = load_sound(path)?;
    let mut peak = 0.0_f32;
    let mut sum = 0.0_f64;
    for frame in data.frames.iter() {
        let v = frame.left.abs().max(frame.right.abs());
        peak = peak.max(v);
        sum += f64::from(v) * f64::from(v);
    }
    let count = data.frames.len().max(1) as f64;
    Ok(SoundInfo {
        duration_secs: data.duration().as_secs_f64(),
        sample_rate: data.sample_rate,
        peak,
        rms: (sum / count).sqrt() as f32,
    })
}

/// Échantillons mono (moyenne gauche/droite) d'un son et sa fréquence d'échantillonnage :
/// sert à la capture faciale par la voix (phase 78, analyse locale).
///
/// # Errors
/// [`AudioError::Load`] si le fichier est absent ou illisible.
pub fn sound_samples(path: impl AsRef<Path>) -> Result<(Vec<f32>, u32), AudioError> {
    let path = path.as_ref();
    let data = load_sound(path)?;
    let samples = data
        .frames
        .iter()
        .map(|f| 0.5 * (f.left + f.right))
        .collect();
    Ok((samples, data.sample_rate))
}

/// Enveloppe d'amplitude (RMS par fenêtre) d'un son, à `rate` valeurs par seconde : sert au
/// lip sync par amplitude (phase 32).
///
/// # Errors
/// [`AudioError::Load`] si le fichier est absent ou illisible.
pub fn sound_envelope(path: impl AsRef<Path>, rate: f32) -> Result<Vec<f32>, AudioError> {
    let path = path.as_ref();
    let data = load_sound(path)?;
    let window = ((data.sample_rate as f32 / rate.max(1.0)) as usize).max(1);
    Ok(data
        .frames
        .chunks(window)
        .map(|chunk| {
            let sum: f32 = chunk
                .iter()
                .map(|f| 0.5 * (f.left * f.left + f.right * f.right))
                .sum();
            (sum / chunk.len() as f32).sqrt()
        })
        .collect())
}
