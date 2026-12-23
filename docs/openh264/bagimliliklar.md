# OpenH264 bileşeni: yeni bağımlılıklar (2026-12-21)

Kapsam: Cisco'nun OpenH264 ikilisini kullanıcı isteyince indiren alt süreç (`src-tauri/src/components/`). Bu işten önce Linux derleme grafiğinde **hiç HTTP/TLS paketi yoktu**. Bağımlılıklar yalnızca `src-tauri`'de (uygulama), sürümler `Cargo.toml`'da `=` ile sabit, `Cargo.lock` işlendi.

Ağ kodu tek dosyada (`components/net.rs`) ve yalnızca `pathfinder --pf-component openh264 <dizin>` alt sürecinde çalışır. `support.rs`'deki koruma testi bunu denetler:
- `ureq` yalnızca bu tek satırla bulunabilir.
- `ureq::`, `rustls::` ve soket çağrıları başka hiçbir kaynak dosyada geçemez.

## Seçim

| Gerek | Seçilen | Neden |
|---|---|---|
| HTTP istemcisi | `ureq` 3.6.0, `default-features = false`, yalnızca `rustls-no-provider` + `rustls-webpki-roots` | Eşzamanlı (tokio/hyper yok), küçük, `#![forbid(unsafe_code)]`. Çerez, gzip/brotli, json, vekil sunucu ve native-tls kapalı. |
| TLS | `rustls` 0.23.49, `default-features = false`, `ring` + `std` + `tls12` | Saf Rust TLS, `#![forbid(unsafe_code)]`. OpenSSL yok, sistem kitaplığı gerekmiyor. |
| Kriptografi | `ring` 0.17.14 | Bkz. "aws-lc-rs yerine ring". |
| Kök sertifikalar | `webpki-roots` 1.0.12 (Mozilla deposu, koda gömülü) | Bkz. "Kök sertifikalar". |
| bz2 açma | `bzip2` 0.6.1, varsayılan arka uç `libbz2-rs-sys` 0.2.7 (saf Rust) | C `libbz2`/`bzip2-sys` yok. Sürüm 0.2.8 (2026-12-15) 6 günlük olduğu için bir önceki sabitlendi. |
| SHA-256 | `sha2` 0.11.3 | Yeni değil, `lopdf` ve `tauri-codegen` üzerinden zaten ağaçta. |
| `O_NOFOLLOW` | `libc` 0.2 (yalnızca `cfg(unix)`) | Yeni değil, zaten ağaçta. |

Ayar özeti (`net::agent`):
- `https_only`, `proxy(None)`: `HTTPS_PROXY` vb. okunmaz.
- `max_redirects(0)` ve 200 dışı her yanıt hata.
- `User-Agent: Pathfinder/<sürüm>`, `Accept-Encoding` gönderilmez.
- Bağlantı 15 sn, toplam 5 dk, gövde sınırı 2 MiB + 1.

### aws-lc-rs yerine ring

- `ureq` ve `rustls`'ın varsayılan sağlayıcısı `aws-lc-rs`.
- AWS-LC büyük bir C/asm kod tabanı: derlemesi cmake ister, Windows'ta ek araç gerektirir.
- ring daha küçük. Derlemede C derleyicisiyle `pregenerated/` altındaki hazır asm dosyalarını derler; Windows x86_64'te hazır `.o` nesneleri kullanır, nasm gerekmez.
- `rustls` 0.23.48'den beri ring sağlayıcısını "kuantum sonrası anahtar değişimi yok" diye kullanımdan kalkmış (deprecated) işaretliyor. `net.rs`'de bu uyarı gerekçesiyle `#[allow(deprecated)]` ile susturuldu:
  - İndirilen dosya herkese açık; gizlilik gerekmiyor.
  - Bütünlük, koda gömülü iki SHA-256'dan geliyor.
  - "Şimdi kaydet, sonra çöz" saldırısının burada değeri yok.

### Kök sertifikalar

- **Seçilen:** `webpki-roots`, yani Mozilla deposu koda gömülü.
  - Cisco'nun sertifika zinciri: `TrustID Server CA O1` → `IdenTrust Commercial Root CA 1`. Bu kök 1.0.12'de var. Gerçek indirme testi bunu doğruladı.
  - Gömülü depo bütün makinelerde aynı davranır, ek paket yok.
- **Seçilmeyen:** `rustls-platform-verifier` ya da sistem kökleri. Sistem deposunu kullanır ve kurumsal kök sertifikalarını tanır, ama Linux'ta ek bağımlılıklar getirir ve dağıtıma göre farklı davranır. Kurumsal TLS denetimi yapan ağlarda gömülü depo `tls` hatası verir; şimdilik kabul edildi.
- **Windows'a geçerken** yeniden değerlendirilmeli; platform doğrulayıcısı orada doğal seçim.

## Paket kayıtları

Yayın tarihleri crates.io API'sinden alındı (2026-12-21). "Kaynak = etiket" sütunu iki denetimi gösterir:
- crates.io paketindeki `.cargo_vcs_info.json` commit'i, GitHub'daki sürüm etiketinin commit'iyle aynı mı (`git ls-remote`).
- Paket içeriği, o etiketin sığ klonuyla `diff -r` ile karşılaştırıldığında aynı mı. Yalnızca `.cargo-ok`, cargo'nun yeniden yazdığı `Cargo.toml` ve iş alanı README kopyası farklı olabilir; `Cargo.toml.orig` her pakette etiketteki `Cargo.toml` ile aynı.

| Paket | Sürüm | Yayın | Lisans (SPDX) | Depo (ilk yayın) | Yayımlayan | build.rs / C | `unsafe` | Kaynak = etiket |
|---|---|---|---|---|---|---|---|---|
| ureq | 3.6.0 | 2026-12-05 | MIT OR Apache-2.0 | github.com/algesten/ureq (2018) | algesten (Martin Algesten) | yok / yok | `#![forbid(unsafe_code)]` | evet (etiket `3.6.0`) |
| ureq-proto | 0.7.2 | 2026-12-05 | MIT OR Apache-2.0 | github.com/algesten/ureq-proto (2024) | algesten | yok / yok | 1 yer | evet (`0.7.2`) |
| utf8-zero | 0.8.1 | 2026-02-28 | MIT OR Apache-2.0 | github.com/algesten/utf8-zero (2026, `utf-8`in devamı) | algesten | yok / yok | 3 yer | evet (`0.8.1`) |
| rustls | 0.23.49 | 2026-12-11 | Apache-2.0 OR ISC OR MIT | github.com/rustls/rustls (2016) | ctz | var (yalnızca nightly `read_buf` bayrağı) / yok | `#![forbid(unsafe_code)]` | evet (`v/0.23.49`) |
| rustls-webpki | 0.103.17 | 2026-11-12 | ISC | github.com/rustls/webpki (2023) | cpu | yok / yok | yok | evet (`v/0.103.17`) |
| rustls-pki-types | 1.16.0 | 2026-11-10 | MIT OR Apache-2.0 | github.com/rustls/pki-types (2023) | ctz | yok / yok | 2 yer | evet (`v/1.16.0`) |
| webpki-roots | 1.0.12 | 2026-11-10 | CDLA-Permissive-2.0 | github.com/rustls/webpki-roots (2016) | ctz | yok / yok | 1 yer | evet (`v/1.0.12`) |
| ring | 0.17.14 | 2025-03-11 | Apache-2.0 AND ISC | github.com/briansmith/ring (2016) | briansmith (Brian Smith) | **var / var**: ~145 C/asm dosyası, `cc` ile derlenir; asm `pregenerated/` altında hazır | çok (kripto çekirdeği) | Etiket yok. Paket commit'i `2723abbc` ("0.17.14.") upstream'de var. `pregenerated/` dışındaki her dosya o commit'le aynı. Hazır asm, perlasm'dan yeniden üretilerek denetlenmedi. |
| untrusted | 0.9.0 | 2021-07-13 | ISC | github.com/briansmith/untrusted (2016) | briansmith | yok / yok | yok | denetlenmedi (küçük, 2021'den beri değişmedi) |
| subtle | 2.6.1 | 2024-06-24 | BSD-3-Clause | github.com/dalek-cryptography/subtle (2017) | isislovecruft | yok / yok | 2 yer | denetlenmedi |
| zeroize | 1.9.2 | 2026-11-17 | Apache-2.0 OR MIT | github.com/RustCrypto/utils (2018) | RustCrypto | yok / yok | var (bellek silme) | denetlenmedi |
| getrandom | 0.2.17 | 2026-01-11 | MIT OR Apache-2.0 | github.com/rust-random/getrandom (2019) | newpavlov | yok / yok | var (sistem çağrısı) | denetlenmedi (ring 0.17 eski 0.2 dalını istiyor; 0.3/0.4 de ağaçta) |
| bzip2 | 0.6.1 | 2025-10-16 | MIT OR Apache-2.0 | github.com/trifectatechfoundation/bzip2-rs (2014) | folkertdev (Trifecta Tech) | yok / yok | 18 yer (FFI sarmalayıcı) | evet (`v0.6.1`) |
| libbz2-rs-sys | 0.2.7 | 2026-11-19 | bzip2-1.0.6 | github.com/trifectatechfoundation/libbzip2-rs (2024) | folkertdev | yok / **yok** (saf Rust, C'den çeviri) | çok (C API uyumu) | evet (`v0.2.7`) |

Yalnızca Windows hedefinde gelenler (Linux paketine girmez): `windows-sys` 0.52.0 ve `windows-targets`/`windows_*` 0.52.6. ring 0.17'nin Windows bağımlılıkları bunlar.

`http` 1.6.0, `httparse` 1.10.1, `base64` 0.23.1, `log`, `percent-encoding`, `once_cell`, `bytes`, `itoa` zaten ağaçtaydı. `httparse` önceden yalnızca derleme aracıydı, artık uygulamaya bağlanıyor.

## Bilinen güvenlik bildirimleri (RustSec, 2026-12-21)

Seçilen sürümler bilinen bütün bildirimlerin düzeltmesini içeriyor:

| Paket | Bildirimler | Düzeltilmiş sürüm |
|---|---|---|
| rustls | RUSTSEC-2026-0285, -0346, -0347, -0348, -0349 | ≥ 0.23.46 |
| rustls-webpki | RUSTSEC-2026-0382 | ≥ 0.103.16 |
| webpki-roots | RUSTSEC-2026-0381 (emSign ara sertifikaları) | ≥ 1.0.10 |
| ring | RUSTSEC-2025-0009 | ≥ 0.17.12 |

ring'in "bakımsız" bildirimi (RUSTSEC-2025-0007) 2025-02-22'de geri çekildi. RUSTSEC-2025-0010 yalnızca < 0.17 için.

## Lisanslar

- `scripts/gen-licenses.py --write` yeniden üretildi.
- Uygulamaya statik bağlanan paket sayısı 485'ten 500'e çıktı.
- Yeni lisans atomları zaten izin listesinde: CDLA-Permissive-2.0, bzip2-1.0.6, `Apache-2.0 AND ISC`.
- ring'in BoringSSL/OpenSSL kökenli bildirim dosyaları `--collect-notices` ile toplanıyor.
- Cisco'nun `BINARY_LICENSE.txt` metni `src-tauri/licenses/openh264-BINARY_LICENSE.txt`'de, değiştirilmeden; uygulamaya `include_str!` ile gömülü. OpenH264 ikilisinin kendisi pakette **yok**.
