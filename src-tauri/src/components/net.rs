//! Uygulamanın ağa çıkan tek kodu: sabitlenmiş bir HTTPS adresinden tek bir GET.
//!
//! Yalnızca `--pf-component` alt sürecinde kullanılır (`child.rs`); arayüz süreci ve
//! dönüştürme işçileri bu modülü hiç çağırmaz.
//!
//! Kurallar (`docs/OPENH264-ARCHITECTURE.md` §3.3):
//! - Yalnızca `https://<sabit host>/...`; kullanıcı adı/parola, başka port, başka host ya da
//!   başka şema bağlantı kurulmadan reddedilir.
//! - Sertifika doğrulanır: rustls (ring) + Mozilla kök sertifikaları (`webpki-roots`, koda
//!   gömülü). Sertifika ya da parmak izi sabitlenmez (Cisco'nunki ~6 ayda bir yenileniyor);
//!   güven, indirilen baytların koda gömülü hash'lerinden gelir.
//! - Yönlendirme izlenmez; 200 dışındaki her yanıt hatadır.
//! - Vekil sunucu ortam değişkenleri okunmaz; çerez, sıkıştırma, ek başlık yok. `User-Agent`
//!   yalnızca `Pathfinder/<sürüm>`; istekte kullanıcıya ait hiçbir bilgi yok.
//! - Zaman aşımı: bağlantı 15 sn, bütün indirme 5 dk.

use std::io::{self, Read};
use std::time::Duration;

use ureq::Agent;

use super::openh264::{ErrorCode, Fetch, MAX_COMPRESSED};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
pub const GLOBAL_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Bir isteğin izinli olduğu yer ve süreleri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub host: String,
    /// `None`: yalnızca varsayılan HTTPS portu (adreste port yazılmamalı). Testler yerel bir
    /// porta izin verir.
    pub port: Option<u16>,
    pub connect_timeout: Duration,
    pub global_timeout: Duration,
}

impl Policy {
    /// Yalnızca `host`'a, varsayılan portla, varsayılan sürelerle.
    pub fn pinned(host: &str) -> Policy {
        Policy {
            host: host.to_string(),
            port: None,
            connect_timeout: CONNECT_TIMEOUT,
            global_timeout: GLOBAL_TIMEOUT,
        }
    }
}

/// Bağlantı kurmadan önce adresi denetler. Uymayan adres `Network` hatasıdır (sabit adres
/// değiştirilmiş demektir; kullanıcı adres giremez).
pub fn check_url(url: &str, p: &Policy) -> Result<(), ErrorCode> {
    let bad = Err(ErrorCode::Network);
    // Şema harfi harfine küçük `https://`; ayrıştırıcının hoşgörüsüne bırakılmaz.
    let Some(rest) = url.strip_prefix("https://") else {
        return bad;
    };
    if !url.is_ascii() || url.bytes().any(|b| b <= b' ' || b == b'\\' || b == 0x7f) {
        return bad;
    }
    let Ok(uri) = url.parse::<ureq::http::Uri>() else {
        return bad;
    };
    let Some(auth) = uri.authority() else {
        return bad;
    };
    // Kullanıcı bilgisi (`user@`, `host@başka`) yok.
    if auth.as_str().contains('@') || uri.scheme_str() != Some("https") {
        return bad;
    }
    if auth.host() != p.host || auth.port_u16() != p.port {
        return bad;
    }
    // Ayrıştırıcı ile ham metin aynı yeri göstermeli: `https://<authority>/<yol>`.
    let Some(path) = rest.strip_prefix(auth.as_str()) else {
        return bad;
    };
    if !path.starts_with('/')
        || path.len() < 2
        || path.contains(['?', '#'])
        || uri.query().is_some()
    {
        return bad;
    }
    Ok(())
}

/// Gönderilen tek tanıtıcı başlık: uygulama adı ve sürümü, başka bir şey değil.
pub fn user_agent() -> String {
    format!("Pathfinder/{}", env!("CARGO_PKG_VERSION"))
}

/// İlkeye göre kurulmuş istemci.
pub fn agent(p: &Policy) -> Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // rustls 0.23.48'den beri ring sağlayıcısı "kuantum sonrası anahtar değişimi yok" diye
    // kullanımdan kalkmış sayılıyor (aws-lc-rs'e yönlendiriyor). Burada indirilen dosya herkese
    // açık ve bütünlüğü koda gömülü hash'lerle denetleniyor; gizlilik gerekmiyor. aws-lc-rs çok
    // daha büyük bir C kitaplığı (bkz. docs/openh264/bagimliliklar.md).
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(provider))
        .build();
    Agent::config_builder()
        .https_only(true)
        // Ortamdaki vekil değişkenleri (HTTPS_PROXY …) okunmaz.
        .proxy(None)
        .max_redirects(0)
        .save_redirect_history(false)
        // Durum kodunu kendimiz denetleriz (`check_status`): yönlendirme de hata.
        .http_status_as_error(false)
        .user_agent(user_agent())
        .accept_encoding("")
        .max_response_header_size(32 * 1024)
        .max_idle_connections(0)
        .timeout_connect(Some(p.connect_timeout))
        .timeout_global(Some(p.global_timeout))
        .tls_config(tls)
        .build()
        .new_agent()
}

/// 200 dışındaki her yanıt (yönlendirmeler dahil) hatadır.
pub fn check_status(code: u16) -> Result<(), ErrorCode> {
    if code == 200 {
        Ok(())
    } else {
        Err(ErrorCode::Network)
    }
}

/// `ureq` hatasının kodu.
pub fn classify(e: &ureq::Error) -> ErrorCode {
    use ureq::Error as E;
    match e {
        E::Timeout(_) => ErrorCode::Timeout,
        E::Tls(_) | E::Rustls(_) => ErrorCode::Tls,
        E::BodyExceedsLimit(_) => ErrorCode::TooLarge,
        E::Io(io) => classify_io(io),
        _ => ErrorCode::Network,
    }
}

/// Gövde okunurken gelen hatanın kodu (`ureq` hatası `io::Error` içinde sarılı gelir).
pub fn classify_io(e: &io::Error) -> ErrorCode {
    if let Some(inner) = e.get_ref() {
        if let Some(u) = inner.downcast_ref::<ureq::Error>() {
            return classify(u);
        }
        if inner.downcast_ref::<rustls::Error>().is_some() {
            return ErrorCode::Tls;
        }
    }
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ErrorCode::Timeout,
        _ => ErrorCode::Network,
    }
}

/// Gerçek HTTPS istemcisi.
pub struct RealFetch {
    policy: Policy,
    agent: Agent,
}

impl RealFetch {
    /// Resmi bileşen adresinin ilkesiyle.
    pub fn pinned(host: &str) -> RealFetch {
        RealFetch::new(Policy::pinned(host))
    }

    pub fn new(policy: Policy) -> RealFetch {
        let agent = agent(&policy);
        RealFetch { policy, agent }
    }
}

impl Fetch for RealFetch {
    fn get(&self, url: &str) -> Result<(Box<dyn Read + '_>, Option<u64>), ErrorCode> {
        check_url(url, &self.policy)?;
        let resp = self.agent.get(url).call().map_err(|e| classify(&e))?;
        check_status(resp.status().as_u16())?;
        let len = resp.body().content_length();
        // Sınırın bir bayt fazlası: aşan gövde okurken `TooLarge` olur.
        let reader = resp
            .into_body()
            .into_with_config()
            .limit(MAX_COMPRESSED + 1)
            .reader();
        Ok((Box::new(reader), len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::time::Instant;

    const HOST: &str = "ciscobinary.openh264.org";

    fn local(port: u16, timeout: Duration) -> Policy {
        Policy {
            host: "127.0.0.1".into(),
            port: Some(port),
            connect_timeout: timeout,
            global_timeout: timeout,
        }
    }

    #[test]
    fn pinned_url_is_accepted() {
        let p = Policy::pinned(HOST);
        assert_eq!(p.connect_timeout, Duration::from_secs(15));
        assert_eq!(p.global_timeout, Duration::from_secs(300));
        check_url(
            "https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2",
            &p,
        )
        .unwrap();
    }

    #[test]
    fn other_urls_are_refused() {
        let p = Policy::pinned(HOST);
        for url in [
            "http://ciscobinary.openh264.org/x.bz2",
            "HTTPS://ciscobinary.openh264.org/x.bz2",
            "ftp://ciscobinary.openh264.org/x.bz2",
            "file:///etc/passwd",
            "https://evil.example/x.bz2",
            "https://user@ciscobinary.openh264.org/x.bz2",
            "https://user:pw@ciscobinary.openh264.org/x.bz2",
            "https://ciscobinary.openh264.org@evil.example/x.bz2",
            "https://ciscobinary.openh264.org.evil.example/x.bz2",
            "https://xciscobinary.openh264.org/x.bz2",
            "https://ciscobinary.openh264.org:443/x.bz2",
            "https://ciscobinary.openh264.org:8443/x.bz2",
            "https://ciscobinary.openh264.org/x.bz2?next=https://evil.example",
            "https://ciscobinary.openh264.org/x.bz2#frag",
            "https://ciscobinary.openh264.org",
            "https:///x.bz2",
            "//ciscobinary.openh264.org/x.bz2",
            "https://ciscobinary.openh264.org/a b",
            "https://ciscobinary.openh264.org\\@evil.example/x",
            "",
        ] {
            assert_eq!(check_url(url, &p), Err(ErrorCode::Network), "{url:?}");
        }
        // Yerel deneme ilkesi yalnızca kendi portuna izin verir.
        let l = local(4000, Duration::from_secs(1));
        check_url("https://127.0.0.1:4000/x", &l).unwrap();
        assert!(check_url("https://127.0.0.1:4001/x", &l).is_err());
        assert!(check_url("https://127.0.0.1/x", &l).is_err());
    }

    #[test]
    fn user_agent_carries_no_user_data() {
        assert_eq!(
            user_agent(),
            format!("Pathfinder/{}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn agent_follows_no_redirects_and_uses_no_proxy() {
        // Ortamda vekil olsa bile okunmaz.
        let a = agent(&Policy::pinned(HOST));
        let c = a.config();
        assert!(c.https_only());
        assert!(c.proxy().is_none());
        assert_eq!(c.max_redirects(), 0);
        assert!(!c.save_redirect_history());
        assert!(matches!(
            c.user_agent(),
            ureq::config::AutoHeaderValue::Provided(v) if **v == user_agent()
        ));
        assert!(matches!(
            c.accept_encoding(),
            ureq::config::AutoHeaderValue::None
        ));
        assert_eq!(c.timeouts().connect, Some(CONNECT_TIMEOUT));
        assert_eq!(c.timeouts().global, Some(GLOBAL_TIMEOUT));
        let tls = c.tls_config();
        assert!(!tls.disable_verification());
        assert!(matches!(tls.root_certs(), ureq::tls::RootCerts::WebPki));
    }

    #[test]
    fn only_200_is_accepted() {
        check_status(200).unwrap();
        for code in [
            201, 204, 206, 301, 302, 303, 307, 308, 304, 403, 404, 500, 503,
        ] {
            assert_eq!(check_status(code), Err(ErrorCode::Network), "{code}");
        }
    }

    #[test]
    fn errors_are_classified() {
        use ureq::Error as E;
        assert_eq!(
            classify(&E::Timeout(ureq::Timeout::Global)),
            ErrorCode::Timeout
        );
        assert_eq!(classify(&E::Tls("x")), ErrorCode::Tls);
        assert_eq!(
            classify(&E::Rustls(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer
            ))),
            ErrorCode::Tls
        );
        assert_eq!(classify(&E::HostNotFound), ErrorCode::Network);
        assert_eq!(classify(&E::ConnectionFailed), ErrorCode::Network);
        assert_eq!(classify(&E::StatusCode(404)), ErrorCode::Network);
        assert_eq!(classify(&E::TooManyRedirects), ErrorCode::Network);
        assert_eq!(classify(&E::BodyExceedsLimit(10)), ErrorCode::TooLarge);
        assert_eq!(
            classify(&E::Io(io::Error::from(io::ErrorKind::TimedOut))),
            ErrorCode::Timeout
        );
        assert_eq!(
            classify(&E::Io(io::Error::from(io::ErrorKind::ConnectionRefused))),
            ErrorCode::Network
        );
        // rustls el sıkışma hatası io::Error içinde gelir.
        let tls_io = io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::InvalidCertificate(rustls::CertificateError::Expired),
        );
        assert_eq!(classify_io(&tls_io), ErrorCode::Tls);
        assert_eq!(classify(&E::Io(tls_io)), ErrorCode::Tls);
        // Gövde okurken ureq'in sardığı hatalar.
        assert_eq!(
            classify_io(&E::Timeout(ureq::Timeout::RecvBody).into_io()),
            ErrorCode::Timeout
        );
        assert_eq!(
            classify_io(&E::BodyExceedsLimit(5).into_io()),
            ErrorCode::TooLarge
        );
        assert_eq!(
            classify_io(&io::Error::from(io::ErrorKind::UnexpectedEof)),
            ErrorCode::Network
        );
    }

    /// Dinleyen bir soket: bağlantı gelip gelmediği sonradan denetlenir.
    fn listener() -> (TcpListener, u16) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        (l, port)
    }

    fn no_connection_arrived(l: &TcpListener) -> bool {
        l.set_nonblocking(true).unwrap();
        matches!(l.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
    }

    #[test]
    fn plain_http_is_refused_before_connecting() {
        let (l, port) = listener();
        let f = RealFetch::new(local(port, Duration::from_secs(2)));
        let r = f.get(&format!("http://127.0.0.1:{port}/x"));
        assert_eq!(r.err(), Some(ErrorCode::Network));
        assert!(no_connection_arrived(&l), "bağlantı kurulmamalıydı");
        // Başka host da.
        let r = f.get(&format!("https://localhost:{port}/x"));
        assert_eq!(r.err(), Some(ErrorCode::Network));
        assert!(no_connection_arrived(&l));
    }

    #[test]
    fn refused_connection_is_a_network_error() {
        let (l, port) = listener();
        drop(l);
        let f = RealFetch::new(local(port, Duration::from_secs(5)));
        assert_eq!(
            f.get(&format!("https://127.0.0.1:{port}/x")).err(),
            Some(ErrorCode::Network)
        );
    }

    #[test]
    fn server_without_tls_is_a_tls_error() {
        let (l, port) = listener();
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            std::thread::sleep(Duration::from_millis(300));
        });
        let f = RealFetch::new(local(port, Duration::from_secs(5)));
        assert_eq!(
            f.get(&format!("https://127.0.0.1:{port}/x")).err(),
            Some(ErrorCode::Tls)
        );
        server.join().unwrap();
    }

    #[test]
    fn silent_server_times_out() {
        let (l, port) = listener();
        let server = std::thread::spawn(move || {
            let (s, _): (TcpStream, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_secs(3));
            drop(s);
        });
        let f = RealFetch::new(local(port, Duration::from_millis(700)));
        let t = Instant::now();
        assert_eq!(
            f.get(&format!("https://127.0.0.1:{port}/x")).err(),
            Some(ErrorCode::Timeout)
        );
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        server.join().unwrap();
    }
}
