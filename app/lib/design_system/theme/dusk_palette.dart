import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_colors.dart';
import 'package:flutter/material.dart';

/// 8 curated seed presets for custom theme generation (zero raw colors in screens).
@immutable
class DuskSeedPreset {
  const DuskSeedPreset({
    required this.id,
    required this.label,
    required this.color,
  });

  final String id;
  final String label;
  final Color color;
}

const List<DuskSeedPreset> kDuskSeedPresets = <DuskSeedPreset>[
  DuskSeedPreset(id: 'dusklight', label: '暮光青', color: Color(0xFF13C097)),
  DuskSeedPreset(id: 'sakura', label: '樱粉', color: Color(0xFFE86C9B)),
  DuskSeedPreset(id: 'amber', label: '琥珀', color: Color(0xFFE09F3E)),
  DuskSeedPreset(id: 'indigo', label: '靛蓝', color: Color(0xFF5B7CFA)),
  DuskSeedPreset(id: 'violet', label: '紫罗兰', color: Color(0xFF9B6BFF)),
  DuskSeedPreset(id: 'coral', label: '珊瑚', color: Color(0xFFEB6F5D)),
  DuskSeedPreset(id: 'pine', label: '松绿', color: Color(0xFF2E9E6E)),
  DuskSeedPreset(id: 'slate', label: '石墨', color: Color(0xFF6B7B8C)),
];

/// Dynamic palette generator preserving Dusklight's tonal hierarchy while
/// enforcing WCAG 2.1 AA (>= 4.5:1) contrast on foreground text tokens.
abstract final class DuskPalette {
  static double contrastRatio(Color fg, Color bg) {
    final l1 = fg.computeLuminance();
    final l2 = bg.computeLuminance();
    final lighter = l1 > l2 ? l1 : l2;
    final darker = l1 > l2 ? l2 : l1;
    return (lighter + 0.05) / (darker + 0.05);
  }

  /// Adjusts [foreground] lightness along HSL until its contrast against [background]
  /// reaches at least [minRatio] (default `4.5`).
  static Color ensureContrast(
    Color foreground,
    Color background, {
    double minRatio = 4.5,
  }) {
    if (contrastRatio(foreground, background) >= minRatio) {
      return foreground;
    }
    final bgLight = background.computeLuminance() > 0.45;
    final hsl = HSLColor.fromColor(foreground);
    var best = foreground;
    var bestRatio = contrastRatio(foreground, background);

    for (var step = 1; step <= 24; step++) {
      final delta = step * 0.04;
      final nextL =
          bgLight
              ? (hsl.lightness - delta).clamp(0.02, 0.98)
              : (hsl.lightness + delta).clamp(0.02, 0.98);
      final candidate = hsl.withLightness(nextL).toColor();
      final ratio = contrastRatio(candidate, background);
      if (ratio >= minRatio) {
        return candidate;
      }
      if (ratio > bestRatio) {
        bestRatio = ratio;
        best = candidate;
      }
    }

    final fallback =
        bgLight ? const Color(0xFF0A0D0C) : const Color(0xFFF6FAF8);
    return contrastRatio(fallback, background) > bestRatio ? fallback : best;
  }

  /// Generates a full [DuskThemeColors] token set from [seed] and [brightness].
  static DuskThemeColors fromSeed(Color seed, Brightness brightness) {
    final seedHsl = HSLColor.fromColor(seed);
    final hue = seedHsl.hue;
    final chroma = seedHsl.saturation.clamp(0.08, 0.85);
    final isLight = brightness == Brightness.light;

    Color tone(double sFactor, double lightness, {double alpha = 1.0}) {
      return HSLColor.fromAHSL(
        alpha,
        hue,
        (chroma * sFactor).clamp(0.0, 0.92),
        lightness.clamp(0.0, 1.0),
      ).toColor();
    }

    if (isLight) {
      final brandPrimary = ensureContrast(
        tone(0.95, 0.28),
        tone(0.28, 0.96),
        minRatio: 4.5,
      );
      final surfaceCanvas = tone(0.26, 0.94);
      final surfaceBase = tone(0.30, 0.97);
      const surfaceElevated1 = Color(0xFFFFFFFF);
      final surfaceElevated2 = tone(0.26, 0.91);
      final surfaceElevated3 = tone(0.26, 0.87);

      final textPrimary = ensureContrast(
        tone(0.20, 0.08),
        surfaceElevated1,
        minRatio: 7.0,
      );
      final textSecondary = ensureContrast(
        tone(0.18, 0.28),
        surfaceCanvas,
        minRatio: 4.5,
      );
      final textMuted = ensureContrast(
        tone(0.16, 0.36),
        surfaceCanvas,
        minRatio: 4.5,
      );
      final textOnPrimary = ensureContrast(
        const Color(0xFFFFFFFF),
        brandPrimary,
        minRatio: 4.5,
      );

      return DuskThemeColors(
        brandPrimary: brandPrimary,
        brandPrimaryHover: tone(0.95, 0.24),
        brandPrimaryDeep: tone(0.98, 0.21),
        brandSecondary: tone(0.75, 0.34),
        brandTintSubtle: brandPrimary.withValues(alpha: 0.11),
        surfaceCanvas: surfaceCanvas,
        surfaceBase: surfaceBase,
        surfaceElevated1: surfaceElevated1,
        surfaceElevated2: surfaceElevated2,
        surfaceElevated3: surfaceElevated3,
        glassFill: surfaceBase.withValues(alpha: 0.72),
        glassFillHeavy: const Color(0xFFFFFFFF).withValues(alpha: 0.82),
        glassFillLowOverhead: surfaceBase.withValues(alpha: 0.95),
        glassTopHighlight: const Color(0xFFFFFFFF).withValues(alpha: 0.85),
        glassShadow: tone(0.35, 0.08, alpha: 0.08),
        borderSubtle: tone(0.20, 0.08, alpha: 0.09),
        borderStrong: tone(0.20, 0.08, alpha: 0.18),
        textPrimary: textPrimary,
        textSecondary: textSecondary,
        textMuted: textMuted,
        textOnPrimary: textOnPrimary,
        semanticSuccess: DuskLightColors.semanticSuccess,
        semanticSuccessTint: DuskLightColors.semanticSuccessTint,
        semanticWarning: DuskLightColors.semanticWarning,
        semanticWarningTint: DuskLightColors.semanticWarningTint,
        semanticDanger: DuskLightColors.semanticDanger,
        semanticDangerTint: DuskLightColors.semanticDangerTint,
        semanticInfo: DuskLightColors.semanticInfo,
        semanticInfoTint: DuskLightColors.semanticInfoTint,
      );
    }

    final brandPrimary = tone(0.92, 0.45);
    final surfaceCanvas = tone(0.28, 0.035);
    final surfaceBase = tone(0.30, 0.06);
    final surfaceElevated1 = tone(0.28, 0.09);
    final surfaceElevated2 = tone(0.28, 0.125);
    final surfaceElevated3 = tone(0.28, 0.165);

    final textPrimary = ensureContrast(
      tone(0.30, 0.94),
      surfaceElevated1,
      minRatio: 7.0,
    );
    final textSecondary = ensureContrast(
      tone(0.18, 0.72),
      surfaceElevated1,
      minRatio: 4.5,
    );
    final textMuted = ensureContrast(
      tone(0.16, 0.62),
      surfaceElevated1,
      minRatio: 4.5,
    );
    final textOnPrimary = ensureContrast(
      const Color(0xFF04120E),
      brandPrimary,
      minRatio: 4.5,
    );

    return DuskThemeColors(
      brandPrimary: brandPrimary,
      brandPrimaryHover: tone(0.95, 0.50),
      brandPrimaryDeep: tone(0.92, 0.34),
      brandSecondary: tone(0.70, 0.62),
      brandTintSubtle: brandPrimary.withValues(alpha: 0.14),
      surfaceCanvas: surfaceCanvas,
      surfaceBase: surfaceBase,
      surfaceElevated1: surfaceElevated1,
      surfaceElevated2: surfaceElevated2,
      surfaceElevated3: surfaceElevated3,
      glassFill: surfaceElevated1.withValues(alpha: 0.68),
      glassFillHeavy: surfaceBase.withValues(alpha: 0.78),
      glassFillLowOverhead: surfaceElevated1.withValues(alpha: 0.94),
      glassTopHighlight: tone(0.65, 0.90, alpha: 0.15),
      glassShadow: const Color(0xFF000000).withValues(alpha: 0.36),
      borderSubtle: tone(0.35, 0.76, alpha: 0.11),
      borderStrong: tone(0.35, 0.76, alpha: 0.24),
      textPrimary: textPrimary,
      textSecondary: textSecondary,
      textMuted: textMuted,
      textOnPrimary: textOnPrimary,
      semanticSuccess: DuskDarkColors.semanticSuccess,
      semanticSuccessTint: DuskDarkColors.semanticSuccessTint,
      semanticWarning: DuskDarkColors.semanticWarning,
      semanticWarningTint: DuskDarkColors.semanticWarningTint,
      semanticDanger: DuskDarkColors.semanticDanger,
      semanticDangerTint: DuskDarkColors.semanticDangerTint,
      semanticInfo: DuskDarkColors.semanticInfo,
      semanticInfoTint: DuskDarkColors.semanticInfoTint,
    );
  }
}
