//! Kaynağın akışlarını öğrenme: `ffmpeg -i <kaynak>` standart hataya yazdığı dökümden.
//!
//! Neden bu yol: `ffprobe` ayrı bir ikili olurdu (pakete ~yüzlerce KB daha ve ikinci bir
//! yan program); `-i` dökümü ffmpeg'in her sürümünde aynı biçimde basılır, dile göre
//! değişmez ve kaynağın yalnızca başını okur (milisaniyeler). Döküm yalnızca karar vermek
//! için kullanılır (akış kopyası mı kodlama mı, süre, HDR); asıl işi yapan ffmpeg dosyayı
//! yeniden doğrular. Anlaşılamayan satır yok sayılır.
//!
//! Örnek satırlar (ffmpeg 7–9):
//! ```text
//!   Duration: 00:00:02.00, start: 0.000000, bitrate: 107 kb/s
//!   Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 160x120 [SAR 1:1 DAR 4:3], 55 kb/s, 25 fps, 25 tbr, 12800 tbn (default)
//!   Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 39 kb/s (default)
//! ```

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stream {
    /// Kaynaktaki akış sırası (`-map 0:<index>`).
    pub index: usize,
    pub kind: Kind,
    /// ffmpeg'in kodlayıcı adı (`h264`, `aac`, `pcm_s16le` …); bilinmiyorsa `none`.
    pub codec: String,
    /// Kapak resmi (MP3/M4A kapağı, MKV eki): video sayılmaz.
    pub attached_pic: bool,
    pub default: bool,
    /// Akışın dili (`(tur)` gibi üç harfli ISO 639-2 kodu); yoksa ya da `und` ise `None`.
    /// Oynatıcının ses/altyazı seçimi için gereken teknik alan: metadata atılırken de korunur.
    pub language: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub channels: Option<u32>,
    /// Örnek biçimi (`s16`, `s32`, `fltp` …).
    pub sample_fmt: Option<String>,
    /// Renk bilgisi (yalnızca video): aralık, matris, ana renkler, aktarım.
    pub color: Color,
    /// Dolby Vision: akışın yapılandırma kaydı ya da çift katmanlı Dolby Vision grubundaki
    /// video (kaydı olmayabilir).
    pub dovi: Option<Dovi>,
}

/// Piksel biçiminin yanındaki renk bilgisi: `yuv420p10le(tv, bt2020nc/bt2020/smpte2084)`.
/// Adlar ffmpeg'in adlarıdır (`av_color_*_name`); belirtilmemişse `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Color {
    /// `tv` (sınırlı) ya da `pc` (tam).
    pub range: Option<String>,
    pub matrix: Option<String>,
    pub primaries: Option<String>,
    pub transfer: Option<String>,
}

/// Dolby Vision yapılandırma kaydı (`DOVI configuration record: …, profile: 8, …,
/// compatibility id: 4`). Grup içinde kaydı basılmamış katmanda alanlar `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Dovi {
    pub profile: Option<u8>,
    /// Taban katmanın uyumluluğu: 0 yok (IPT-PQ-c2), 1 HDR10, 2 SDR, 4 HLG, 6 HDR10 (UHD BD).
    pub compat: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Probe {
    /// Saniye; bilinmiyorsa `None`.
    pub duration: Option<f64>,
    pub streams: Vec<Stream>,
    /// Bölüm sayısı ve başlığı olmayanların sayısı.
    pub chapters: usize,
    pub untitled_chapters: usize,
}

impl Probe {
    /// Asıl video akışı: kapak resmi olmayan, varsa "default" işaretli ilk video.
    pub fn video(&self) -> Option<&Stream> {
        pick(
            self.streams
                .iter()
                .filter(|s| s.kind == Kind::Video && !s.attached_pic),
        )
    }

    /// Asıl ses akışı: varsa "default" işaretli ilk ses.
    pub fn audio(&self) -> Option<&Stream> {
        pick(self.streams.iter().filter(|s| s.kind == Kind::Audio))
    }

    pub fn audios(&self) -> impl Iterator<Item = &Stream> {
        self.streams.iter().filter(|s| s.kind == Kind::Audio)
    }

    pub fn subtitles(&self) -> impl Iterator<Item = &Stream> {
        self.streams.iter().filter(|s| s.kind == Kind::Subtitle)
    }

    /// Kapak resmi var mı.
    pub fn cover(&self) -> bool {
        self.streams.iter().any(|s| s.attached_pic)
    }
}

fn pick<'a>(mut it: impl Iterator<Item = &'a Stream> + Clone) -> Option<&'a Stream> {
    it.clone().find(|s| s.default).or_else(|| it.next())
}

/// `ffmpeg -i` dökümünü okur. Yalnızca ilk girişin (`Input #0`) satırlarına bakılır.
/// Hiç akış bulunamazsa `None`.
pub(crate) fn parse(stderr: &str) -> Option<Probe> {
    let mut probe = Probe::default();
    let mut in_input = false;
    // Son akış satırı: akışın dizideki yeri ve girintisi. Daha derin satırlar ona aittir.
    let mut current: Option<(usize, usize)> = None;
    // ffmpeg 9 "Stream group" bölümünün içinde miyiz; içindeki akışlar Dolby Vision
    // katmanları mı. Grup içindeki akış satırları dört boşlukla girintilidir.
    let mut group: Option<bool> = None;
    // "Chapters:" bölümünün içinde miyiz; son bölümün başlığı görüldü mü.
    let mut in_chapters = false;
    let mut titled = true;
    for line in stderr.lines() {
        if let Some(rest) = line.strip_prefix("Input #") {
            if in_input || !rest.starts_with("0,") {
                break;
            }
            in_input = true;
            continue;
        }
        if !in_input {
            continue;
        }
        // Girişin bölümleri en az iki boşlukla girintilidir; girintisiz satır (çıkış ya da
        // hata iletisi) dökümün sonudur.
        if !line.starts_with("  ") {
            break;
        }
        // Ölçülü girinti: akış ve süre satırları tam iki boşlukla başlar; ffmpeg 9'da bir
        // akış grubunun (ör. zaman kodu izinin başvurduğu video ve ses) akışları dört
        // boşlukla. Meta veri satırları daha derindedir ya da grup dışındadır; bir meta veri
        // anahtarı "Stream #…" gibi görünse de akış sayılmaz.
        let depth = line.len() - line.trim_start_matches(' ').len();
        let body = line.trim_start_matches(' ');
        if depth == 2 {
            current = None;
            group = None;
            in_chapters = body == "Chapters:";
            if let Some(d) = body.strip_prefix("Duration: ") {
                probe.duration = parse_duration(d);
            } else if let Some(g) = body.strip_prefix("Stream group #0:") {
                group = Some(g.contains(": Dolby Vision:"));
            } else if let Some(s) = body.strip_prefix("Stream #0:") {
                current = add_stream(&mut probe, s, false).map(|i| (i, depth));
            }
        } else if in_chapters {
            if depth == 4 && body.starts_with("Chapter #") {
                probe.chapters += 1;
                probe.untitled_chapters += 1;
                titled = false;
            } else if !titled
                && body
                    .strip_prefix("title")
                    .and_then(|r| r.trim_start().strip_prefix(':'))
                    .is_some_and(|t| !t.trim().is_empty())
            {
                probe.untitled_chapters -= 1;
                titled = true;
            }
        } else if let (4, Some(dolby), Some(s)) = (depth, group, body.strip_prefix("Stream #0:")) {
            current = add_stream(&mut probe, s, dolby).map(|i| (i, depth));
        } else if let Some((i, d)) = current {
            if depth <= d {
                current = None;
            } else if let Some(r) = body.strip_prefix("DOVI configuration record:") {
                // Akışın yan verisi: Dolby Vision kaydı.
                probe.streams[i].dovi = Some(parse_dovi(r));
            }
        }
    }
    // Gruplar önce basılır: akışlar kaynaktaki sıraya dizilir ("ilk video" doğru seçilsin).
    probe.streams.sort_by_key(|s| s.index);
    (!probe.streams.is_empty()).then_some(probe)
}

/// Akış satırını ekler (aynı akış ikinci kez basılmışsa eklemez); dizideki yerini döner.
fn add_stream(probe: &mut Probe, line: &str, dolby: bool) -> Option<usize> {
    let mut st = parse_stream(line)?;
    if probe.streams.iter().any(|x| x.index == st.index) {
        return None;
    }
    if dolby && st.kind == Kind::Video {
        st.dovi = Some(Dovi::default());
    }
    probe.streams.push(st);
    Some(probe.streams.len() - 1)
}

fn parse_duration(s: &str) -> Option<f64> {
    let t = s.split(',').next()?.trim();
    let mut parts = t.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    let d = h * 3600.0 + m * 60.0 + sec;
    (d.is_finite() && d > 0.0).then_some(d)
}

/// `1[0x2](und): Audio: aac (LC), 44100 Hz, stereo, fltp (default)` gibi bir satır (baştaki
/// `Stream #0:` atılmış).
fn parse_stream(s: &str) -> Option<Stream> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let index: usize = s[..digits].parse().ok()?;
    let mut rest = &s[digits..];
    let mut language = None;
    // `[0x1]` kimliği ve `(und)` dili.
    loop {
        rest = if let Some(r) = rest.strip_prefix('[') {
            &r[r.find(']')? + 1..]
        } else if let Some(r) = rest.strip_prefix('(') {
            let end = r.find(')')?;
            let lang = &r[..end];
            if lang.len() == 3 && lang.bytes().all(|b| b.is_ascii_lowercase()) && lang != "und" {
                language = Some(lang.to_string());
            }
            &r[end + 1..]
        } else {
            break;
        };
    }
    let rest = rest.strip_prefix(": ")?;
    let (kind, desc) = if let Some(d) = rest.strip_prefix("Video: ") {
        (Kind::Video, d)
    } else if let Some(d) = rest.strip_prefix("Audio: ") {
        (Kind::Audio, d)
    } else if let Some(d) = rest.strip_prefix("Subtitle: ") {
        (Kind::Subtitle, d)
    } else {
        (Kind::Other, rest)
    };
    let fields = split_top(desc);
    let codec = fields
        .first()
        .and_then(|f| f.split([' ', ',']).next())
        .filter(|c| !c.is_empty())
        .unwrap_or("none")
        .to_string();
    let mut st = Stream {
        index,
        kind,
        codec,
        attached_pic: desc.contains("(attached pic)"),
        default: desc.contains("(default)"),
        language,
        width: None,
        height: None,
        fps: None,
        channels: None,
        sample_fmt: None,
        color: Color::default(),
        dovi: None,
    };
    match kind {
        Kind::Video => {
            // İkinci alan piksel biçimi ve renk bilgisi: `yuv420p10le(tv, bt2020nc/bt2020/smpte2084)`.
            if let Some(pix) = fields.get(1) {
                st.color = parse_color(pix);
            }
            for f in fields.iter().skip(1) {
                let first = f.split(' ').next().unwrap_or("");
                if st.width.is_none() {
                    if let Some((w, h)) = first.split_once('x') {
                        if let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
                            if w > 0 && h > 0 {
                                st.width = Some(w);
                                st.height = Some(h);
                                continue;
                            }
                        }
                    }
                }
                if let Some(v) = f.strip_suffix(" fps") {
                    st.fps = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0);
                }
            }
        }
        Kind::Audio => {
            // `44100 Hz, stereo, fltp, 39 kb/s`: kanal düzeni ve örnek biçimi sırayla gelir.
            let mut it = fields.iter().skip(1);
            for f in it.by_ref() {
                if f.ends_with(" Hz") {
                    break;
                }
            }
            if let Some(layout) = it.next() {
                st.channels = channels(layout);
            }
            if let Some(fmt) = it.next() {
                let fmt = fmt.split(' ').next().unwrap_or("");
                if !fmt.is_empty() {
                    st.sample_fmt = Some(fmt.to_string());
                }
            }
        }
        Kind::Subtitle | Kind::Other => {}
    }
    Some(st)
}

/// Piksel biçimi alanının parantez içi: `(aralık, matris/ana renkler/aktarım, alan sırası)`.
/// Üçü aynıysa ffmpeg adı bir kez basar (`bt709`); belirtilmeyen `unknown` yazılır; aralık
/// ve renk belirtilmemişse basılmaz.
fn parse_color(pix: &str) -> Color {
    let mut c = Color::default();
    let Some(inner) = pix
        .split_once('(')
        .and_then(|(_, r)| r.rsplit_once(')'))
        .map(|(i, _)| i)
    else {
        return c;
    };
    let known = |s: &str| (s != "unknown" && !s.is_empty()).then(|| s.to_string());
    for (n, part) in inner.split(", ").enumerate() {
        let part = part.trim();
        if n == 0 && matches!(part, "tv" | "pc") {
            c.range = Some(part.to_string());
        } else if part.contains(' ') || part == "progressive" {
            // Alan sırası (`progressive`, `top first` …).
        } else if let Some((m, rest)) = part.split_once('/') {
            let (p, t) = rest.split_once('/').unwrap_or((rest, ""));
            c.matrix = known(m);
            c.primaries = known(p);
            c.transfer = known(t);
        } else if c.matrix.is_none() {
            c.matrix = known(part);
            c.primaries = known(part);
            c.transfer = known(part);
        }
    }
    c
}

/// `version: 1.0, profile: 8, level: 4, rpu flag: 1, el flag: 0, bl flag: 1,
/// compatibility id: 4, compression: 0`
fn parse_dovi(s: &str) -> Dovi {
    let mut d = Dovi::default();
    for f in s.split(',') {
        if let Some((k, v)) = f.split_once(':') {
            let v = v.trim().parse::<u8>().ok();
            match k.trim() {
                "profile" => d.profile = v,
                "compatibility id" => d.compat = v,
                _ => {}
            }
        }
    }
    d
}

/// Kanal düzeni adından kanal sayısı (ffmpeg'in `av_channel_layout_describe` adları).
fn channels(layout: &str) -> Option<u32> {
    let name = layout.split('(').next().unwrap_or(layout).trim();
    if let Some(n) = name.strip_suffix(" channels") {
        return n.parse().ok();
    }
    Some(match name {
        "mono" => 1,
        "stereo" | "downmix" => 2,
        "2.1" | "3.0" => 3,
        "3.1" | "4.0" | "quad" => 4,
        "4.1" | "5.0" => 5,
        "5.1" | "6.0" | "hexagonal" => 6,
        "6.1" | "7.0" => 7,
        "7.1" | "octagonal" | "cube" => 8,
        _ => return None,
    })
}

/// Virgülle ayrılmış alanlar; parantez ve köşeli parantez içindeki virgüller bölmez.
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let b = s.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' if depth <= 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MP4: &str = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'file:/tmp/a.mp4':
  Metadata:
    major_brand     : isom
    Stream #0:9[0x1]: Video: hevc, yuv420p10le(tv, bt2020nc/bt2020/smpte2084), 9x9
  Duration: 00:01:02.50, start: 0.000000, bitrate: 107 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 160x120 [SAR 1:1 DAR 4:3], 55 kb/s, 29.97 fps, 25 tbr, 12800 tbn (default)
      Metadata:
        handler_name    : VideoHandler
      Side data:
        Display Matrix: rotation of 90.00 degrees
  Stream #0:1[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, 5.1(side), fltp, 39 kb/s (default)
  Stream #0:2[0x3](und): Video: mjpeg (Baseline), yuvj420p(pc, bt470bg/unknown/unknown), 300x300, 90k tbr, 90k tbn (attached pic)
  Stream #0:3[0x4](und): Data: none (tmcd / 0x64636D74)
At least one output file must be specified
";

    #[test]
    fn parses_streams_and_duration() {
        let p = parse(MP4).unwrap();
        assert_eq!(p.duration, Some(62.5));
        assert_eq!(p.streams.len(), 4);
        let v = p.video().unwrap();
        assert_eq!(v.index, 0);
        assert_eq!(v.codec, "h264");
        assert_eq!((v.width, v.height), (Some(160), Some(120)));
        assert_eq!(v.fps, Some(29.97));
        assert_eq!(v.color, Color::default());
        assert_eq!(v.dovi, None);
        assert!(v.default);
        // `(und)` dil sayılmaz; `(eng)` korunacak dil.
        assert_eq!(v.language, None);
        let a = p.audio().unwrap();
        assert_eq!(a.index, 1);
        assert_eq!(a.language.as_deref(), Some("eng"));
        assert_eq!(a.codec, "aac");
        assert_eq!(a.channels, Some(6));
        assert_eq!(a.sample_fmt.as_deref(), Some("fltp"));
        assert!(p.streams[2].attached_pic);
        assert_eq!(p.streams[3].kind, Kind::Other);
    }

    #[test]
    fn metadata_lines_are_not_streams() {
        // Girintisi derin olan "Stream #0:9" bir meta veri satırıdır.
        let p = parse(MP4).unwrap();
        assert!(p.streams.iter().all(|s| s.index != 9));
    }

    fn color(range: &str, m: &str, p: &str, t: &str) -> Color {
        let o = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Color {
            range: o(range),
            matrix: o(m),
            primaries: o(p),
            transfer: o(t),
        }
    }

    #[test]
    fn hdr_transfer_and_dolby_vision() {
        let pq = "Input #0, matroska,webm, from 'a':\n  Duration: N/A\n  Stream #0:0: Video: hevc (Main 10), yuv420p10le(tv, bt2020nc/bt2020/smpte2084), 3840x2160, 25 fps\n";
        let p = parse(pq).unwrap();
        assert_eq!(p.duration, None);
        let v = p.video().unwrap();
        assert_eq!(v.color, color("tv", "bt2020nc", "bt2020", "smpte2084"));
        assert_eq!((v.width, v.fps), (Some(3840), Some(25.0)));
        let hlg = "Input #0, mov, from 'a':\n  Stream #0:0: Video: hevc, yuv420p10le(tv, bt2020nc/bt2020/arib-std-b67, progressive), 1920x1080\n";
        let v = parse(hlg).unwrap().video().unwrap().clone();
        assert_eq!(v.color, color("tv", "bt2020nc", "bt2020", "arib-std-b67"));
        assert_eq!(v.width, Some(1920));
        let dv = "Input #0, mov, from 'a':\n  Stream #0:0: Video: hevc, yuv420p10le(tv), 1920x1080\n    Side data:\n      DOVI configuration record: version: 1.0, profile: 5, level: 6, rpu flag: 1, el flag: 0, bl flag: 1, compatibility id: 0, compression: 0\n";
        let v = parse(dv).unwrap().video().unwrap().clone();
        assert_eq!(v.color, color("tv", "", "", ""));
        assert_eq!(
            v.dovi,
            Some(Dovi {
                profile: Some(5),
                compat: Some(0)
            })
        );
        let sdr =
            "Input #0, mov, from 'a':\n  Stream #0:0: Video: h264, yuv420p(tv, bt709), 1920x1080\n";
        let v = parse(sdr).unwrap().video().unwrap().clone();
        assert_eq!(v.color, color("tv", "bt709", "bt709", "bt709"));
        assert_eq!(v.dovi, None);
    }

    #[test]
    fn color_field_variants() {
        assert_eq!(parse_color("yuv420p"), Color::default());
        assert_eq!(parse_color("yuv420p(progressive)"), Color::default());
        assert_eq!(
            parse_color("yuvj420p(pc, bt470bg/unknown/unknown)"),
            color("pc", "bt470bg", "", "")
        );
        assert_eq!(
            parse_color("yuv420p10le(bt2020nc/bt2020/smpte2084, top first)"),
            color("", "bt2020nc", "bt2020", "smpte2084")
        );
        assert_eq!(
            parse_color("none(bt2020nc/bt2020/smpte2084, progressive)"),
            color("", "bt2020nc", "bt2020", "smpte2084")
        );
        assert_eq!(parse_color("yuv420p(tv"), Color::default());
        // Eski sürümler sıkıştırma alanını basmaz; bozuk değer yok sayılır.
        assert_eq!(
            parse_dovi(" version: 1.0, profile: 8, level: 4, rpu flag: 1, el flag: 0, bl flag: 1, compatibility id: 4"),
            Dovi {
                profile: Some(8),
                compat: Some(4)
            }
        );
        assert_eq!(parse_dovi("profile: x"), Dovi::default());
    }

    #[test]
    fn audio_only_and_garbage() {
        let a = "Input #0, matroska,webm, from 'a':\n  Duration: 00:00:02.01, start: 0.000000\n  Stream #0:0: Audio: opus, 48000 Hz, stereo, fltp\n";
        let p = parse(a).unwrap();
        assert!(p.video().is_none());
        assert_eq!(p.audio().unwrap().channels, Some(2));
        assert_eq!(
            parse("file: Invalid data found when processing input\n"),
            None
        );
        assert_eq!(parse(""), None);
        // İkinci girişin akışları sayılmaz.
        let two =
            format!("{a}Input #1, mov, from 'b':\n  Stream #0:5: Video: h264, yuv420p, 2x2\n");
        assert_eq!(parse(&two).unwrap().streams.len(), 1);
    }

    #[test]
    fn layouts() {
        assert_eq!(channels("mono"), Some(1));
        assert_eq!(channels("7.1(wide)"), Some(8));
        assert_eq!(channels("3 channels"), Some(3));
        assert_eq!(channels("garip"), None);
    }

    /// ffmpeg 9: zaman kodu izi (`tmcd`) olan MOV/MP4'te (GoPro, iPhone ProRes, çoğu kamera)
    /// izin başvurduğu akışlar "Stream group" altında iki boşluk daha içeride basılır.
    const GOPRO: &str = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'file:/a/sample.mp4':
  Metadata:
    major_brand     : mp41
    firmware        : demo-1
  Duration: 00:00:23.59, start: 0.000000, bitrate: 3010 kb/s
  Stream group #0:0[0x3]: Track Reference:
    Stream #0:0[0x1](eng): Video: h264 (Main) (avc1 / 0x31637661), yuvj420p(tv, bt709, progressive), 848x480 [SAR 1:1 DAR 53:30], 2754 kb/s, 29.97 fps, 29.97 tbr, 90k tbn (default)
      Metadata:
        handler_name    : GoPro AVC
        timecode        : 00:00:00:00
    Stream #0:1[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 188 kb/s (default)
      Metadata:
        handler_name    : GoPro AAC
    Stream #0:2[0x3](eng): Data: none (tmcd / 0x64636D74), 0 kb/s (default)
      Metadata:
        handler_name    : GoPro TCD
  Stream #0:3[0x4](eng): Data: bin_data (gpmd / 0x646D7067), 37 kb/s (default)
    Metadata:
      handler_name    : GoPro MET
  Stream #0:4[0x5](eng): Data: none (fdsc / 0x63736466), 10 kb/s (default)
At least one output file must be specified
";

    #[test]
    fn streams_inside_a_stream_group() {
        let p = parse(GOPRO).unwrap();
        let idx: Vec<usize> = p.streams.iter().map(|s| s.index).collect();
        assert_eq!(idx, [0, 1, 2, 3, 4]);
        let v = p.video().unwrap();
        assert_eq!((v.index, v.codec.as_str()), (0, "h264"));
        assert_eq!((v.width, v.height), (Some(848), Some(480)));
        let a = p.audio().unwrap();
        assert_eq!((a.index, a.channels), (1, Some(2)));
        assert_eq!(p.streams[2].kind, Kind::Other);
        assert_eq!(p.duration, Some(23.59));

        // Grup içindeki akışın yan verisi o akışa aittir (Dolby Vision).
        let dv = "Input #0, mov, from 'a':\n  Stream group #0:0[0x2]: Track Reference:\n    Stream #0:0[0x1]: Video: hevc (Main 10), yuv420p10le(tv), 1920x1080\n      Side data:\n        DOVI configuration record: version: 1.0, profile: 8, level: 5\n    Stream #0:1[0x2]: Data: none (tmcd / 0x64636D74)\n  Stream #0:2[0x3]: Audio: aac, 48000 Hz, stereo, fltp\n";
        let p = parse(dv).unwrap();
        assert_eq!(
            p.video().unwrap().dovi,
            Some(Dovi {
                profile: Some(8),
                compat: None
            })
        );
        assert_eq!(p.audio().unwrap().dovi, None);
        // Çift katmanlı Dolby Vision grubu: içindeki video HDR sayılır.
        let dl = "Input #0, matroska,webm, from 'a':\n  Stream group #0:0: Dolby Vision: hevc (Main 10), yuv420p10le(tv), 1920x1080\n    Stream #0:0: Video: hevc (Main 10), yuv420p10le(tv), 1920x1080 (default)\n    Stream #0:1: Video: hevc (Rext), yuv420p10le(tv), 960x540\n  Stream #0:2: Audio: eac3, 48000 Hz, 5.1(side), fltp\n";
        let p = parse(dl).unwrap();
        assert_eq!(p.streams.len(), 3);
        assert_eq!(p.video().unwrap().dovi, Some(Dovi::default()));
    }

    #[test]
    fn chapters_and_their_titles() {
        let s = "Input #0, matroska,webm, from 'a':\n  Duration: 00:00:02.00, start: 0.000000, bitrate: 1 kb/s\n  Chapters:\n    Chapter #0:0: start 0.000000, end 1.000000\n      Metadata:\n        title           : Giriş\n    Chapter #0:1: start 1.000000, end 2.000000\n    Chapter #0:2: start 2.000000, end 3.000000\n      Metadata:\n        title           : \n  Stream #0:0: Video: h264, yuv420p, 64x48\n    Metadata:\n      title           : akış başlığı\n";
        let p = parse(s).unwrap();
        assert_eq!((p.chapters, p.untitled_chapters), (3, 2));
        assert_eq!(p.streams.len(), 1);
        assert_eq!(parse(GOPRO).unwrap().chapters, 0);
    }

    #[test]
    fn group_context_ends_at_the_next_top_level_line() {
        // Gruptan sonra gelen genel meta veri değil; ama dosya meta verisindeki derin
        // "Stream #0:" satırları grup dışında akış sayılmaz.
        let s = "Input #0, mov, from 'a':\n  Metadata:\n    Stream #0:7: Video: h264, yuv420p, 2x2\n  Duration: 00:00:01.00, start: 0.000000, bitrate: 1 kb/s\n  Stream #0:0: Video: h264, yuv420p, 64x48 (default)\n    Metadata:\n      Stream #0:8: Video: h264, yuv420p, 2x2\n";
        let p = parse(s).unwrap();
        assert_eq!(p.streams.len(), 1);
        assert_eq!(p.video().unwrap().width, Some(64));
    }

    #[test]
    fn hex_codec_tag_is_not_a_size() {
        let s = "Input #0, avi, from 'a':\n  Stream #0:0: Video: mpeg4 (Simple Profile) (XVID / 0x44495658), yuv420p, 160x120 [SAR 1:1 DAR 4:3], 25 fps\n";
        let v = parse(s).unwrap();
        let v = v.video().unwrap();
        assert_eq!((v.width, v.height), (Some(160), Some(120)));
    }
}
