/*
 * Pathfinder OpenH264 ara katmanı (SPDX-License-Identifier: MIT OR Apache-2.0).
 *
 * pf-ffmpeg Cisco'nun OpenH264 kodunu İÇERMEZ. FFmpeg'in libopenh264 kodlayıcısı derleme
 * anında yalnızca WelsCreateSVCEncoder / WelsDestroySVCEncoder (ve configure denetimi için
 * WelsGetCodecVersion) işlevlerini ister; kodlayıcıyla geri kalan bütün iletişim bu işlevlerin
 * verdiği işlev tablosu üzerinden yürür. Bu dosya o işlevleri sağlar ve gerçek kodlayıcıyı,
 * kullanıcının Cisco'dan kendi indirdiği resmi ikiliden çalışma anında yükler.
 *
 * Yükleme yalnızca uygulamanın hazırladığı dosya tanıtıcısından yapılır (PF_OPENH264_FD): işçi
 * süreci ikiliyi mühürlü bir memfd'ye kopyalayıp SHA-256'sını orada doğrular, bu tanıtıcıyı
 * ffmpeg'e devreder. Yol, PATH ya da LD_LIBRARY_PATH ile arama yapılmaz. Tanıtıcı yoksa,
 * yükleme başarısızsa ya da kütüphanenin sürümü derlendiği başlıklarla (ABI) uyuşmuyorsa
 * kodlayıcı açılmaz ("Unable to create encoder"); ffmpeg'in geri kalanı etkilenmez.
 *
 * Kod çözücü taraf (WelsCreateDecoder) hiç kullanılmaz: pf-ffmpeg H.264'ü kendi çözücüsüyle
 * çözer ve libopenh264 çözücüsü --disable-decoder=libopenh264 ile kapalıdır.
 */
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>

#include <wels/codec_api.h>
#include <wels/codec_ver.h>

typedef int (*create_fn)(ISVCEncoder **);
typedef void (*destroy_fn)(ISVCEncoder *);
typedef void (*version_ex_fn)(OpenH264Version *);

static pthread_once_t once = PTHREAD_ONCE_INIT;
static create_fn real_create;
static destroy_fn real_destroy;

static void load(void)
{
    const char *fd = getenv("PF_OPENH264_FD");
    char path[64];
    char *end;
    long n;
    void *h;
    version_ex_fn version_ex;
    OpenH264Version v = {0, 0, 0, 0};

    if (!fd || !*fd)
        return;
    n = strtol(fd, &end, 10);
    if (*end != '\0' || n < 3 || n > 4096)
        return;
    snprintf(path, sizeof path, "/proc/self/fd/%ld", n);
    h = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!h) {
        fputs("pf-openh264: OpenH264 bileşeni yüklenemedi\n", stderr);
        return;
    }
    version_ex = (version_ex_fn)dlsym(h, "WelsGetCodecVersionEx");
    if (version_ex)
        version_ex(&v);
    if (!version_ex || v.uMajor != OPENH264_MAJOR || v.uMinor != OPENH264_MINOR) {
        fputs("pf-openh264: OpenH264 sürümü uyumsuz\n", stderr);
        dlclose(h);
        return;
    }
    real_create = (create_fn)dlsym(h, "WelsCreateSVCEncoder");
    real_destroy = (destroy_fn)dlsym(h, "WelsDestroySVCEncoder");
    if (!real_create || !real_destroy) {
        real_create = NULL;
        real_destroy = NULL;
        dlclose(h);
    }
    /* Başarılıysa kütüphane süreç sonuna dek açık kalır. */
}

int WelsCreateSVCEncoder(ISVCEncoder **encoder)
{
    pthread_once(&once, load);
    if (!real_create) {
        *encoder = NULL;
        return 1;
    }
    return real_create(encoder);
}

void WelsDestroySVCEncoder(ISVCEncoder *encoder)
{
    pthread_once(&once, load);
    if (real_destroy && encoder)
        real_destroy(encoder);
}

/* Yalnızca FFmpeg'in configure denetimi için; çalışma anında çağrılmaz. */
OpenH264Version WelsGetCodecVersion(void)
{
    OpenH264Version v = {OPENH264_MAJOR, OPENH264_MINOR, OPENH264_REVISION, OPENH264_RESERVED};
    return v;
}

void WelsGetCodecVersionEx(OpenH264Version *v)
{
    *v = WelsGetCodecVersion();
}

long WelsCreateDecoder(ISVCDecoder **decoder)
{
    *decoder = NULL;
    return 1;
}

void WelsDestroyDecoder(ISVCDecoder *decoder)
{
    (void)decoder;
}
