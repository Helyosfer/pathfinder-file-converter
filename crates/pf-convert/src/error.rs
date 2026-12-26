use pf_core::DetectError;

/// Dönüştürme hataları. İletiler dosya yolu ya da dosya içeriği taşımaz; arayüz `code()`
/// değerini kullanıcının dilinde bir cümleye çevirir.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConvertError {
    #[error("could not detect the file: {0}")]
    Detect(#[from] DetectError),
    #[error("this conversion is not supported")]
    Unsupported,
    #[error("the file could not be read")]
    Read,
    #[error("the file is damaged or uses an unsupported variant")]
    Decode,
    #[error("the PDF is password protected")]
    Encrypted,
    #[error("the image is too large")]
    TooLarge,
    #[error("the image uses more than 8 bits per channel")]
    HighBitDepth,
    #[error("the image is HDR")]
    Hdr,
    #[error("the file has no audio")]
    NoAudio,
    #[error("the file has no video")]
    NoVideo,
    #[error("the audio codec is not supported")]
    UnsupportedCodec,
    #[error("the result could not be encoded")]
    Encode,
    #[error("no permission to write next to the file")]
    ReadOnly,
    #[error("the disk is full")]
    NoSpace,
    #[error("the computer does not have enough memory")]
    Memory,
    #[error("the result could not be written")]
    Write,
    #[error("cancelled")]
    Cancelled,
    #[error("the file is already within the size limit")]
    AlreadySmall,
    #[error("the size limit cannot be reached")]
    CannotReach,
    /// Dijital imzalı PDF: küçültmek için yeniden yazmak imzayı geçersiz kılar.
    #[error("the PDF is digitally signed")]
    Signed,
    /// Dinamik XFA formu: asıl form yalnızca Adobe Reader'ın çizdiği veridedir, sayfası kapaktan ibaret.
    #[error("the PDF form only opens in Adobe Reader")]
    AdobeForm,
    /// Gerekli yardımcı program (video için `pf-ffmpeg`) kurulu değil ya da çalışmıyor.
    #[error("a required component is not installed")]
    MissingComponent,
    /// H.264 CPU kodlaması gerekiyor ama isteğe bağlı OpenH264 bileşeni kurulu ya da etkin
    /// değil. ffmpeg hiç başlatılmadan verilir; arkada dosya kalmaz.
    #[error("the optional H.264 component is needed")]
    NeedsH264,
    /// OpenH264 bileşeni bozuk: dosya resmi manifestle (boyut, SHA-256) uyuşmuyor, normal
    /// dosya değil ya da ffmpeg onu yükleyemedi. Kendiliğinden yeniden indirilmez.
    #[error("the H.264 component is damaged")]
    H264Broken,
    /// Windows'un kendi H.264 kodlayıcısı yok: Media Foundation içermeyen "N" sürümleri.
    #[error("the Windows video encoder is missing")]
    NeedsMediaPack,
    /// Ekran kartı kullanılabilir ama tek donanım yuvası dolu: sıra beklenmedi
    /// ([`crate::WhenBusy`]) ya da yuvanın sahibi uzun süre hiç ilerlemedi.
    #[error("the graphics card is in use")]
    GpuBusy,
    /// Donanım yuvasının kilit dosyası açılamıyor ya da kilitlenemiyor (izin, eksik dizin).
    /// Kilitsiz kodlama yapılmaz; H.264 bileşeni eksikliğiyle karıştırılmaz.
    #[error("the graphics card queue could not be set up")]
    GpuLock,
    /// PDF, sayfaları listelendikten sonra değişmiş: istenen sayfa numaraları artık başka sayfaları gösterir.
    #[error("the PDF was changed after its pages were read")]
    Changed,
    /// E-kitap için seçilen kapak resmi açılamıyor (belge değil, resim).
    #[error("the cover picture could not be opened")]
    Cover,
    /// Küçültülecek TIFF çok sayfalı: tek resme inerse öteki sayfalar kaybolurdu.
    #[error("the file has more than one page")]
    ManyPages,
    /// Küçültülecek resim hareketli ve hareketi korunamıyor.
    #[error("the picture is animated")]
    Animated,
    /// Düz metinde altyazı yapılacak süre yazmıyor.
    #[error("the text has no times")]
    NoTimes,
    /// Altyazı dosyasında gösterilecek yazı yok.
    #[error("the file has no subtitles")]
    NoSubtitles,
}

impl ConvertError {
    pub fn code(&self) -> &'static str {
        match self {
            ConvertError::Detect(e) => e.code(),
            ConvertError::Unsupported => "unsupported",
            ConvertError::Read => "read",
            ConvertError::Decode => "decode",
            ConvertError::Encrypted => "encrypted",
            ConvertError::TooLarge => "tooLarge",
            ConvertError::HighBitDepth => "highBitDepth",
            ConvertError::Hdr => "hdr",
            ConvertError::NoAudio => "noAudio",
            ConvertError::NoVideo => "noVideo",
            ConvertError::UnsupportedCodec => "unsupportedCodec",
            ConvertError::Encode => "encode",
            ConvertError::ReadOnly => "readOnly",
            ConvertError::NoSpace => "noSpace",
            ConvertError::Memory => "memory",
            ConvertError::Write => "write",
            ConvertError::Cancelled => "cancelled",
            ConvertError::AlreadySmall => "alreadySmall",
            ConvertError::CannotReach => "cannotReach",
            ConvertError::Signed => "signed",
            ConvertError::AdobeForm => "adobeForm",
            ConvertError::MissingComponent => "missingComponent",
            ConvertError::NeedsH264 => "needsH264",
            ConvertError::H264Broken => "h264Broken",
            ConvertError::NeedsMediaPack => "needsMediaPack",
            ConvertError::GpuBusy => "gpuBusy",
            ConvertError::GpuLock => "gpuLock",
            ConvertError::Changed => "changed",
            ConvertError::Cover => "cover",
            ConvertError::ManyPages => "manyPages",
            ConvertError::Animated => "animated",
            ConvertError::NoTimes => "noTimes",
            ConvertError::NoSubtitles => "noSubtitles",
        }
    }

    pub(crate) fn from_write(e: &std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
                ConvertError::ReadOnly
            }
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => {
                ConvertError::NoSpace
            }
            _ => ConvertError::Write,
        }
    }

    pub(crate) fn from_read(e: &std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => ConvertError::Detect(DetectError::NotFound),
            std::io::ErrorKind::PermissionDenied => ConvertError::Detect(DetectError::Permission),
            _ => ConvertError::Read,
        }
    }
}
