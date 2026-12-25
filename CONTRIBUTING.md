# Contributing to Pathfinder File Converter

Thank you for your interest in contributing to Pathfinder! This project is maintained on a best-effort volunteer basis; there are no guaranteed response times or SLA commitments, and thoughtful, well-tested pull requests are always appreciated.

## Core Design Principles (Non-Negotiable)

Before proposing or implementing changes, keep these invariants in mind:

1. **Local by design:** Never add telemetry, crash reporting, background update checks, or remote fonts. The only network code is the optional component download (`src-tauri/src/components/net.rs`): it runs in the separate `--pf-component` process, only after the user confirms, and only against the pinned host. Do not use HTTP client crates (`reqwest`, `ureq`, `hyper`, etc.) anywhere else; a test enforces this. Never bundle or mirror Cisco's OpenH264 binary.
2. **Bundled converters:** Users must never be asked to install FFmpeg, LAME, an office program, or external CLI tools.
3. **Source safety:** Never modify input files, never overwrite existing outputs, and always clean up partial temporary files on failure, timeout, or cancellation.
4. **Worker isolation:** Untrusted file decoding/encoding runs in a subprocess (`--pf-worker`, or `pf-ffmpeg` alone for thumbnails), never directly inside the main UI process.
5. **Privacy in errors:** Error codes sent to the UI must never include local file paths or file contents.
6. **Bilingual UI:** Every user-facing string must be updated in both `src/i18n/en.json` and `src/i18n/tr.json`.

## Development Workflow

1. **Start with a failing test:** Every bug fix or new conversion behavior should begin with the smallest test reproducing the issue or specifying the behavior.
2. **Use synthetic test fixtures only:** Never commit personal photos, videos, private documents, or files with personal EXIF/GPS/author metadata. Document every fixture's origin in `crates/pf-convert/tests/fixtures/README.md`.
3. **Keep licenses in sync:** If you add, remove, or upgrade any Cargo or npm dependency, run:
   ```sh
   python3 scripts/gen-licenses.py --write
   ```
   Run `scripts/gen-licenses.py --check` locally before submitting changes.
4. **Evaluate new dependencies carefully:** Check license compatibility (no GPL/AGPL; no static LGPL in the main binary), repository age, `build.rs`, `unsafe` usage, and fuzz/corrupt-file resilience.
5. **Run the full check suite before opening a PR:**
   ```sh
   scripts/check.sh
   ```
   On machines with a supported GPU, you can also run `PF_TEST_GPU=1 scripts/check.sh`.

## Commit & Pull Request Guidelines

- Keep commits focused with concise English commit messages explaining *what* changed and *why*.
- Fill out `.github/PULL_REQUEST_TEMPLATE.md` when opening a PR.
- Do not include personal file paths, usernames, or private logs in PR descriptions or screenshots.

## Licensing

By submitting a contribution, you agree that your contribution is dual-licensed under the project's **MIT OR Apache-2.0** license (see `LICENSE-MIT` and `LICENSE-APACHE`), without any additional terms or conditions.

---

# Katkıda Bulunma (Özet)

- Uygulamaya otomatik ağ erişimi ya da telemetri eklemeyin. Ağa çıkan tek kod isteğe bağlı bileşen indirmesidir (`components/net.rs`, ayrı süreç, kullanıcı onayıyla, sabit adres); HTTP istemcisini başka yerde kullanmayın. Cisco'nun OpenH264 ikilisini pakete ya da depoya koymayın.
- Her hata düzeltmesi ve davranış değişikliği için önce başarısız olan en küçük testi yazın; testlerde yalnızca sentetik, kişisel meta veri içermeyen örnek dosyalar kullanın.
- Arayüz metinlerini `src/i18n/tr.json` ve `src/i18n/en.json` dosyalarında birlikte güncelleyin.
- Bağımlılık değiştiğinde `python3 scripts/gen-licenses.py --write` çalıştırın.
- PR göndermeden önce `scripts/check.sh` kontrolünün geçtiğini doğrulayın.
- Gönderilen katkılar projenin **MIT OR Apache-2.0** çift lisansı altında sunulur.
