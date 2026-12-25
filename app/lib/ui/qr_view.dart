/// A QR code, black on white with the quiet zone scanners need.
library;

import 'package:material_ui/material_ui.dart';
import 'package:qr/qr.dart';

class QrView extends StatelessWidget {
  const QrView(this.data, {required this.size, super.key});

  final String data;
  final double size;

  @override
  Widget build(BuildContext context) => CustomPaint(
    size: Size.square(size),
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
