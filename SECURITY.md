# Security Policy / Güvenlik Politikası

## Security Model

Pathfinder File Converter is built as a local-first desktop application designed to handle untrusted media files and documents safely:

- **Your files stay on your computer:** Conversions run locally. There is no telemetry, crash uploader, or update check. CSP restricts WebView access (`default-src 'self'`, `connect-src ipc: http://ipc.localhost`), and `opener:allow-open-url` is not granted to the WebView. The only network access is the optional component download described below.
- **Process isolation:** Every conversion and compression job executes in a short-lived worker subprocess (`--pf-worker`) with idle timeouts, parent-death cleanup (`PR_SET_PDEATHSIG` on Linux, a job object on Windows), and temporary-file cleanup. The worker may use at most three quarters of the computer's memory, or 3 GB if that is more; a file that needs more ends with an error message. The same limit applies to `pf-ffmpeg`, which handles videos; on Linux it does not cover videos that are encoded on the graphics card.
- **Hardened media sidecar:** `pf-ffmpeg` is built from verified upstream tarballs with `--disable-network` and only `file` and `pipe` protocols enabled; user paths are passed with explicit `file:` prefixes so filenames cannot be misinterpreted as options or protocols.
- **Documents are only read, never run:** Office files are read by Pathfinder's own converter. Macros are ignored, no other program is started, and pictures or files that a document only links to are neither downloaded nor opened.
- **Safe file output:** Source files are read-only inputs; outputs write to unique temporary files and never silently overwrite existing files.

## Network Behaviour

Pathfinder makes exactly one kind of network request, and only when you ask for it:

- **What:** Cisco's OpenH264 component, needed for H.264 (MP4) encoding on the CPU. It is not included in the packages.
- **When:** Only after you click *Download from Cisco* in *Settings → Optional components*, or *Download* in the message that appears when a conversion needs the component, and then confirm. Never automatically, never in the background, and a broken or missing component is never re-downloaded on its own.
- **Where:** One fixed HTTPS address, `https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2`. The certificate is verified, redirects are refused, proxy settings from the environment are ignored, and no other host can be contacted.
- **Which process:** A separate short-lived process (`pathfinder --pf-component openh264`). The UI process, the conversion workers (`--pf-worker`), and `pf-ffmpeg` (built with `--disable-network`, `file`/`pipe` protocols only) never use the network.
- **What is sent:** A plain GET request with `User-Agent: Pathfinder/<version>`. No file names, file contents, settings, or identifiers. Cisco (and its CDN) can see your IP address and the time of the request, as with any download.
- **Integrity:** The download is checked against SHA-256 values built into Pathfinder (for the compressed file and for the library) before anything is written to disk. On mismatch nothing is installed.
- **After installation** no network is needed. You can turn the component off or remove it in Settings.
- **Windows preview:** The component is not used or offered, so the app itself makes no network requests. The interface runs on Microsoft's WebView2 runtime, which Microsoft updates separately; the installer downloads it from Microsoft if it is missing.

## Supported Versions

Security fixes are provided on a best-effort basis for the latest minor release series (`0.2.x`).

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

**Belgeler:** Office belgeleri yalnızca okunur. Makrolar çalıştırılmaz, başka bir program başlatılmaz, belgenin bağlantı verdiği dış resim ve dosyalar indirilmez ve açılmaz.

**Ağ davranışı:** Dosyalarınız bilgisayarınızda kalır; dönüşümler yerel olarak yapılır. Pathfinder yalnızca siz onay verdiğinizde (*Ayarlar → İsteğe bağlı bileşenler* altından ya da bir dönüşüm bu bileşeni istediğinde çıkan pencereden), ayrı bir süreçte, yalnızca `ciscobinary.openh264.org` adresinden Cisco'nun OpenH264 bileşenini indirir. İstekte dosya ya da kişisel bilgi gönderilmez; Cisco IP adresinizi görür. Arayüz, dönüştürme işçileri ve `pf-ffmpeg` ağı kullanmaz. Windows önizlemesinde bu bileşen kullanılmaz; arayüz Microsoft'un WebView2 bileşeniyle çalışır, eksikse kurulum programı onu Microsoft'tan indirir.

Lütfen güvenlik açıklarını herkese açık GitHub Issue olarak paylaşmayın. Deponun **Security → Advisories → Report a vulnerability** (GitHub Private Vulnerability Reporting) kanalını kullanarak özel bildirim gönderin. Bildirimlerde yalnızca sentetik veya kişisel veri içermeyen örnek dosyalar paylaşın; kullanıcı adınızı içeren yerel yolları ve kişisel belgeleri eklemeyin.
