#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // İşçi kipinde (her dönüşüm için başlatılan alt süreç) arayüz hiç açılmaz.
    if let Some(code) = pathfinder_lib::worker::maybe_run() {
        std::process::exit(code);
    }
    // Bileşen indirme kipinde (kullanıcının onayladığı tek indirme; ağa çıkan tek süreç) de öyle.
    if let Some(code) = pathfinder_lib::components::child::maybe_run() {
        std::process::exit(code);
    }
    pathfinder_lib::platform::apply_startup_env();
    pathfinder_lib::run();
}
