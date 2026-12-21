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
    /// Gerekli yardımcı program (video için `pf-ffmpeg`) kurulu değil ya da çalışmıyor.
    #[error("a required component is not installed")]
    MissingComponent,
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
            ConvertError::Write => "write",
            ConvertError::Cancelled => "cancelled",
            ConvertError::AlreadySmall => "alreadySmall",
            ConvertError::CannotReach => "cannotReach",
            ConvertError::Signed => "signed",
            ConvertError::MissingComponent => "missingComponent",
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
