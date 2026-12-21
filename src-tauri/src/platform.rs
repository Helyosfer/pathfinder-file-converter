/// NVIDIA + Wayland oturumunda, değişken henüz ayarlanmamışsa açık eşitleme geçici olarak
/// kapatılır (WebKitGTK aksi halde bazı sürücülerde boş pencere çizer).
pub fn needs_nvidia_sync_override(
    nvidia_loaded: bool,
    session_type: Option<&str>,
    already_set: bool,
) -> bool {
    nvidia_loaded && session_type == Some("wayland") && !already_set
}

/// GTK başlamadan önce `main.rs`'in ilk satırında çağrılır. Yalnızca Linux'ta bir şey yapar.
pub fn apply_startup_env() {
    #[cfg(target_os = "linux")]
    {
        const VAR: &str = "__NV_DISABLE_EXPLICIT_SYNC";
        let nvidia_loaded = std::path::Path::new("/proc/driver/nvidia/version").exists();
        let session = std::env::var("XDG_SESSION_TYPE").ok();
        let already_set = std::env::var_os(VAR).is_some();
        if needs_nvidia_sync_override(nvidia_loaded, session.as_deref(), already_set) {
            std::env::set_var(VAR, "1");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_only_for_nvidia_wayland_unset() {
        assert!(needs_nvidia_sync_override(true, Some("wayland"), false));
        assert!(!needs_nvidia_sync_override(false, Some("wayland"), false));
        assert!(!needs_nvidia_sync_override(true, Some("x11"), false));
        assert!(!needs_nvidia_sync_override(true, None, false));
        assert!(!needs_nvidia_sync_override(true, Some("wayland"), true));
    }
}
