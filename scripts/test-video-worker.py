#!/usr/bin/env python3
"""Linux packaged worker smoke test. Requires system ffprobe and a single-stream FFV1 or AV1 MKV."""
import argparse
import hashlib
import json
import os
import pathlib
import subprocess
import tempfile
import time

Path = pathlib.Path


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(block)
    return digest.digest()


def probe(path):
    data = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-count_frames",
        "-show_entries", "stream=width,height,nb_read_frames,codec_name:stream_tags=encoder",
        "-of", "json", str(path),
    ])
    return json.loads(data)["streams"][0]


# İşçinin veri dizini (geçici dosya defteri `gecici/`): hata ayıklama derlemesi PF_DATA_DIR'e uyar,
# böylece test gerçek ~/.local/share/pathfinder'a dokunmaz. Yayın derlemesi PF_DATA_DIR'i yok sayar ve
# gerçek uygulama gibi kendi veri dizinini kullanır (iş bitince defter silinir, boş `gecici/` kalabilir).
DATA_DIR = tempfile.TemporaryDirectory(prefix="pf-test-data-")


def leftover_journals():
    d = Path(DATA_DIR.name) / "gecici"
    return sorted(p.name for p in d.glob("*.kayit")) if d.exists() else []


def worker(binary, job):
    env = dict(os.environ, PF_DATA_DIR=DATA_DIR.name)
    result = subprocess.run(
        [str(binary), "--pf-worker"], input=json.dumps(job) + "\n",
        capture_output=True, text=True, timeout=300, check=True, env=env,
    )
    return [json.loads(row) for row in result.stdout.splitlines() if row.strip()]


def run(binary, src, mode, device):
    ref = probe(src)
    if ref["codec_name"] not in ("ffv1", "av1"):
        raise ValueError("Use an FFV1 or AV1 fixture to force transcoding")
    digest = sha256(src)
    gpu = None
    expected = "libopenh264"
    hw_video = "on"
    if mode == "no-device":
        if worker(binary, {"op": "gpu_probe"})[-1] != {"gpu": None}:
            raise RuntimeError("Hardware detected. Use cpu to force CPU or isolate devices")
        hw_video = "auto"
    elif mode == "probe":
        gpu = worker(binary, {"op": "gpu_probe"})[-1]["gpu"]
        if not gpu:
            raise RuntimeError("No hardware encoder detected")
        expected = "h264_" + gpu["api"]
    elif mode == "fallback":
        gpu = dict(api="vaapi", device="/dev/dri/renderD99999", name="AMD")
    elif mode == "cpu":
        hw_video = "off"
    else:
        api, vendor = mode.split("-")
        gpu = dict(api=api, device=device, name=vendor)
        expected = "h264_" + api
    with tempfile.TemporaryDirectory(prefix="pf-video-") as dest:
        job = dict(op="convert", src=str(src), to="mp4", out_dir=dest,
                   hw_video=hw_video, gpu=gpu)
        start = time.monotonic()
        events = worker(binary, job)
        seconds = time.monotonic() - start
        if not events or "done" not in events[-1]:
            raise RuntimeError(events[-2:])
        output, = map(Path, events[-1]["done"]["files"])
        if list(Path(dest).iterdir()) != [output]:
            raise RuntimeError("Unexpected output or partial files")
        info = probe(output)
        encoder = info.get("tags", {}).get("encoder", "")
        if info["codec_name"] != "h264" or not encoder.endswith(expected):
            raise RuntimeError(f"Expected {expected}, got {info}")
        if any(ref[k] != info[k] for k in ("width", "height", "nb_read_frames")):
            raise RuntimeError(f"Geometry/frame mismatch: {ref}, {info}")
        if events.count("gpuStarted") != 1 and expected.startswith("h264_"):
            raise RuntimeError("Missing or duplicate GPU signal")
        if mode == "fallback" and events.count("gpuStarted") != 1:
            raise RuntimeError("Fallback test did not attempt hardware encoding")
        if mode in ("cpu", "no-device") and "gpuStarted" in events:
            raise RuntimeError("Unexpected GPU signal")
        if sha256(src) != digest:
            raise RuntimeError("Input changed")
        if leftover_journals():
            raise RuntimeError(f"Temp-file journal left after a finished job: {leftover_journals()}")
        print(json.dumps(dict(mode=mode, seconds=round(seconds, 3), bytes=output.stat().st_size,
                              gpu_events=events.count("gpuStarted"), video=info)), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("src", type=Path)
    parser.add_argument("mode", choices=["cpu", "no-device", "probe", "fallback", "vaapi-AMD",
                                         "vulkan-AMD", "vulkan-NVIDIA"])
    parser.add_argument("--device", default="/dev/dri/renderD128")
    args = parser.parse_args()
    run(args.binary.resolve(strict=True), args.src.resolve(strict=True), args.mode, args.device)
