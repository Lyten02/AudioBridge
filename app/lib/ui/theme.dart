/// The look in one place: colors, sizes, text styles and motion of the approved design.
library;

import 'package:material_ui/material_ui.dart';

abstract final class AppColors {
  static const background = Color(0xFF101314);
  static const card = Color(0xFF191D1F);

  /// Volume bars, tiles that are off, hovered buttons.
  static const control = Color(0xFF24292C);
  static const text = Color(0xFFEEF1F1);
  static const muted = Color(0xFF96A0A3);
  static const accent = Color(0xFF3CC8CF);
  static const onAccent = Color(0xFF06282A);
  static const tileOn = Color(0xFF173A3D);
  static const onTileOn = Color(0xFFA9EEF1);
  static const switchOff = Color(0xFF3A4245);
  static const knobOff = Color(0xFFC3CBCD);

  /// Fill of a muted volume bar, the grip of a sheet.
  static const inactive = Color(0xFF4B5558);
  static const danger = Color(0xFFF58A8A);
  static const scrim = Color(0x99000000);
}

abstract final class AppSizes {
  static const cardRadius = 24.0;
  static const controlRadius = 16.0;
  static const buttonRadius = 14.0;
  static const sheetRadius = 28.0;
  static const cardPadding = 18.0;
  static const controlHeight = 52.0;
  static const gap = 12.0;
  static const smallGap = 8.0;

  /// Smallest touch target.
  static const target = 48.0;
  static const icon = 22.0;

  /// Below this width the two columns of the PC window stack.
  static const wide = 640.0;
}

abstract final class AppText {
  static const body = TextStyle(fontSize: 15, height: 1.35, color: AppColors.text);
  static const strong = TextStyle(fontSize: 15, height: 1.35, fontWeight: FontWeight.w600);
  static const medium = TextStyle(fontSize: 15, height: 1.35, fontWeight: FontWeight.w500);
  static const value = TextStyle(fontSize: 15, height: 1.35, fontWeight: FontWeight.w500, color: AppColors.accent);
  static const caption = TextStyle(fontSize: 13, height: 1.35, color: AppColors.muted);
  static const tile = TextStyle(fontSize: 14, height: 1.35, fontWeight: FontWeight.w500);
  static const cardTitle = TextStyle(fontSize: 18, height: 1.2, fontWeight: FontWeight.w600);
  static const windowTitle = TextStyle(fontSize: 20, height: 1.35, fontWeight: FontWeight.w600);
  static const phoneTitle = TextStyle(fontSize: 24, height: 1.35, fontWeight: FontWeight.w600);
}

abstract final class Motion {
  static const curve = Cubic(.2, .8, .2, 1);

  /// 180 ms, or nothing when the system has animations switched off.
  static Duration of(BuildContext context) =>
      MediaQuery.disableAnimationsOf(context) ? Duration.zero : const Duration(milliseconds: 180);
}

ThemeData appTheme() {
  const colors = ColorScheme.dark(
    primary: AppColors.accent,
    onPrimary: AppColors.onAccent,
    surface: AppColors.background,
    onSurface: AppColors.text,
    error: AppColors.danger,
  );
  final base = ThemeData(colorScheme: colors, fontFamily: 'Onest', splashFactory: NoSplash.splashFactory);
  return base.copyWith(
    scaffoldBackgroundColor: AppColors.background,
    textTheme: base.textTheme.copyWith(bodyMedium: AppText.body.copyWith(fontFamily: 'Onest')),
    snackBarTheme: SnackBarThemeData(
      backgroundColor: AppColors.control,
      contentTextStyle: AppText.body.copyWith(fontFamily: 'Onest'),
      behavior: SnackBarBehavior.floating,
      width: 340,
      elevation: 0,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(AppSizes.controlRadius)),
    ),
  );
}
