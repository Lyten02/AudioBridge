/// Command line of `audiobridge-ui`.
library;

class LaunchOptions {
  const LaunchOptions({this.fakeSample});

  /// Throws [FormatException] on unknown arguments.
  factory LaunchOptions.parse(List<String> args) => switch (args) {
    [] => const LaunchOptions(),
    ['--fake', final sample] => LaunchOptions(fakeSample: sample),
    _ => throw FormatException('unexpected arguments: ${args.join(' ')}'),
  };

  /// Run without the service on this state sample (a name in docs/ui-contract or a file).
  final String? fakeSample;
}
