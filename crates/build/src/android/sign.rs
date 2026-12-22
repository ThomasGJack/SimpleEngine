//! Signature d'un APK (APK Signature Scheme v2, Android 7 et plus) : ECDSA P-256 et SHA-256,
//! sans `apksigner` ni Java.
//!
//! Android refuse la mise à jour d'un jeu signé avec une autre clé : elle est créée au premier
//! build puis gardée dans le dossier de données de l'utilisateur, hors du projet pour ne pas
//! partir avec lui.

use std::path::{Path, PathBuf};

use ring::digest::{SHA256, digest};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

use crate::BuildError;

/// Identifiant de la signature v2 dans son bloc.
const V2_BLOCK_ID: u32 = 0x7109_871a;
/// ECDSA avec SHA-256.
const ALGORITHM: u32 = 0x0201;
const MAGIC: &[u8; 16] = b"APK Sig Block 42";
/// L'APK est haché par morceaux de 1 Mo.
const CHUNK: usize = 1 << 20;
/// Début d'une clé publique P-256 au format `SubjectPublicKeyInfo`.
const P256_SPKI: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// Clé qui signe les versions d'un jeu.
pub struct SigningKey {
    pair: EcdsaKeyPair,
    certificate: Vec<u8>,
    /// Dossier de la clé, à sauvegarder.
    pub dir: PathBuf,
    /// Elle vient d'être créée.
    pub created: bool,
}

impl SigningKey {
    /// Clé de l'application `id` dans `store`, créée si elle n'existe pas.
    ///
    /// # Errors
    /// Clé illisible ou dossier non inscriptible.
    pub fn load_or_create(store: &Path, id: &str) -> Result<Self, BuildError> {
        let dir = store.join(id);
        let (key_file, cert_file) = (dir.join("cle.p8"), dir.join("certificat.der"));
        let created = !key_file.is_file();
        if created {
            std::fs::create_dir_all(&dir).map_err(|e| BuildError::io(&dir, &e))?;
            let (key, certificate) = generate(id)?;
            // Le certificat d'abord : une clé présente a toujours le sien.
            std::fs::write(&cert_file, certificate).map_err(|e| BuildError::io(&cert_file, &e))?;
            write_secret(&key_file, &key)?;
        }
        let read = |path: &Path| std::fs::read(path).map_err(|e| BuildError::io(path, &e));
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            &read(&key_file)?,
            &SystemRandom::new(),
        )
        .map_err(|e| signing(format!("clé « {} » inutilisable ({e})", key_file.display())))?;
        Ok(Self {
            pair,
            certificate: read(&cert_file)?,
            dir,
            created,
        })
    }

    fn public_key(&self) -> Vec<u8> {
        [&P256_SPKI[..], self.pair.public_key().as_ref()].concat()
    }
}

fn signing(reason: String) -> BuildError {
    BuildError::Signature { reason }
}

fn generate(id: &str) -> Result<(Vec<u8>, Vec<u8>), BuildError> {
    let failed = |e: String| signing(format!("création de la clé impossible ({e})"));
    let key = rcgen::KeyPair::generate().map_err(|e| failed(e.to_string()))?;
    let mut params = rcgen::CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, id);
    params.not_before = rcgen::date_time_ymd(2024, 1, 1);
    // Google Play demande une clé valable au-delà de 2033.
    params.not_after = rcgen::date_time_ymd(2074, 1, 1);
    let certificate = params
        .self_signed(&key)
        .map_err(|e| failed(e.to_string()))?;
    Ok((key.serialize_der(), certificate.der().to_vec()))
}

/// Écrit la clé, lisible seulement par l'utilisateur là où le système le permet.
fn write_secret(path: &Path, data: &[u8]) -> Result<(), BuildError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, data))
        .map_err(|e| BuildError::io(path, &e))
}

/// Donnée précédée de sa taille.
fn prefixed(data: &[u8]) -> Vec<u8> {
    let mut out = len32(data).to_vec();
    out.extend(data);
    out
}

fn len32(data: &[u8]) -> [u8; 4] {
    u32::try_from(data.len()).unwrap_or(u32::MAX).to_le_bytes()
}

/// Les trois parties d'un APK : fichiers, table centrale, fin de table.
struct Sections<'a> {
    entries: &'a [u8],
    central: &'a [u8],
    end: &'a [u8],
}

fn sections(apk: &[u8]) -> Result<Sections<'_>, BuildError> {
    let broken = || signing("archive ZIP illisible".to_owned());
    let end = apk
        .len()
        .checked_sub(22)
        .filter(|at| apk[*at..].starts_with(b"PK\x05\x06"))
        .ok_or_else(broken)?;
    let offset = apk[end + 16..end + 20]
        .try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| broken())? as usize;
    if offset > end {
        return Err(broken());
    }
    Ok(Sections {
        entries: &apk[..offset],
        central: &apk[offset..end],
        end: &apk[end..],
    })
}

/// Empreinte de l'APK : celle des empreintes de ses morceaux.
fn content_digest(sections: &Sections<'_>) -> Vec<u8> {
    let mut count = 0_u32;
    let mut digests = Vec::new();
    for section in [sections.entries, sections.central, sections.end] {
        for part in section.chunks(CHUNK) {
            let mut context = ring::digest::Context::new(&SHA256);
            context.update(&[0xa5]);
            context.update(&len32(part));
            context.update(part);
            digests.extend(context.finish().as_ref());
            count += 1;
        }
    }
    let top = [&[0x5a][..], &count.to_le_bytes(), &digests].concat();
    digest(&SHA256, &top).as_ref().to_vec()
}

/// Signe un APK complet (ZIP sans commentaire) : le bloc de signature se place entre les
/// fichiers et la table centrale.
///
/// # Errors
/// Archive illisible.
pub fn sign(apk: &[u8], key: &SigningKey) -> Result<Vec<u8>, BuildError> {
    let parts = sections(apk)?;
    let algorithm = ALGORITHM.to_le_bytes();
    let content = [&algorithm[..], &prefixed(&content_digest(&parts))].concat();
    let signed_data = [
        prefixed(&prefixed(&content)),
        prefixed(&prefixed(&key.certificate)),
        prefixed(&[]),
    ]
    .concat();
    let signature = key
        .pair
        .sign(&SystemRandom::new(), &signed_data)
        .map_err(|e| signing(e.to_string()))?;
    let signature = [&algorithm[..], &prefixed(signature.as_ref())].concat();
    let signer = [
        prefixed(&signed_data),
        prefixed(&prefixed(&signature)),
        prefixed(&key.public_key()),
    ]
    .concat();
    let value = prefixed(&prefixed(&signer));

    let pair_size = value.len() as u64 + 4;
    let block_size = (8 + pair_size + 8 + 16).to_le_bytes();
    let block = [
        &block_size[..],
        &pair_size.to_le_bytes(),
        &V2_BLOCK_ID.to_le_bytes(),
        &value,
        &block_size,
        MAGIC,
    ]
    .concat();
    let central_at = u32::try_from(parts.entries.len() + block.len())
        .map_err(|_| signing("APK de plus de 4 Go".to_owned()))?;
    let mut end = parts.end.to_vec();
    end[16..20].copy_from_slice(&central_at.to_le_bytes());
    Ok([parts.entries, &block, parts.central, &end].concat())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};

    use super::*;

    fn take<'a>(data: &mut &'a [u8]) -> &'a [u8] {
        let n = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let out = &data[4..4 + n];
        *data = &data[4 + n..];
        out
    }

    #[test]
    fn signature_covers_the_whole_apk_and_the_key_is_kept() {
        let store = std::env::temp_dir().join(format!("se_cle_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        let key = SigningKey::load_or_create(&store, "fr.test").unwrap();
        assert!(key.created);
        let again = SigningKey::load_or_create(&store, "fr.test").unwrap();
        assert!(!again.created);
        assert_eq!(key.public_key(), again.public_key());

        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("gros", zip::write::SimpleFileOptions::default())
            .unwrap();
        let noise: Vec<u8> = (0..3_000_000_u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        zip.write_all(&noise).unwrap();
        let apk = zip.finish().unwrap().into_inner();
        let signed = sign(&apk, &key).unwrap();

        // Relecture comme Android : bloc avant la table centrale, puis signature et empreinte.
        let parts = sections(&signed).unwrap();
        let block_end = parts.entries.len();
        assert_eq!(&parts.entries[block_end - 16..], MAGIC);
        let size = u64::from_le_bytes(
            parts.entries[block_end - 24..block_end - 16]
                .try_into()
                .unwrap(),
        ) as usize;
        let block = &parts.entries[block_end - size - 8..];
        assert_eq!(&block[16..20], &V2_BLOCK_ID.to_le_bytes());
        let mut value = &block[20..block.len() - 24];
        let mut signers = take(&mut value);
        assert!(value.is_empty());
        let mut signer = take(&mut signers);
        let signed_data = take(&mut signer);
        let mut signatures = take(&mut signer);
        let public = take(&mut signer);
        let mut signature = take(&mut signatures);
        assert_eq!(&signature[..4], &ALGORITHM.to_le_bytes());
        signature = &signature[4..];
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &public[26..])
            .verify(signed_data, take(&mut signature))
            .unwrap();
        let mut data = signed_data;
        let mut digests = take(&mut data);
        let mut content = &take(&mut digests)[4..];
        assert_eq!(take(&mut content), content_digest(&sections(&apk).unwrap()));
        let mut certificates = take(&mut data);
        // Le certificat porte la même clé que la signature.
        let certificate = take(&mut certificates);
        assert!(certificate.windows(public.len()).any(|w| w == public));
        // L'archive reste lisible.
        assert_eq!(
            zip::ZipArchive::new(std::io::Cursor::new(signed))
                .unwrap()
                .len(),
            1
        );
        let _ = std::fs::remove_dir_all(&store);
    }
}
