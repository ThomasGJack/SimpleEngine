//! Les trois modèles facultatifs : où ils sont, leur téléchargement qui reprend après une coupure,
//! et la vérification de leur empreinte. Rien n'est téléchargé sans qu'on le demande.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::PhotoError;
use crate::nn::Weights;

/// Un des modèles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// Sépare l'objet du fond.
    Cutout,
    /// Reconnaît la matière et le genre d'objet.
    Looker,
    /// Devine la forme entière d'après une seule photo.
    Shape,
}

/// Début des poids qui regardent les images, après l'en-tête du fichier de SigLIP 2.
const LOOKER_FROM: u64 = 1_129_214_984;

/// Morceau d'un fichier publié : premier octet, taille, empreinte.
struct Piece {
    from: u64,
    bytes: u64,
    sha256: &'static str,
}

impl Model {
    /// Tous, du plus utile au plus facultatif.
    pub const ALL: [Self; 3] = [Self::Cutout, Self::Looker, Self::Shape];

    /// Nom court, dans les outils.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Cutout => "detourage",
            Self::Looker => "matiere",
            Self::Shape => "forme",
        }
    }

    /// À quoi il sert, d'où il vient et sa licence.
    #[must_use]
    pub fn about(self) -> &'static str {
        match self {
            Self::Cutout => {
                "sépare l'objet du fond (BiRefNet lite, licence MIT) ; nécessaire dans tous les cas"
            }
            Self::Looker => {
                "reconnaît la matière et le genre d'objet, avertit pour une personne ou une marque \
                 (SigLIP 2 base, licence Apache 2.0)"
            }
            Self::Shape => {
                "devine l'objet entier d'après une seule photo (TripoSR, licence MIT) ; inutile \
                 avec dix photos ou plus"
            }
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Cutout => {
                "https://huggingface.co/ZhengPeng7/BiRefNet_lite/resolve/2ae66b9b0d60c56f52edeb37328a1fa5e425bfcc/model.safetensors"
            }
            Self::Looker => {
                "https://huggingface.co/google/siglip2-base-patch16-224/resolve/75de2d55ec2d0b4efc50b3e9ad70dba96a7b2fa2/model.safetensors"
            }
            Self::Shape => {
                "https://huggingface.co/stabilityai/TripoSR/resolve/5b521936b01fbe1890f6f9baed0254ab6351c04a/model.ckpt"
            }
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Cutout => "birefnet_lite.safetensors",
            Self::Looker => "siglip2_vision.safetensors",
            Self::Shape => "triposr.ckpt",
        }
    }

    /// Ce qu'on prend du fichier publié. De SigLIP 2, seule la moitié qui regarde les images : la
    /// moitié qui lit le texte est remplacée par les phrases déjà traduites en nombres.
    fn pieces(self) -> &'static [Piece] {
        match self {
            Self::Cutout => &[Piece {
                from: 0,
                bytes: 177_634_392,
                sha256: "4417d89795250e698c3cb0ae8df15743810065f646f48a694fdfa7ca052d0815",
            }],
            Self::Looker => &[
                Piece {
                    from: 0,
                    bytes: 49_024,
                    sha256: "167617e55db5fb474d2078c2644c8cf53bc326a7a79b738054dd1f6acdd00777",
                },
                Piece {
                    from: 49_024 + LOOKER_FROM,
                    bytes: 371_536_896,
                    sha256: "18961e504f32bb65c0c1bb0ae3d0b23b7b2d587c733644d3df1be655b4a52fb5",
                },
            ],
            Self::Shape => &[Piece {
                from: 0,
                bytes: 1_677_246_742,
                sha256: "429e2c6b22a0923967459de24d67f05962b235f79cde6b032aa7ed2ffcd970ee",
            }],
        }
    }

    /// Octets à télécharger.
    #[must_use]
    pub fn bytes(self) -> u64 {
        self.pieces().iter().map(|p| p.bytes).sum()
    }
}

/// Dossier des modèles sur cette machine.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    source: Option<String>,
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Erreur d'écriture, avec la place qu'il faut si le disque est plein.
fn full(path: &Path, e: &std::io::Error, need: u64) -> PhotoError {
    if e.kind() == ErrorKind::StorageFull {
        PhotoError::io(
            path,
            format!(
                "disque plein : il faut encore {} Mo libres",
                need / 1_000_000 + 1
            ),
        )
    } else {
        PhotoError::io(path, e)
    }
}

impl Store {
    /// Modèles rangés dans `dir` (créé au premier téléchargement).
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            source: None,
        }
    }

    /// Télécharge depuis `source` (`<source>/<fichier publié>`) au lieu du site d'origine : copie
    /// interne d'une école ou d'une entreprise. L'empreinte exigée reste la même.
    #[must_use]
    pub fn mirror(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Fichier d'un modèle, qu'il existe ou non.
    #[must_use]
    pub fn path(&self, model: Model) -> PathBuf {
        self.dir.join(model.file())
    }

    /// Le modèle est entier sur le disque (son empreinte a été vérifiée au téléchargement).
    #[must_use]
    pub fn has(&self, model: Model) -> bool {
        std::fs::metadata(self.path(model)).is_ok_and(|m| m.len() == model.bytes())
    }

    /// Ouvre un modèle.
    ///
    /// # Errors
    /// [`PhotoError::Missing`] qui dit quoi télécharger ; [`PhotoError::Weights`] s'il est abîmé.
    pub fn open(&self, model: Model) -> Result<Weights, PhotoError> {
        if !self.has(model) {
            return Err(PhotoError::Missing(format!(
                "le modèle « {} » n'est pas sur cette machine : il {}. Téléchargement facultatif de \
                 {} Mo, une seule fois ; les photos, elles, ne quittent pas la machine",
                model.id(),
                model.about(),
                model.bytes() / 1_000_000
            )));
        }
        let first = match model {
            Model::Looker => LOOKER_FROM,
            _ => 0,
        };
        Weights::open_from(&self.path(model), first)
    }

    /// Retire un modèle, et le téléchargement commencé.
    ///
    /// # Errors
    /// Fichier utilisé ou protégé.
    pub fn remove(&self, model: Model) -> Result<(), PhotoError> {
        for path in [self.path(model), self.partial(model)] {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(PhotoError::io(&path, e)),
                _ => {}
            }
        }
        Ok(())
    }

    fn partial(&self, model: Model) -> PathBuf {
        self.dir.join(format!("{}.part", model.file()))
    }

    /// Télécharge un modèle, en reprenant où le dernier essai s'est arrêté, puis vérifie son
    /// empreinte. `tick` reçoit les octets déjà là et rend `false` pour arrêter.
    ///
    /// # Errors
    /// Réseau coupé (rappeler reprend au même endroit), disque plein, fichier différent de celui
    /// attendu, arrêt demandé.
    pub fn fetch(&self, model: Model, tick: &mut dyn FnMut(u64) -> bool) -> Result<(), PhotoError> {
        if self.has(model) {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| PhotoError::io(&self.dir, e))?;
        let part = self.partial(model);
        let url = match &self.source {
            Some(s) => {
                let name = model.source().rsplit('/').next().unwrap_or_default();
                format!("{}/{}-{name}", s.trim_end_matches('/'), model.id())
            }
            None => model.source().to_owned(),
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut have = std::fs::metadata(&part)
            .map_or(0, |m| m.len())
            .min(model.bytes());
        let mut out = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(|e| full(&part, &e, model.bytes()))?;
        let mut old = File::open(&part).map_err(|e| PhotoError::io(&part, e))?;
        let mut before = 0;
        let mut block = vec![0u8; 1 << 20];
        for piece in model.pieces() {
            let mut hash = Sha256::new();
            let mut done = have.saturating_sub(before).min(piece.bytes);
            // Ce qui est déjà là compte aussi dans l'empreinte.
            std::io::copy(&mut Read::by_ref(&mut old).take(done), &mut hash)
                .map_err(|e| PhotoError::io(&part, e))?;
            if done < piece.bytes {
                let range = format!(
                    "bytes={}-{}",
                    piece.from + done,
                    piece.from + piece.bytes - 1
                );
                let net = |e: &dyn std::fmt::Display| {
                    PhotoError::Request(format!(
                        "téléchargement du modèle « {} » interrompu ({e}) ; le relancer reprend où \
                         il en est",
                        model.id()
                    ))
                };
                let answer = agent
                    .get(&url)
                    .header("Range", &range)
                    .call()
                    .map_err(|e| net(&e))?;
                let mut body = if answer.status().as_u16() == 206 {
                    answer.into_body().into_reader()
                } else {
                    return Err(net(&"le site ne sait pas envoyer un morceau de fichier"));
                };
                while done < piece.bytes {
                    if !tick(before + done) {
                        return Err(PhotoError::Cancelled);
                    }
                    let want = (piece.bytes - done).min(block.len() as u64) as usize;
                    let n = body.read(&mut block[..want]).map_err(|e| net(&e))?;
                    if n == 0 {
                        return Err(net(&"connexion fermée trop tôt"));
                    }
                    out.write_all(&block[..n])
                        .map_err(|e| full(&part, &e, model.bytes() - before - done))?;
                    hash.update(&block[..n]);
                    done += n as u64;
                }
                have = before + done;
            }
            if hex(hash) != piece.sha256 {
                drop(out);
                let _ = std::fs::remove_file(&part);
                return Err(PhotoError::weights(
                    &part,
                    "le fichier reçu n'est pas celui attendu (empreinte différente) ; il a été \
                     effacé, relancez le téléchargement",
                ));
            }
            before += piece.bytes;
            // Le vieux fichier est relu depuis le début du morceau suivant.
            std::io::Seek::seek(&mut old, std::io::SeekFrom::Start(before))
                .map_err(|e| PhotoError::io(&part, e))?;
        }
        out.sync_all().map_err(|e| PhotoError::io(&part, e))?;
        drop(out);
        std::fs::rename(&part, self.path(model)).map_err(|e| PhotoError::io(&part, e))?;
        tick(model.bytes());
        Ok(())
    }
}
