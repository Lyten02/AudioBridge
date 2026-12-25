import { readdirSync, readFileSync } from 'node:fs';
import { expect, test } from 'vitest';

import { ContractError, share } from '../src/contract/json';
import { parseMessage } from '../src/contract/message';
import { parseState, shown } from '../src/contract/state';

const dir = new URL('../../docs/ui-contract/', import.meta.url);
const read = (name: string): any => JSON.parse(readFileSync(new URL(name, dir), 'utf8'));
const samples = readdirSync(dir).filter((name) => name.startsWith('state-'));

test('every golden sample is understood, also with fields and messages of a newer service', () => {
  expect(samples.length).toBeGreaterThan(0);
  for (const name of samples) {
    const json = read(name);
    const state = parseState({ ...json, future: 1, self: { ...json.self, future: {} } });
    expect(state.peers.length, name).toBe(json.peers.length);
    expect(state.self.settings.volume, name).toBe(json.self.settings.volume);
  }
  expect(read('events.json').map((e: unknown) => parseMessage(JSON.stringify(e)).type)).not.toContain('unknown');
  expect(parseMessage('{"type":"future"}').type).toBe('unknown');
});

test('a broken known field is refused with its path and without its value', () => {
  const json = read('state-pc-phone.json');
  json.peers[0].settings.headset.double = 'secret';
  const parse = () => parseState(json);
  expect(parse).toThrow(ContractError);
  expect(parse).toThrow(/^state\.peers\[0\]\.settings\.headset\.double: (?!.*secret)/);
});

test('only keys in caps are shown', () => {
  const [pc, laptop] = parseState(read('state-phone-two-pcs.json')).peers;
  expect(shown(pc!, 'phoneOnly')).toBe(false);
  expect(shown(laptop!, 'phoneOnly')).toBeNull();
});

test('unchanged parts of a new state stay the same objects', () => {
  const json = read('state-phone-two-pcs.json');
  const first = parseState(json);
  json.streams.pcAudio.level = 0.9;
  expect(share(first, parseState(json))).toBe(first);
  json.peers[0].settings.volume = 1;
  const next = share(first, parseState(json));
  expect(next.peers[0]!.settings.volume).toBe(1);
  expect(next.peers[1]).toBe(first.peers[1]);
});
