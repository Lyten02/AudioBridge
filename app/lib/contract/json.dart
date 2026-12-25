/// Typed access to one decoded JSON object. Unknown fields are ignored; a missing or mistyped known field throws
/// [ContractException] with the field path.
library;

class ContractException implements Exception {
  const ContractException(this.path, this.problem);

  final String path;
  final String problem;

  @override
  String toString() => 'ContractException: $path: $problem';
}

class JsonObject {
  JsonObject(Object? value, this.path) : _map = _cast<Map<String, Object?>>(value, path);

  final Map<String, Object?> _map;
  final String path;

  bool has(String key) => _map.containsKey(key);

  /// A required value.
  T get<T extends Object>(String key) => _cast<T>(_map[key], '$path.$key');

  /// A value that may be null or absent.
  T? maybe<T extends Object>(String key) => _map[key] == null ? null : get<T>(key);

  int? maybeInt(String key) => maybe<num>(key)?.round();

  JsonObject object(String key) => JsonObject(_map[key], '$path.$key');

  JsonObject? maybeObject(String key) => _map[key] == null ? null : object(key);

  List<T> list<T>(String key, T Function(Object? value, String path) parse) {
    final items = get<List<Object?>>(key);
    return [for (var i = 0; i < items.length; i++) parse(items[i], '$path.$key[$i]')];
  }

  List<String> strings(String key) => list(key, _cast<String>);

  /// A required enum value, matched by its wire name.
  T choice<T extends Object>(String key, Map<String, T> values) => parseChoice(_map[key], '$path.$key', values);

  T? maybeChoice<T extends Object>(String key, Map<String, T> values) => _map[key] == null ? null : choice(key, values);

  static T parseChoice<T extends Object>(Object? value, String path, Map<String, T> values) {
    final wire = _cast<String>(value, path);
    return values[wire] ?? (throw ContractException(path, 'unknown value "$wire"'));
  }

  static T _cast<T extends Object>(Object? value, String path) =>
      value is T ? value : throw ContractException(path, 'expected $T, got ${value.runtimeType}');
}

/// Structural equality of decoded JSON. Values under a `level` key are ignored: levels change 20 times per second
/// and have their own listenable.
bool sameJsonIgnoringLevels(Object? a, Object? b) {
  if (a is Map<String, Object?> && b is Map<String, Object?>) {
    if (a.length != b.length) return false;
    for (final MapEntry(:key, :value) in a.entries) {
      if (!b.containsKey(key)) return false;
      if (key != 'level' && !sameJsonIgnoringLevels(value, b[key])) return false;
    }
    return true;
  }
  if (a is List<Object?> && b is List<Object?>) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (!sameJsonIgnoringLevels(a[i], b[i])) return false;
    }
    return true;
  }
  return a == b;
}
