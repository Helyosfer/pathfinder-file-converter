#!/usr/bin/env python3
"""Linux video işçisi duman testi. Sistem ffprobe'u ve ffmpeg'i gerekir (yalnızca ölçüm için).

Kullanım:
  test-video-worker.py UYGULAMA KAYNAK KIP [--device YOL] [--timing] [--jobs N --repeat R --warmup W]
  test-video-worker.py --make-vfr DOSYA.mkv [--size 1920x1080]
  test-video-worker.py --self-test

KAYNAK tek video akışlı FFV1 ya da AV1 MKV olmalı (kopya değil, yeniden kodlama zorlansın).

Kipler ikiye ayrılır:
  probe        Uygulamanın kendi seçimi: işçiye `gpu_probe` sorulur, dönen kart kullanılır. Sıra
               NVENC, sonra render düğümleri üzerinden VAAPI, sonra Vulkan'dır; ilk çalışan kazanır.
               Birden çok kartı olan makinede bu kip yalnızca o kartı sınar.
  API-ÜRETİCİ  Seçimi test yapar, `gpu_probe` çağrılmaz:
    nvenc-NVIDIA            Render düğümü kullanılmaz; FFmpeg'in NVENC'te ilk bulduğu kart.
    vaapi-AMD, vaapi-Intel  Render düğümü ister. Düğüm numarası makineye göre değişir: üretici
                            kimliğinden (/sys/class/drm/renderD*/device/vendor) bulunur. Aynı
                            üreticiden birden çok kart varsa --device zorunludur.
    vulkan-AMD, vulkan-Intel, vulkan-NVIDIA
                            Kart Vulkan sürücüsüne üretici adıyla seçtirilir; düğüm yolu kullanılmaz.
  cpu, no-device, fallback  CPU yolu: ayar kapalı, aygıt yok, donanım hatasından sonra dönüş.

--jobs N aynı kaynağın N kopyasını N işçiyle aynı anda çevirir. İşçiler tek bir özel çalışma dizinini,
yani aynı GPU kilidini paylaşır: donanım sırası gerçek uygulamadaki gibi sınanır.

CPU'da H.264 (cpu, no-device, fallback) isteğe bağlı OpenH264 bileşenini ister: PF_TEST_OPENH264
Cisco'nun resmî libopenh264-2.7.0-linux64.8.so dosyasını göstermeli. Yoksa bu kipler `needsH264`
yanıtını ve geride dosya kalmadığını doğrular."""
import argparse
import concurrent.futures
import contextlib
import hashlib
import io
import json
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time

Path = pathlib.Path
VENDORS = {"0x1002": "AMD", "0x8086": "Intel", "0x10de": "NVIDIA"}
EXPLICIT = ["nvenc-NVIDIA", "vaapi-AMD", "vaapi-Intel", "vulkan-AMD", "vulkan-Intel", "vulkan-NVIDIA"]
# Zaman damgası payı: kapsayıcıların 1 ms'lik yuvarlaması (MKV) iki uçta en çok bu kadar oynatır.
TICK = 0.0015


class Fail(RuntimeError):
    pass


def check(ok, message):
    if not ok:
        raise Fail(message)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(block)
    return digest.digest()


def ffprobe(path, *args):
    return json.loads(subprocess.check_output(["ffprobe", "-v", "error", *args, "-of", "json", str(path)]))


def probe(path):
    return ffprobe(path, "-select_streams", "v:0", "-count_frames", "-show_entries",
                   "stream=width,height,nb_read_frames,codec_name:stream_tags=encoder")["streams"][0]


# ------------------------------------------------------------------ yalıtım
# İşçi (ve onun başlattığı pf-ffmpeg) yeni, yalnızca bu kullanıcının okuyabildiği (0700) bir test
# kökünde çalışır. HOME, bütün XDG kökleri, TMPDIR ve PF_DATA_DIR oraya yönlendirilir. Hata ayıklama
# derlemesi PF_DATA_DIR'e, yayın derlemesi XDG_DATA_HOME'a uyar; ikisi aynı yeri gösterir, böylece hangi
# ikili verilirse verilsin gerçek ~/.local/share/pathfinder'a dokunulmaz.
# XDG_RUNTIME_DIR de köktedir: GPU kilidi orada durur. Grafik oturumunun dizini kullanılmaz ve
# değiştirilmez; aynı koşudaki bütün işçiler bu tek dizini paylaşır (ayrı dizinler ayrı kilit demektir
# ve sırayı sınamadan geçirirdi). Kök iş bitince silinir.
_ROOT = None


def make_test_root():
    global _ROOT
    if _ROOT is None:
        _ROOT = tempfile.TemporaryDirectory(prefix="pf-test-root-")
        root = Path(_ROOT.name)
        root.chmod(0o700)
        for d in ("home", "data", "config", "cache", "state", "tmp", "runtime"):
            (root / d).mkdir(mode=0o700)
    return Path(_ROOT.name)


def cleanup_test_root():
    global _ROOT
    if _ROOT is not None:
        _ROOT.cleanup()
        _ROOT = None


def isolated_env():
    root = make_test_root()
    return dict(
        os.environ,
        HOME=str(root / "home"),
        XDG_DATA_HOME=str(root / "data"),
        XDG_CONFIG_HOME=str(root / "config"),
        XDG_CACHE_HOME=str(root / "cache"),
        XDG_STATE_HOME=str(root / "state"),
        XDG_RUNTIME_DIR=str(root / "runtime"),
        TMPDIR=str(root / "tmp"),
        PF_DATA_DIR=str(root / "data" / "pathfinder"),
    )


def leftover_journals():
    d = make_test_root() / "data" / "pathfinder" / "gecici"
    return sorted(p.name for p in d.glob("*.kayit")) if d.exists() else []


def leftover_processes():
    """Bu test kökünün ortamıyla hâlâ çalışan süreçler (işçi ve onun pf-ffmpeg'i)."""
    mark = ("HOME=" + str(make_test_root() / "home")).encode()
    found = []
    for p in Path("/proc").glob("[0-9]*"):
        try:
            if mark in (p / "environ").read_bytes().split(b"\0"):
                found.append(int(p.name))
        except OSError:
            continue
    return found


def check_nothing_left():
    check(not leftover_journals(), f"Temp-file journal left after a finished job: {leftover_journals()}")
    check(not leftover_processes(), f"Processes left after a finished job: {leftover_processes()}")


def worker(binary, job, times=None):
    """İşçiyi çalıştırır, satırlarını döndürür. `times` verilirse her satırın geliş anı eklenir."""
    p = subprocess.Popen([str(binary), "--pf-worker"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, text=True, env=isolated_env())
    killer = None
    try:
        import threading
        killer = threading.Timer(900, p.kill)
        killer.start()
        p.stdin.write(json.dumps(job) + "\n")
        p.stdin.close()
        rows = []
        for row in p.stdout:
            if row.strip():
                rows.append(json.loads(row))
                if times is not None:
                    times.append(time.monotonic())
        check(p.wait() == 0, f"Worker exit code {p.returncode}")
        return rows
    finally:
        if killer:
            killer.cancel()
        if p.poll() is None:
            p.kill()
            p.wait()


# ------------------------------------------------------------------ aygıt seçimi
def render_nodes(vendor, sysfs=Path("/sys/class/drm")):
    """Üreticinin render düğümleri, numara sırasıyla."""
    out = []
    for node in sorted(sysfs.glob("renderD*"), key=lambda p: (len(p.name), p.name)):
        try:
            found = VENDORS.get((node / "device/vendor").read_text().strip())
        except OSError:
            continue
        if found == vendor:
            out.append("/dev/dri/" + node.name)
    return out


def explicit_gpu(mode, device=None, sysfs=Path("/sys/class/drm")):
    """`API-ÜRETİCİ` kipinin işçiye verilecek kart bilgisi."""
    api, vendor = mode.split("-")
    if api != "vaapi":
        why = "NVENC uses FFmpeg's first NVIDIA card" if api == "nvenc" else "Vulkan is selected by vendor name"
        check(device is None, f"--device has no effect with {mode}: {why}")
        return dict(api=api, device=None, name=vendor)
    nodes = render_nodes(vendor, sysfs)
    if device is not None:
        check(device in nodes, f"{device} is not a render node of {vendor}; found: {nodes or 'none'}")
        return dict(api=api, device=device, name=vendor)
    check(nodes, f"No {vendor} render node on this machine")
    check(len(nodes) == 1, f"Several {vendor} render nodes, choose one with --device: {nodes}")
    return dict(api=api, device=nodes[0], name=vendor)


# ------------------------------------------------------------------ zamanlama
# MP4'te üç ayrı "süre" vardır ve karıştırılmamalıdır:
#  - Kare zamanı (PTS) ve kareler arası aralık: izleyicinin gördüğü. Denetlenen budur.
#  - Gösterim sonu: düzenleme listesi (elst) ve mvhd. Son karenin PTS'i + süresi. Denetlenen budur.
#  - stts: çözme sırasındaki (DTS) aralıklar. ffprobe'un paket süresi ve akış süresi buradan gelir.
#    B-kare varken son paketin "süresi" son karenin gösterim süresi değildir, toplamı da gösterim
#    sonundan kısadır. Yalnızca bilgi olarak yazılır; kare kaybı sayılmaz.
def mp4_boxes(data, start, end, path=""):
    while start + 8 <= end:
        size, kind = struct.unpack(">I4s", data[start:start + 8])
        head = 8
        if size == 1:
            size, head = struct.unpack(">Q", data[start + 8:start + 16])[0], 16
        elif size == 0:
            size = end - start
        if size < head:
            return
        name = path + kind.decode("latin1")
        yield name, start + head, min(start + size, end)
        if kind in (b"moov", b"trak", b"mdia", b"edts"):
            yield from mp4_boxes(data, start + head, min(start + size, end), name + "/")
        start += size


def mp4_video_end(path):
    """Video izinin düzenleme listesindeki gösterim sonu (sn)."""
    data = path.read_bytes()
    scale, tracks = None, []
    for name, s, _ in mp4_boxes(data, 0, len(data)):
        wide = data[s] == 1
        if name == "moov/mvhd":
            scale = struct.unpack(">I", data[s + (20 if wide else 12):][:4])[0]
        elif name == "moov/trak":
            tracks.append({})
        elif name == "moov/trak/edts/elst":
            count, step = struct.unpack(">I", data[s + 4:s + 8])[0], 20 if wide else 12
            tracks[-1]["end"] = sum(struct.unpack(">Q" if wide else ">I", data[s + 8 + i * step:][:8 if wide else 4])[0]
                                    for i in range(count))
        elif name == "moov/trak/mdia/hdlr":
            tracks[-1]["kind"] = data[s + 8:s + 12]
    ends = [t["end"] for t in tracks if t.get("kind") == b"vide" and "end" in t]
    check(scale and len(ends) == 1, "Output has no single video track with an edit list")
    return ends[0] / scale


def frame_times(path):
    """Gösterim sırasındaki kare zamanları (ilk kare 0) ve son karenin ffprobe'a göre süresi."""
    frames = ffprobe(path, "-select_streams", "v:0", "-show_entries", "frame=pts_time,duration_time")["frames"]
    pts = [float(f["pts_time"]) for f in frames]
    return [t - pts[0] for t in pts], float(frames[-1].get("duration_time", 0)), pts[0]


# Kare kimliği: --make-vfr üst şeride kare numarasını 8 blokluk ikili kod olarak yazar. Kayıplı
# kodlamadan ve yeniden boyutlandırmadan sağ çıkar; eksik, yinelenen ve yer değiştiren kareyi bulur.
def frame_ids(path):
    raw = subprocess.check_output([
        "ffmpeg", "-v", "error", "-i", str(path), "-map", "0:v:0", "-fps_mode", "passthrough", "-vf",
        "crop=iw:ih/8:0:0,scale=8:1:flags=area,format=gray", "-f", "rawvideo", "-"])
    return [sum((raw[i + b] > 127) << b for b in range(8)) for i in range(0, len(raw), 8)]


def click_time(path):
    """Ses izindeki tek tıkın, ilk video karesine göre zamanı (sn)."""
    raw = subprocess.check_output(["ffmpeg", "-v", "error", "-i", str(path), "-map", "0:a:0", "-af",
                                   "aresample=48000:async=1:first_pts=0", "-ac", "1", "-f", "s16le", "-"])
    samples = memoryview(raw).cast("h")
    peak = max(max(samples), -min(samples))
    check(peak > 3000, "No click in the audio track")
    first = next(i for i, v in enumerate(samples) if abs(v) >= peak / 2)
    return first / 48000


def has_audio(path):
    return bool(ffprobe(path, "-select_streams", "a:0", "-show_entries", "stream=index")["streams"])


def check_timing(src, out):
    want, last, zero = frame_times(src)
    got, naive_last, out_zero = frame_times(out)
    check(len(want) == len(got), f"Frame count: source {len(want)}, output {len(got)}")
    check(all(b > a for a, b in zip(got, got[1:])), "Output frame times are not strictly increasing")
    worst = max(abs(a - b) for a, b in zip(want, got))
    check(worst <= TICK, f"Frame time differs from the source by {worst * 1000:.3f} ms")
    gaps = lambda t: [b - a for a, b in zip(t, t[1:])]
    gap = max((abs(a - b) for a, b in zip(gaps(want), gaps(got))), default=0)
    check(gap <= 2 * TICK, f"Frame interval differs from the source by {gap * 1000:.3f} ms")
    end, want_end = mp4_video_end(out), want[-1] + last
    check(abs(end - out_zero - want_end) <= 2 * TICK,
          f"Presentation ends at {end - out_zero:.4f} s, source at {want_end:.4f} s")
    ids = frame_ids(src)
    known = ids == [i % 256 for i in range(len(want))]
    if known:
        seen = frame_ids(out)
        wrong = [i for i, (a, b) in enumerate(zip(ids, seen)) if a != b]
        check(len(seen) == len(ids) and not wrong,
              f"Frame identity: {len(seen)}/{len(ids)} frames, first wrong at {wrong[:1]}")
    report = dict(frames=len(got), max_pts_diff_ms=round(worst * 1000, 3), max_gap_diff_ms=round(gap * 1000, 3),
                  last_pts=round(got[-1], 4), presentation_end=round(end - out_zero, 4), source_end=round(want_end, 4),
                  identity="checked" if known else "source has no frame codes",
                  info_dts_based=dict(last_packet_duration=round(naive_last, 4), stream_duration=float(
                      ffprobe(out, "-select_streams", "v:0", "-show_entries", "stream=duration")["streams"][0]["duration"])))
    if known and has_audio(src):
        check(has_audio(out), "Audio track missing")
        a, b = click_time(src) - zero, click_time(out) - out_zero
        check(abs(a - b) <= 0.005, f"Audio moved by {(b - a) * 1000:.1f} ms against the video")
        report["audio_shift_ms"] = round((b - a) * 1000, 2)
    return report


def make_vfr(path, size="640x360"):
    """120 benzersiz kareli, gerçekten değişken kare hızlı sentetik kaynak: 60 fps, 12 fps, 33 fps.
    Ses: 3 sn'de tek tık (video ile hizası ölçülür)."""
    check(not path.exists(), "Output exists")
    times = "if(lt(N,40),N*17,if(lt(N,80),680+(N-40)*83,4000+(N-80)*30))"
    code = "if(lt(Y,H/8),if(mod(floor(N/pow(2,floor(X*8/W))),2),235,16),lum(X,Y))"
    subprocess.run([
        "ffmpeg", "-v", "error", "-n", "-f", "lavfi", "-i",
        f"testsrc2=s={size}:r=60:d=2,format=yuv420p,geq=lum='{code}':cb='if(lt(Y,H/16),128,cb(X,Y))':"
        f"cr='if(lt(Y,H/16),128,cr(X,Y))',settb=1/1000,setpts='{times}'",
        "-f", "lavfi", "-i", "aevalsrc='if(between(t,3,3.02),0.8*sin(2*PI*1000*t),0)':s=48000:d=5.186",
        "-fps_mode", "passthrough", "-enc_time_base:v", "1/1000", "-c:v", "ffv1", "-c:a", "pcm_s16le",
        str(path)], check=True)


# ------------------------------------------------------------------ koşu
def choose(binary, mode, device):
    """Kart, ayar ve beklenen kodlayıcı."""
    if mode in ("cpu", "no-device", "probe", "fallback"):
        check(device is None, f"--device has no effect with {mode}")
    if mode == "cpu":
        return None, "off", "libopenh264"
    if mode == "fallback":
        return dict(api="vaapi", device="/dev/dri/renderD99999", name="AMD"), "on", "libopenh264"
    if mode in ("no-device", "probe"):
        last = worker(binary, {"op": "gpu_probe"})[-1]
        check("gpu" in last, f"GPU probe failed: {last}")
        if mode == "no-device":
            check(last["gpu"] is None, "Hardware detected. Use cpu to force CPU or isolate devices")
            return None, "auto", "libopenh264"
        check(last["gpu"], "No hardware encoder detected")
        return last["gpu"], "on", "h264_" + last["gpu"]["api"]
    gpu = explicit_gpu(mode, device)
    return gpu, "on", "h264_" + gpu["api"]


def convert_once(binary, src, dest, gpu, hw_video, openh264=None):
    job = dict(op="convert", src=str(src), to="mp4", out_dir=str(dest), hw_video=hw_video, gpu=gpu)
    if openh264:
        job["openh264"] = openh264
    times, start = [], time.monotonic()
    events = worker(binary, job, times)
    return events, times, time.monotonic() - start


def check_output(events, dest, ref, expected, mode):
    check(events and isinstance(events[-1], dict) and "done" in events[-1], f"Job failed: {events[-2:]}")
    output, = map(Path, events[-1]["done"]["files"])
    check(output.parent == Path(dest), "Output in an unexpected folder")
    info = probe(output)
    encoder = info.get("tags", {}).get("encoder", "")
    check(info["codec_name"] == "h264" and encoder.endswith(expected), f"Expected {expected}, got {info}")
    check(all(ref[k] == info[k] for k in ("width", "height", "nb_read_frames")),
          f"Geometry/frame mismatch: {ref}, {info}")
    started = events.count("gpuStarted")
    if mode in ("cpu", "no-device"):
        check(started == 0, "Unexpected GPU signal")
    else:
        check(started == 1, "Missing or duplicate GPU signal")
    return output, info


def run(binary, src, mode, device, timing):
    ref = probe(src)
    check(ref["codec_name"] in ("ffv1", "av1"), "Use an FFV1 or AV1 fixture to force transcoding")
    digest = sha256(src)
    gpu, hw_video, expected = choose(binary, mode, device)
    # CPU H.264 (libopenh264) isteğe bağlı bileşen ister; GPU kodlayıcıları istemez.
    needs_h264 = expected == "libopenh264"
    openh264 = os.environ.get("PF_TEST_OPENH264") or None
    openh264 = str(Path(openh264).resolve(strict=True)) if needs_h264 and openh264 else None
    with tempfile.TemporaryDirectory(prefix="pf-video-") as dest:
        events, _, seconds = convert_once(binary, src, dest, gpu, hw_video, openh264)
        if needs_h264 and not openh264:
            check(events and events[-1] == {"failed": "needsH264"},
                  f"Expected needsH264 without the component, got {events[-2:]}")
            check(not list(Path(dest).iterdir()), "Output or partial files left without the component")
            check(events.count("gpuStarted") == (1 if mode == "fallback" else 0), "Wrong number of GPU signals")
            report = dict(mode=mode, failed="needsH264", gpu_events=events.count("gpuStarted"))
            print(f"ATLANDI (PF_TEST_OPENH264 yok): {mode} H.264 kodlaması; needsH264 doğrulandı",
                  file=sys.stderr, flush=True)
        else:
            output, info = check_output(events, dest, ref, expected, mode)
            check(list(Path(dest).iterdir()) == [output], "Unexpected output or partial files")
            report = dict(mode=mode, gpu=gpu, seconds=round(seconds, 3), bytes=output.stat().st_size,
                          gpu_events=events.count("gpuStarted"), video=info)
            if timing:
                report["timing"] = check_timing(src, output)
        check(sha256(src) == digest, "Input changed")
        check_nothing_left()
        print(json.dumps(report), flush=True)


def gpu_overlap(spans):
    """Aynı anda iki işin GPU'da göründüğü en uzun süre (sn)."""
    spans = sorted(spans)
    return max((a[1] - b[0] for a, b in zip(spans, spans[1:])), default=0)


def run_group(binary, src, mode, device, jobs, repeat, warmup):
    """`jobs` işçi aynı anda, aynı çalışma dizininde. Süre yalnızca bütün işler başarılıysa yazılır."""
    ref = probe(src)
    check(ref["codec_name"] in ("ffv1", "av1"), "Use an FFV1 or AV1 fixture to force transcoding")
    digest = sha256(src)
    gpu, hw_video, expected = choose(binary, mode, device)
    check(expected.startswith("h264_"), "--jobs tests the GPU queue: use probe or an API-VENDOR mode")
    # Kök havuzdan önce kurulur: aynı anda başlayan işçiler yoksa ayrı kökler, yani ayrı GPU kilitleri alır.
    make_test_root()
    total = passed = 0
    for n in range(-warmup, repeat):
        with tempfile.TemporaryDirectory(prefix="pf-video-") as t:
            inputs = Path(t) / "in"
            dest = Path(t) / "out"
            inputs.mkdir()
            dest.mkdir()
            copies = []
            for i in range(jobs):
                copies.append(inputs / f"is-{i + 1}{src.suffix}")
                shutil.copyfile(src, copies[-1])
            start = time.monotonic()
            with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
                results = list(pool.map(lambda c: convert_once(binary, c, dest, gpu, hw_video), copies))
            wall = time.monotonic() - start
            errors, spans, outputs = [], [], []
            for events, times, _ in results:
                try:
                    outputs.append(check_output(events, dest, ref, expected, mode)[0])
                    spans.append((times[events.index("gpuStarted")], times[-1]))
                except Fail as e:
                    errors.append(str(e))
            check(sorted(dest.iterdir()) == sorted(outputs), "Unexpected output or partial files")
            check(all(sha256(c) == digest for c in copies), "Input changed")
            check_nothing_left()
            ok = len(outputs)
            row = dict(round="warmup" if n < 0 else n + 1, jobs=jobs, passed=ok, errors=errors,
                       waited=sum("gpuWaiting" in e for e, _, _ in results))
            if ok == jobs:
                row["wall_seconds"] = round(wall, 3)
                # Yuva, "done" satırından hemen önce bırakılır; kısa örtüşme satırın gecikmesidir.
                over = gpu_overlap(spans)
                row["gpu_overlap_seconds"] = round(max(over, 0), 3)
                check(over < 1, f"Two jobs were on the GPU at the same time for {over:.1f} s")
            print(json.dumps(row), flush=True)
            if n >= 0:
                total, passed = total + jobs, passed + ok
    print(json.dumps(dict(mode=mode, jobs=jobs, repeat=repeat, passed=passed, total=total)), flush=True)
    check(passed == total, f"{passed}/{total} jobs passed")


# ------------------------------------------------------------------ öz-test (--self-test)
# Ağsız, uygulama ikilisi, ffprobe ve ekran kartı gerektirmez. Sahte işçi, kendisinin ve alt sürecinin
# gördüğü ortamı yazar; istenirse bilerek defter kaydı ya da süreç bırakır (denetimin yakaladığı görülür).
FAKE_WORKER = r"""
import json, os, pathlib, subprocess, sys
job = json.loads(sys.stdin.readline())
child = subprocess.run([sys.executable, "-c",
    "import json,os;print(json.dumps(dict(os.environ)))"], capture_output=True, text=True, check=True)
base = os.environ.get("XDG_DATA_HOME") or os.path.join(os.environ["HOME"], ".local/share")
data = pathlib.Path(base) / "pathfinder" / "gecici"
data.mkdir(parents=True, exist_ok=True)
(data / "isci-buradaydi").write_text("x")
if job.get("leave") == "journal":
    (data / "sentetik.kayit").write_text("bilerek")
if job.get("leave") == "process":
    subprocess.Popen(["sleep", "60"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                     stderr=subprocess.DEVNULL, start_new_session=True)
pathlib.Path(os.environ["PF_SELFTEST_REPORT"]).write_text(json.dumps(
    dict(worker=dict(os.environ), child=json.loads(child.stdout))))
print(json.dumps({"gpu": None}), flush=True)
"""


def refuses(f, *args):
    try:
        f(*args)
    except Fail as e:
        return str(e)
    raise AssertionError(f"{f.__name__}{args} reddedilmeliydi")


def self_test_devices(t):
    """Düğüm numarası makineye göre değişir: masaüstünde D128 AMD, D129 NVIDIA; başka makinede tersi."""
    def drm(name, *vendors):
        for i, v in enumerate(vendors):
            d = t / name / f"renderD{128 + i}" / "device"
            d.mkdir(parents=True)
            (d / "vendor").write_text(v + "\n")
        (t / name).mkdir(exist_ok=True)
        return t / name
    desk, swapped = drm("masaustu", "0x1002", "0x10de"), drm("ters", "0x10de", "0x1002")
    two, none = drm("iki-amd", "0x1002", "0x1002"), drm("bos")
    assert explicit_gpu("vaapi-AMD", None, desk)["device"] == "/dev/dri/renderD128"
    assert explicit_gpu("vaapi-AMD", None, swapped)["device"] == "/dev/dri/renderD129"
    assert explicit_gpu("vaapi-AMD", "/dev/dri/renderD129", two)["device"] == "/dev/dri/renderD129"
    assert "--device" in refuses(explicit_gpu, "vaapi-AMD", None, two)
    assert "No AMD" in refuses(explicit_gpu, "vaapi-AMD", None, none)
    # Başka üreticinin düğümü verilirse sessizce yanlış kart sınanmaz.
    assert "not a render node of AMD" in refuses(explicit_gpu, "vaapi-AMD", "/dev/dri/renderD129", desk)
    for mode, name in (("vulkan-AMD", "AMD"), ("vulkan-NVIDIA", "NVIDIA"), ("nvenc-NVIDIA", "NVIDIA")):
        assert explicit_gpu(mode, None, none) == dict(api=mode.split("-")[0], device=None, name=name)
        refuses(explicit_gpu, mode, "/dev/dri/renderD128", desk)


def self_test_boxes(t):
    """Gösterim sonu yalnızca video izinin düzenleme listesinden okunur."""
    box = lambda kind, body: struct.pack(">I4s", 8 + len(body), kind) + body
    trak = lambda kind, end: box(b"trak", box(b"edts", box(b"elst", struct.pack(">IIIiI", 0, 1, end, 544, 65536)))
                                 + box(b"mdia", box(b"hdlr", bytes(8) + kind + bytes(12))))
    mvhd = box(b"mvhd", struct.pack(">IIIII", 0, 0, 0, 1000, 5235))
    p = t / "kutu.mp4"
    p.write_bytes(box(b"ftyp", b"isom") + box(b"moov", mvhd + trak(b"soun", 5235) + trak(b"vide", 5184)))
    assert mp4_video_end(p) == 5.184
    p.write_bytes(box(b"moov", mvhd + trak(b"soun", 5235)))
    refuses(mp4_video_end, p)


def self_test_group(t):
    """--jobs: işçiler aynı anda başlasa da test kökü ve çalışma dizini (GPU kilidi) tektir.

    Kök kurulumu bilerek yavaşlatılır ve işçiler birlikte bırakılır: kök havuzdan önce kurulmazsa her
    işçi kendi kökünü kurar ve test her seferinde kalır."""
    jobs, seen, real = 4, [], tempfile.TemporaryDirectory
    together = threading.Barrier(jobs)
    src = t / "kaynak.mkv"
    src.write_bytes(b"sentetik")

    class SlowRoot(real):
        def __init__(self, *a, **k):
            if k.get("prefix") == "pf-test-root-":
                time.sleep(0.1)
            super().__init__(*a, **k)

    def convert(binary, copy, dest, gpu, hw_video):
        together.wait(10)
        seen.append(isolated_env()["XDG_RUNTIME_DIR"])
        out = Path(dest) / (copy.stem + ".mp4")
        out.write_bytes(b"x")
        n = int(copy.stem.split("-")[1])
        return ["gpuStarted", str(out)], [n, n + 0.5], 0.5

    fakes = dict(probe=lambda p: {"codec_name": "av1"}, choose=lambda b, m, d: (None, "auto", "h264_nvenc"),
                 convert_once=convert, check_output=lambda ev, *a: (Path(ev[-1]), None))
    saved = {k: globals()[k] for k in fakes}
    assert _ROOT is None, "öz-test temiz başlamadı"
    try:
        globals().update(fakes)
        tempfile.TemporaryDirectory = SlowRoot
        with contextlib.redirect_stdout(io.StringIO()):
            run_group(t / "yok", src, "nvenc-NVIDIA", None, jobs, repeat=1, warmup=0)
    finally:
        globals().update(saved)
        tempfile.TemporaryDirectory = real
        cleanup_test_root()
    assert len(seen) == jobs and len(set(seen)) == 1, f"işçiler {len(set(seen))} ayrı çalışma dizini aldı"


def self_test():
    keys = ("HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME",
            "XDG_RUNTIME_DIR", "TMPDIR", "PF_DATA_DIR")
    assert round(gpu_overlap([(0, 5), (4.99, 9)]), 2) == 0.01 and gpu_overlap([(0, 5), (1, 6)]) == 4
    with tempfile.TemporaryDirectory(prefix="pf-vw-selftest-") as t:
        t = Path(t)
        self_test_devices(t / "drm")
        self_test_boxes(t)
        self_test_group(t)
        fake_home = t / "sahte-kullanici"
        real_data = fake_home / ".local/share/pathfinder"
        real_data.mkdir(parents=True)
        session = fake_home / "oturum-calisma"
        session.mkdir(mode=0o700)
        marker = real_data / "isaret"
        marker.write_bytes(b"dokunulmamali")
        before = sorted(str(p.relative_to(fake_home)) for p in fake_home.rglob("*"))
        fake = t / "sahte-isci"
        fake.write_text("#!" + sys.executable + "\n" + FAKE_WORKER)
        fake.chmod(0o700)
        report = t / "rapor.json"
        saved = {k: os.environ.get(k) for k in keys + ("PF_SELFTEST_REPORT",)}
        try:
            # Dışarıdaki ortam gerçek bir kullanıcınınki gibi: HOME ve oturumun çalışma dizini sahte
            # kullanıcıda, öteki XDG değişkenleri yok.
            for k in keys:
                os.environ.pop(k, None)
            os.environ["HOME"] = str(fake_home)
            os.environ["XDG_RUNTIME_DIR"] = str(session)
            os.environ["PF_SELFTEST_REPORT"] = str(report)
            root = make_test_root()
            try:
                shared = set()
                for _ in range(2):
                    assert worker(fake, {"op": "gpu_probe"}) == [{"gpu": None}]
                    seen = json.loads(report.read_text())
                    for who in ("worker", "child"):
                        env = seen[who]
                        for k in keys:
                            v = env.get(k)
                            assert v and Path(v).is_absolute(), f"{who}: {k} yok"
                            assert Path(v).resolve().is_relative_to(root.resolve()), f"{who}: {k} test kökü dışında"
                            assert not Path(v).resolve().is_relative_to(fake_home.resolve()), f"{who}: {k} kullanıcı dizininde"
                        shared.add(env["XDG_RUNTIME_DIR"])
                assert len(shared) == 1, "aynı koşudaki işçiler çalışma dizinini paylaşmıyor"
                for d in (root, Path(shared.pop())):
                    assert oct(d.stat().st_mode & 0o777) == "0o700", f"{d.name} özel değil"
                assert os.environ["XDG_RUNTIME_DIR"] == str(session), "oturumun çalışma dizini değişti"
                assert (Path(seen["worker"]["XDG_DATA_HOME"]) / "pathfinder/gecici/isci-buradaydi").exists()
                check_nothing_left()
                # Denetimin kendisi: bilerek bırakılan kayıt ve süreç yakalanmalı.
                worker(fake, {"op": "gpu_probe", "leave": "journal"})
                assert "sentetik.kayit" in refuses(check_nothing_left)
                (root / "data/pathfinder/gecici/sentetik.kayit").unlink()
                worker(fake, {"op": "gpu_probe", "leave": "process"})
                left = leftover_processes()
                try:
                    assert "Processes left" in refuses(check_nothing_left)
                finally:
                    for pid in left:
                        os.kill(pid, 9)
            finally:
                cleanup_test_root()
        finally:
            for k, v in saved.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v
        after = sorted(str(p.relative_to(fake_home)) for p in fake_home.rglob("*"))
        assert after == before, f"kullanıcı dizini değişti: {set(after) ^ set(before)}"
        assert marker.read_bytes() == b"dokunulmamali"
    print("TEST_VIDEO_WORKER_SELF_TEST: PASS", flush=True)


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if sys.argv[1:2] == ["--make-vfr"]:
        p = argparse.ArgumentParser()
        p.add_argument("--make-vfr", type=Path)
        p.add_argument("--size", default="640x360")
        a = p.parse_args()
        return make_vfr(a.make_vfr, a.size)
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("binary", type=Path)
    p.add_argument("src", type=Path)
    p.add_argument("mode", choices=["cpu", "no-device", "probe", "fallback", *EXPLICIT])
    p.add_argument("--device", help="render node for vaapi-* when the vendor has several cards")
    p.add_argument("--timing", action="store_true", help="check frame times, order, identity, end and audio")
    p.add_argument("--jobs", type=int, default=0, help="run N workers at once in one runtime directory")
    p.add_argument("--repeat", type=int, default=3)
    p.add_argument("--warmup", type=int, default=1)
    a = p.parse_args()
    binary, src = a.binary.resolve(strict=True), a.src.resolve(strict=True)
    if a.jobs:
        run_group(binary, src, a.mode, a.device, a.jobs, a.repeat, a.warmup)
    else:
        run(binary, src, a.mode, a.device, a.timing)


if __name__ == "__main__":
    try:
        main()
    except Fail as e:
        sys.exit(f"FAIL: {e}")
    finally:
        cleanup_test_root()
