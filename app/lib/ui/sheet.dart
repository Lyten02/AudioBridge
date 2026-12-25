/// A sheet over the screen: slides up from the bottom, or stands in the middle of a wide window. Esc, a press
/// outside and the system "back" close it.
library;

import 'package:material_ui/material_ui.dart';

import 'controls.dart';
import 'theme.dart';

Future<T?> showSheet<T>(BuildContext context, WidgetBuilder builder) {
  final wide = MediaQuery.sizeOf(context).width >= AppSizes.wide;
  if (wide) {
    return showDialog<T>(
      context: context,
      barrierColor: AppColors.scrim,
      barrierLabel: 'Закрыть',
      animationStyle: AnimationStyle(duration: Motion.of(context), reverseDuration: Motion.of(context)),
      builder: (context) => Dialog(
        backgroundColor: AppColors.card,
        elevation: 0,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(AppSizes.sheetRadius)),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 360),
          child: SingleChildScrollView(padding: const EdgeInsets.all(20), child: builder(context)),
        ),
      ),
    );
  }
  return showModalBottomSheet<T>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: AppColors.card,
    barrierColor: AppColors.scrim,
    barrierLabel: 'Закрыть',
    elevation: 0,
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(AppSizes.sheetRadius)),
    ),
    sheetAnimationStyle: AnimationStyle(duration: Motion.of(context), reverseDuration: Motion.of(context)),
    builder: (context) => SafeArea(
      top: false,
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 22),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Center(
              child: Container(
                width: 36,
                height: 4,
                margin: const EdgeInsets.only(bottom: 16),
                decoration: BoxDecoration(color: AppColors.inactive, borderRadius: BorderRadius.circular(2)),
              ),
            ),
            builder(context),
          ],
        ),
      ),
    ),
  );
}

class SheetTitle extends StatelessWidget {
  const SheetTitle(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 6),
    child: Semantics(header: true, child: Text(text, style: AppText.cardTitle)),
  );
}

/// One of several values; null when the user closed the sheet without choosing.
Future<Choice<T>?> showChoiceSheet<T>(BuildContext context, String title, List<Choice<T>> choices, T current) =>
    showSheet(
      context,
      (context) => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SheetTitle(title),
          for (final choice in choices)
            ActionRow(
              label: choice.label,
              selected: choice.value == current,
              color: choice.value == current ? AppColors.accent : null,
              trailing: choice.value == current ? const PhosphorIcon('check', color: AppColors.accent) : null,
              onPressed: () => Navigator.pop(context, choice),
            ),
        ],
      ),
    );

class Choice<T> {
  const Choice(this.value, this.label);

  final T value;
  final String label;
}

/// A row with the current choice; pressing it opens a menu beside the row (PC) or a sheet (phone).
class ChoiceRow<T> extends StatelessWidget {
  const ChoiceRow({
    required this.label,
    required this.value,
    required this.choices,
    required this.onChanged,
    required this.menu,
    super.key,
  });

  final String label;
  final T value;
  final List<Choice<T>> choices;
  final ValueChanged<T> onChanged;
  final bool menu;

  @override
  Widget build(BuildContext context) => ActionRow(
    label: label,
    onPressed: () => _choose(context),
    trailing: ChoiceValue(choices.where((c) => c.value == value).firstOrNull?.label ?? ''),
  );

  Future<void> _choose(BuildContext context) async {
    final choice = menu ? await _showMenu(context) : await showChoiceSheet(context, label, choices, value);
    if (choice != null && choice.value != value) onChanged(choice.value);
  }

  Future<Choice<T>?> _showMenu(BuildContext context) {
    final row = context.findRenderObject()! as RenderBox;
    final overlay = Overlay.of(context).context.findRenderObject()! as RenderBox;
    final corner = row.localToGlobal(Offset(row.size.width, row.size.height), ancestor: overlay);
    return showMenu<Choice<T>>(
      context: context,
      color: AppColors.control,
      elevation: 0,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(AppSizes.controlRadius)),
      popUpAnimationStyle: AnimationStyle(duration: Motion.of(context), reverseDuration: Motion.of(context)),
      position: RelativeRect.fromLTRB(corner.dx - 1, corner.dy, overlay.size.width - corner.dx, 0),
      items: [
        for (final choice in choices)
          PopupMenuItem(
            value: choice,
            height: AppSizes.target,
            child: Text(
              choice.label,
              style: AppText.body.copyWith(
                fontFamily: 'Onest',
                color: choice.value == value ? AppColors.accent : AppColors.text,
              ),
            ),
          ),
      ],
    );
  }
}
