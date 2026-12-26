//! Lecture des poids publiés, sans Python : fichiers `.safetensors` et points de contrôle
//! PyTorch (`.ckpt`, archive Zip non compressée et index « pickle »).
//!
//! Le pickle n'est jamais exécuté : seules les instructions qui décrivent des tenseurs sont
//! reconnues, tout le reste est refusé. Un fichier piégé ne peut donc rien lancer.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::PhotoError;

/// Plus gros en-tête accepté (octets).
const MAX_HEADER: u64 = 64 << 20;

/// Nature des nombres d'un tenseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    F32,
    F16,
    /// Entiers et autres : jamais lus par nos réseaux.
    Other(usize),
}

impl Kind {
    const fn size(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::F16 => 2,
            Self::Other(n) => n,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    kind: Kind,
    shape: Vec<usize>,
    offset: u64,
}

/// Poids d'un réseau, lus à la demande sur le disque.
#[derive(Debug)]
pub struct Weights {
    path: PathBuf,
    file: Mutex<File>,
    entries: BTreeMap<String, Entry>,
}

impl Weights {
    /// Ouvre un fichier de poids ; le format est reconnu à son contenu.
    ///
    /// # Errors
    /// [`PhotoError`] si le fichier manque, est abîmé ou d'un autre format.
    pub fn open(path: &Path) -> Result<Self, PhotoError> {
        Self::open_from(path, 0)
    }

    /// Comme [`Weights::open`], pour un `.safetensors` dont on n'a gardé que l'en-tête et les
    /// données à partir de l'octet `first` : les tenseurs d'avant sont ignorés.
    ///
    /// # Errors
    /// Comme [`Weights::open`].
    pub fn open_from(path: &Path, first: u64) -> Result<Self, PhotoError> {
        let mut file = File::open(path).map_err(|e| PhotoError::io(path, e))?;
        let len = file.metadata().map_err(|e| PhotoError::io(path, e))?.len();
        let mut magic = [0u8; 4];
        file.read_exact(&mut magic)
            .map_err(|e| PhotoError::weights(path, e))?;
        let entries = if magic == *b"PK\x03\x04" {
            torch_entries(&mut file, len)
        } else {
            safetensors_entries(&mut file, len, first)
        }
        .map_err(|m| PhotoError::weights(path, m))?;
        for (name, e) in &entries {
            let bytes = (e.shape.iter().try_fold(1usize, |a, &b| a.checked_mul(b)))
                .and_then(|n| n.checked_mul(e.kind.size()))
                .and_then(|n| e.offset.checked_add(n as u64));
            if bytes.is_none_or(|end| end > len) {
                return Err(PhotoError::weights(
                    path,
                    format!(
                        "le tenseur « {name} » dépasse la fin du fichier : téléchargement incomplet ?"
                    ),
                ));
            }
        }
        Ok(Self {
            path: path.to_owned(),
            file: Mutex::new(file),
            entries,
        })
    }

    /// Dimensions d'un tenseur.
    #[must_use]
    pub fn shape(&self, name: &str) -> Option<&[usize]> {
        self.entries.get(name).map(|e| e.shape.as_slice())
    }

    /// Noms des tenseurs.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Lit un tenseur en `f32`.
    ///
    /// # Errors
    /// [`PhotoError::Weights`] si le tenseur n'existe pas ou n'est pas un nombre à virgule.
    pub fn read(&self, name: &str) -> Result<(Vec<usize>, Vec<f32>), PhotoError> {
        let e = self.entries.get(name).ok_or_else(|| {
            let near: Vec<&str> = self.names().take(5).collect();
            PhotoError::weights(
                &self.path,
                format!(
                    "tenseur « {name} » absent ; exemples présents : {}",
                    near.join(", ")
                ),
            )
        })?;
        let n: usize = e.shape.iter().product();
        let mut bytes = vec![0u8; n * e.kind.size()];
        {
            let mut file = self
                .file
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            file.seek(SeekFrom::Start(e.offset))
                .and_then(|_| file.read_exact(&mut bytes))
                .map_err(|err| PhotoError::weights(&self.path, err))?;
        }
        let data = match e.kind {
            Kind::F32 => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect(),
            Kind::F16 => bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| half_to_f32(u16::from_le_bytes(*b)))
                .collect(),
            Kind::Other(_) => {
                return Err(PhotoError::weights(
                    &self.path,
                    format!("« {name} » n'est pas un tenseur à virgule"),
                ));
            }
        };
        Ok((e.shape.clone(), data))
    }
}

/// Demi-précision (IEEE 754 binary16) → `f32`.
pub(crate) fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let frac = f32::from(h & 0x3ff);
    match exp {
        0 => sign * frac * 2f32.powi(-24),
        31 if frac == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
    }
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn safetensors_entries(
    file: &mut File,
    len: u64,
    first: u64,
) -> Result<BTreeMap<String, Entry>, String> {
    file.seek(SeekFrom::Start(0)).map_err(text)?;
    let mut n = [0u8; 8];
    file.read_exact(&mut n).map_err(text)?;
    let n = u64::from_le_bytes(n);
    if n > MAX_HEADER || n + 8 > len {
        return Err("format inconnu (ni .safetensors, ni point de contrôle PyTorch)".to_owned());
    }
    let mut header = vec![0u8; n as usize];
    file.read_exact(&mut header).map_err(text)?;
    let header: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&header).map_err(text)?;
    let mut out = BTreeMap::new();
    for (name, v) in header {
        if name == "__metadata__" {
            continue;
        }
        let bad = || format!("entrée « {name} » illisible");
        let kind = match v["dtype"].as_str().ok_or_else(bad)? {
            "F32" => Kind::F32,
            "F16" => Kind::F16,
            "I64" | "U64" | "F64" => Kind::Other(8),
            "I32" | "U32" => Kind::Other(4),
            "BF16" | "I16" | "U16" => Kind::Other(2),
            _ => Kind::Other(1),
        };
        let shape = v["shape"]
            .as_array()
            .ok_or_else(bad)?
            .iter()
            .map(|d| d.as_u64().map(|d| d as usize))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(bad)?;
        let start = v["data_offsets"][0].as_u64().ok_or_else(bad)?;
        let Some(start) = start.checked_sub(first) else {
            continue;
        };
        out.insert(
            name,
            Entry {
                kind,
                shape,
                offset: n + 8 + start,
            },
        );
    }
    Ok(out)
}

/// Fichiers d'une archive Zip dont le contenu n'est pas compressé : nom → (début, taille).
fn stored_files(file: &mut File, len: u64) -> Result<BTreeMap<String, (u64, u64)>, String> {
    let u16_at = |b: &[u8], i: usize| {
        b.get(i..i + 2)
            .map(|b| u64::from(u16::from_le_bytes([b[0], b[1]])))
            .ok_or("archive tronquée")
    };
    let u32_at = |b: &[u8], i: usize| {
        b.get(i..i + 4)
            .map(|b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
            .ok_or("archive tronquée")
    };
    let u64_at =
        |b: &[u8], i: usize| -> Result<u64, &str> { Ok(u32_at(b, i)? | (u32_at(b, i + 4)? << 32)) };
    let tail_len = len.min(66_000);
    file.seek(SeekFrom::Start(len - tail_len)).map_err(text)?;
    let mut tail = vec![0u8; tail_len as usize];
    file.read_exact(&mut tail).map_err(text)?;
    let end = tail
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or("fin d'archive introuvable : téléchargement incomplet ?")?;
    let mut size = u32_at(&tail, end + 12)?;
    let mut start = u32_at(&tail, end + 16)?;
    // Archive de plus de 4 Go, ou écrite comme telle (Zip64).
    if let Some(z) = tail[..end].windows(4).rposition(|w| w == b"PK\x06\x06") {
        size = u64_at(&tail, z + 40)?;
        start = u64_at(&tail, z + 48)?;
    }
    if size > MAX_HEADER || start.checked_add(size).is_none_or(|e| e > len) {
        return Err("table de l'archive illisible".to_owned());
    }
    file.seek(SeekFrom::Start(start)).map_err(text)?;
    let mut table = vec![0u8; size as usize];
    file.read_exact(&mut table).map_err(text)?;
    let mut out = BTreeMap::new();
    let mut at = 0;
    while table.get(at..at + 4) == Some(b"PK\x01\x02") {
        let method = u16_at(&table, at + 10)?;
        let mut bytes = u32_at(&table, at + 24)?;
        let (name_len, extra_len, comment) = (
            u16_at(&table, at + 28)? as usize,
            u16_at(&table, at + 30)? as usize,
            u16_at(&table, at + 32)? as usize,
        );
        let mut offset = u32_at(&table, at + 42)?;
        let name = table
            .get(at + 46..at + 46 + name_len)
            .ok_or("archive tronquée")?;
        let name = String::from_utf8_lossy(name).into_owned();
        let extra = table
            .get(at + 46 + name_len..at + 46 + name_len + extra_len)
            .ok_or("archive tronquée")?;
        let mut x = 0;
        while x + 4 <= extra.len() {
            let (id, n) = (u16_at(extra, x)?, u16_at(extra, x + 2)? as usize);
            if id == 1 {
                let mut f = x + 4;
                if bytes == u64::from(u32::MAX) {
                    bytes = u64_at(extra, f)?;
                    f += 8;
                }
                if u32_at(&table, at + 20)? == u64::from(u32::MAX) {
                    f += 8;
                }
                if offset == u64::from(u32::MAX) {
                    offset = u64_at(extra, f)?;
                }
            }
            x += 4 + n;
        }
        if method != 0 {
            return Err(format!(
                "« {name} » est compressé dans l'archive, ce qui n'est pas prévu"
            ));
        }
        let mut local = [0u8; 30];
        file.seek(SeekFrom::Start(offset)).map_err(text)?;
        file.read_exact(&mut local).map_err(text)?;
        let data = offset + 30 + u16_at(&local, 26)? + u16_at(&local, 28)?;
        out.insert(name, (data, bytes));
        at += 46 + name_len + extra_len + comment;
    }
    Ok(out)
}

/// Valeur d'un pickle, réduite à ce qui décrit des tenseurs.
#[derive(Debug, Clone)]
enum Value {
    Mark,
    None,
    Int(i64),
    Text(String),
    Global(String),
    List(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    Storage {
        kind: Kind,
        key: String,
    },
    Tensor {
        kind: Kind,
        key: String,
        offset: usize,
        shape: Vec<usize>,
        plain: bool,
    },
    Opaque,
}

fn torch_entries(file: &mut File, len: u64) -> Result<BTreeMap<String, Entry>, String> {
    let files = stored_files(file, len)?;
    let (index, &(start, size)) = files
        .iter()
        .find(|(n, _)| n.ends_with("/data.pkl"))
        .ok_or("index « data.pkl » absent de l'archive")?;
    let root = index.trim_end_matches("data.pkl").to_owned();
    if size > MAX_HEADER {
        return Err("index trop gros".to_owned());
    }
    file.seek(SeekFrom::Start(start)).map_err(text)?;
    let mut pickle = vec![0u8; size as usize];
    file.read_exact(&mut pickle).map_err(text)?;
    let mut out = BTreeMap::new();
    collect(&read_pickle(&pickle)?, "", &mut |name, value| {
        if let Value::Tensor {
            kind,
            key,
            offset,
            shape,
            plain,
        } = value
        {
            if !plain {
                return Err(format!("« {name} » n'est pas rangé d'un bloc"));
            }
            let (data, _) = files
                .get(&format!("{root}data/{key}"))
                .ok_or_else(|| format!("données de « {name} » absentes de l'archive"))?;
            out.insert(
                name.to_owned(),
                Entry {
                    kind: *kind,
                    shape: shape.clone(),
                    offset: data + (offset * kind.size()) as u64,
                },
            );
        }
        Ok(())
    })?;
    Ok(out)
}

/// Parcourt les dictionnaires ; `state_dict` et autres enveloppes sont traversées.
fn collect(
    value: &Value,
    prefix: &str,
    visit: &mut dyn FnMut(&str, &Value) -> Result<(), String>,
) -> Result<(), String> {
    if let Value::Dict(items) = value {
        for (k, v) in items {
            if let Value::Text(k) = k {
                match v {
                    Value::Dict(_) => collect(v, prefix, visit)?,
                    _ => visit(&format!("{prefix}{k}"), v)?,
                }
            }
        }
    }
    Ok(())
}

fn read_pickle(b: &[u8]) -> Result<Value, String> {
    const SHORT: &str = "index tronqué";
    let mut stack: Vec<Value> = Vec::new();
    let mut memo: BTreeMap<u32, Value> = BTreeMap::new();
    let mut at = 0usize;
    let take = |at: &mut usize, n: usize| -> Result<&[u8], String> {
        let s = b.get(*at..at.saturating_add(n)).ok_or(SHORT)?;
        *at += n;
        Ok(s)
    };
    let u32_le = |s: &[u8]| u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
    let line = |at: &mut usize| -> Result<String, String> {
        let rest = b.get(*at..).ok_or(SHORT)?;
        let n = rest.iter().position(|&c| c == b'\n').ok_or(SHORT)?;
        *at += n + 1;
        Ok(String::from_utf8_lossy(&rest[..n]).into_owned())
    };
    let since_mark = |stack: &mut Vec<Value>| -> Result<Vec<Value>, String> {
        let m = stack
            .iter()
            .rposition(|v| matches!(v, Value::Mark))
            .ok_or("index incohérent")?;
        let items = stack.split_off(m + 1);
        stack.pop();
        Ok(items)
    };
    loop {
        let op = take(&mut at, 1)?[0];
        match op {
            0x80 => {
                take(&mut at, 1)?;
            }
            b'(' => stack.push(Value::Mark),
            b'}' => stack.push(Value::Dict(Vec::new())),
            b']' | b')' => stack.push(Value::List(Vec::new())),
            b'N' => stack.push(Value::None),
            0x88 => stack.push(Value::Int(1)),
            0x89 => stack.push(Value::Int(0)),
            b'K' => stack.push(Value::Int(i64::from(take(&mut at, 1)?[0]))),
            b'M' => {
                let s = take(&mut at, 2)?;
                stack.push(Value::Int(i64::from(u16::from_le_bytes([s[0], s[1]]))));
            }
            b'J' => {
                let s = take(&mut at, 4)?;
                stack.push(Value::Int(i64::from(u32_le(s) as i32)));
            }
            0x8a => {
                let n = take(&mut at, 1)?[0] as usize;
                let s = take(&mut at, n)?;
                if n > 8 {
                    return Err("nombre trop grand dans l'index".to_owned());
                }
                let mut v = 0i64;
                for (i, &x) in s.iter().enumerate() {
                    v |= i64::from(x) << (8 * i);
                }
                if n > 0 && n < 8 && s[n - 1] & 0x80 != 0 {
                    v -= 1 << (8 * n);
                }
                stack.push(Value::Int(v));
            }
            b'G' => {
                take(&mut at, 8)?;
                stack.push(Value::Opaque);
            }
            b'X' => {
                let n = u32_le(take(&mut at, 4)?) as usize;
                let s = take(&mut at, n)?;
                stack.push(Value::Text(String::from_utf8_lossy(s).into_owned()));
            }
            b'c' => {
                let module = line(&mut at)?;
                let name = line(&mut at)?;
                stack.push(Value::Global(format!("{module}.{name}")));
            }
            b'q' => {
                let k = u32::from(take(&mut at, 1)?[0]);
                memo.insert(k, stack.last().cloned().ok_or(SHORT)?);
            }
            b'r' => {
                let k = u32_le(take(&mut at, 4)?);
                memo.insert(k, stack.last().cloned().ok_or(SHORT)?);
            }
            b'h' => {
                let k = u32::from(take(&mut at, 1)?[0]);
                stack.push(memo.get(&k).cloned().ok_or(SHORT)?);
            }
            b'j' => {
                let k = u32_le(take(&mut at, 4)?);
                stack.push(memo.get(&k).cloned().ok_or(SHORT)?);
            }
            b't' | b'l' => {
                let items = since_mark(&mut stack)?;
                stack.push(Value::List(items));
            }
            0x85..=0x87 => {
                let n = usize::from(op - 0x84);
                let from = stack.len().checked_sub(n).ok_or(SHORT)?;
                let items = stack.split_off(from);
                stack.push(Value::List(items));
            }
            b'Q' => {
                let id = stack.pop().ok_or(SHORT)?;
                stack.push(storage(&id)?);
            }
            b'R' => {
                let args = stack.pop().ok_or(SHORT)?;
                let f = stack.pop().ok_or(SHORT)?;
                stack.push(reduce(&f, args)?);
            }
            b's' => {
                let v = stack.pop().ok_or(SHORT)?;
                let k = stack.pop().ok_or(SHORT)?;
                if let Some(Value::Dict(d)) = stack.last_mut() {
                    d.push((k, v));
                }
            }
            b'u' => {
                let mut items = since_mark(&mut stack)?.into_iter();
                if let Some(Value::Dict(d)) = stack.last_mut() {
                    while let (Some(k), Some(v)) = (items.next(), items.next()) {
                        d.push((k, v));
                    }
                }
            }
            b'a' => {
                let v = stack.pop().ok_or(SHORT)?;
                if let Some(Value::List(l)) = stack.last_mut() {
                    l.push(v);
                }
            }
            b'e' => {
                let items = since_mark(&mut stack)?;
                if let Some(Value::List(l)) = stack.last_mut() {
                    l.extend(items);
                }
            }
            // Attributs d'un objet (`_metadata` d'un `state_dict`) : sans intérêt ici.
            b'b' => {
                stack.pop();
            }
            b'.' => return stack.pop().ok_or_else(|| SHORT.to_owned()),
            other => {
                return Err(format!(
                    "instruction 0x{other:02x} refusée dans l'index du fichier"
                ));
            }
        }
        if stack.len() > 1_000_000 {
            return Err("index démesuré".to_owned());
        }
    }
}

fn storage(id: &Value) -> Result<Value, String> {
    if let Value::List(items) = id
        && let [_, Value::Global(class), Value::Text(key), ..] = items.as_slice()
    {
        let kind = match class.as_str() {
            "torch.FloatStorage" => Kind::F32,
            "torch.HalfStorage" => Kind::F16,
            "torch.LongStorage" | "torch.DoubleStorage" => Kind::Other(8),
            "torch.IntStorage" => Kind::Other(4),
            "torch.ShortStorage" | "torch.BFloat16Storage" => Kind::Other(2),
            _ => Kind::Other(1),
        };
        return Ok(Value::Storage {
            kind,
            key: key.clone(),
        });
    }
    Err("référence de données illisible".to_owned())
}

fn reduce(f: &Value, args: Value) -> Result<Value, String> {
    let Value::Global(f) = f else {
        return Err("index incohérent".to_owned());
    };
    let Value::List(args) = args else {
        return Err("index incohérent".to_owned());
    };
    match f.as_str() {
        "collections.OrderedDict" => Ok(Value::Dict(Vec::new())),
        "torch._utils._rebuild_parameter" => {
            args.into_iter().next().ok_or("index incohérent".into())
        }
        "torch._utils._rebuild_tensor_v2" => {
            let [
                Value::Storage { kind, key },
                Value::Int(offset),
                Value::List(shape),
                Value::List(stride),
                ..,
            ] = args.as_slice()
            else {
                return Err("tenseur illisible".to_owned());
            };
            let ints = |l: &[Value]| {
                l.iter()
                    .map(|v| match v {
                        Value::Int(i) => usize::try_from(*i).ok(),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
                    .ok_or("tenseur illisible")
            };
            let (shape, stride) = (ints(shape)?, ints(stride)?);
            let mut expect = 1usize;
            let mut plain = true;
            for (&n, &s) in shape.iter().zip(&stride).rev() {
                plain &= n == 1 || s == expect;
                expect = expect.saturating_mul(n);
            }
            Ok(Value::Tensor {
                kind: *kind,
                key: key.clone(),
                offset: usize::try_from(*offset).map_err(text)?,
                shape,
                plain,
            })
        }
        other => Err(format!("appel « {other} » refusé dans l'index du fichier")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision() {
        for (h, f) in [
            (0x3c00, 1.0),
            (0xc000, -2.0),
            (0x3555, 0.333_251_95),
            (0x0001, 5.960_464_5e-8),
            (0x7bff, 65504.0),
            (0, 0.0),
        ] {
            assert_eq!(half_to_f32(h), f);
        }
    }

    #[test]
    fn a_pickle_that_calls_something_else_is_refused() {
        // `os.system("…")` : la charge classique d'un point de contrôle piégé.
        let evil = b"\x80\x02cos\nsystem\nX\x02\x00\x00\x00ls\x85R.";
        let err = read_pickle(evil).unwrap_err();
        assert!(err.contains("os.system"), "{err}");
        for n in 0..evil.len() {
            assert!(read_pickle(&evil[..n]).is_err());
        }
    }

    #[test]
    fn damaged_files_give_an_error() {
        let dir = std::env::temp_dir().join(format!("se_photo_w_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("w.safetensors");
        let header = br#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(header);
        bytes.extend_from_slice(&1.5f32.to_le_bytes());
        bytes.extend_from_slice(&(-2.0f32).to_le_bytes());
        std::fs::write(&p, &bytes).unwrap();
        let w = Weights::open(&p).unwrap();
        assert_eq!(w.read("a").unwrap(), (vec![2], vec![1.5, -2.0]));
        assert!(w.read("b").unwrap_err().to_string().contains("absent"));
        for n in [0, 3, 9, 30, bytes.len() - 1] {
            std::fs::write(&p, &bytes[..n]).unwrap();
            assert!(Weights::open(&p).is_err(), "{n} octets");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
