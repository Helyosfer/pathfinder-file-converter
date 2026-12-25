//! Bellekteki OOXML paketi: bölümler ve ilişkileri.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::esc;
use crate::OfficeError;

pub(crate) struct Pack {
    zip: ZipWriter<Cursor<Vec<u8>>>,
}

impl Pack {
    pub fn new() -> Self {
        Pack {
            zip: ZipWriter::new(Cursor::new(vec![])),
        }
    }

    pub fn xml(&mut self, name: &str, body: &str) -> Result<(), OfficeError> {
        // Paket hemen yeniden okunacak: hızlı düzey yeter.
        self.put(
            name,
            body.as_bytes(),
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(1)),
        )
    }

    pub fn file(&mut self, name: &str, body: &[u8]) -> Result<(), OfficeError> {
        self.put(
            name,
            body,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
    }

    fn put(&mut self, name: &str, body: &[u8], how: SimpleFileOptions) -> Result<(), OfficeError> {
        self.zip
            .start_file(name, how)
            .map_err(|_| OfficeError::Encode)?;
        self.zip.write_all(body).map_err(|_| OfficeError::Encode)
    }

    /// `part`ın ilişki dosyası; ilişkisi yoksa yazılmaz.
    pub fn rels(&mut self, part: &str, rels: &Rels) -> Result<(), OfficeError> {
        if rels.0.is_empty() {
            return Ok(());
        }
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let sep = if dir.is_empty() { "" } else { "/" };
        self.xml(&format!("{dir}{sep}_rels/{file}.rels"), &rels.body())
    }

    pub fn finish(self) -> Result<Vec<u8>, OfficeError> {
        Ok(self
            .zip
            .finish()
            .map_err(|_| OfficeError::Encode)?
            .into_inner())
    }
}

/// Bir bölümün ilişkileri; aynı hedef bir kez yazılır.
#[derive(Default)]
pub(crate) struct Rels(Vec<String>, HashMap<(String, String), usize>);

impl Rels {
    /// `target`: paket köküne göre yol ya da dış adres.
    pub fn add(&mut self, kind: &str, target: &str, external: bool) -> String {
        let key = (kind.to_owned(), target.to_owned());
        let next = self.0.len();
        let i = *self.1.entry(key).or_insert(next);
        if i == next {
            let (slash, mode) = if external {
                ("", " TargetMode=\"External\"")
            } else {
                ("/", "")
            };
            self.0.push(format!(
                "<Relationship Id=\"r{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{slash}{}\"{mode}/>",
                esc(target)
            ));
        }
        format!("r{i}")
    }

    fn body(&self) -> String {
        let mut out = String::from("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
        for r in &self.0 {
            let _ = write!(out, "{r}");
        }
        out + "</Relationships>"
    }
}
