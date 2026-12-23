import { expect, it } from 'vitest';
import * as ipc from './ipc';
import * as demo from './ipc.demo';

it('exposes every runtime IPC export in demo mode', () => {
  expect(Object.keys(demo)).toEqual(expect.arrayContaining(Object.keys(ipc)));
});
