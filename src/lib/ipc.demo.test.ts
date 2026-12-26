import { expect, it } from 'vitest';
import * as ipc from './ipc';
import * as demo from './ipc.demo';

it('exposes every runtime IPC export in demo mode', () => {
  expect(Object.keys(demo)).toEqual(expect.arrayContaining(Object.keys(ipc)));
});

it('offers a downloaded film the targets of the real backend', async () => {
  const [film] = await demo.api.inspect(['/v/film.ts']);
  expect([film.label, film.kind, film.targets.slice(0, 3).map((t) => t.format)]).toEqual(['TS', 'video', ['mp4', 'mkv', 'mp3']]);
});

it('offers subtitles the targets of the real backend, old encodings their own format first', async () => {
  const infos = await demo.api.inspect(['/s/film.srt', '/s/eski-film.srt', '/s/dokum.txt']);
  expect(infos.map((i) => i.targets.map((t) => t.label))).toEqual([
    ['VTT', 'TXT', 'ASS'],
    ['SRT (UTF-8)', 'VTT', 'TXT', 'ASS'],
    ['SRT', 'VTT', 'ASS'],
  ]);
  expect(infos.map((i) => [i.label, i.kind, i.error])).toEqual([['SRT', 'subtitle', null], ['SRT', 'subtitle', null], ['TXT', 'subtitle', null]]);
});

it('offers OpenDocument files the targets of the real backend, templates included', async () => {
  const infos = await demo.api.inspect(['/b/not.odt', '/b/sablon.ott', '/b/butce.ods', '/b/sablon.OTS']);
  expect(infos.map((i) => i.targets.map((t) => t.format))).toEqual([['pdf', 'epub'], ['pdf', 'epub'], ['pdf'], ['pdf']]);
  expect(infos.map((i) => [i.label, i.kind, i.error])).toEqual([
    ['ODT', 'document', null],
    ['ODT', 'document', null],
    ['ODS', 'document', null],
    ['ODS', 'document', null],
  ]);
});
