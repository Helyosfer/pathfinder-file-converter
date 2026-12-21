//! Ayarlar → Hakkında / Destek: derleme zamanı sürüm numarası ve yalnızca sabit izin
//! listesindeki harici bağlantıları sistem tarayıcısında açma (U1).
//!
//! Uygulama ikilisi hiçbir koşulda ağa çıkmaz: WebView'e `opener:allow-open-url` izni
//! verilmez; ön yüz yalnızca sabit [`SupportLink`] anahtarı yollar, arka uç bu anahtarı
//! [`ALLOWED_URLS`] tablosundan eşleyip işletim sisteminin varsayılan tarayıcısına iletir.

use serde::{Deserialize, Serialize};

/// Derleme zamanında `Cargo.toml`'dan gelen sürüm numarası (elle yazılmaz).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Açılmasına izin verilen destek/hakkında bağlantıları.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SupportLink {
    /// Güncellemeleri kontrol et (U1): GitHub Releases sayfası.
    Releases,
    /// Geri bildirim / hata bildir: GitHub Issues şablon seçici.
    Issues,
    /// Üçüncü taraf lisans bildirimleri.
    Licenses,
}

/// Açılabilen tek adres listesi. Bu tablo dışındaki hiçbir adres açılmaz.
pub const ALLOWED_URLS: &[(SupportLink, &str)] = &[
    (
        SupportLink::Releases,
        "https://github.com/Helyosfer/pathfinder-file-converter/releases",
    ),
    (
        SupportLink::Issues,
        "https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose",
    ),
    (
        SupportLink::Licenses,
        "https://github.com/Helyosfer/pathfinder-file-converter/blob/main/THIRD_PARTY_LICENSES.md",
    ),
];

/// İzinli bağlantı anahtarının tam adresini döner.
pub fn url_for(link: SupportLink) -> &'static str {
    ALLOWED_URLS
        .iter()
        .find(|(k, _)| *k == link)
        .map(|(_, url)| *url)
        .expect("SupportLink tümlüğü ALLOWED_URLS ile eşleşmeli")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[test]
    fn only_allowlisted_links_deserialize_and_resolve() {
        for (raw, expected_link) in [
            ("\"releases\"", SupportLink::Releases),
            ("\"issues\"", SupportLink::Issues),
            ("\"licenses\"", SupportLink::Licenses),
        ] {
            let parsed: SupportLink = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected_link);
            let url = url_for(parsed);
            assert!(
                url.starts_with("https://github.com/Helyosfer/pathfinder-file-converter/"),
                "izin dışı adres: {url}"
            );
        }
        // Kamu deposunun varsayılan dalı (`main`) lisans bağlantısıyla eşleşmeli.
        assert_eq!(
            url_for(SupportLink::Licenses),
            "https://github.com/Helyosfer/pathfinder-file-converter/blob/main/THIRD_PARTY_LICENSES.md"
        );
        // İzin listesi dışındaki hiçbir adres veya anahtar çözülemez.
        for bad in [
            "\"https://example.com\"",
            "\"file:///etc/passwd\"",
            "\"mailto:someone@example.com\"",
            "\"update\"",
            "\"\"",
        ] {
            assert!(
                serde_json::from_str::<SupportLink>(bad).is_err(),
                "{bad} reddedilmeliydi"
            );
        }
    }

    #[test]
    fn csp_and_capabilities_preserve_offline_contract() {
        let tauri_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let conf: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(tauri_dir.join("tauri.conf.json")).unwrap())
                .unwrap();
        let csp = &conf["app"]["security"]["csp"];
        assert_eq!(csp["default-src"], "'self'");
        assert_eq!(csp["connect-src"], "ipc: http://ipc.localhost");
        // Sürüm numarası tauri.conf.json ile eşleşmeli.
        assert_eq!(conf["version"], VERSION);

        // WebView'e sınırsız open-url izni verilmez; bağlantılar yalnızca Rust izin listesinden açılır.
        let cap = fs::read_to_string(tauri_dir.join("capabilities/default.json")).unwrap();
        assert!(
            !cap.contains("opener:allow-open-url"),
            "WebView'e serbest open-url izni verilmemeli"
        );
    }

    #[test]
    fn no_http_client_in_workspace_manifests_and_versions_match() {
        let tauri_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = tauri_dir.parent().unwrap();
        let manifests = [
            root.join("Cargo.toml"),
            tauri_dir.join("Cargo.toml"),
            root.join("crates/pf-core/Cargo.toml"),
            root.join("crates/pf-convert/Cargo.toml"),
            root.join("crates/pf-store/Cargo.toml"),
        ];
        let forbidden = ["reqwest", "ureq", "hyper", "isahc", "surf", "attohttpc"];
        for path in manifests {
            let text = fs::read_to_string(&path).unwrap();
            for bad in forbidden {
                assert!(
                    !text.contains(bad),
                    "{} içinde ağ istemcisi ({bad}) bulunmamalı",
                    path.display()
                );
            }
        }
        let pkg: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join("package.json")).unwrap()).unwrap();
        assert_eq!(pkg["version"], VERSION);
    }
}
