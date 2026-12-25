/// The card of one device: who it is, how it is connected, and its controls below.
library;

import 'package:material_ui/material_ui.dart';

import 'controls.dart';
import 'theme.dart';

class DeviceCard extends StatelessWidget {
  const DeviceCard({
    this.icon,
    this.title,
    this.subtitle,
    this.trailing,
    this.dimmed = false,
    this.compact = false,
    this.onPressed,
    this.children = const [],
    super.key,
  });

  final String? icon;

  /// Null = a card without a header.
  final String? title;
  final String? subtitle;

  /// A button at the end of the header.
  final Widget? trailing;

  /// Offline: the header only, faded.
  final bool dimmed;

  /// The denser header of the phone's cards.
  final bool compact;

  /// Pressing the header, or the whole card when there is nothing below it.
  final VoidCallback? onPressed;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final title = this.title;
    final flat = children.isEmpty;
    Widget? header = title == null
        ? null
        : DeviceHeader(title: title, icon: icon, subtitle: subtitle, trailing: trailing);
    if (header != null && flat && compact) {
      header = Padding(padding: const EdgeInsets.symmetric(vertical: 6), child: header);
    }
    if (header != null && onPressed != null) {
      header = Pressable(onPressed: onPressed, radius: AppSizes.buttonRadius, child: header);
    }
    return Opacity(
      opacity: dimmed ? .6 : 1,
      child: Container(
        padding: EdgeInsets.symmetric(
          horizontal: AppSizes.cardPadding,
          vertical: flat && compact ? 6 : AppSizes.cardPadding,
        ),
        decoration: BoxDecoration(color: AppColors.card, borderRadius: BorderRadius.circular(AppSizes.cardRadius)),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ?header,
            if (header != null && !flat) SizedBox(height: compact ? 10 : 14),
            ...children,
          ],
        ),
      ),
    );
  }
}

/// Icon, name and connection of a device; also the top of its sheet.
class DeviceHeader extends StatelessWidget {
  const DeviceHeader({required this.title, this.icon, this.subtitle, this.trailing, super.key});

  final String title;
  final String? icon;
  final String? subtitle;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) => Row(
    spacing: AppSizes.gap,
    children: [
      if (icon case final icon?) PhosphorIcon(icon, size: 28, color: AppColors.accent),
      Expanded(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(title, maxLines: 1, overflow: TextOverflow.ellipsis, style: AppText.cardTitle),
            if (subtitle case final subtitle?)
              Text(subtitle, maxLines: 1, overflow: TextOverflow.ellipsis, style: AppText.caption),
          ],
        ),
      ),
      ?trailing,
    ],
  );
}
