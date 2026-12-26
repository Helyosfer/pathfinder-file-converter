import { describe, expect, it } from 'vitest';
import type { FileInfo, Format, Kind, Profile, Suggestion } from '../../lib/ipc';
import {
  commonTargets,
  compressTask,
  compressedAs,
  canCompress,
  compressKinds,
  offersJpg,
  profilePlan,
  reducer,
  sections,
  tabCounts,
  inTab,
  batchSummary,
  batchRemaining,
  startedIds,
  type Item,
  type Task,
} from './store';

const sug = (formats: Format[]): Suggestion[] =>
  formats.map((format, i) => ({ format, label: format.toUpperCase(), top: i < 3 }));

const info = (
  path: string,
  targets: Format[] = ['jpeg', 'webp', 'pdf', 'gif'],
  error: string | null = null,
  kind: Kind | null = 'image',
  format: Format | null = 'png',
): FileInfo => ({
  path,
  name: path,
  size: 1,
  format,
  label: format ? format.toUpperCase() : null,
  kind,
  extMismatch: false,
  targets: sug(targets),
  error,
});

const add = (items: Item[], ...infos: FileInfo[]) =>
  reducer(items, { type: 'add', infos, ids: infos.map((i) => `id-${i.path}`) });

const JPG: Task = { op: 'convert', target: sug(['jpeg'])[0] };

describe('reducer', () => {
  it('adds files and refreshes a re-dropped idle file in place', () => {
    let s = add([], info('a'), info('b'));
    s = add(s, { ...info('a'), size: 99 });
    expect(s.map((i) => i.info.path)).toEqual(['a', 'b']);
    expect(s[0].info.size).toBe(99);
  });

  it('runs a job through progress to done', () => {
    let s = add([], info('a'));
    s = reducer(s, { type: 'start', path: 'a', id: 'j1', task: JPG });
    expect(s[0].job.state).toBe('queued');
    s = reducer(s, { type: 'progress', id: 'j1', progress: 0.5 });
    s = reducer(s, { type: 'progress', id: 'j1', progress: 0.3 });
    expect(s[0].job).toMatchObject({ state: 'running', progress: 0.5 });
    s = reducer(s, { type: 'done', id: 'j1', result: { files: ['a.jpg'], dir: null } });
    expect(s[0].job.state).toBe('done');
  });

  it('keeps the compress result with before and after sizes', () => {
    let s = add([], info('a'));
    const task = compressTask(s[0].info, 2_000_000);
    s = reducer(s, { type: 'start', path: 'a', id: 'j1', task });
    const compress = { file: 'a (1).png', before: 5_000_000, after: 1_900_000, method: 'lossy' as const };
    s = reducer(s, { type: 'done', id: 'j1', result: { files: [compress.file], dir: null, compress } });
    expect(s[0].job).toMatchObject({ state: 'done', task: { op: 'compress', maxBytes: 2_000_000 }, result: { compress } });
  });

  it('ignores late results of a cancelled job', () => {
    let s = add([], info('a'));
    s = reducer(s, { type: 'start', path: 'a', id: 'j1', task: JPG });
    s = reducer(s, { type: 'cancelled', id: 'j1' });
    s = reducer(s, { type: 'done', id: 'j1', result: { files: ['a.jpg'], dir: null } });
    s = reducer(s, { type: 'progress', id: 'j1', progress: 0.9 });
    expect(s[0].job.state).toBe('cancelled');
  });

  it('ignores results of an older job after a retry', () => {
    let s = add([], info('a'));
    s = reducer(s, { type: 'start', path: 'a', id: 'j1', task: JPG });
    s = reducer(s, { type: 'failed', id: 'j1', error: 'decode' });
    s = reducer(s, { type: 'start', path: 'a', id: 'j2', task: JPG });
    s = reducer(s, { type: 'failed', id: 'j1', error: 'decode' });
    expect(s[0].job.state).toBe('queued');
  });

  it('never removes or replaces a running file', () => {
    let s = add([], info('a'));
    s = reducer(s, { type: 'start', path: 'a', id: 'j1', task: JPG });
    s = reducer(s, { type: 'remove', path: 'a' });
    s = add(s, info('a'));
    s = reducer(s, { type: 'clearFinished', tab: 'all' });
    expect(s).toHaveLength(1);
    expect(s[0].job.state).toBe('queued');
  });

  it('clear finished keeps pending and running files only', () => {
    let s = add([], info('done'), info('idle'), info('bad', [], 'unknown'));
    s = reducer(s, { type: 'start', path: 'done', id: 'j', task: JPG });
    s = reducer(s, { type: 'done', id: 'j', result: { files: [], dir: null } });
    s = reducer(s, { type: 'clearFinished', tab: 'all' });
    expect(s.map((i) => i.info.path)).toEqual(['idle']);
  });
});

describe('tabs', () => {
  const mixed = add(
    [],
    info('a.png'),
    info('b.mp4', ['webm'], null, 'video', 'mp4'),
    info('c.png'),
    info('d.flac', ['mp3'], null, 'audio', 'flac'),
    info('x.xyz', [], 'unknown', null, null),
    info('e.mov', [], 'notYet', 'video', 'mov'),
  );

  it('counts files per kind; unrecognised files only count in all', () => {
    expect(tabCounts(mixed)).toEqual({ all: 6, image: 2, video: 2, audio: 1, subtitle: 0, pdf: 0, document: 0, gif: 0 });
  });

  it('shows unrecognised files only in the all tab', () => {
    expect(inTab(mixed, 'image').map((i) => i.info.path)).toEqual(['a.png', 'c.png']);
    expect(inTab(mixed, 'all').map((i) => i.info.path)).toContain('x.xyz');
    expect(['image', 'video', 'audio', 'subtitle', 'pdf', 'document'].flatMap((k) => inTab(mixed, k as Kind))).toHaveLength(5);
  });

  it('keeps subtitles apart from documents and videos', () => {
    const items = add(mixed, info('f.srt', ['vtt'], null, 'subtitle', 'srt'));
    expect(inTab(items, 'subtitle').map((i) => i.info.path)).toEqual(['f.srt']);
    expect(tabCounts(items)).toMatchObject({ all: 7, video: 2, subtitle: 1, document: 0 });
  });

  it('groups the all tab by kind in tab order, unrecognised last', () => {
    expect(sections(mixed, 'all').map((s) => [s.kind, s.items.length])).toEqual([
      ['image', 2],
      ['video', 2],
      ['audio', 1],
      [null, 1],
    ]);
    expect(sections(mixed, 'pdf')).toEqual([]);
  });

  it('bulk targets are per kind', () => {
    const byKind = (k: Kind) => commonTargets(inTab(mixed, k)).map((t) => t.format);
    expect(byKind('image')).toEqual(['jpeg', 'webp', 'pdf', 'gif']);
    // Bir video dönüştürülemiyor: boşta tek video kaldığı için toplu şerit yok.
    expect(byKind('video')).toEqual([]);
  });
});

describe('commonTargets', () => {
  it('needs at least two pending files', () => {
    expect(commonTargets(add([], info('a')))).toEqual([]);
  });

  it('keeps only targets every file supports, best ranked first', () => {
    const s = add([], info('a', ['jpeg', 'webp', 'pdf']), info('b', ['webp', 'png', 'pdf', 'jpeg']));
    const c = commonTargets(s);
    expect(c.map((t) => t.format)).toEqual(['webp', 'jpeg', 'pdf']);
    expect(c.every((t) => t.top)).toBe(true);
  });

  it('names a shared target plainly unless every file is written again in its own format', () => {
    const old = (path: string) => ({
      ...info(path, [], null, 'subtitle', 'srt'),
      targets: [{ format: 'srt' as Format, label: 'SRT (UTF-8)', top: true }, ...sug(['vtt'])],
    });
    const names = (...infos: FileInfo[]) => commonTargets(add([], ...infos)).map((t) => t.label);
    expect(names(old('a.srt'), old('b.srt'))).toEqual(['SRT (UTF-8)', 'VTT']);
    expect(names(old('a.srt'), info('c.ass', ['srt', 'vtt'], null, 'subtitle', 'ass'))).toEqual(['SRT', 'VTT']);
  });

  it('skips files with errors or running jobs', () => {
    let s = add([], info('a', ['jpeg']), info('b', ['png']), info('c', ['jpeg']), info('x', [], 'unknown'));
    s = reducer(s, { type: 'start', path: 'b', id: 'j', task: JPG });
    expect(commonTargets(s).map((t) => t.format)).toEqual(['jpeg']);
  });
});

describe('compressTask', () => {
  it('keeps the source format when it can be written', () => {
    expect(compressTask(info('a.png'), 1_000_000)).toEqual({ op: 'compress', maxBytes: 1_000_000, to: null, label: 'PNG' });
  });

  it('leaves formats that cannot be written to the backend: JPG, unless the file is small already', () => {
    const heic = info('a.heic', [], null, 'image', 'heic');
    const task = compressTask(heic, 1_000_000);
    expect(task).toMatchObject({ to: null, label: 'JPG' });
    expect(compressedAs(heic, task.to)).toBe('jpeg');
    expect(offersJpg(task, heic)).toBe(false);
    expect(compressTask(heic, 1_000_000, 'jpeg')).toMatchObject({ to: 'jpeg', label: 'JPG' });
  });

  it('asking for the source format means keeping it', () => {
    expect(compressTask(info('a.png'), 5, 'png')).toMatchObject({ to: null });
    expect(compressTask(info('a.png'), 5, 'webp')).toMatchObject({ to: 'webp', label: 'WEBP' });
  });

  it('leaves the choice for a GIF to the backend: an animated one stays a GIF', () => {
    const gif = info('a.gif', [], null, 'image', 'gif');
    expect(compressTask(gif, 5)).toEqual({ op: 'compress', maxBytes: 5, to: null, label: 'GIF' });
    expect(compressTask(gif, 5, 'webp')).toMatchObject({ to: 'webp' });
    expect(offersJpg(compressTask(gif, 5), gif)).toBe(false);
  });

  it('keeps PDFs as PDF whatever is asked (only their page images are recompressed)', () => {
    const pdf = info('a.pdf', ['jpeg', 'png'], null, 'pdf', 'pdf');
    expect(compressTask(pdf, 1_000_000)).toEqual({ op: 'compress', maxBytes: 1_000_000, to: null, label: 'PDF' });
    expect(compressTask(pdf, 1_000_000, 'jpeg')).toMatchObject({ to: null, label: 'PDF' });
  });
});

describe('canCompress', () => {
  it('offers compression for idle images and PDFs only', () => {
    const s = add(
      [],
      info('a.png'),
      info('b.pdf', ['jpeg', 'png'], null, 'pdf', 'pdf'),
      info('c.mp4', ['webm'], null, 'video', 'mp4'),
      info('d.flac', ['mp3'], null, 'audio', 'flac'),
      // Çizimi arka uç küçültmez.
      info('e.svg', ['png', 'pdf'], null, 'image', 'svg'),
    );
    expect(s.map(canCompress)).toEqual([true, true, false, false, false]);
    const busy = reducer(s, { type: 'start', path: 'b.pdf', id: 'j', task: compressTask(s[1].info, 5) });
    expect(canCompress(busy[1])).toBe(false);
    expect(compressKinds).toEqual(['image', 'pdf']);
  });

  it('suggests JPG after cannotReach only for images that are not JPG already', () => {
    const png = info('a.png');
    const jpg = info('b.jpg', [], null, 'image', 'jpeg');
    const pdf = info('c.pdf', [], null, 'pdf', 'pdf');
    expect(offersJpg(compressTask(png, 5), png)).toBe(true);
    expect(offersJpg(compressTask(png, 5, 'jpeg'), png)).toBe(false);
    expect(offersJpg(compressTask(jpg, 5), jpg)).toBe(false);
    expect(offersJpg(compressTask(pdf, 5), pdf)).toBe(false);
  });
});

describe('profilePlan', () => {
  const profile = (p: Partial<Profile>): Profile => ({
    id: 'p',
    name: 'P',
    targets: {},
    maxBytes: null,
    outputDir: null,
    ...p,
  });
  const files = add(
    [],
    info('a.png', ['jpeg', 'webp']),
    info('b.heic', ['jpeg', 'png'], null, 'image', 'heic'),
    info('c.flac', ['mp3', 'wav'], null, 'audio', 'flac'),
    info('d.mp4', ['webm'], null, 'video', 'mp4'),
    info('e.pdf', ['jpeg', 'png'], null, 'pdf', 'pdf'),
    info('x', [], 'unknown', null, null),
  );

  it('converts every idle file to its kind target and skips the rest', () => {
    const plan = profilePlan(files, profile({ targets: { image: 'webp', audio: 'mp3' } }));
    expect(plan.map((p) => [p.path, p.task.op === 'convert' && p.task.target.format])).toEqual([
      ['a.png', 'webp'],
      ['c.flac', 'mp3'],
    ]);
  });

  it('compresses images and PDFs when the profile has a size limit', () => {
    const plan = profilePlan(files, profile({ targets: { image: 'jpeg' }, maxBytes: 2_000_000 }));
    expect(plan.map((p) => [p.path, p.task])).toEqual([
      ['a.png', { op: 'compress', maxBytes: 2_000_000, to: 'jpeg', label: 'JPG' }],
      ['b.heic', { op: 'compress', maxBytes: 2_000_000, to: 'jpeg', label: 'JPG' }],
      ['e.pdf', { op: 'compress', maxBytes: 2_000_000, to: null, label: 'PDF' }],
    ]);
  });

  it.each(['pdf', 'gif', 'tiff', 'bmp', 'ico'] as const)('skips images for a size-limited %s target', (image) => {
    const items = add([], info('a.png', [image]));
    const saved = profile({ targets: { image }, maxBytes: 2_000_000 });
    expect(profilePlan(items, saved)).toEqual([]);
    expect(profilePlan(items, { ...saved, maxBytes: null })).toMatchObject([
      { path: 'a.png', task: { op: 'convert', target: { format: image } } },
    ]);
  });

  it.each(['jpeg', 'png', 'webp', 'avif'] as const)('compresses images to a size-limited %s target', (image) => {
    const plan = profilePlan(add([], info('a.png')), profile({ targets: { image }, maxBytes: 2_000_000 }));
    expect(plan).toMatchObject([
      { path: 'a.png', task: { op: 'compress', maxBytes: 2_000_000, to: image === 'png' ? null : image } },
    ]);
  });

  it('keeps the original image format or JPG fallback without a target', () => {
    expect(profilePlan(files, profile({ maxBytes: 2_000_000 }))).toMatchObject([
      { path: 'a.png', task: { op: 'compress', to: null } },
      { path: 'b.heic', task: { op: 'compress', to: null, label: 'JPG' } },
      { path: 'e.pdf', task: { op: 'compress', to: null } },
    ]);
  });

  it('converts drawings but never compresses them', () => {
    const items = add([], info('a.svg', ['png', 'jpeg'], null, 'image', 'svg'));
    const saved = profile({ targets: { image: 'jpeg' }, maxBytes: 2_000_000 });
    expect(profilePlan(items, saved)).toEqual([]);
    expect(profilePlan(items, { ...saved, maxBytes: null })).toMatchObject([{ path: 'a.svg', task: { op: 'convert' } }]);
  });

  it('still compresses PDFs as PDFs when the image target is incompatible', () => {
    const saved = profile({ targets: { image: 'gif', pdf: 'png' }, maxBytes: 2_000_000 });
    expect(profilePlan(files, saved)).toMatchObject([
      { path: 'e.pdf', task: { op: 'compress', to: null, label: 'PDF' } },
    ]);
  });

  it('leaves running and finished files alone', () => {
    let s = reducer(files, { type: 'start', path: 'a.png', id: 'j', task: JPG });
    s = reducer(s, { type: 'start', path: 'c.flac', id: 'k', task: JPG });
    s = reducer(s, { type: 'done', id: 'k', result: { files: [], dir: null } });
    expect(profilePlan(s, profile({ targets: { image: 'png', audio: 'mp3' } })).map((p) => p.path)).toEqual(['b.heic']);
  });
});

describe('timing and batches', () => {
  const vid = (p: string, size = 100) => ({ ...info(p, ['webm', 'mp4'], null, 'video', 'mp4'), size });
  const WEBM: Task = { op: 'convert', target: sug(['webm'])[0] };
  const start = (s: Item[], path: string, id: string, at: number) =>
    reducer(s, { type: 'start', path, id, task: WEBM, at });

  it('resets progress and rate samples when an encoder restarts at zero', () => {
    let s = start(add([], vid('a')), 'a', 'j', 1000);
    s = reducer(s, { type: 'progress', id: 'j', progress: 0.8, at: 1500 });
    s = reducer(s, { type: 'progress', id: 'j', progress: 0, at: 2000 });
    expect(s[0].job).toMatchObject({ state: 'running', beganAt: 1500, progress: 0, samples: [] });
    s = reducer(s, { type: 'progress', id: 'j', progress: 0.1, at: 2500 });
    expect(s[0].job).toMatchObject({ progress: 0.1, samples: [{ t: 2500, p: 0.1 }] });
  });

  it('records when a job was queued and every forward progress step', () => {
    let s = start(add([], vid('a')), 'a', 'j', 1000);
    expect(s[0].job).toMatchObject({ state: 'queued', queuedAt: 1000, samples: [] });
    s = reducer(s, { type: 'progress', id: 'j', progress: 0.05, at: 1500 });
    s = reducer(s, { type: 'progress', id: 'j', progress: 0.1, at: 2000 });
    expect(s[0].job).toMatchObject({
      state: 'running',
      beganAt: 1500,
      samples: [{ t: 1500, p: 0.05 }, { t: 2000, p: 0.1 }],
    });
  });

  it('marks inferred starts once, and the first progress keeps an earlier start', () => {
    let s = start(add([], vid('a')), 'a', 'j', 1000);
    s = reducer(s, { type: 'began', ids: ['j'], at: 1200 });
    s = reducer(s, { type: 'began', ids: ['j'], at: 5000 });
    s = reducer(s, { type: 'progress', id: 'j', progress: 0.3, at: 9000 });
    expect(s[0].job).toMatchObject({ beganAt: 1200 });
  });

  it('jobs started while others run join the same batch; a new batch starts when all are idle', () => {
    let s = add([], vid('a'), vid('b'), vid('c'));
    s = start(s, 'a', 'ja', 0);
    s = start(s, 'b', 'jb', 0);
    s = reducer(s, { type: 'done', id: 'ja', result: { files: [], dir: null } });
    s = reducer(s, { type: 'done', id: 'jb', result: { files: [], dir: null } });
    s = start(s, 'c', 'jc', 5);
    const batches = s.map((it) => ('batch' in it.job ? it.job.batch : null));
    expect(batches[0]).toBe(batches[1]);
    expect(batches[2]).toBe(batches[0]! + 1);
  });

  it('infers which waiting jobs already run from the job limit, in start order', () => {
    let s = add([], vid('a'), vid('b'), vid('c'), vid('d'));
    s = start(s, 'c', 'jc', 1);
    s = start(s, 'a', 'ja', 2);
    s = start(s, 'b', 'jb', 3);
    expect([...startedIds(s, 2)]).toEqual(['jc', 'ja']);
    // Olay gelen iş kesin çalışıyordur; kalan yer sıradaki ilk işe.
    s = reducer(s, { type: 'progress', id: 'jb', progress: 0.1, at: 4 });
    expect([...startedIds(s, 2)].sort()).toEqual(['jb', 'jc']);
    expect([...startedIds(s, 1)]).toEqual(['jb']);
  });

  it('a job waiting for the GPU is neither running nor assumed to be', () => {
    let s = add([], vid('a'), vid('b'), vid('c'));
    s = start(s, 'a', 'ja', 1);
    s = start(s, 'b', 'jb', 2);
    s = start(s, 'c', 'jc', 3);
    s = reducer(s, { type: 'progress', id: 'ja', progress: 0.4, at: 4 });
    s = reducer(s, { type: 'progress', id: 'jb', progress: 0.05, at: 4 });
    s = reducer(s, { type: 'gpuWaiting', id: 'jb' });
    expect(s[1].job).toMatchObject({ state: 'queued', waitingForGpu: true, progress: 0, samples: [] });
    expect((s[1].job as { beganAt?: number }).beganAt).toBeUndefined();
    // Beklerken yer kaplamaz: ondan sonra istenen iş çalışıyor olabilir.
    expect([...startedIds(s, 2)].sort()).toEqual(['ja', 'jc']);
    // Sırası gelince (0 olayı) çalışır; süresi o andan sayılır.
    s = reducer(s, { type: 'progress', id: 'jb', progress: 0, at: 90 });
    expect(s[1].job).toMatchObject({ state: 'running', progress: 0, beganAt: 90 });
    expect(s[1].job).not.toHaveProperty('waitingForGpu', true);
    // Biten ya da iptal edilen işe geç gelen bekleme olayı yok sayılır.
    s = reducer(s, { type: 'cancelled', id: 'jb' });
    s = reducer(s, { type: 'gpuWaiting', id: 'jb' });
    expect(s[1].job.state).toBe('cancelled');
  });

  it('summarises the running batch, weighted by file size', () => {
    let s = add([], vid('a', 100), vid('b', 300), vid('old', 50));
    s = start(s, 'old', 'jo', 0);
    s = reducer(s, { type: 'done', id: 'jo', result: { files: [], dir: null } });
    expect(batchSummary(s)).toBeNull();
    s = start(s, 'a', 'ja', 10);
    s = start(s, 'b', 'jb', 10);
    s = reducer(s, { type: 'done', id: 'ja', result: { files: [], dir: null } });
    s = reducer(s, { type: 'progress', id: 'jb', progress: 0.5, at: 20 });
    expect(batchSummary(s)).toEqual({ total: 2, finished: 1, busy: 1, fraction: (100 + 150) / 400, startedAt: 10 });
  });
});

describe('batch time left', () => {
  const vid = (p: string, size = 100) => ({ ...info(p, ['webm'], null, 'video', 'mp4'), size });
  const WEBM: Task = { op: 'convert', target: sug(['webm'])[0] };
  const run = (s: Item[], id: string, steps: [number, number][]) =>
    steps.reduce((acc, [at, progress]) => reducer(acc, { type: 'progress', id, progress, at }), s);

  it('failed files neither count as progress nor speed up the estimate', () => {
    let s = add([], vid('a', 100), vid('bad', 900));
    s = reducer(s, { type: 'start', path: 'a', id: 'ja', task: WEBM, at: 0 });
    s = reducer(s, { type: 'start', path: 'bad', id: 'jb', task: WEBM, at: 0 });
    s = reducer(s, { type: 'failed', id: 'jb', error: 'hdr' });
    s = run(s, 'ja', [[1000, 0.1]]);
    expect(batchSummary(s)).toMatchObject({ total: 2, finished: 1, busy: 1, fraction: 0.1 });
  });

  it('with nothing waiting, the batch ends when its slowest running job ends', () => {
    let s = add([], vid('a'), vid('b'));
    s = reducer(s, { type: 'start', path: 'a', id: 'ja', task: WEBM, at: 0 });
    s = reducer(s, { type: 'start', path: 'b', id: 'jb', task: WEBM, at: 0 });
    // a: saniyede %10 (kalan ~5 sn), b: saniyede %2 (kalan ~25 sn).
    s = run(s, 'ja', [[0, 0.05], [5000, 0.55]]);
    s = run(s, 'jb', [[0, 0.05], [5000, 0.5]].map(([t, p]) => [t, 0.05 + (p - 0.05) / 5] as [number, number]));
    expect(batchRemaining(s, new Set(['ja', 'jb']), 5000)).toBeCloseTo(47.5, 0);
    // Tahmini olmayan iş varsa toplu tahmin de yok.
    s = add(s, vid('c'));
    s = reducer(s, { type: 'start', path: 'c', id: 'jc', task: WEBM, at: 5000 });
    expect(batchRemaining(s, new Set(['ja', 'jb', 'jc']), 5000)).toBeNull();
  });

  it('with files waiting, uses the average rate since the batch started', () => {
    let s = add([], vid('a'), vid('b'), vid('c'), vid('d'));
    for (const p of ['a', 'b', 'c', 'd']) s = reducer(s, { type: 'start', path: p, id: `j${p}`, task: WEBM, at: 0 });
    s = reducer(s, { type: 'done', id: 'ja', result: { files: [], dir: null } });
    s = run(s, 'jb', [[10_000, 0.2]]);
    // 10 sn'de 1,2 / 4 = 0,3 bitti: kalan 10 · 0,7 / 0,3 ≈ 23,3 sn.
    expect(batchRemaining(s, new Set(['jb']), 10_000)).toBeCloseTo(23.3, 0);
  });
});
