import { expect, it } from 'vitest';
import * as ipc from './ipc';
import * as demo from './ipc.demo';

it('exposes every runtime IPC export in demo mode', () => {
  expect(Object.keys(demo)).toEqual(expect.arrayContaining(Object.keys(ipc)));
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
