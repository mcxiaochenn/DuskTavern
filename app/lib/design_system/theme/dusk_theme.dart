import 'package:dusk_tavern/design_system/tokens/dusk_colors.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Complete Dusklight Glass color tokens from `docs/DESIGN_SYSTEM.md` §2.
@immutable
class DuskThemeColors extends ThemeExtension<DuskThemeColors> {
  const DuskThemeColors({
    required this.brandPrimary,
    required this.brandPrimaryHover,
    required this.brandPrimaryDeep,
    required this.brandSecondary,
    required this.brandTintSubtle,
    required this.surfaceCanvas,
    required this.surfaceBase,
    required this.surfaceElevated1,
    required this.surfaceElevated2,
    required this.surfaceElevated3,
    required this.glassFill,
    required this.glassFillHeavy,
    required this.glassFillLowOverhead,
    required this.glassTopHighlight,
    required this.glassShadow,
    required this.borderSubtle,
    required this.borderStrong,
    required this.textPrimary,
    required this.textSecondary,
    required this.textMuted,
    required this.textOnPrimary,
    required this.semanticSuccess,
    required this.semanticSuccessTint,
    required this.semanticWarning,
    required this.semanticWarningTint,
    required this.semanticDanger,
    required this.semanticDangerTint,
    required this.semanticInfo,
    required this.semanticInfoTint,
  });

  final Color brandPrimary;
  final Color brandPrimaryHover;
  final Color brandPrimaryDeep;
  final Color brandSecondary;
  final Color brandTintSubtle;

  final Color surfaceCanvas;
  final Color surfaceBase;
  final Color surfaceElevated1;
  final Color surfaceElevated2;
  final Color surfaceElevated3;

  final Color glassFill;
  final Color glassFillHeavy;
  final Color glassFillLowOverhead;
  final Color glassTopHighlight;
  final Color glassShadow;

  final Color borderSubtle;
  final Color borderStrong;

  final Color textPrimary;
  final Color textSecondary;
  final Color textMuted;
  final Color textOnPrimary;

  final Color semanticSuccess;
  final Color semanticSuccessTint;
  final Color semanticWarning;
  final Color semanticWarningTint;
  final Color semanticDanger;
  final Color semanticDangerTint;
  final Color semanticInfo;
  final Color semanticInfoTint;

  static const DuskThemeColors dark = DuskThemeColors(
    brandPrimary: DuskDarkColors.brandPrimary,
    brandPrimaryHover: DuskDarkColors.brandPrimaryHover,
    brandPrimaryDeep: DuskDarkColors.brandPrimaryDeep,
    brandSecondary: DuskDarkColors.brandSecondary,
    brandTintSubtle: DuskDarkColors.brandTintSubtle,
    surfaceCanvas: DuskDarkColors.surfaceCanvas,
    surfaceBase: DuskDarkColors.surfaceBase,
    surfaceElevated1: DuskDarkColors.surfaceElevated1,
    surfaceElevated2: DuskDarkColors.surfaceElevated2,
    surfaceElevated3: DuskDarkColors.surfaceElevated3,
    glassFill: DuskDarkColors.glassFill,
    glassFillHeavy: DuskDarkColors.glassFillHeavy,
    glassFillLowOverhead: DuskDarkColors.glassFillLowOverhead,
    glassTopHighlight: DuskDarkColors.glassTopHighlight,
    glassShadow: DuskDarkColors.glassShadow,
    borderSubtle: DuskDarkColors.borderSubtle,
    borderStrong: DuskDarkColors.borderStrong,
    textPrimary: DuskDarkColors.textPrimary,
    textSecondary: DuskDarkColors.textSecondary,
    textMuted: DuskDarkColors.textMuted,
    textOnPrimary: DuskDarkColors.textOnPrimary,
    semanticSuccess: DuskDarkColors.semanticSuccess,
    semanticSuccessTint: DuskDarkColors.semanticSuccessTint,
    semanticWarning: DuskDarkColors.semanticWarning,
    semanticWarningTint: DuskDarkColors.semanticWarningTint,
    semanticDanger: DuskDarkColors.semanticDanger,
    semanticDangerTint: DuskDarkColors.semanticDangerTint,
    semanticInfo: DuskDarkColors.semanticInfo,
    semanticInfoTint: DuskDarkColors.semanticInfoTint,
  );

  static const DuskThemeColors light = DuskThemeColors(
    brandPrimary: DuskLightColors.brandPrimary,
    brandPrimaryHover: DuskLightColors.brandPrimaryHover,
    brandPrimaryDeep: DuskLightColors.brandPrimaryDeep,
    brandSecondary: DuskLightColors.brandSecondary,
    brandTintSubtle: DuskLightColors.brandTintSubtle,
    surfaceCanvas: DuskLightColors.surfaceCanvas,
    surfaceBase: DuskLightColors.surfaceBase,
    surfaceElevated1: DuskLightColors.surfaceElevated1,
    surfaceElevated2: DuskLightColors.surfaceElevated2,
    surfaceElevated3: DuskLightColors.surfaceElevated3,
    glassFill: DuskLightColors.glassFill,
    glassFillHeavy: DuskLightColors.glassFillHeavy,
    glassFillLowOverhead: DuskLightColors.glassFillLowOverhead,
    glassTopHighlight: DuskLightColors.glassTopHighlight,
    glassShadow: DuskLightColors.glassShadow,
    borderSubtle: DuskLightColors.borderSubtle,
    borderStrong: DuskLightColors.borderStrong,
    textPrimary: DuskLightColors.textPrimary,
    textSecondary: DuskLightColors.textSecondary,
    textMuted: DuskLightColors.textMuted,
    textOnPrimary: DuskLightColors.textOnPrimary,
    semanticSuccess: DuskLightColors.semanticSuccess,
    semanticSuccessTint: DuskLightColors.semanticSuccessTint,
    semanticWarning: DuskLightColors.semanticWarning,
    semanticWarningTint: DuskLightColors.semanticWarningTint,
    semanticDanger: DuskLightColors.semanticDanger,
    semanticDangerTint: DuskLightColors.semanticDangerTint,
    semanticInfo: DuskLightColors.semanticInfo,
    semanticInfoTint: DuskLightColors.semanticInfoTint,
  );

  /// Reads [DuskThemeColors] from [context], falling back by brightness.
  static DuskThemeColors of(BuildContext context) {
    final theme = Theme.of(context);
    return theme.extension<DuskThemeColors>() ??
        (theme.brightness == Brightness.light ? light : dark);
  }

  @override
  DuskThemeColors copyWith({
    Color? brandPrimary,
    Color? brandPrimaryHover,
    Color? brandPrimaryDeep,
    Color? brandSecondary,
    Color? brandTintSubtle,
    Color? surfaceCanvas,
    Color? surfaceBase,
    Color? surfaceElevated1,
    Color? surfaceElevated2,
    Color? surfaceElevated3,
    Color? glassFill,
    Color? glassFillHeavy,
    Color? glassFillLowOverhead,
    Color? glassTopHighlight,
    Color? glassShadow,
    Color? borderSubtle,
    Color? borderStrong,
    Color? textPrimary,
    Color? textSecondary,
    Color? textMuted,
    Color? textOnPrimary,
    Color? semanticSuccess,
    Color? semanticSuccessTint,
    Color? semanticWarning,
    Color? semanticWarningTint,
    Color? semanticDanger,
    Color? semanticDangerTint,
    Color? semanticInfo,
    Color? semanticInfoTint,
  }) {
    return DuskThemeColors(
      brandPrimary: brandPrimary ?? this.brandPrimary,
      brandPrimaryHover: brandPrimaryHover ?? this.brandPrimaryHover,
      brandPrimaryDeep: brandPrimaryDeep ?? this.brandPrimaryDeep,
      brandSecondary: brandSecondary ?? this.brandSecondary,
      brandTintSubtle: brandTintSubtle ?? this.brandTintSubtle,
      surfaceCanvas: surfaceCanvas ?? this.surfaceCanvas,
      surfaceBase: surfaceBase ?? this.surfaceBase,
      surfaceElevated1: surfaceElevated1 ?? this.surfaceElevated1,
      surfaceElevated2: surfaceElevated2 ?? this.surfaceElevated2,
      surfaceElevated3: surfaceElevated3 ?? this.surfaceElevated3,
      glassFill: glassFill ?? this.glassFill,
      glassFillHeavy: glassFillHeavy ?? this.glassFillHeavy,
      glassFillLowOverhead: glassFillLowOverhead ?? this.glassFillLowOverhead,
      glassTopHighlight: glassTopHighlight ?? this.glassTopHighlight,
      glassShadow: glassShadow ?? this.glassShadow,
      borderSubtle: borderSubtle ?? this.borderSubtle,
      borderStrong: borderStrong ?? this.borderStrong,
      textPrimary: textPrimary ?? this.textPrimary,
      textSecondary: textSecondary ?? this.textSecondary,
      textMuted: textMuted ?? this.textMuted,
      textOnPrimary: textOnPrimary ?? this.textOnPrimary,
      semanticSuccess: semanticSuccess ?? this.semanticSuccess,
      semanticSuccessTint: semanticSuccessTint ?? this.semanticSuccessTint,
      semanticWarning: semanticWarning ?? this.semanticWarning,
      semanticWarningTint: semanticWarningTint ?? this.semanticWarningTint,
      semanticDanger: semanticDanger ?? this.semanticDanger,
      semanticDangerTint: semanticDangerTint ?? this.semanticDangerTint,
      semanticInfo: semanticInfo ?? this.semanticInfo,
      semanticInfoTint: semanticInfoTint ?? this.semanticInfoTint,
    );
  }

  @override
  DuskThemeColors lerp(ThemeExtension<DuskThemeColors>? other, double t) {
    if (other is! DuskThemeColors) {
      return this;
    }
    return DuskThemeColors(
      brandPrimary: Color.lerp(brandPrimary, other.brandPrimary, t)!,
      brandPrimaryHover:
          Color.lerp(brandPrimaryHover, other.brandPrimaryHover, t)!,
      brandPrimaryDeep:
          Color.lerp(brandPrimaryDeep, other.brandPrimaryDeep, t)!,
      brandSecondary: Color.lerp(brandSecondary, other.brandSecondary, t)!,
      brandTintSubtle: Color.lerp(brandTintSubtle, other.brandTintSubtle, t)!,
      surfaceCanvas: Color.lerp(surfaceCanvas, other.surfaceCanvas, t)!,
      surfaceBase: Color.lerp(surfaceBase, other.surfaceBase, t)!,
      surfaceElevated1:
          Color.lerp(surfaceElevated1, other.surfaceElevated1, t)!,
      surfaceElevated2:
          Color.lerp(surfaceElevated2, other.surfaceElevated2, t)!,
      surfaceElevated3:
          Color.lerp(surfaceElevated3, other.surfaceElevated3, t)!,
      glassFill: Color.lerp(glassFill, other.glassFill, t)!,
      glassFillHeavy: Color.lerp(glassFillHeavy, other.glassFillHeavy, t)!,
      glassFillLowOverhead:
          Color.lerp(glassFillLowOverhead, other.glassFillLowOverhead, t)!,
      glassTopHighlight:
          Color.lerp(glassTopHighlight, other.glassTopHighlight, t)!,
      glassShadow: Color.lerp(glassShadow, other.glassShadow, t)!,
      borderSubtle: Color.lerp(borderSubtle, other.borderSubtle, t)!,
      borderStrong: Color.lerp(borderStrong, other.borderStrong, t)!,
      textPrimary: Color.lerp(textPrimary, other.textPrimary, t)!,
      textSecondary: Color.lerp(textSecondary, other.textSecondary, t)!,
      textMuted: Color.lerp(textMuted, other.textMuted, t)!,
      textOnPrimary: Color.lerp(textOnPrimary, other.textOnPrimary, t)!,
      semanticSuccess: Color.lerp(semanticSuccess, other.semanticSuccess, t)!,
      semanticSuccessTint:
          Color.lerp(semanticSuccessTint, other.semanticSuccessTint, t)!,
      semanticWarning: Color.lerp(semanticWarning, other.semanticWarning, t)!,
      semanticWarningTint:
          Color.lerp(semanticWarningTint, other.semanticWarningTint, t)!,
      semanticDanger: Color.lerp(semanticDanger, other.semanticDanger, t)!,
      semanticDangerTint:
          Color.lerp(semanticDangerTint, other.semanticDangerTint, t)!,
      semanticInfo: Color.lerp(semanticInfo, other.semanticInfo, t)!,
      semanticInfoTint:
          Color.lerp(semanticInfoTint, other.semanticInfoTint, t)!,
    );
  }
}

/// Factory for dark and light Dusklight Glass [ThemeData].
abstract final class DuskTheme {
  static ThemeData dark({
    DuskThemeColors? colors,
    String? fontFamily,
    PageTransitionsTheme? pageTransitionsTheme,
  }) {
    return _buildTheme(
      brightness: Brightness.dark,
      colors: colors ?? DuskThemeColors.dark,
      fontFamily: fontFamily,
      pageTransitionsTheme: pageTransitionsTheme,
    );
  }

  static ThemeData light({
    DuskThemeColors? colors,
    String? fontFamily,
    PageTransitionsTheme? pageTransitionsTheme,
  }) {
    return _buildTheme(
      brightness: Brightness.light,
      colors: colors ?? DuskThemeColors.light,
      fontFamily: fontFamily,
      pageTransitionsTheme: pageTransitionsTheme,
    );
  }

  static ThemeData _buildTheme({
    required Brightness brightness,
    required DuskThemeColors colors,
    String? fontFamily,
    PageTransitionsTheme? pageTransitionsTheme,
  }) {
    final isLight = brightness == Brightness.light;
    final primaryContainer = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceBase,
    );
    final errorContainer = Color.alphaBlend(
      colors.semanticDangerTint,
      colors.surfaceBase,
    );

    final colorScheme = ColorScheme(
      brightness: brightness,
      primary: colors.brandPrimary,
      onPrimary: colors.textOnPrimary,
      primaryContainer: primaryContainer,
      onPrimaryContainer:
          isLight ? colors.brandPrimaryDeep : colors.brandPrimary,
      secondary: colors.brandSecondary,
      onSecondary: colors.textOnPrimary,
      secondaryContainer: colors.surfaceElevated2,
      onSecondaryContainer: colors.textPrimary,
      error: colors.semanticDanger,
      onError: colors.textOnPrimary,
      errorContainer: errorContainer,
      onErrorContainer: colors.semanticDanger,
      surface: colors.surfaceBase,
      onSurface: colors.textPrimary,
      onSurfaceVariant: colors.textSecondary,
      outline: colors.borderStrong,
      outlineVariant: colors.borderSubtle,
      surfaceContainerLowest: colors.surfaceCanvas,
      surfaceContainerLow: colors.surfaceBase,
      surfaceContainer: colors.surfaceElevated1,
      surfaceContainerHigh: colors.surfaceElevated2,
      surfaceContainerHighest: colors.surfaceElevated3,
    );

    final baseTheme = DuskTypography.buildTextTheme(
      primary: colors.textPrimary,
      secondary: colors.textSecondary,
      muted: colors.textMuted,
    );
    final textTheme =
        fontFamily == null || fontFamily.isEmpty
            ? baseTheme
            : baseTheme.apply(fontFamily: fontFamily);

    return ThemeData(
      useMaterial3: true,
      brightness: brightness,
      fontFamily: fontFamily,
      colorScheme: colorScheme,
      pageTransitionsTheme: pageTransitionsTheme,
      scaffoldBackgroundColor: colors.surfaceCanvas,
      canvasColor: colors.surfaceBase,
      cardColor: colors.surfaceElevated1,
      dividerColor: colors.borderSubtle,
      textTheme: textTheme,
      appBarTheme: AppBarTheme(
        backgroundColor: Colors.transparent,
        foregroundColor: colors.textPrimary,
        elevation: 0,
        scrolledUnderElevation: 0,
        surfaceTintColor: Colors.transparent,
        titleTextStyle: DuskTypography.title(colors.textPrimary),
      ),
      cardTheme: CardThemeData(
        color: colors.surfaceElevated1,
        elevation: 0,
        margin: EdgeInsets.zero,
        shape: DuskRadius.squircle(
          DuskRadius.md,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      dividerTheme: DividerThemeData(
        color: colors.borderSubtle,
        thickness: 1,
        space: 1,
      ),
      extensions: <ThemeExtension<dynamic>>[colors],
    );
  }
}
