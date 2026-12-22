//! Fichiers binaires d'Android : manifeste (`AndroidManifest.xml` compilé) et table des
//! ressources (`resources.arsc`), au format de `ResourceTypes.h` d'AOSP. Les écrire ici évite
//! `aapt2`, donc le kit de développement Android.

/// Aucune chaîne.
const NONE: u32 = 0xFFFF_FFFF;
/// Espace de noms des attributs `android:`.
const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

/// Attributs `android:` utilisés et leur numéro (stables d'une version d'Android à l'autre).
const ATTRIBUTES: [(&str, u32); 24] = [
    ("theme", 0x0101_0000),
    ("label", 0x0101_0001),
    ("icon", 0x0101_0002),
    ("name", 0x0101_0003),
    ("hasCode", 0x0101_000c),
    ("debuggable", 0x0101_000f),
    ("exported", 0x0101_0010),
    ("launchMode", 0x0101_001d),
    ("screenOrientation", 0x0101_001e),
    ("configChanges", 0x0101_001f),
    ("value", 0x0101_0024),
    ("minSdkVersion", 0x0101_020c),
    ("versionCode", 0x0101_021b),
    ("versionName", 0x0101_021c),
    ("targetSdkVersion", 0x0101_0270),
    ("allowBackup", 0x0101_0280),
    ("glEsVersion", 0x0101_0281),
    ("required", 0x0101_028e),
    ("isGame", 0x0101_03f4),
    ("extractNativeLibs", 0x0101_04ea),
    ("resizeableActivity", 0x0101_04f6),
    ("version", 0x0101_0519),
    ("appCategory", 0x0101_0545),
    ("compileSdkVersion", 0x0101_0572),
];

/// Valeur d'un attribut.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    /// Texte.
    Text(String),
    /// Nombre.
    Int(u32),
    /// Vrai ou faux.
    Bool(bool),
    /// Ressource (`@mipmap/icon`, thème du système).
    Reference(u32),
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

/// Élément XML.
#[derive(Debug, Clone)]
pub(super) struct Element {
    name: &'static str,
    attributes: Vec<(&'static str, Value)>,
    children: Vec<Element>,
}

impl Element {
    pub(super) fn new(name: &'static str) -> Self {
        Self {
            name,
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Attribut `android:<name>` ; seul `package` n'a pas d'espace de noms.
    pub(super) fn with(mut self, name: &'static str, value: impl Into<Value>) -> Self {
        self.attributes.push((name, value.into()));
        self
    }

    pub(super) fn child(mut self, child: Element) -> Self {
        self.children.push(child);
        self
    }
}

fn attribute_id(name: &str) -> Option<u32> {
    ATTRIBUTES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, id)| *id)
}

fn u16_le(out: &mut Vec<u8>, v: u16) {
    out.extend(v.to_le_bytes());
}

fn u32_le(out: &mut Vec<u8>, v: u32) {
    out.extend(v.to_le_bytes());
}

fn length(data: &[u8]) -> u32 {
    u32::try_from(data.len()).unwrap_or(u32::MAX)
}

/// Bloc : type, taille de l'en-tête, taille totale, puis suite de l'en-tête et contenu.
fn chunk(kind: u16, header: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + header.len() + body.len());
    u16_le(&mut out, kind);
    u16_le(
        &mut out,
        u16::try_from(8 + header.len()).unwrap_or(u16::MAX),
    );
    u32_le(&mut out, 8 + length(header) + length(body));
    out.extend(header);
    out.extend(body);
    out
}

/// Chaînes d'un fichier, en UTF-16.
#[derive(Default)]
struct Strings(Vec<String>);

impl Strings {
    fn id(&mut self, text: &str) -> u32 {
        let found = self.0.iter().position(|s| s == text);
        let index = found.unwrap_or_else(|| {
            self.0.push(text.to_owned());
            self.0.len() - 1
        });
        u32::try_from(index).unwrap_or(NONE)
    }

    fn chunk(&self) -> Vec<u8> {
        let mut offsets = Vec::new();
        let mut data = Vec::new();
        for text in &self.0 {
            u32_le(&mut offsets, length(&data));
            let units: Vec<u16> = text.encode_utf16().take(0x7FFF).collect();
            u16_le(&mut data, u16::try_from(units.len()).unwrap_or(0x7FFF));
            for unit in units {
                u16_le(&mut data, unit);
            }
            u16_le(&mut data, 0);
        }
        while !data.len().is_multiple_of(4) {
            data.push(0);
        }
        let mut header = Vec::new();
        u32_le(&mut header, u32::try_from(self.0.len()).unwrap_or(NONE));
        u32_le(&mut header, 0); // styles
        u32_le(&mut header, 0); // UTF-16
        u32_le(&mut header, 28 + length(&offsets));
        u32_le(&mut header, 0);
        offsets.extend(data);
        chunk(0x0001, &header, &offsets)
    }
}

/// `AndroidManifest.xml` compilé.
pub(super) fn manifest(root: &Element) -> Vec<u8> {
    let mut strings = Strings::default();
    // Les attributs numérotés ouvrent la table, dans l'ordre de leurs numéros.
    let mut used = Vec::new();
    collect_attributes(root, &mut used);
    let mut ids = Vec::new();
    for (name, id) in ATTRIBUTES {
        if used.contains(&name) {
            strings.id(name);
            u32_le(&mut ids, id);
        }
    }
    let namespace = {
        let mut body = Vec::new();
        u32_le(&mut body, strings.id("android"));
        u32_le(&mut body, strings.id(ANDROID_NS));
        body
    };
    let mut nodes = Vec::new();
    write_element(root, &mut strings, &mut nodes);

    let mut body = strings.chunk();
    body.extend(chunk(0x0180, &[], &ids));
    body.extend(chunk(0x0100, &node_header(), &namespace));
    body.extend(nodes);
    body.extend(chunk(0x0101, &node_header(), &namespace));
    chunk(0x0003, &[], &body)
}

fn collect_attributes(element: &Element, used: &mut Vec<&'static str>) {
    used.extend(element.attributes.iter().map(|(name, _)| *name));
    for child in &element.children {
        collect_attributes(child, used);
    }
}

/// Ligne 1, sans commentaire.
fn node_header() -> Vec<u8> {
    let mut out = Vec::new();
    u32_le(&mut out, 1);
    u32_le(&mut out, NONE);
    out
}

fn write_element(element: &Element, strings: &mut Strings, out: &mut Vec<u8>) {
    let name = strings.id(element.name);
    let mut attributes: Vec<_> = element.attributes.iter().collect();
    // Android cherche les attributs par numéro croissant ; ceux sans numéro viennent après.
    attributes.sort_by_key(|(name, _)| attribute_id(name).unwrap_or(NONE));
    let mut body = Vec::new();
    u32_le(&mut body, NONE);
    u32_le(&mut body, name);
    u16_le(&mut body, 20); // début des attributs
    u16_le(&mut body, 20); // taille d'un attribut
    u16_le(&mut body, u16::try_from(attributes.len()).unwrap_or(0));
    for _ in 0..3 {
        u16_le(&mut body, 0); // id, class, style
    }
    for (name, value) in attributes {
        let namespace = match attribute_id(name) {
            Some(_) => strings.id(ANDROID_NS),
            None => NONE,
        };
        u32_le(&mut body, namespace);
        u32_le(&mut body, strings.id(name));
        let (raw, kind, data) = match value {
            Value::Text(text) => {
                let id = strings.id(text);
                (id, 0x03, id)
            }
            Value::Int(v) => (NONE, 0x10, *v),
            Value::Bool(v) => (NONE, 0x12, if *v { NONE } else { 0 }),
            Value::Reference(id) => (NONE, 0x01, *id),
        };
        u32_le(&mut body, raw);
        typed_value(&mut body, kind, data);
    }
    out.extend(chunk(0x0102, &node_header(), &body));
    for child in &element.children {
        write_element(child, strings, out);
    }
    let mut end = Vec::new();
    u32_le(&mut end, NONE);
    u32_le(&mut end, name);
    out.extend(chunk(0x0103, &node_header(), &end));
}

fn typed_value(out: &mut Vec<u8>, kind: u8, data: u32) {
    u16_le(out, 8);
    out.push(0);
    out.push(kind);
    u32_le(out, data);
}

/// Numéro de l'icône dans [`icon_table`] : paquet 0x7f, premier type, première entrée.
pub(super) const ICON_ID: u32 = 0x7f01_0000;

/// `resources.arsc` d'une application dont la seule ressource est son icône, rangée dans
/// l'APK sous `icon_path`.
pub(super) fn icon_table(package: &str, icon_path: &str) -> Vec<u8> {
    let mut values = Strings::default();
    values.id(icon_path);
    let mut types = Strings::default();
    types.id("mipmap");
    let mut keys = Strings::default();
    keys.id("icon");
    let (types, keys) = (types.chunk(), keys.chunk());

    const PACKAGE_HEADER: u32 = 288;
    let mut header = Vec::new();
    u32_le(&mut header, 0x7f);
    let mut name: Vec<u16> = package.encode_utf16().take(127).collect();
    name.resize(128, 0);
    for unit in name {
        u16_le(&mut header, unit);
    }
    u32_le(&mut header, PACKAGE_HEADER);
    u32_le(&mut header, 1);
    u32_le(&mut header, PACKAGE_HEADER + length(&types));
    u32_le(&mut header, 1);
    u32_le(&mut header, 0);

    let mut spec_header = vec![1, 0, 0, 0];
    u32_le(&mut spec_header, 1);
    let spec = chunk(0x0202, &spec_header, &0_u32.to_le_bytes());

    const CONFIG_SIZE: u32 = 64;
    let mut type_header = vec![1, 0, 0, 0];
    u32_le(&mut type_header, 1);
    u32_le(&mut type_header, 20 + CONFIG_SIZE + 4);
    let mut config = CONFIG_SIZE.to_le_bytes().to_vec();
    config.resize(CONFIG_SIZE as usize, 0);
    // Icône de 192 pixels : écrans à 640 points par pouce, réduite pour les autres.
    config[14..16].copy_from_slice(&640_u16.to_le_bytes());
    type_header.extend(config);
    let mut entries = 0_u32.to_le_bytes().to_vec();
    u16_le(&mut entries, 8);
    u16_le(&mut entries, 0);
    u32_le(&mut entries, 0);
    typed_value(&mut entries, 0x03, 0);
    let entries = chunk(0x0201, &type_header, &entries);

    let package = chunk(0x0200, &header, &[types, keys, spec, entries].concat());
    chunk(
        0x0002,
        &1_u32.to_le_bytes(),
        &[values.chunk(), package].concat(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(data: &[u8], i: usize) -> u32 {
        u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]])
    }

    /// Les blocs s'enchaînent exactement et tout est aligné sur 4 octets, comme l'exige Android.
    fn walk(data: &[u8]) -> Vec<u16> {
        let (mut i, mut kinds) = (0, Vec::new());
        while i < data.len() {
            assert_eq!(i % 4, 0);
            kinds.push(u16::from_le_bytes([data[i], data[i + 1]]));
            i += at(data, i + 4) as usize;
        }
        assert_eq!(i, data.len());
        kinds
    }

    #[test]
    fn manifest_is_a_well_formed_chunk_tree() {
        let xml = manifest(
            &Element::new("manifest")
                .with("package", "fr.test")
                .with("versionCode", Value::Int(3))
                .child(Element::new("application").with("label", "Été")),
        );
        assert_eq!(at(&xml, 4) as usize, xml.len());
        assert_eq!(
            walk(&xml[8..]),
            [1, 0x180, 0x100, 0x102, 0x102, 0x103, 0x103, 0x101]
        );
        // Table des chaînes : les attributs numérotés d'abord, dans l'ordre des numéros.
        let ids = 8 + at(&xml, 12) as usize;
        assert_eq!(
            [at(&xml, ids + 8), at(&xml, ids + 12)],
            [0x0101_0001, 0x0101_021b]
        );
    }

    #[test]
    fn attribute_numbers_are_sorted() {
        assert!(ATTRIBUTES.is_sorted_by_key(|(_, id)| *id));
    }

    #[test]
    fn icon_table_names_the_icon() {
        let table = icon_table("fr.test", "res/icon.png");
        assert_eq!(at(&table, 4) as usize, table.len());
        assert_eq!(walk(&table[12..]), [1, 0x200]);
        let package = 12 + at(&table, 16) as usize;
        assert_eq!(walk(&table[package + 288..]), [1, 1, 0x202, 0x201]);
    }
}
