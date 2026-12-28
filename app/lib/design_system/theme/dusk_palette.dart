import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_colors.dart';
import 'package:flutter/material.dart';

/// Curated seed presets for custom theme generation (zero raw colors in screens).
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
  DuskSeedPreset(id: 'dusklight', label: '默认', color: Color(0xFF13C097)),
  DuskSeedPreset(id: 'sakura', label: '樱粉', color: Color(0xFFE86C9B)),
  DuskSeedPreset(id: 'amber', label: '琥珀', color: Color(0xFFE09F3E)),
  DuskSeedPreset(id: 'indigo', label: '靛蓝', color: Color(0xFF5B7CFA)),
  DuskSeedPreset(id: 'violet', label: '紫罗兰', color: Color(0xFF9B6BFF)),
  DuskSeedPreset(id: 'coral', label: '珊瑚', color: Color(0xFFEB6F5D)),
  DuskSeedPreset(id: 'pine', label: '松绿', color: Color(0xFF2E9E6E)),
  DuskSeedPreset(id: 'slate', label: '石墨', color: Color(0xFF6B7B8C)),
  DuskSeedPreset(id: 'azure', label: '天青', color: Color(0xFF2FA4E7)),
  DuskSeedPreset(id: 'osmanthus', label: '金桂', color: Color(0xFFD9A62E)),
  DuskSeedPreset(id: 'deepsea', label: '深海', color: Color(0xFF2D6A9F)),
  DuskSeedPreset(id: 'rose', label: '玫瑰', color: Color(0xFFD65780)),
];

/// Monet contrast standard presets mapped to Flutter's `contrastLevel`.
enum MonetContrastLevel {
  standard(0.0, '标准'),
  medium(0.5, '中等对比'),
  high(1.0, '高对比');

  const MonetContrastLevel(this.level, this.label);

  final double level;
  final String label;
}

/// Human-readable Chinese labels for Flutter's native [DynamicSchemeVariant].
String monetVariantLabel(DynamicSchemeVariant variant) {
  return switch (variant) {
    DynamicSchemeVariant.tonalSpot => '柔和标准',
    DynamicSchemeVariant.vibrant => '鲜艳活力',
    DynamicSchemeVariant.expressive => '表现力撞色',
    DynamicSchemeVariant.fidelity => '高保真',
    DynamicSchemeVariant.content => '内容和谐',
    DynamicSchemeVariant.neutral => '低饱和中性',
    DynamicSchemeVariant.monochrome => '极简单色',
    DynamicSchemeVariant.rainbow => '彩虹多色',
    DynamicSchemeVariant.fruitSalad => '果味撞色',
  };
}

/// Dynamic palette generator powered by Material Color Utilities (Monet)
/// while enforcing WCAG 2.1 AA (>= 4.5:1) contrast on foreground text tokens.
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

  /// Generates a full [DuskThemeColors] token set from [seed], [brightness],
  /// Monet [variant], and [contrastLevel].
  static DuskThemeColors fromSeed(
    Color seed,
    Brightness brightness, {
    DynamicSchemeVariant variant = DynamicSchemeVariant.tonalSpot,
    MonetContrastLevel contrastLevel = MonetContrastLevel.standard,
  }) {
    final scheme = ColorScheme.fromSeed(
      seedColor: seed,
      brightness: brightness,
      dynamicSchemeVariant: variant,
      contrastLevel: contrastLevel.level,
    );
    final isLight = brightness == Brightness.light;
    final minBodyRatio = switch (contrastLevel) {
      MonetContrastLevel.standard => 4.5,
      MonetContrastLevel.medium => 5.5,
      MonetContrastLevel.high => 7.0,
    };

    final surfaceCanvas =
        isLight ? scheme.surfaceContainerLow : scheme.surfaceContainerLowest;
    final surfaceBase = scheme.surface;
    final surfaceElevated1 =
        isLight ? scheme.surfaceContainerLowest : scheme.surfaceContainerLow;
    final surfaceElevated2 = scheme.surfaceContainer;
    final surfaceElevated3 = scheme.surfaceContainerHigh;

    final brandPrimary = ensureContrast(
      scheme.primary,
      surfaceBase,
      minRatio: minBodyRatio,
    );
    final brandHsl = HSLColor.fromColor(brandPrimary);
    final brandPrimaryHover =
        brandHsl
            .withLightness(
              (brandHsl.lightness + (isLight ? -0.05 : 0.06)).clamp(0.08, 0.92),
            )
            .toColor();
    final brandPrimaryDeep =
        brandHsl
            .withLightness((brandHsl.lightness - 0.10).clamp(0.06, 0.85))
            .toColor();

    final textPrimary = ensureContrast(
      scheme.onSurface,
      surfaceElevated1,
      minRatio: 7.0,
    );
    final textSecondary = ensureContrast(
      scheme.onSurfaceVariant,
      surfaceCanvas,
      minRatio: minBodyRatio,
    );
    final textMuted = ensureContrast(
      Color.lerp(scheme.onSurfaceVariant, surfaceCanvas, 0.18)!,
      surfaceCanvas,
      minRatio: 4.5,
    );
    final textOnPrimary = ensureContrast(
      scheme.onPrimary,
      brandPrimary,
      minRatio: 4.5,
    );

    if (isLight) {
      return DuskThemeColors(
        brandPrimary: brandPrimary,
        brandPrimaryHover: brandPrimaryHover,
        brandPrimaryDeep: brandPrimaryDeep,
        brandSecondary: scheme.secondary,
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
        glassShadow: scheme.shadow.withValues(alpha: 0.08),
        borderSubtle: scheme.outlineVariant.withValues(alpha: 0.55),
        borderStrong: scheme.outline.withValues(alpha: 0.55),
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

    return DuskThemeColors(
      brandPrimary: brandPrimary,
      brandPrimaryHover: brandPrimaryHover,
      brandPrimaryDeep: brandPrimaryDeep,
      brandSecondary: scheme.secondary,
      brandTintSubtle: brandPrimary.withValues(alpha: 0.14),
      surfaceCanvas: surfaceCanvas,
      surfaceBase: surfaceBase,
      surfaceElevated1: surfaceElevated1,
      surfaceElevated2: surfaceElevated2,
      surfaceElevated3: surfaceElevated3,
      glassFill: surfaceElevated1.withValues(alpha: 0.68),
      glassFillHeavy: surfaceBase.withValues(alpha: 0.78),
      glassFillLowOverhead: surfaceElevated1.withValues(alpha: 0.94),
      glassTopHighlight: scheme.primaryContainer.withValues(alpha: 0.22),
      glassShadow: const Color(0xFF000000).withValues(alpha: 0.36),
      borderSubtle: scheme.outlineVariant.withValues(alpha: 0.42),
      borderStrong: scheme.outline.withValues(alpha: 0.50),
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
