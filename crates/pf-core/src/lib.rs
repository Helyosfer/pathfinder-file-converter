//! Pathfinder çekirdeği: biçim tanıma, dönüşüm tablosu, öneri sıralaması ve çıktı adları.
//! Dosya sistemine yalnızca `detect` okumak için dokunur; geri kalanı saf mantıktır.

mod detect;
mod format;
mod matrix;
mod output;
mod rank;

pub use detect::{detect, detect_bytes, DetectError, Detected};
pub use format::{Format, Kind};
pub use matrix::{is_supported, targets};
pub use output::{output_name, page_name, pages_dir_name};
pub use rank::{rank, Suggestion, TOP_COUNT};
