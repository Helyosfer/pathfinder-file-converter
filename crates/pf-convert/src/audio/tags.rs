//! Temel etiketler (ad, sanatçı, albüm, kapak …): kaynaktan okunur; yalnızca kullanıcı metadata
//! korumayı açtıysa (`Options::keep_metadata`, gelişmiş mod) çıktıya yazılır. Varsayılanda yalnızca
//! oynatma için gereken teknik alan (kanal düzeni, [`Tags::technical_only`]) kalır.
//!
//! Yalnızca her biçimde karşılığı olan alanlar taşınır; geri kalanı (ReplayGain, MusicBrainz
//! kimlikleri, şarkı sözleri …) bilerek bırakılır: başka bir kodlayıcıyla üretilen seste
//! ReplayGain değerleri zaten yanlış olur.

use std::sync::Arc;

use symphonia::core::formats::FormatReader;
use symphonia::core::meta::{MetadataContainer, RawValue, StandardTag, StandardVisualKey};

/// Kapak resmi bundan büyükse taşınmaz (FLAC üst veri bloğu sınırı 16 MiB).
const MAX_COVER: usize = 8 << 20;

#[derive(Debug, Default, Clone)]
pub(crate) struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub comment: Option<String>,
    /// Kaynakta yazıldığı gibi ("2021", "2021-03-04").
    pub date: Option<String>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub cover: Option<Cover>,
    /// Kaynakta kapak (ya da başka bir resim) var; taşınabilir olmasa da.
    pub pictures: bool,
    /// FLAC/Vorbis'te `WAVEFORMATEXTENSIBLE_CHANNEL_MASK`: varsayılan dışı kanal düzeni.
    /// symphonia bu etiketi uygulamaz; `decode` uygular.
    pub channel_mask: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct Cover {
    pub mime: String,
    pub data: Arc<[u8]>,
}

pub(crate) fn read(format: &mut dyn FormatReader, track_id: u32) -> Tags {
    let mut tags = Tags::default();
    let mut meta = format.metadata();
    loop {
        if let Some(rev) = meta.current() {
            tags.merge(&rev.media);
            for t in &rev.per_track {
                if t.track_id == u64::from(track_id) {
                    tags.merge(&t.metadata);
                }
            }
        }
        if meta.pop().is_none() {
            break;
        }
    }
    tags
}

impl Tags {
    /// Kişisel ya da tanımlayıcı her alan (ad, sanatçı, albüm, yorum, tarih, parça/disk, kapak) atılır;
    /// yalnızca sesin doğru çalınması için gereken kanal düzeni kalır.
    pub(crate) fn technical_only(&self) -> Tags {
        Tags {
            channel_mask: self.channel_mask,
            ..Tags::default()
        }
    }

    /// Şarkıyı tanıtan bir alan (ad, sanatçı, albüm …) var mı.
    pub(crate) fn song_details(&self) -> bool {
        let text = [
            &self.title,
            &self.artist,
            &self.album,
            &self.album_artist,
            &self.genre,
            &self.composer,
        ];
        text.iter().any(|t| t.is_some()) || self.track.is_some() || self.disc.is_some()
    }

    /// Boş alanları doldurur; önce gelen kazanır (MP3'te ID3v2, sondaki kısaltılmış ID3v1'den
    /// önce okunur).
    fn merge(&mut self, c: &MetadataContainer) {
        fn set(slot: &mut Option<String>, v: &Arc<String>) {
            let v = v.trim_matches(char::from(0)).trim();
            if slot.is_none() && !v.is_empty() {
                *slot = Some(v.to_owned());
            }
        }
        fn num(slot: &mut Option<u32>, v: u64) {
            if slot.is_none() && v > 0 {
                *slot = u32::try_from(v).ok();
            }
        }
        for tag in &c.tags {
            if self.channel_mask.is_none()
                && tag
                    .raw
                    .key
                    .eq_ignore_ascii_case("WAVEFORMATEXTENSIBLE_CHANNEL_MASK")
            {
                if let RawValue::String(v) = &tag.raw.value {
                    let v = v.trim();
                    let hex = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X"));
                    self.channel_mask = match hex {
                        Some(h) => u64::from_str_radix(h, 16).ok(),
                        None => v.parse().ok(),
                    };
                }
            }
            let Some(std) = &tag.std else { continue };
            match std {
                StandardTag::TrackTitle(v) => set(&mut self.title, v),
                StandardTag::Artist(v) => set(&mut self.artist, v),
                StandardTag::Album(v) => set(&mut self.album, v),
                StandardTag::AlbumArtist(v) => set(&mut self.album_artist, v),
                StandardTag::Genre(v) => set(&mut self.genre, v),
                StandardTag::Composer(v) => set(&mut self.composer, v),
                StandardTag::Comment(v) => set(&mut self.comment, v),
                StandardTag::RecordingDate(v) | StandardTag::ReleaseDate(v) => {
                    set(&mut self.date, v)
                }
                StandardTag::TrackNumber(v) => num(&mut self.track, *v),
                StandardTag::TrackTotal(v) => num(&mut self.track_total, *v),
                StandardTag::DiscNumber(v) => num(&mut self.disc, *v),
                StandardTag::DiscTotal(v) => num(&mut self.disc_total, *v),
                _ => {}
            }
        }
        self.pictures |= !c.visuals.is_empty();
        if self.cover.is_none() {
            let usable = |v: &&symphonia::core::meta::Visual| {
                !v.data.is_empty()
                    && v.data.len() <= MAX_COVER
                    && v.media_type
                        .as_deref()
                        .is_some_and(|m| m == "image/jpeg" || m == "image/png")
            };
            let front = c
                .visuals
                .iter()
                .filter(usable)
                .find(|v| v.usage == Some(StandardVisualKey::FrontCover))
                .or_else(|| c.visuals.iter().find(usable));
            if let Some(v) = front {
                self.cover = Some(Cover {
                    mime: v.media_type.clone().unwrap_or_default(),
                    data: Arc::from(&*v.data),
                });
            }
        }
    }

    /// Vorbis yorumları (FLAC ve OGG). Kapak ayrı yazılır.
    pub fn vorbis_comments(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        let mut text = |k: &'static str, v: &Option<String>| {
            if let Some(v) = v {
                out.push((k, v.clone()));
            }
        };
        text("TITLE", &self.title);
        text("ARTIST", &self.artist);
        text("ALBUM", &self.album);
        text("ALBUMARTIST", &self.album_artist);
        text("GENRE", &self.genre);
        text("COMPOSER", &self.composer);
        text("COMMENT", &self.comment);
        text("DATE", &self.date);
        let mut num = |k: &'static str, v: Option<u32>| {
            if let Some(v) = v {
                out.push((k, v.to_string()));
            }
        };
        num("TRACKNUMBER", self.track);
        num("TRACKTOTAL", self.track_total);
        num("DISCNUMBER", self.disc);
        num("DISCTOTAL", self.disc_total);
        out
    }

    /// Kaynakta hiç etiket yok mu?
    pub fn is_empty(&self) -> bool {
        self.vorbis_comments().is_empty() && self.cover.is_none()
    }
}

/// FLAC PICTURE bloğunun gövdesi (OGG'de METADATA_BLOCK_PICTURE yorumu olarak da kullanılır).
pub(crate) fn flac_picture(cover: &Cover) -> Vec<u8> {
    let mut b = Vec::with_capacity(cover.data.len() + 64);
    let be = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_be_bytes());
    be(&mut b, 3); // ön kapak
    be(&mut b, cover.mime.len() as u32);
    b.extend_from_slice(cover.mime.as_bytes());
    be(&mut b, 0); // açıklama
    for _ in 0..4 {
        be(&mut b, 0); // genişlik, yükseklik, renk derinliği, palet: bilinmiyor
    }
    be(&mut b, cover.data.len() as u32);
    b.extend_from_slice(&cover.data);
    b
}

pub(crate) fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// ID3v2.3 etiketi (MP3). v2.3, Windows Gezgini dahil en geniş desteği olan sürüm.
pub(crate) fn id3(tags: &Tags) -> Option<Vec<u8>> {
    use id3::TagLike;
    if tags.is_empty() {
        return None;
    }
    let mut t = id3::Tag::new();
    if let Some(v) = &tags.title {
        t.set_title(v);
    }
    if let Some(v) = &tags.artist {
        t.set_artist(v);
    }
    if let Some(v) = &tags.album {
        t.set_album(v);
    }
    if let Some(v) = &tags.album_artist {
        t.set_album_artist(v);
    }
    if let Some(v) = &tags.genre {
        t.set_genre(v);
    }
    if let Some(v) = &tags.composer {
        t.set_text("TCOM", v);
    }
    if let Some(v) = &tags.comment {
        t.add_frame(id3::frame::Comment {
            lang: "eng".into(),
            description: String::new(),
            text: v.clone(),
        });
    }
    if let Some(ts) = tags
        .date
        .as_deref()
        .and_then(|d| d.parse::<id3::Timestamp>().ok())
    {
        t.set_date_recorded(ts);
    }
    if let Some(v) = tags.track {
        t.set_track(v);
    }
    if let Some(v) = tags.track_total {
        t.set_total_tracks(v);
    }
    if let Some(v) = tags.disc {
        t.set_disc(v);
    }
    if let Some(v) = tags.disc_total {
        t.set_total_discs(v);
    }
    if let Some(c) = &tags.cover {
        t.add_frame(id3::frame::Picture {
            mime_type: c.mime.clone(),
            picture_type: id3::frame::PictureType::CoverFront,
            description: String::new(),
            data: c.data.to_vec(),
        });
    }
    let mut out = Vec::new();
    t.write_to(&mut out, id3::Version::Id3v23).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
