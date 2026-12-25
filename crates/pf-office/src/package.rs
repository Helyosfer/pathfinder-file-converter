//! DOCX/XLSX kabı: sınırlı ZIP okuma ve ilişki (rels) dosyaları.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{Cursor, Read};

use zip::ZipArchive;

use crate::drawing::budget::Budget;
use crate::xml::{parse, NodeExt};
use crate::OfficeError;

/// Açılmış boyut sınırları: küçük bir ZIP gigabaytlarca veriye açılmasın.
const MAX_PART: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;

pub(crate) struct Package<'a> {
    zip: std::cell::RefCell<ZipArchive<Cursor<&'a [u8]>>>,
    /// Küçük harfli ad → gerçek ad: bölüm adları büyük/küçük harfe duyarsızdır.
    names: HashMap<String, String>,
    left: Cell<u64>,
    /// Belgenin çizimlerinin ortak sınırı.
    pub budget: Budget,
}

#[derive(Debug, Clone)]
pub(crate) struct Rel {
    pub kind: String,
    pub target: String,
    pub external: bool,
}

impl<'a> Package<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, OfficeError> {
        // Parolalı OOXML, ZIP değil OLE kabıdır.
        if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            return Err(OfficeError::Encrypted);
        }
        let zip = ZipArchive::new(Cursor::new(data)).map_err(|_| OfficeError::Decode)?;
        let names = zip
            .file_names()
            .filter_map(Result::ok)
            // Kimi program yolları ters bölü işaretiyle yazar.
            .map(|n| {
                let key = n.replace('\\', "/").to_lowercase();
                (key.trim_start_matches('/').to_owned(), n.into_owned())
            })
            .collect();
        Ok(Package {
            zip: zip.into(),
            names,
            left: Cell::new(MAX_TOTAL),
            budget: Budget::default(),
        })
    }

    pub fn has_prefix(&self, prefix: &str) -> bool {
        self.names.keys().any(|n| n.starts_with(prefix))
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, OfficeError> {
        let mut zip = self.zip.borrow_mut();
        // Yazıldığı gibi duran bölüm, yalnız harf büyüklüğü farklı olandan önce gelir.
        let own = name.trim_start_matches('/');
        let real = if zip.index_for_name(own).is_some() {
            own
        } else {
            match self.names.get(&own.to_lowercase()) {
                Some(real) => real,
                None => return Ok(None),
            }
        };
        let entry = zip.by_name(real).map_err(|_| OfficeError::Decode)?;
        let limit = MAX_PART.min(self.left.get());
        let mut out = Vec::new();
        // Başlıktaki boyuta güvenilmez; gerçekten açılan bayt sayılır.
        entry
            .take(limit + 1)
            .read_to_end(&mut out)
            .map_err(|_| OfficeError::Decode)?;
        if out.len() as u64 > limit {
            return Err(OfficeError::TooLarge);
        }
        self.left.set(self.left.get() - out.len() as u64);
        Ok(Some(out))
    }

    pub fn text(&self, name: &str) -> Result<Option<String>, OfficeError> {
        self.read(name)?.map(decode_text).transpose()
    }

    /// Adı böyle başlayan, okunabilen XML bölümleri.
    pub fn texts<'s>(&'s self, prefix: &'s str) -> impl Iterator<Item = String> + use<'s, 'a> {
        let wanted = move |n: &&String| n.starts_with(prefix) && n.ends_with(".xml");
        self.names
            .keys()
            .filter(wanted)
            .filter_map(|n| self.text(n).ok().flatten())
    }

    /// `part` dosyasının ilişkileri; hedefler paket köküne göre çözülmüş.
    pub fn rels(&self, part: &str) -> Result<HashMap<String, Rel>, OfficeError> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let Some(text) = self.text(&path)? else {
            return Ok(HashMap::new());
        };
        let doc = parse(&text)?;
        Ok(doc
            .root_element()
            .kids("Relationship")
            .filter_map(|r| {
                let external = r.attribute("TargetMode") == Some("External");
                let target = r.attribute("Target")?;
                Some((
                    r.attribute("Id")?.to_owned(),
                    Rel {
                        kind: r
                            .attribute("Type")
                            .and_then(|t| t.rsplit('/').next())
                            .unwrap_or("")
                            .to_owned(),
                        target: if external {
                            target.to_owned()
                        } else {
                            resolve(dir, target)
                        },
                        external,
                    },
                ))
            })
            .collect())
    }

    /// Ana belgenin yolu (`word/document.xml`, `xl/workbook.xml`).
    pub fn main_part(&self) -> Result<String, OfficeError> {
        self.rels("")?
            .into_values()
            .find(|r| r.kind == "officeDocument" && !r.external)
            .map(|r| r.target)
            .ok_or(OfficeError::Decode)
    }
}

fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        vec![]
    } else {
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

pub(crate) fn decode_text(bytes: Vec<u8>) -> Result<String, OfficeError> {
    let utf16 = |rest: &[u8], f: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| f(*c)).collect();
        String::from_utf16(&units).map_err(|_| OfficeError::Decode)
    };
    match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => {
            String::from_utf8(rest.to_vec()).map_err(|_| OfficeError::Decode)
        }
        _ => String::from_utf8(bytes).map_err(|_| OfficeError::Decode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn part_names_written_by_other_programs() {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (n, t) in [
            ("xl\\a.xml", "ters"),
            ("xl/B.xml", "büyük"),
            ("xl/b.xml", "küçük"),
        ] {
            z.start_file(n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        let data = z.finish().unwrap().into_inner();
        let p = Package::open(&data).unwrap();
        let read = |n: &str| p.text(n).unwrap();
        assert_eq!(read("/xl/A.xml").as_deref(), Some("ters"));
        // İki ad yalnız harf büyüklüğünde ayrılıyorsa yazılan bulunur.
        assert_eq!(read("xl/b.xml").as_deref(), Some("küçük"));
        assert_eq!(read("xl/B.xml").as_deref(), Some("büyük"));
        assert_eq!(read("xl/yok.xml"), None);
    }
}
