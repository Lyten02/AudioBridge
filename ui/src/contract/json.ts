// Typed access to one decoded JSON object. Unknown fields are ignored; a missing or mistyped known field throws
// ContractError with the field path, never with the value: a pairing answer holds a secret.

export class ContractError extends Error {
  constructor(
    readonly path: string,
    readonly problem: string,
  ) {
    super(`${path}: ${problem}`);
  }
}

type Fields = Record<string, unknown>;

export class JsonObject {
  private readonly fields: Fields;

  constructor(
    value: unknown,
    readonly path: string,
  ) {
    if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new ContractError(path, 'expected an object');
    this.fields = value as Fields;
  }

  /** The field is there and not null. */
  has(key: string): boolean {
    return this.fields[key] !== undefined && this.fields[key] !== null;
  }

  string(key: string): string {
    return this.typed<string>(key, 'string');
  }

  bool(key: string): boolean {
    return this.typed<boolean>(key, 'boolean');
  }

  number(key: string): number {
    return this.typed<number>(key, 'number');
  }

  object(key: string): JsonObject {
    return new JsonObject(this.fields[key], `${this.path}.${key}`);
  }

  list<T>(key: string, parse: (value: unknown, path: string) => T): T[] {
    const value = this.fields[key];
    if (!Array.isArray(value)) throw new ContractError(`${this.path}.${key}`, 'expected a list');
    return value.map((item, i) => parse(item, `${this.path}.${key}[${i}]`));
  }

  strings(key: string): string[] {
    return this.list(key, (value, path) => {
      if (typeof value !== 'string') throw new ContractError(path, 'expected string');
      return value;
    });
  }

  choice<T extends string>(key: string, values: readonly T[]): T {
    return choiceOf(this.fields[key], `${this.path}.${key}`, values);
  }

  /** `read` for a field that may be null or absent. */
  maybe<T>(key: string, read: (key: string) => T): T | null {
    return this.has(key) ? read.call(this, key) : null;
  }

  private typed<T>(key: string, type: 'string' | 'boolean' | 'number'): T {
    const value = this.fields[key];
    if (typeof value !== type) throw new ContractError(`${this.path}.${key}`, `expected ${type}`);
    return value as T;
  }
}

export function choiceOf<T extends string>(value: unknown, path: string, values: readonly T[]): T {
  if (!values.includes(value as T)) throw new ContractError(path, 'unknown value');
  return value as T;
}

/**
 * `next` with every part that did not change taken from `prev`, so an unchanged state is the same object
 * (`===`) and costs the screen nothing.
 */
export function share<T>(prev: unknown, next: T): T {
  if (Object.is(prev, next)) return next;
  if (Array.isArray(prev) && Array.isArray(next)) {
    const items = next.map((item, i) => share(prev[i], item));
    const same = items.length === prev.length && items.every((item, i) => item === prev[i]);
    return (same ? prev : items) as T;
  }
  if (isPlain(prev) && isPlain(next)) {
    const keys = Object.keys(next);
    const merged = Object.fromEntries(keys.map((key) => [key, share(prev[key], next[key])]));
    const same = keys.length === Object.keys(prev).length && keys.every((key) => key in prev && merged[key] === prev[key]);
    return (same ? prev : merged) as T;
  }
  return next;
}

const isPlain = (value: unknown): value is Fields =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
