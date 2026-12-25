import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';

import { Bridge } from '../src/control/bridge';
import { DragValue } from '../src/control/drag-value';
import { closesSheet, direction } from '../src/control/gesture';
import { FakeLink } from '../src/link/fake';
import type { LinkEvent } from '../src/link/link';

const sample = readFileSync(new URL('../../docs/ui-contract/state-pc-phone.json', import.meta.url), 'utf8');

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

test('a drag sends at most 20 commands per second and ends on the last value', () => {
  const sent: number[] = [];
  const value = new DragValue(0, (v) => sent.push(v), () => {});
  for (let v = 1; v <= 100; v++) {
    value.drag(v);
    vi.advanceTimersByTime(10);
  }
  value.dragEnd(100);
  vi.advanceTimersByTime(100);
  expect(sent.length).toBeGreaterThan(15);
  expect(sent.length).toBeLessThanOrEqual(21);
  expect(sent.at(-1)).toBe(100);
});

test('the service cannot move the handle during a drag; it takes over once it confirms or refuses', () => {
  const shown: number[] = [];
  const value = new DragValue(10, () => {}, (v) => shown.push(v));
  value.drag(60);
  value.remote(12);
  value.dragEnd(70);
  value.remote(60); // the echo of an intermediate value
  expect(value.value).toBe(70);
  value.remote(70);
  value.remote(30);
  expect(value.value).toBe(30);
  value.dragEnd(80);
  vi.advanceTimersByTime(1100);
  expect(value.value).toBe(30);
  expect(shown).toEqual([30, 30]);
});

test('commands change the state, a refusal rejects, a lost answer times out', async () => {
  const link = new FakeLink(sample);
  const bridge = new Bridge(link);
  const phone = bridge.getView().state!.peers[0]!;
  const accepted = bridge.send({ cmd: 'set', target: phone.id, key: 'volume', value: 7 });
  await vi.advanceTimersByTimeAsync(60);
  await accepted;
  expect(bridge.getView().state!.peers[0]!.settings.volume).toBe(7);

  const refused = expect(bridge.send({ cmd: 'set', target: phone.id, key: 'audio', value: true })).rejects;
  const check = refused.toMatchObject({ code: 'unsupported' });
  await vi.advanceTimersByTimeAsync(60);
  await check;

  link.send = () => {};
  const lost = expect(bridge.send({ cmd: 'wake' })).rejects.toMatchObject({ code: 'timeout' });
  await vi.advanceTimersByTimeAsync(5000);
  await lost;
});

test('a moving sound level does not wake the screen; a lost service fails what waits', async () => {
  let emit: (event: LinkEvent) => void = () => {};
  const bridge = new Bridge({ open: (onEvent) => (emit = onEvent), send: () => {} });
  const state = JSON.parse(sample);
  emit({ kind: 'line', line: sample });
  const notified = vi.fn();
  bridge.subscribe(notified);
  for (const level of [0.1, 0.5, 0.9]) {
    state.streams.pcAudio.level = level;
    emit({ kind: 'line', line: JSON.stringify(state) });
  }
  expect(notified).not.toHaveBeenCalled();
  const waiting = expect(bridge.send({ cmd: 'wake' })).rejects.toMatchObject({ code: 'offline' });
  emit({ kind: 'down' });
  await waiting;
  expect(bridge.getView()).toEqual({ status: 'offline', state: null });
});

test('a mostly vertical movement is never a volume change; a flick closes a sheet, a short pull does not', () => {
  expect(direction(3, 3)).toBeNull();
  expect(direction(9, 10)).toBe('y');
  expect(direction(-12, 5)).toBe('x');
  expect(closesSheet(30, 400, 0.8)).toBe(true);
  expect(closesSheet(100, 400, 0)).toBe(false);
  expect(closesSheet(200, 400, 0)).toBe(true);
  expect(closesSheet(200, 400, -0.6)).toBe(false);
});
