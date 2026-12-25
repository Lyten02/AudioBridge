/// The small controls every screen is built from: icon, pressable surface, switch, buttons, tile and list rows.
/// All of them work by touch, mouse, keyboard (Tab, Space, Enter) and screen reader.
library;

import 'package:flutter_svg/flutter_svg.dart';
import 'package:material_ui/material_ui.dart';

import 'theme.dart';

/// An icon of assets/icons (Phosphor, see tool/phosphor.sh).
class PhosphorIcon extends StatelessWidget {
  const PhosphorIcon(this.name, {this.size = AppSizes.icon, this.color, super.key});

  final String name;
  final double size;

  /// Null = the color of the surrounding text.
  final Color? color;

  @override
  Widget build(BuildContext context) => SvgPicture.asset(
    'assets/icons/$name.svg',
    width: size,
    height: size,
    excludeFromSemantics: true,
    colorFilter: ColorFilter.mode(color ?? DefaultTextStyle.of(context).style.color!, BlendMode.srcIn),
  );
}

/// The base of everything that can be pressed: gestures, keyboard, focus ring and the screen reader node.
class Pressable extends StatefulWidget {
  const Pressable({
    required this.onPressed,
    required this.child,
    this.label,
    this.toggled,
    this.selected,
    this.radius = AppSizes.controlRadius,
    this.hoverColor,
    super.key,
  });

  final VoidCallback? onPressed;
  final Widget child;

  /// What a screen reader says; null = the texts inside.
  final String? label;

  /// Set for switches.
  final bool? toggled;

  /// Set for options of a choice.
  final bool? selected;
  final double radius;
  final Color? hoverColor;

  @override
  State<Pressable> createState() => _PressableState();
}

class _PressableState extends State<Pressable> {
  bool _focused = false;
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onPressed != null;
    final label = widget.label;
    return MergeSemantics(
      child: Semantics(
        button: widget.toggled == null,
        toggled: widget.toggled,
        selected: widget.selected,
        enabled: enabled,
        label: label,
        child: FocusableActionDetector(
          enabled: enabled,
          mouseCursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
          onShowFocusHighlight: (on) => setState(() => _focused = on),
          onShowHoverHighlight: (on) => setState(() => _hovered = on),
          actions: {ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) => widget.onPressed?.call())},
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: widget.onPressed,
            child: FocusRing(
              visible: _focused,
              radius: widget.radius,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: _hovered ? widget.hoverColor : null,
                  borderRadius: BorderRadius.circular(widget.radius),
                ),
                child: label == null ? widget.child : ExcludeSemantics(child: widget.child),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Outlines [child] while the keyboard is on it, without moving anything.
class FocusRing extends StatelessWidget {
  const FocusRing({required this.visible, required this.radius, required this.child, super.key});

  final bool visible;
  final double radius;
  final Widget child;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    position: DecorationPosition.foreground,
    decoration: BoxDecoration(
      borderRadius: BorderRadius.circular(radius),
      border: visible ? Border.all(color: AppColors.text, width: 2) : null,
    ),
    child: child,
  );
}

/// An icon button, 48 px to the finger.
class RoundButton extends StatelessWidget {
  const RoundButton({required this.icon, required this.label, required this.onPressed, this.filled = false, super.key});

  final String icon;
  final String label;
  final VoidCallback onPressed;

  /// The light circle of play/pause.
  final bool filled;

  @override
  Widget build(BuildContext context) => Tooltip(
    message: label,
    excludeFromSemantics: true,
    child: Pressable(
      label: label,
      onPressed: onPressed,
      radius: filled ? AppSizes.target / 2 : AppSizes.buttonRadius,
      hoverColor: filled ? null : AppColors.control,
      child: SizedBox.square(
        dimension: AppSizes.target,
        child: Center(
          child: filled
              ? Container(
                  width: 44,
                  height: 44,
                  alignment: Alignment.center,
                  decoration: const BoxDecoration(color: AppColors.text, shape: BoxShape.circle),
                  child: PhosphorIcon(icon, color: AppColors.background),
                )
              : PhosphorIcon(icon),
        ),
      ),
    ),
  );
}

/// The one button a screen without content offers.
class PrimaryButton extends StatelessWidget {
  const PrimaryButton({required this.label, required this.onPressed, this.icon, super.key});

  final String label;
  final String? icon;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) => Pressable(
    onPressed: onPressed,
    child: Container(
      constraints: const BoxConstraints(minHeight: AppSizes.controlHeight),
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 8),
      decoration: BoxDecoration(color: AppColors.accent, borderRadius: BorderRadius.circular(AppSizes.controlRadius)),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        mainAxisAlignment: MainAxisAlignment.center,
        spacing: 10,
        children: [
          if (icon case final icon?) PhosphorIcon(icon, color: AppColors.onAccent),
          Flexible(
            child: Text(label, style: AppText.strong.copyWith(color: AppColors.onAccent)),
          ),
        ],
      ),
    ),
  );
}

/// The picture of a switch; the row or header around it takes the press.
class SwitchKnob extends StatelessWidget {
  const SwitchKnob({required this.on, super.key});

  final bool on;

  @override
  Widget build(BuildContext context) {
    final duration = Motion.of(context);
    return AnimatedContainer(
      duration: duration,
      curve: Motion.curve,
      width: 46,
      height: 28,
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: on ? AppColors.accent : AppColors.switchOff,
        borderRadius: BorderRadius.circular(14),
      ),
      child: AnimatedAlign(
        duration: duration,
        curve: Motion.curve,
        alignment: on ? Alignment.centerRight : Alignment.centerLeft,
        child: AnimatedContainer(
          duration: duration,
          width: 20,
          height: 20,
          decoration: BoxDecoration(color: on ? AppColors.onAccent : AppColors.knobOff, shape: BoxShape.circle),
        ),
      ),
    );
  }
}

/// A list row: optional icon, label with an optional note under it, and what stands at the end.
class ActionRow extends StatelessWidget {
  const ActionRow({
    required this.label,
    required this.onPressed,
    this.icon,
    this.note,
    this.trailing,
    this.toggled,
    this.selected,
    this.color,
    super.key,
  });

  final String label;
  final VoidCallback? onPressed;
  final String? icon;
  final String? note;
  final Widget? trailing;
  final bool? toggled;
  final bool? selected;
  final Color? color;

  @override
  Widget build(BuildContext context) => Pressable(
    onPressed: onPressed,
    toggled: toggled,
    selected: selected,
    radius: AppSizes.buttonRadius,
    child: ConstrainedBox(
      constraints: const BoxConstraints(minHeight: AppSizes.controlHeight),
      child: Row(
        spacing: AppSizes.gap,
        children: [
          if (icon case final icon?) PhosphorIcon(icon, color: color),
          Expanded(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(label, style: TextStyle(color: color)),
                if (note case final note?) Text(note, style: AppText.caption),
              ],
            ),
          ),
          ?trailing,
        ],
      ),
    ),
  );
}

class SwitchRow extends StatelessWidget {
  const SwitchRow({required this.label, required this.value, required this.onChanged, this.icon, this.note, super.key});

  final String label;
  final bool value;
  final ValueChanged<bool> onChanged;
  final String? icon;
  final String? note;

  @override
  Widget build(BuildContext context) => ActionRow(
    label: label,
    icon: icon,
    note: note,
    toggled: value,
    onPressed: () => onChanged(!value),
    trailing: SwitchKnob(on: value),
  );
}

/// The current choice at the end of a row.
class ChoiceValue extends StatelessWidget {
  const ChoiceValue(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => ConstrainedBox(
    constraints: const BoxConstraints(maxWidth: 190),
    child: Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 4,
      children: [
        Flexible(
          child: Text(text, style: AppText.value, textAlign: TextAlign.end),
        ),
        const PhosphorIcon('caret-down', size: 14, color: AppColors.accent),
      ],
    ),
  );
}

/// A square of the phone's grid: lit while [on].
class Tile extends StatelessWidget {
  const Tile({
    required this.icon,
    required this.text,
    required this.on,
    required this.onPressed,
    this.label,
    this.toggles = true,
    super.key,
  });

  final String icon;
  final String text;
  final bool on;
  final VoidCallback onPressed;

  /// For the screen reader when [text] alone is not clear.
  final String? label;

  /// False when pressing opens something instead of switching.
  final bool toggles;

  @override
  Widget build(BuildContext context) {
    final color = on ? AppColors.onTileOn : AppColors.muted;
    return Pressable(
      onPressed: onPressed,
      toggled: toggles ? on : null,
      label: label ?? text,
      child: AnimatedContainer(
        duration: Motion.of(context),
        constraints: const BoxConstraints(minHeight: AppSizes.controlHeight),
        padding: const EdgeInsets.symmetric(horizontal: 13, vertical: 6),
        decoration: BoxDecoration(
          color: on ? AppColors.tileOn : AppColors.control,
          borderRadius: BorderRadius.circular(AppSizes.controlRadius),
        ),
        child: Row(
          spacing: 10,
          children: [
            PhosphorIcon(icon, color: color),
            Expanded(
              child: FittedBox(
                fit: BoxFit.scaleDown,
                alignment: Alignment.centerLeft,
                child: Text(text, style: AppText.tile.copyWith(color: color)),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Two tiles per line.
class TileGrid extends StatelessWidget {
  const TileGrid({required this.children, super.key});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Column(
    spacing: AppSizes.smallGap,
    children: [
      for (var i = 0; i < children.length; i += 2)
        Row(
          spacing: AppSizes.smallGap,
          children: [
            Expanded(child: children[i]),
            Expanded(child: i + 1 < children.length ? children[i + 1] : const SizedBox()),
          ],
        ),
    ],
  );
}
