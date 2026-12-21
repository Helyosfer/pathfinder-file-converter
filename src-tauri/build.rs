fn main() {
    tauri_build::build();
    // `custom-protocol` olmadan derlenen uygulama arayüzü http://localhost:1420'den yükler:
    // o portu dinleyen her süreç bütün komutlara erişir. Yayın derlemesi bu yüzden yalnızca
    // `npm run release` (tauri build) ile yapılır; düz `cargo build --release` durdurulur.
    if std::env::var("PROFILE").as_deref() == Ok("release") && tauri_build::is_dev() {
        panic!(
            "yayın derlemesi geliştirme kipinde (arayüz localhost:1420'den yüklenirdi); \
             `npm run release` kullanın"
        );
    }
}
