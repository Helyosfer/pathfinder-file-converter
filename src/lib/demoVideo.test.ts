import { describe, expect, it } from 'vitest';
import { demoVideoOf, progressAt, totalMs, videoPlan } from './demoVideo';
import { api } from './ipc.demo';

const mp4 = demoVideoOf('tatil-videosu.mp4')!;

describe('demo video plans', () => {
  it('knows video files by extension and reads hints from the name', () => {
    expect(demoVideoOf('foto.png')).toBeNull();
    expect(demoVideoOf('x.webm')).toMatchObject({ video: 'vp9', audio: 'opus' });
    expect(demoVideoOf('hdr-telefon.mov')).toMatchObject({ hdr: true, dolby5: false });
    expect(demoVideoOf('dolby-dv5.mov')).toMatchObject({ hdr: true, dolby5: true });
    expect(demoVideoOf('sadece-ses.mp4')).toMatchObject({ video: 'none' });
  });

  it('stream copy is fast, encoding is slow', () => {
    const copy = totalMs(videoPlan(mp4, 'mov'));
    const h264 = totalMs(videoPlan(demoVideoOf('klip.webm')!, 'mp4'));
    const vp9 = totalMs(videoPlan(mp4, 'webm'));
    expect(copy).toBeLessThan(5_000);
    expect(vp9).toBeGreaterThanOrEqual(20_000);
    expect(vp9).toBeLessThanOrEqual(60_000);
    expect(h264).toBeGreaterThan(copy * 3);
  });

  it('needs the optional H.264 component only when encoding to MP4/MOV/MKV', () => {
    const webm = demoVideoOf('klip.webm')!;
    expect(videoPlan(webm, 'mp4', { noH264: true }).error).toBe('needsH264');
    expect(videoPlan(webm, 'mov', { noH264: true }).error).toBe('needsH264');
    expect(videoPlan(webm, 'mp4').error).toBeUndefined();
    // Akış kopyası, WebM ve GIF bileşene bağlı değil.
    expect(videoPlan(mp4, 'mov', { noH264: true }).error).toBeUndefined();
    expect(videoPlan(mp4, 'webm', { noH264: true }).error).toBeUndefined();
    expect(videoPlan(mp4, 'gif', { noH264: true }).error).toBeUndefined();
  });

  it('speed scales the whole plan', () => {
    expect(totalMs(videoPlan(mp4, 'webm', { speed: 4 }))).toBeCloseTo(totalMs(videoPlan(mp4, 'webm')) / 4, -2);
  });

  it('starts with a silent probe and reports like the engine (0.05 → 0.95 → 1)', () => {
    const plan = videoPlan(mp4, 'webm');
    expect(plan.steps[0].silent).toBe(true);
    const enc = plan.steps.find((s) => !s.silent)!;
    expect([enc.from, enc.to]).toEqual([0.05, 0.95]);
    expect(progressAt(plan, totalMs(plan))).toBe(1);
  });

  it('GIF stays silent during the palette pass, then jumps to 0.3', () => {
    const plan = videoPlan(mp4, 'gif');
    const silent = plan.steps.filter((s) => s.silent);
    expect(silent.length).toBe(2);
    const afterPalette = silent.reduce((a, s) => a + s.ms, 0);
    expect(progressAt(plan, afterPalette - 1)).toBeNull();
    expect(progressAt(plan, afterPalette + 1)).toBeCloseTo(0.3, 2);
  });

  it('progress never goes back', () => {
    const plan = videoPlan(mp4, 'mp3');
    let last = 0;
    for (let t = 0; t <= totalMs(plan); t += 97) {
      const p = progressAt(plan, t);
      if (p === null) continue;
      expect(p).toBeGreaterThanOrEqual(last);
      last = p;
    }
  });

  it('tone-maps HDR when encoding: slower than the same SDR file, with a silent peak scan', () => {
    const src = demoVideoOf('hdr-telefon.mov')!;
    const hdr = videoPlan(src, 'webm');
    expect(hdr.error).toBeUndefined();
    expect(totalMs(hdr)).toBeGreaterThan(totalMs(videoPlan({ ...src, hdr: false }, 'webm')));
    expect(hdr.steps.filter((s) => s.silent).length).toBeGreaterThanOrEqual(2);
    expect(videoPlan(demoVideoOf('hdr-telefon.mov')!, 'gif').error).toBeUndefined();
  });

  it('fails like the engine: hdr and noVideo right after probing, missingComponent at once', () => {
    // Yalnızca Dolby Vision profil 5 eşlenemez (kodlamada `hdr`).
    expect(videoPlan(demoVideoOf('dolby-dv5.mov')!, 'webm')).toMatchObject({ error: 'hdr' });
    expect(videoPlan(demoVideoOf('dolby-dv5.mov')!, 'gif')).toMatchObject({ error: 'hdr' });
    // HDR akışı kopyalanabiliyorsa (MOV → MKV) kodlama yok, hata da yok.
    expect(videoPlan(demoVideoOf('dolby-dv5.mov')!, 'mkv').error).toBeUndefined();
    expect(videoPlan(demoVideoOf('sadece-ses.mp4')!, 'gif')).toMatchObject({ error: 'noVideo' });
    const none = videoPlan(mp4, 'webm', { missing: true });
    expect(none.error).toBe('missingComponent');
    expect(totalMs(none)).toBeLessThan(200);
  });

  it('damaged files fail part way through', () => {
    const plan = videoPlan(demoVideoOf('bozuk-video.mp4')!, 'webm');
    expect(plan.error).toBe('decode');
    expect(plan.steps.at(-1)!.to).toBeLessThan(0.6);
  });

  it('demo inspect exposes flac and ogg extraction for every video container', async () => {
    const files = await api.inspect(['a.mp4', 'b.mov', 'c.mkv', 'd.webm', 'e.avi']);
    for (const f of files) {
      const fmts = f.targets.map((t) => t.format);
      expect(fmts).toContain('flac');
      expect(fmts).toContain('ogg');
      const commonAudioMax = Math.max(fmts.indexOf('mp3'), fmts.indexOf('m4a'), fmts.indexOf('wav'));
      expect(fmts.indexOf('flac')).toBeGreaterThan(commonAudioMax);
      expect(fmts.indexOf('ogg')).toBeGreaterThan(commonAudioMax);
    }
    expect(videoPlan(mp4, 'flac').error).toBeUndefined();
    expect(videoPlan(mp4, 'ogg').error).toBeUndefined();
  });
});
