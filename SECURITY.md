# Security Policy / Güvenlik Politikası

## Security Model

Pathfinder File Converter is built as a local-first desktop application designed to handle untrusted media files safely:

- **Zero automatic network access:** The application never opens outbound connections on its own. CSP restricts WebView access (`default-src 'self'`, `connect-src ipc: http://ipc.localhost`), no HTTP client crates are linked into the workspace, and `opener:allow-open-url` is not granted to the WebView.
- **Process isolation:** Every conversion and compression job executes in a short-lived worker subprocess (`--pf-worker`) with idle timeouts, parent-death cleanup (`PR_SET_PDEATHSIG` on Linux), and temporary-file cleanup.
- **Hardened media sidecar:** `pf-ffmpeg` is built from verified upstream tarballs with `--disable-network` and only `file` and `pipe` protocols enabled; user paths are passed with explicit `file:` prefixes so filenames cannot be misinterpreted as options or protocols.
- **Safe file output:** Source files are read-only inputs; outputs write to unique temporary files and never silently overwrite existing files.

## Supported Versions

Security fixes are provided on a best-effort basis for the latest minor release series (`0.1.x`).

## Reporting a Vulnerability (Private Disclosure)

**Please do NOT report security vulnerabilities through public GitHub Issues, Discussions, or Pull Requests.**

Report security issues privately through GitHub's **Private Vulnerability Reporting** channel on this repository:

- Navigate to **Security → Advisories → Report a vulnerability** on `https://github.com/Helyosfer/pathfinder-file-converter/security/advisories/new`.


### What to Include

- A concise description of the issue and affected component (e.g., `pf-convert` decoder, worker isolation, packaging, or UI/IPC boundary).
- Minimal reproduction steps using **synthetic or non-sensitive sample files only**—do not include personal documents, private paths, or credentials.
- Your OS, Pathfinder version, and package format (`.deb`, `AppImage`, `.tar.gz`, or source build).

Because Pathfinder is maintained on a volunteer basis, response and patch timelines are best-effort and not bound by an SLA.

---

## Güvenlik Açığı Bildirimi (Türkçe Özet)

Lütfen güvenlik açıklarını herkese açık GitHub Issue olarak paylaşmayın. Deponun **Security → Advisories → Report a vulnerability** (GitHub Private Vulnerability Reporting) kanalını kullanarak özel bildirim gönderin. Bildirimlerde yalnızca sentetik veya kişisel veri içermeyen örnek dosyalar paylaşın; kullanıcı adınızı içeren yerel yolları ve kişisel belgeleri eklemeyin.
