// Messages from the service.
import { ContractError, JsonObject } from './json';
import { parseState, type UiState } from './state';

/** The contract version this UI speaks (`hello.api`). */
export const CONTRACT_API = 1;

export type ServiceMessage =
  | { type: 'hello'; api: number }
  | { type: 'state'; state: UiState }
  | { type: 'ok'; re: string }
  /** `code`: offline | unsupported | invalid | failed. */
  | { type: 'error'; re: string; code: string; message: string }
  /** Answer to `pairing`. `uri` is a secret: never log it. */
  | { type: 'pairing'; re: string; uri: string }
  /** Added by a newer service. */
  | { type: 'unknown' };

/** Parses one line. Throws ContractError on malformed input. */
export function parseMessage(line: string): ServiceMessage {
  const json = decode(line);
  const o = new JsonObject(json, 'message');
  switch (o.string('type')) {
    case 'hello':
      return { type: 'hello', api: o.number('api') };
    case 'state':
      return { type: 'state', state: parseState(json) };
    case 'ok':
      return { type: 'ok', re: o.string('re') };
    case 'error':
      return {
        type: 'error',
        re: o.maybe('re', o.string) ?? '',
        code: o.string('code'),
        message: o.maybe('message', o.string) ?? '',
      };
    case 'pairing':
      return { type: 'pairing', re: o.string('re'), uri: o.string('uri') };
    default:
      return { type: 'unknown' };
  }
}

function decode(line: string): unknown {
  try {
    return JSON.parse(line);
  } catch {
    // Not the parser's own error: it quotes the input.
    throw new ContractError('message', 'not JSON');
  }
}
