/// A volume as one wide bar: press or drag anywhere to set it, press the icon to mute.
///
/// Only horizontal drags count, so scrolling a list that starts on the bar never changes the volume. While the user
/// drags, changes from the other device do not move the bar (control/drag_value.dart).
library;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../control/drag_value.dart';
import 'controls.dart';
import 'theme.dart';

class VolumeBar extends StatefulWidget {
  const VolumeBar({
    required this.icon,
    required this.label,
    required this.value,
    required this.onChanged,
    this.muted = false,
    this.onMute,
    super.key,
  });

  final String icon;
  final String label;

  /// 0–100, as the service reports it.
  final int value;
  final ValueChanged<int> onChanged;
  final bool muted;

  /// Null = this device cannot be muted.
  final ValueChanged<bool>? onMute;

  @override
  State<VolumeBar> createState() => _VolumeBarState();
}

class _VolumeBarState extends State<VolumeBar> {
  static const _keyStep = 5;

  /// The icon with the space around it.
  static const _muteWidth = 50.0;

  late final _value = DragValue(widget.value, (v) => widget.onChanged(v));

  /// Where the finger is, 0–1: finer than the whole percents that are sent.
  double? _finger;
  bool _focused = false;

  @override
  void didUpdateWidget(VolumeBar old) {
    super.didUpdateWidget(old);
    _value.remote(widget.value);
  }

  @override
  void dispose() {
    _value.dispose();
    super.dispose();
  }

  void _follow(Offset position) {
    final finger = (position.dx / context.size!.width).clamp(0.0, 1.0);
    setState(() => _finger = finger);
    _value.drag((finger * 100).round());
  }

  void _letGo() {
    if (_finger == null) return;
    setState(() => _finger = null);
    _value.dragEnd(_value.value);
  }

  void _set(int value) => _value.dragEnd(value.clamp(0, 100));

  void _toggleMute() => widget.onMute?.call(!widget.muted);

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _value,
    builder: (context, _) {
      final value = _value.value;
      return Stack(
        children: [
          Semantics(
            slider: true,
            label: widget.label,
            value: '$value%',
            increasedValue: '${(value + _keyStep).clamp(0, 100)}%',
            decreasedValue: '${(value - _keyStep).clamp(0, 100)}%',
            onIncrease: () => _set(_value.value + _keyStep),
            onDecrease: () => _set(_value.value - _keyStep),
            child: ExcludeSemantics(child: _keyboard(_gestures(_bar(value)))),
          ),
          if (widget.onMute != null)
            Positioned(
              left: 0,
              top: 0,
              bottom: 0,
              width: _muteWidth,
              child: Semantics(
                button: true,
                label: '${widget.label}: ${widget.muted ? 'включить' : 'выключить'} звук',
                child: MouseRegion(
                  cursor: SystemMouseCursors.click,
                  child: GestureDetector(behavior: HitTestBehavior.opaque, onTap: _toggleMute),
                ),
              ),
            ),
        ],
      );
    },
  );

  Widget _keyboard(Widget child) => FocusableActionDetector(
    onShowFocusHighlight: (on) => setState(() => _focused = on),
    shortcuts: const {
      SingleActivator(LogicalKeyboardKey.arrowLeft): _StepIntent(-_keyStep),
      SingleActivator(LogicalKeyboardKey.arrowDown): _StepIntent(-_keyStep),
      SingleActivator(LogicalKeyboardKey.arrowRight): _StepIntent(_keyStep),
      SingleActivator(LogicalKeyboardKey.arrowUp): _StepIntent(_keyStep),
    },
    actions: {
      _StepIntent: CallbackAction<_StepIntent>(onInvoke: (intent) => _set(_value.value + intent.by)),
      ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) => _toggleMute()),
    },
    child: FocusRing(visible: _focused, radius: AppSizes.controlRadius, child: child),
  );

  Widget _gestures(Widget child) => GestureDetector(
    behavior: HitTestBehavior.opaque,
    dragStartBehavior: DragStartBehavior.down,
    onTapUp: (d) {
      _follow(d.localPosition);
      _letGo();
    },
    onHorizontalDragStart: (d) => _follow(d.localPosition),
    onHorizontalDragUpdate: (d) => _follow(d.localPosition),
    onHorizontalDragEnd: (_) => _letGo(),
    onHorizontalDragCancel: _letGo,
    child: child,
  );

  Widget _bar(int value) => TweenAnimationBuilder<double>(
    tween: Tween(end: _finger ?? value / 100),
    duration: _finger == null ? Motion.of(context) : Duration.zero,
    curve: Motion.curve,
    builder: (context, fraction, _) => ClipRRect(
      borderRadius: BorderRadius.circular(AppSizes.controlRadius),
      child: ColoredBox(
        color: AppColors.control,
        child: Stack(
          children: [
            _content(value, AppColors.text),
            Positioned.fill(
              child: ClipRRect(
                clipper: _Filled(fraction),
                child: ColoredBox(
                  color: widget.muted ? AppColors.inactive : AppColors.accent,
                  child: _content(value, widget.muted ? AppColors.text : AppColors.onAccent),
                ),
              ),
            ),
          ],
        ),
      ),
    ),
  );

  /// Drawn twice, so the text changes color exactly at the edge of the fill.
  Widget _content(int value, Color color) => ConstrainedBox(
    constraints: const BoxConstraints(minHeight: AppSizes.controlHeight),
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16),
      child: Row(
        spacing: AppSizes.gap,
        children: [
          PhosphorIcon(widget.muted ? 'speaker-slash' : widget.icon, color: color),
          Expanded(
            child: Text(
              widget.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: AppText.strong.copyWith(color: color),
            ),
          ),
          Text(
            '$value',
            style: AppText.strong.copyWith(color: color, fontFeatures: const [FontFeature.tabularFigures()]),
          ),
        ],
      ),
    ),
  );
}

class _StepIntent extends Intent {
  const _StepIntent(this.by);

  final int by;
}

class _Filled extends CustomClipper<RRect> {
  const _Filled(this.fraction);

  final double fraction;

  @override
  RRect getClip(Size size) => RRect.fromLTRBAndCorners(
    0,
    0,
    size.width * fraction,
    size.height,
    topRight: const Radius.circular(5),
    bottomRight: const Radius.circular(5),
  );

  @override
  bool shouldReclip(_Filled old) => old.fraction != fraction;
}
