/// Small building blocks of the temporary screen.
library;

import 'package:material_ui/material_ui.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:qr/qr.dart';

import '../control/drag_value.dart';

/// A Phosphor icon from assets/icons, tinted like [Icon].
class PhosphorIcon extends StatelessWidget {
  const PhosphorIcon(this.name, {super.key, this.size});

  final String name;
  final double? size;

  @override
  Widget build(BuildContext context) {
    final theme = IconTheme.of(context);
    final side = size ?? theme.size ?? 24;
    return SvgPicture.asset(
      'assets/icons/$name.svg',
      width: side,
      height: side,
      colorFilter: ColorFilter.mode(theme.color ?? Theme.of(context).colorScheme.onSurface, BlendMode.srcIn),
    );
  }
}

/// A 0–100 slider bound to a service value through [DragValue].
class LevelSlider extends StatefulWidget {
  const LevelSlider({super.key, required this.value, required this.onSend});

  final int value;

  /// Null = read-only.
  final void Function(int value)? onSend;

  @override
  State<LevelSlider> createState() => _LevelSliderState();
}

class _LevelSliderState extends State<LevelSlider> {
  late final _value = DragValue(widget.value, (v) => widget.onSend?.call(v));

  @override
  void didUpdateWidget(LevelSlider old) {
    super.didUpdateWidget(old);
    _value.remote(widget.value);
  }

  @override
  void dispose() {
    _value.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onSend != null;
    return ListenableBuilder(
      listenable: _value,
      builder: (context, _) => Row(
        children: [
          Expanded(
            child: Slider(
              max: 100,
              value: _value.value.clamp(0, 100).toDouble(),
              onChanged: enabled ? (v) => _value.drag(v.round()) : null,
              onChangeEnd: enabled ? (v) => _value.dragEnd(v.round()) : null,
            ),
          ),
          SizedBox(width: 44, child: Text('${_value.value} %', textAlign: TextAlign.end)),
        ],
      ),
    );
  }
}

/// A QR code, black on white with the quiet zone scanners need.
class QrView extends StatelessWidget {
  const QrView(this.data, {super.key});

  final String data;

  @override
  Widget build(BuildContext context) => CustomPaint(
    size: const Size.square(280),
    painter: _QrPainter(QrImage(QrCode.fromData(data: data, errorCorrectLevel: QrErrorCorrectLevel.M))),
  );
}

class _QrPainter extends CustomPainter {
  _QrPainter(this.image);

  static const _quietZone = 4;

  final QrImage image;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = Colors.white);
    final module = size.width / (image.moduleCount + 2 * _quietZone);
    final dark = Paint()
      ..color = Colors.black
      ..isAntiAlias = false;
    for (var row = 0; row < image.moduleCount; row++) {
      for (var col = 0; col < image.moduleCount; col++) {
        if (!image.isDark(row, col)) continue;
        final corner = Offset((col + _quietZone) * module, (row + _quietZone) * module);
        canvas.drawRect(corner & Size.square(module), dark);
      }
    }
  }

  @override
  bool shouldRepaint(_QrPainter old) => old.image != image;
}
