//! Ayarlar: dil, kayıt yeri, performans düzeyi, video için ekran kartı ve profiller. `usage.json`'ın yanındaki
//! `settings.json` dosyasında tutulur; hiçbir yere gönderilmez.
//!
//! Okuma hiç başarısız olmaz: dosya yoksa, bozuksa ya da başka bir sürümdense varsayılanlar
//! döner. Her okunan ve kaydedilen ayar `validated` ile düzeltilir; böylece uygulama geçersiz
//! bir değerle (sıfır iş, göreli klasör, olmayan profil) hiç çalışmaz.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use pf_core::{Format, Kind};
use serde::{Deserialize, Serialize, Serializer};

const FILE_NAME: &str = "settings.json";
const VERSION: u32 = 1;

/// Elle seçilen (`custom`) iş sayısının üst sınırı çekirdek sayısıdır; alt sınır 1.
const MIN_JOBS: u32 = 1;
/// Küçültme arama süresi sınırları (saniye).
const MIN_COMPRESS_SECONDS: u32 = 1;
const MAX_COMPRESS_SECONDS: u32 = 120;
/// Yazar adının en çok harfi.
const MAX_AUTHOR: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    /// `None` = henüz seçilmedi (ilk açılış); `"tr"` ya da `"en"`.
    pub language: Option<String>,
    /// `None` = kaynağın yanına. Yalnızca mutlak yol.
    pub output_dir: Option<String>,
    pub perf: Perf,
    /// Video kodlamada ekran kartı kullanımı. Bu alandan önce yazılmış dosyalarda yoktur
    /// (`auto`'ya döner); tanınmayan değer de yalnızca bu alanı `auto` yapar.
    pub hw_video: HwVideo,
    /// Son başarılı taramanın tek çekirdek ölçümü. Tarama yapılmadıysa bilinmez.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bench_ms: Option<u64>,
    pub advanced: bool,
    /// Kaynağın konum, cihaz, tarih ve diğer etiketlerini (fotoğraf EXIF'i, video ve ses etiketleri,
    /// kapak resmi, PDF belge bilgileri) çıktıda koru. Varsayılan kapalı; yalnızca gelişmiş modda
    /// geçerlidir ([`Settings::keeps_metadata`]). Bu alandan
    /// önce yazılmış dosyalarda yoktur (kapalı).
    pub keep_metadata: bool,
    pub hide_category_tabs: bool,
    /// Arayüzün görünüşü. Bu alandan önce yazılmış dosyalarda yoktur (varsayılana döner).
    pub look: Look,
    pub thumbnails: bool,
    /// İsteğe bağlı OpenH264 bileşeni (Cisco ikilisi) dönüşümlerde kullanılsın mı. Varsayılan
    /// kapalı; bu alandan önce yazılmış dosyalarda yoktur (kapalı). Yalnızca kullanıcı açar:
    /// bileşeni kendisi indirip kurunca ya da anahtarla. Hiçbir zaman kendiliğinden açılmaz.
    pub openh264_enabled: bool,
    /// E-kitap ayarlarına son yazılan yazar; sonraki kitapta hazır gelir. Boş metin, kişinin belgeden
    /// gelen adı sildiğini söyler: o ad yeniden önerilmez. Bu alandan önce yazılmış dosyalarda yoktur.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "text_or_none"
    )]
    pub ebook_author: Option<String>,
    pub profiles: Vec<Profile>,
    /// `Profile::id`.
    pub active_profile: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: VERSION,
            language: None,
            output_dir: None,
            perf: Perf::default(),
            hw_video: HwVideo::Auto,
            bench_ms: None,
            advanced: false,
            keep_metadata: false,
            hide_category_tabs: false,
            look: Look::Folder,
            thumbnails: false,
            openh264_enabled: false,
            ebook_author: None,
            profiles: Vec::new(),
            active_profile: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Perf {
    pub level: PerfLevel,
    /// Tarama yapıldı ya da düzey elle seçildi.
    pub configured: bool,
    /// Aynı anda çalışan iş sayısı; düzeyden türetilir, `custom`'da elle.
    pub jobs: u32,
    /// Küçültme arama süresi (saniye).
    pub compress_seconds: u32,
}

impl Default for Perf {
    fn default() -> Self {
        let level = PerfLevel::Low;
        Perf {
            level,
            configured: false,
            // Düşük düzeyin değerleri çekirdek sayısına bağlı değildir.
            jobs: level.jobs(1).unwrap_or(MIN_JOBS),
            compress_seconds: level.compress_seconds().unwrap_or(5),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PerfLevel {
    #[default]
    Low,
    Medium,
    High,
    Custom,
}

impl PerfLevel {
    /// Düzeyin iş sayısı (`cores` = mantıksal çekirdek). `custom`'da `None`: kişinin değeri.
    pub fn jobs(self, cores: u32) -> Option<u32> {
        match self {
            PerfLevel::Low => Some(1),
            PerfLevel::Medium => Some((cores / 2).clamp(1, 4)),
            PerfLevel::High => Some(cores.saturating_sub(1).clamp(1, 8)),
            PerfLevel::Custom => None,
        }
    }

    /// Düzeyin küçültme arama süresi (saniye). `custom`'da `None`.
    pub fn compress_seconds(self) -> Option<u32> {
        match self {
            PerfLevel::Low => Some(5),
            PerfLevel::Medium => Some(15),
            PerfLevel::High => Some(30),
            PerfLevel::Custom => None,
        }
    }
}

/// "Ekran kartıyla hızlandır (video)" ayarı. Motorun kararı (`pf_convert::HwVideo`):
/// `auto` ekran kartını yalnızca ağır içerikte ya da yavaş işlemcide kullanır, `on` her uygun
/// H.264 işinde, `off` hiç kullanmaz. Kart yoksa ya da sınama başarısızsa üçü de işlemciyle çalışır.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HwVideo {
    #[default]
    Auto,
    On,
    Off,
}

/// Bozuk ya da ileride eklenmiş bir değer (`"turbo"`, `null`, sayı …) bütün dosyayı
/// geçersiz kılmasın diye elle okunur: tanınmayan her değer `Auto`'dur.
impl<'de> Deserialize<'de> for HwVideo {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match serde_json::Value::deserialize(d)?.as_str() {
            Some("on") => HwVideo::On,
            Some("off") => HwVideo::Off,
            _ => HwVideo::Auto,
        })
    }
}

/// Arayüzün görünüşü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Folder,
    Dial,
    Plain,
}

/// [`HwVideo`] gibi: tanınmayan değer bütün dosyayı geçersiz kılmaz.
impl<'de> Deserialize<'de> for Look {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match serde_json::Value::deserialize(d)?.as_str() {
            Some("dial") => Look::Dial,
            Some("plain") => Look::Plain,
            _ => Look::Folder,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Tür başına hedef biçim. `pf_core::Kind` sıralanamadığı için `BTreeMap` yerine
    /// `HashMap`; dosyaya yine türlerin sabit sırasıyla yazılır.
    #[serde(
        default,
        serialize_with = "sorted_targets",
        deserialize_with = "known_targets"
    )]
    pub targets: HashMap<Kind, Format>,
    /// Resimler ve PDF'ler için en çok bayt.
    #[serde(default)]
    pub max_bytes: Option<u64>,
    /// `None` = genel kayıt yeri. Yalnızca mutlak yol.
    #[serde(default)]
    pub output_dir: Option<String>,
}

/// [`HwVideo`] gibi: daha yeni bir sürümün eklediği tür ya da biçim bütün dosyayı geçersiz kılmaz, yalnız kendisi
/// atlanır.
fn known_targets<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<HashMap<Kind, Format>, D::Error> {
    let all = HashMap::<String, serde_json::Value>::deserialize(d)?;
    let known = |(kind, format)| {
        let kind = serde_json::from_value(serde_json::Value::String(kind)).ok()?;
        Some((kind, serde_json::from_value(format).ok()?))
    };
    Ok(all.into_iter().filter_map(known).collect())
}

fn sorted_targets<S: Serializer>(t: &HashMap<Kind, Format>, s: S) -> Result<S::Ok, S::Error> {
    let order = |k: &Kind| match k {
        Kind::Image => 0,
        Kind::Video => 1,
        Kind::Audio => 2,
        Kind::Pdf => 3,
        Kind::Document => 4,
        Kind::Subtitle => 5,
    };
    let mut v: Vec<_> = t.iter().collect();
    v.sort_by_key(|(k, _)| order(k));
    s.collect_map(v)
}

impl Settings {
    /// `dir` içindeki `settings.json`'ı okur. Yoksa, bozuksa ya da sürümü farklıysa
    /// varsayılanlar döner. Sonuç `cores`'a göre doğrulanmıştır.
    /// Dönüşümlerde metadata korunacak mı: yalnızca gelişmiş mod açıkken ve kullanıcı
    /// istediyse. Gelişmiş mod kapatılınca seçim saklanır ama uygulanmaz.
    pub fn keeps_metadata(&self) -> bool {
        self.advanced && self.keep_metadata
    }

    pub fn load(dir: &Path, cores: u32) -> Self {
        fs::read(dir.join(FILE_NAME))
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .filter(|s| s.version == VERSION)
            .unwrap_or_default()
            .validated(cores)
    }

    /// `dir` içine geçici dosya + yeniden adlandırma ile yazar; yarım dosya kalmaz.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        crate::write_atomic(dir, FILE_NAME, &bytes)
    }

    /// Geçersiz değerleri düzeltir: düzeyin iş sayısı ve süresi yeniden hesaplanır (`custom`'da
    /// sınırlara çekilir), göreli ya da boş klasörler `None` olur, adı ya da kimliği boş
    /// profiller ve aynı kimliğin tekrarları atılır, olmayan profile işaret eden seçim kalkar.
    pub fn validated(mut self, cores: u32) -> Self {
        let cores = cores.max(1);
        self.version = VERSION;
        self.language = self.language.filter(|l| l == "tr" || l == "en");
        self.output_dir = absolute_dir(self.output_dir);
        self.ebook_author = self.ebook_author.map(|a| {
            let line = a.split_whitespace().collect::<Vec<_>>().join(" ");
            line.chars().take(MAX_AUTHOR).collect()
        });

        let p = &mut self.perf;
        p.jobs = p
            .level
            .jobs(cores)
            .unwrap_or_else(|| p.jobs.clamp(MIN_JOBS, cores));
        p.compress_seconds = p.level.compress_seconds().unwrap_or_else(|| {
            p.compress_seconds
                .clamp(MIN_COMPRESS_SECONDS, MAX_COMPRESS_SECONDS)
        });

        let mut seen = std::collections::HashSet::new();
        self.profiles = std::mem::take(&mut self.profiles)
            .into_iter()
            .filter_map(|mut pr| {
                pr.id = pr.id.trim().to_string();
                pr.name = pr.name.trim().to_string();
                if pr.id.is_empty() || pr.name.is_empty() || !seen.insert(pr.id.clone()) {
                    return None;
                }
                pr.max_bytes = pr.max_bytes.filter(|&b| b > 0);
                pr.output_dir = absolute_dir(pr.output_dir);
                Some(pr)
            })
            .collect();
        if let Some(id) = &self.active_profile {
            if !self.profiles.iter().any(|p| &p.id == id) {
                self.active_profile = None;
            }
        }
        self
    }
}

/// [`HwVideo`] gibi: metin olmayan değer bütün dosyayı geçersiz kılmaz.
fn text_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(t) => Some(t),
        _ => None,
    })
}

/// Yalnızca mutlak yollar kabul edilir; boş ya da göreli yol `None` olur.
fn absolute_dir(d: Option<String>) -> Option<String> {
    d.filter(|d| Path::new(d).is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, name: &str) -> Profile {
        Profile {
            id: id.into(),
            name: name.into(),
            targets: HashMap::new(),
            max_bytes: None,
            output_dir: None,
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(&d.path().join("yok"), 8);
        assert_eq!(s, Settings::default());
        assert_eq!(s.perf.level, PerfLevel::Low);
        assert!(!s.perf.configured);
        assert_eq!((s.perf.jobs, s.perf.compress_seconds), (1, 5));
        assert_eq!(s.language, None);
        assert_eq!(s.output_dir, None);
        assert!(!s.advanced);
        assert!(s.profiles.is_empty());
        assert_eq!(s.active_profile, None);
    }

    #[test]
    fn corrupt_or_other_version_gives_defaults() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(FILE_NAME), b"{bozuk").unwrap();
        assert_eq!(Settings::load(d.path(), 8), Settings::default());

        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":2,"language":"tr","advanced":true}"#,
        )
        .unwrap();
        assert_eq!(Settings::load(d.path(), 8), Settings::default());

        // Yapısı yanlış olan da bozuk sayılır.
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"profiles":[{"id":"a","name":"A","targets":["image"]}]}"#,
        )
        .unwrap();
        assert_eq!(Settings::load(d.path(), 8), Settings::default());
    }

    #[test]
    fn save_and_load_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("pf");
        let mut s = Settings {
            language: Some("tr".into()),
            output_dir: Some("/tmp/cikti".into()),
            advanced: true,
            ..Settings::default()
        };
        s.perf.level = PerfLevel::Medium;
        s.perf.configured = true;
        let mut p = profile("p1", "Web");
        p.targets.insert(Kind::Image, Format::Webp);
        p.targets.insert(Kind::Audio, Format::Mp3);
        p.max_bytes = Some(2_000_000);
        s.profiles.push(p);
        s.active_profile = Some("p1".into());
        let s = s.validated(8);
        s.save(&dir).unwrap();

        assert_eq!(Settings::load(&dir, 8), s);
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"], "geçici dosya kalmamalı");
    }

    #[test]
    fn json_shape_is_camel_case() {
        let mut s = Settings::default();
        let mut p = profile("p1", "Web");
        p.targets.insert(Kind::Pdf, Format::Png);
        p.targets.insert(Kind::Image, Format::Jpeg);
        p.max_bytes = Some(1_000_000);
        s.profiles.push(p);
        s.active_profile = Some("p1".into());
        let v = serde_json::to_value(s.validated(4)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "version": 1,
                "language": null,
                "outputDir": null,
                "perf": {"level": "low", "configured": false, "jobs": 1, "compressSeconds": 5},
                "hwVideo": "auto",
                "advanced": false,
                "keepMetadata": false,
                "hideCategoryTabs": false,
                "look": "folder",
                "thumbnails": false,
                "openh264Enabled": false,
                "profiles": [{
                    "id": "p1", "name": "Web",
                    "targets": {"image": "jpeg", "pdf": "png"},
                    "maxBytes": 1000000, "outputDir": null
                }],
                "activeProfile": "p1"
            })
        );
        // Dosyada türler sabit sırayla.
        let text = serde_json::to_string(&v["profiles"][0]["targets"]).unwrap();
        assert_eq!(text, r#"{"image":"jpeg","pdf":"png"}"#);
    }

    #[test]
    fn look_is_remembered_and_unknown_looks_fall_back() {
        let read = |look: &str| {
            let text = format!(r#"{{"version":1,"language":"tr","look":{look}}}"#);
            serde_json::from_str::<Settings>(&text).unwrap()
        };
        assert_eq!(read(r#""dial""#).look, Look::Dial);
        assert_eq!(read(r#""plain""#).look, Look::Plain);
        for odd in [r#""neon""#, "null", "7"] {
            let s = read(odd);
            assert_eq!((s.look, s.language.as_deref()), (Look::Folder, Some("tr")));
        }
        assert_eq!(serde_json::to_value(Look::Dial).unwrap(), "dial");
    }

    #[test]
    fn the_ebook_author_is_remembered() {
        let d = tempfile::tempdir().unwrap();
        // Eski dosya: alan yok, öteki ayarlar korunur ve alan boşken dosyaya yazılmaz.
        let old = br#"{"version":1,"language":"tr","advanced":true}"#;
        fs::write(d.path().join(FILE_NAME), old).unwrap();
        let mut s = Settings::load(d.path(), 8);
        assert_eq!((s.ebook_author.clone(), s.advanced), (None, true));
        assert!(!serde_json::to_string(&s).unwrap().contains("ebookAuthor"));

        for (typed, kept) in [
            ("  Ayşe \n  Öz ", "Ayşe Öz"),
            ("", ""),
            (&"ş".repeat(300), &"ş".repeat(200)),
        ] {
            s.ebook_author = Some(typed.into());
            let v = s.clone().validated(8);
            assert_eq!(serde_json::to_value(&v).unwrap()["ebookAuthor"], kept);
            v.save(d.path()).unwrap();
            assert_eq!(
                Settings::load(d.path(), 8).ebook_author.as_deref(),
                Some(kept)
            );
        }
        // Bozuk değer yalnız bu alanı düşürür.
        for odd in ["7", "null", "[\"a\"]"] {
            let text = format!(r#"{{"version":1,"language":"en","ebookAuthor":{odd}}}"#);
            fs::write(d.path().join(FILE_NAME), text).unwrap();
            let s = Settings::load(d.path(), 8);
            assert_eq!((s.ebook_author, s.language.as_deref()), (None, Some("en")));
        }
    }

    #[test]
    fn metadata_is_dropped_unless_advanced_mode_keeps_it() {
        let d = tempfile::tempdir().unwrap();
        // Eski dosya: alan yok → kapalı.
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"language":"tr","advanced":true}"#,
        )
        .unwrap();
        let s = Settings::load(d.path(), 8);
        assert!(!s.keep_metadata && !s.keeps_metadata());
        assert!(!Settings::default().keeps_metadata());

        let mut s = Settings {
            keep_metadata: true,
            ..Settings::default()
        };
        assert!(!s.keeps_metadata(), "gelişmiş mod kapalıyken uygulanmaz");
        s.advanced = true;
        assert!(s.keeps_metadata());
        s.save(d.path()).unwrap();
        assert!(Settings::load(d.path(), 8).keeps_metadata());
    }

    #[test]
    fn levels_derive_jobs_and_seconds() {
        let derive = |level, cores| {
            let mut s = Settings::default();
            s.perf.level = level;
            s.perf.jobs = 99;
            s.perf.compress_seconds = 999;
            let p = s.validated(cores).perf;
            (p.jobs, p.compress_seconds)
        };
        use PerfLevel::*;
        assert_eq!(derive(Low, 16), (1, 5));
        assert_eq!(derive(Medium, 1), (1, 15));
        assert_eq!(derive(Medium, 4), (2, 15));
        assert_eq!(derive(Medium, 16), (4, 15));
        assert_eq!(derive(High, 1), (1, 30));
        assert_eq!(derive(High, 2), (1, 30));
        assert_eq!(derive(High, 6), (5, 30));
        assert_eq!(derive(High, 32), (8, 30));
    }

    #[test]
    fn custom_keeps_user_values_within_limits() {
        let custom = |jobs, secs, cores| {
            let mut s = Settings::default();
            s.perf.level = PerfLevel::Custom;
            s.perf.jobs = jobs;
            s.perf.compress_seconds = secs;
            let p = s.validated(cores).perf;
            (p.jobs, p.compress_seconds)
        };
        assert_eq!(custom(3, 40, 8), (3, 40));
        assert_eq!(custom(0, 0, 8), (1, 1));
        assert_eq!(custom(64, 1000, 8), (8, 120));
        // Çekirdek sayısı bilinmiyorsa (0) en az bir iş.
        assert_eq!(custom(5, 10, 0), (1, 10));
    }

    #[test]
    fn invalid_values_are_cleaned() {
        let mut s = Settings {
            language: Some("de".into()),
            output_dir: Some("goreli/klasor".into()),
            active_profile: Some("yok".into()),
            ..Settings::default()
        };
        let mut a = profile(" a ", "  Web  ");
        a.output_dir = Some(String::new());
        a.max_bytes = Some(0);
        s.profiles = vec![
            a,
            profile("b", "   "),
            profile("", "Adsız kimlik"),
            profile("a", "Aynı kimlik"),
            profile("c", "Arşiv"),
        ];
        let s = s.validated(8);
        assert_eq!(s.language, None);
        assert_eq!(s.output_dir, None);
        assert_eq!(s.active_profile, None);
        let ids: Vec<_> = s.profiles.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a", "c"]);
        assert_eq!(s.profiles[0].name, "Web");
        assert_eq!(s.profiles[0].output_dir, None);
        assert_eq!(s.profiles[0].max_bytes, None);

        let mut s = s;
        s.active_profile = Some("c".into());
        s.language = Some("en".into());
        let s = s.validated(8);
        assert_eq!(s.active_profile.as_deref(), Some("c"));
        assert_eq!(s.language.as_deref(), Some("en"));
    }

    #[test]
    fn missing_fields_take_defaults() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"language":"en","perf":{"level":"high","configured":true}}"#,
        )
        .unwrap();
        let s = Settings::load(d.path(), 4);
        assert_eq!(s.language.as_deref(), Some("en"));
        assert_eq!(s.perf.level, PerfLevel::High);
        assert!(s.perf.configured);
        assert_eq!((s.perf.jobs, s.perf.compress_seconds), (3, 30));
    }

    #[test]
    fn hw_video_defaults_to_auto() {
        assert_eq!(Settings::default().hw_video, HwVideo::Auto);
        // Bu alanın eklenmesinden önce yazılmış dosya: diğer ayarlar korunur, `auto`'ya döner.
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"language":"tr","advanced":true}"#,
        )
        .unwrap();
        let s = Settings::load(d.path(), 8);
        assert_eq!(s.hw_video, HwVideo::Auto);
        assert_eq!(s.language.as_deref(), Some("tr"));
        assert!(s.advanced);
    }

    #[test]
    fn hw_video_round_trips_and_has_lowercase_names() {
        let d = tempfile::tempdir().unwrap();
        for (hw, name) in [
            (HwVideo::Auto, "auto"),
            (HwVideo::On, "on"),
            (HwVideo::Off, "off"),
        ] {
            let s = Settings {
                hw_video: hw,
                bench_ms: Some(2100),
                ..Settings::default()
            };
            assert_eq!(serde_json::to_value(&s).unwrap()["hwVideo"], name);
            s.save(d.path()).unwrap();
            assert_eq!(Settings::load(d.path(), 8).hw_video, hw);
        }
    }

    /// Daha yeni sürümün eklediği tür ya da biçim, eskiye dönenin bütün ayarlarını sildirmez.
    #[test]
    fn unknown_targets_are_left_out_without_losing_other_settings() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"language":"tr","profiles":[{"id":"a","name":"A","targets":{"image":"webp","hologram":"srt","video":"xyz","audio":5}}]}"#,
        )
        .unwrap();
        let s = Settings::load(d.path(), 8);
        assert_eq!(s.language.as_deref(), Some("tr"));
        assert_eq!(s.profiles[0].name, "A");
        assert_eq!(
            s.profiles[0].targets,
            HashMap::from([(Kind::Image, Format::Webp)])
        );
    }

    #[test]
    fn unknown_hw_video_falls_back_to_auto_without_losing_other_settings() {
        let d = tempfile::tempdir().unwrap();
        for bad in [
            r#""turbo""#,
            r#""ON""#,
            "null",
            "1",
            "true",
            r#"{"a":1}"#,
            r#"["on"]"#,
        ] {
            let text = format!(r#"{{"version":1,"language":"en","hwVideo":{bad}}}"#);
            fs::write(d.path().join(FILE_NAME), text).unwrap();
            let s = Settings::load(d.path(), 8);
            assert_eq!(s.hw_video, HwVideo::Auto, "{bad}");
            assert_eq!(s.language.as_deref(), Some("en"), "{bad}");
        }
    }

    #[test]
    fn openh264_is_off_by_default_and_in_older_files() {
        assert!(!Settings::default().openh264_enabled);
        // Bu alandan önce yazılmış dosya: kapalı, diğer ayarlar korunur.
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"language":"tr","advanced":true}"#,
        )
        .unwrap();
        let s = Settings::load(d.path(), 8);
        assert!(!s.openh264_enabled);
        assert_eq!(s.language.as_deref(), Some("tr"));
        // Bozuk değer yalnızca bu alanı değil bütün dosyayı geçersiz kılar (serde bool);
        // en azından açılmış sayılmaz.
        fs::write(
            d.path().join(FILE_NAME),
            br#"{"version":1,"openh264Enabled":"evet"}"#,
        )
        .unwrap();
        assert!(!Settings::load(d.path(), 8).openh264_enabled);
    }

    #[test]
    fn openh264_flag_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings {
            openh264_enabled: true,
            ..Settings::default()
        };
        assert_eq!(serde_json::to_value(&s).unwrap()["openh264Enabled"], true);
        s.save(d.path()).unwrap();
        assert!(Settings::load(d.path(), 8).openh264_enabled);
        // `validated` bayrağa dokunmaz: kendiliğinden ne açılır ne kapanır.
        assert!(s.clone().validated(8).openh264_enabled);
        assert!(!Settings::default().validated(8).openh264_enabled);
    }

    #[test]
    fn cores_change_is_applied_on_load() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.perf.level = PerfLevel::High;
        s.validated(16).save(d.path()).unwrap();
        assert_eq!(Settings::load(d.path(), 16).perf.jobs, 8);
        assert_eq!(Settings::load(d.path(), 4).perf.jobs, 3);
    }
}
