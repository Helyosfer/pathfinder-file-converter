//! İsteğe bağlı bileşenler: şimdilik yalnızca Cisco'nun OpenH264 ikilisi
//! (`docs/OPENH264-ARCHITECTURE.md` §3.3 ve §4).
//!
//! Ağ sınırı: bu uygulamada ağa çıkan tek kod `net` modülüdür ve yalnızca `child` alt sürecinde
//! (`pathfinder --pf-component openh264 <dizin>`) çalışır. Arayüz süreci ve dönüştürme işçileri
//! hiç soket açmaz. Alt süreç de yalnızca kullanıcı "Cisco'dan indir" deyip onaylayınca başlar;
//! açılışta, ayarlar açılınca ya da bileşen bozuk görününce kendiliğinden hiçbir şey indirilmez.

pub mod child;
pub mod commands;
pub mod net;
pub mod openh264;
