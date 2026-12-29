import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:flutter/material.dart';

/// Glass material elevation tiers from `docs/DESIGN_SYSTEM.md` §5.1.
enum GlassTier { none, subtle, standard, heavy }

/// Rendering quality levels from `docs/DESIGN_SYSTEM.md` §5.2.
enum GlassQuality { full, balanced, lowOverhead }

/// Frosted & liquid glass container with 3-tier degradation, tunable
/// translucency/blur/refraction sliders, and `RepaintBoundary` isolation.
///
/// - `GlassStyle.frosted` uses standard `BackdropFilter` + `ImageFilter.blur`
///   (with Rec. 709 saturation boost in `full` quality).
/// - `GlassStyle.liquid` uses [DuskLiquidGlassBox] (single-pass analytical SDF
///   Impeller shader with exact analytical gradient, zero `dFdx/dFdy`, and
///   sub-pixel edge AA) in `full` quality and an anti-aliased frosted highlight
///   fallback in `balanced` quality or on non-Impeller backends.
/// - `GlassQuality.lowOverhead`, `GlassTier.none`, and system
///   `disableAnimations` completely skip both shader and `BackdropFilter` nodes.
class DuskGlassSurface extends StatelessWidget {
  /// Rec. 709 saturation matrix boosting blurred backdrop chroma by 1.15x.
  static const List<double> saturationBoostMatrix = <double>[
    1.11811,
    -0.10728,
    -0.01083,
    0,
    0,
    -0.03189,
    1.04272,
    -0.01083,
    0,
    0,
    -0.03189,
    -0.10728,
    1.13917,
    0,
    0,
    0,
    0,
    0,
    1,
    0,
  ];

  const DuskGlassSurface({
    super.key,
    required this.child,
    this.tier = GlassTier.standard,
    this.quality,
    this.borderRadius,
    this.isPill = false,
    this.padding,
    this.fillColor,
    this.borderColor,
    this.showShadow = true,
    this.styleOverride,
    this.opacityOverride,
    this.blurStrengthOverride,
    this.refractionOverride,
  });

  final Widget child;
  final GlassTier tier;
  final GlassQuality? quality;
  final double? borderRadius;
  final bool isPill;
  final EdgeInsetsGeometry? padding;
  final Color? fillColor;
  final Color? borderColor;
  final bool showShadow;
  final GlassStyle? styleOverride;
  final double? opacityOverride;
  final double? blurStrengthOverride;
  final double? refractionOverride;

  /// Returns the canonical blur sigma for [tier] and [quality] per `DESIGN_SYSTEM.md` §5.
  /// When [blurStrength] (`0.0–1.0`) is provided, interpolates strictly within the allowed band
  /// (`full: 8–20px`, `balanced: 6–12px`).
  static double blurSigmaFor(
    GlassTier tier,
    GlassQuality quality, {
    double? blurStrength,
  }) {
    if (tier == GlassTier.none || quality == GlassQuality.lowOverhead) {
      return 0;
    }
    if (blurStrength == null) {
      return switch (quality) {
        GlassQuality.full => switch (tier) {
          GlassTier.subtle => 8,
          GlassTier.standard => 14,
          GlassTier.heavy => 20,
          GlassTier.none => 0,
        },
        GlassQuality.balanced => switch (tier) {
          GlassTier.subtle => 6,
          GlassTier.standard => 9,
          GlassTier.heavy => 12,
          GlassTier.none => 0,
        },
        GlassQuality.lowOverhead => 0,
      };
    }

    final t = blurStrength.clamp(0.0, 1.0);
    return switch (quality) {
      GlassQuality.full => lerpDouble(8, 20, t)!,
      GlassQuality.balanced => lerpDouble(6, 12, t)!,
      GlassQuality.lowOverhead => 0,
    };
  }

  /// Maps translucency slider (`0.0` frosted/dense → `1.0` clear/airy) to fill alpha for frosted glass.
  static double fillAlphaFor(double opacitySlider, GlassQuality quality) {
    final t = opacitySlider.clamp(0.0, 1.0);
    if (quality == GlassQuality.lowOverhead) {
      return lerpDouble(0.96, 0.88, t)!;
    }
    return lerpDouble(0.92, 0.34, t)!;
  }

  /// Returns the effective Gaussian blur sigma (`px`) for liquid glass given
  /// the unified translucency slider (`0.0` = frosted `12.0 px` → `1.0` = clear `1.5 px`).
  static double liquidBlurSigmaFor(
    double opacity, {
    GlassQuality quality = GlassQuality.full,
    double? blurNorm,
  }) {
    if (quality == GlassQuality.lowOverhead) {
      return 0.0;
    }
    final opacityT = opacity.clamp(0.0, 1.0);
    final effectiveBlurT = (blurNorm ?? (1.0 - opacityT)).clamp(0.0, 1.0);
    final fullBlur = lerpDouble(1.5, 12.0, effectiveBlurT)!;
    return quality == GlassQuality.balanced ? fullBlur * 0.75 : fullBlur;
  }

  /// Builds iOS-calibrated [DuskLiquidGlassSettings] for [DuskLiquidGlassBox].
  ///
  /// When [blurNorm] is omitted, blur automatically tracks `1.0 - opacity` so
  /// higher translucency yields clearer glass and lower translucency increases
  /// frosted diffusion.
  static DuskLiquidGlassSettings liquidGlassSettingsFor({
    required Color tintColor,
    required double opacity,
    double? blurNorm,
    required double refraction,
    required bool isLight,
    GlassQuality quality = GlassQuality.full,
  }) {
    final opacityT = opacity.clamp(0.0, 1.0);
    final refrT = refraction.clamp(0.0, 1.0);

    final glassAlpha =
        lerpDouble(isLight ? 0.54 : 0.48, isLight ? 0.08 : 0.06, opacityT)!;

    return DuskLiquidGlassSettings(
      glassColor: tintColor.withValues(alpha: glassAlpha),
      thickness: lerpDouble(6.0, 18.0, refrT)!,
      blur: liquidBlurSigmaFor(opacityT, quality: quality, blurNorm: blurNorm),
      refractiveIndex: lerpDouble(1.0, 1.36, refrT)!,
      chromaticAberration: lerpDouble(0.0, 0.08, refrT)!,
      lightIntensity: isLight ? 0.72 : 0.64,
      ambientStrength: isLight ? 0.20 : 0.15,
      saturation: 1.22,
      isLight: isLight,
    );
  }

  /// Builds zero-blur convex lens [DuskLiquidGlassSettings] for the interactive
  /// tab-bar scrubbing magnifier, interpolating optical thickness, refraction,
  /// and dispersion with [visibility] (`pressProgress`).
  static DuskLiquidGlassSettings liquidLensSettingsFor({
    required double refraction,
    required bool isLight,
    double visibility = 1.0,
  }) {
    final refrT = refraction.clamp(0.0, 1.0);
    final visT = visibility.clamp(0.0, 1.0);
    final maxThickness = lerpDouble(12.0, 24.0, refrT)!;
    final maxRefractiveIndex = lerpDouble(1.18, 1.44, refrT)!;
    final maxDispersion = lerpDouble(0.08, 0.28, refrT)!;

    return DuskLiquidGlassSettings(
      visibility: visT,
      glassColor:
          isLight
              ? Colors.white.withValues(alpha: 0.12 * visT)
              : Colors.white.withValues(alpha: 0.05 * visT),
      thickness: lerpDouble(0.0, maxThickness, visT)!,
      blur: 0.0,
      refractiveIndex: lerpDouble(1.0, maxRefractiveIndex, visT)!,
      chromaticAberration: lerpDouble(0.0, maxDispersion, visT)!,
      lightIntensity: (isLight ? 0.86 : 0.92) * visT,
      ambientStrength: (isLight ? 0.22 : 0.20) * visT,
      saturation: lerpDouble(1.0, 1.28, visT)!,
      isLight: isLight,
    );
  }

  /// Builds the [ImageFilter] for [tier] and [quality] (frosted glass), or null when disabled.
  static ImageFilter? imageFilterFor(
    GlassTier tier,
    GlassQuality quality, {
    GlassStyle style = GlassStyle.frosted,
    double? blurStrength,
  }) {
    final baseSigma = blurSigmaFor(tier, quality, blurStrength: blurStrength);
    if (baseSigma <= 0) {
      return null;
    }
    final blur = ImageFilter.blur(sigmaX: baseSigma, sigmaY: baseSigma);
    if (quality == GlassQuality.full) {
      return ImageFilter.compose(
        outer: const ColorFilter.matrix(saturationBoostMatrix),
        inner: blur,
      );
    }
    return blur;
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;

    final scope = DuskGlassScope.maybeOf(context);
    final scopeSettings = scope?.settings ?? const GlassSettings();

    final configuredQuality = quality ?? scopeSettings.quality;
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : configuredQuality;
    final effectiveStyle = styleOverride ?? scopeSettings.style;
    final effectiveOpacity = opacityOverride ?? scopeSettings.opacity;
    final effectiveBlurStrength =
        blurStrengthOverride ??
        (opacityOverride != null
            ? (1.0 - opacityOverride!).clamp(0.0, 1.0)
            : (scope != null ? scopeSettings.blurStrength : null));
    final effectiveRefraction = refractionOverride ?? scopeSettings.refraction;

    final sigma = blurSigmaFor(
      tier,
      effectiveQuality,
      blurStrength: effectiveBlurStrength,
    );
    final isLiquid =
        effectiveStyle == GlassStyle.liquid && tier != GlassTier.none;

    final effectiveRadius = borderRadius ?? DuskRadius.md;
    final side = BorderSide(
      color: borderColor ?? colors.borderSubtle,
      width: 1,
      strokeAlign: BorderSide.strokeAlignInside,
    );
    final OutlinedBorder shape =
        isPill
            ? DuskRadius.pillShape(side: side)
            : DuskRadius.squircle(effectiveRadius, side: side);
    final OutlinedBorder clipShape =
        isPill ? DuskRadius.pillShape() : DuskRadius.squircle(effectiveRadius);
    // Exact shadow silhouette matching the analytical rounded-rectangle SDF.
    final OutlinedBorder liquidShadowShape =
        isPill
            ? const StadiumBorder()
            : RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(effectiveRadius),
            );

    final content =
        padding == null ? child : Padding(padding: padding!, child: child);

    Widget body;
    OutlinedBorder shadowShape = clipShape;
    if (sigma <= 0) {
      // Low-overhead, GlassTier.none, or reduced-motion: zero BackdropFilter / LiquidGlass.
      Color solidFill;
      if (fillColor != null) {
        solidFill = fillColor!;
      } else if (tier == GlassTier.none) {
        solidFill = colors.surfaceElevated1;
      } else {
        solidFill = colors.glassFillLowOverhead;
        if (scope != null || isLiquid) {
          solidFill = solidFill.withValues(
            alpha: fillAlphaFor(effectiveOpacity, effectiveQuality),
          );
        }
      }

      final surface = DecoratedBox(
        decoration: ShapeDecoration(color: solidFill, shape: shape),
        child:
            tier == GlassTier.none
                ? content
                : CustomPaint(
                  foregroundPainter: _DuskGlassHighlightPainter(
                    shape: clipShape,
                    highlightColor: colors.glassTopHighlight,
                    fadeHeight: isPill ? 24 : effectiveRadius,
                  ),
                  child: content,
                ),
      );
      body = ClipPath(clipper: DuskRadius.clipper(clipShape), child: surface);
    } else if (isLiquid) {
      final resolvedBlurNorm =
          effectiveBlurStrength ??
          switch (tier) {
            GlassTier.subtle => 0.15,
            GlassTier.standard => 0.20,
            GlassTier.heavy => 0.45,
            GlassTier.none => 0.0,
          };
      final tintColor =
          fillColor ??
          (tier == GlassTier.heavy ? colors.glassFillHeavy : colors.glassFill);
      final liquidSettings = liquidGlassSettingsFor(
        tintColor: tintColor,
        opacity: effectiveOpacity,
        blurNorm: resolvedBlurNorm,
        refraction: effectiveRefraction,
        isLight: isLight,
        quality: effectiveQuality,
      );

      shadowShape = liquidShadowShape;
      body = DuskLiquidGlassBox(
        isPill: isPill,
        borderRadius: effectiveRadius,
        settings: liquidSettings,
        fake: effectiveQuality != GlassQuality.full,
        child: content,
      );
    } else {
      Color resolvedFill;
      if (fillColor != null) {
        resolvedFill = fillColor!;
      } else if (tier == GlassTier.heavy) {
        resolvedFill = colors.glassFillHeavy;
      } else {
        resolvedFill = colors.glassFill;
      }
      if (fillColor == null && scope != null) {
        resolvedFill = resolvedFill.withValues(
          alpha: fillAlphaFor(effectiveOpacity, effectiveQuality),
        );
      }

      final surface = DecoratedBox(
        decoration: ShapeDecoration(color: resolvedFill, shape: shape),
        child: CustomPaint(
          foregroundPainter: _DuskGlassHighlightPainter(
            shape: clipShape,
            highlightColor: colors.glassTopHighlight,
            fadeHeight: isPill ? 24 : effectiveRadius,
          ),
          child: content,
        ),
      );

      final filter = imageFilterFor(
        tier,
        effectiveQuality,
        style: effectiveStyle,
        blurStrength: effectiveBlurStrength,
      );
      body = ClipPath(
        clipper: DuskRadius.clipper(clipShape),
        child:
            filter == null
                ? surface
                : BackdropFilter(filter: filter, child: surface),
      );
    }

    final decorated =
        !showShadow || tier == GlassTier.none
            ? body
            : DecoratedBox(
              decoration: ShapeDecoration(
                shape: shadowShape,
                shadows: <BoxShadow>[
                  BoxShadow(
                    color: colors.glassShadow,
                    blurRadius: isLight ? 18 : 20,
                    offset: Offset(0, isLight ? 6 : 8),
                  ),
                ],
              ),
              child: body,
            );

    return RepaintBoundary(child: decorated);
  }
}

class _DuskGlassHighlightPainter extends CustomPainter {
  const _DuskGlassHighlightPainter({
    required this.shape,
    required this.highlightColor,
    required this.fadeHeight,
  });

  final OutlinedBorder shape;
  final Color highlightColor;
  final double fadeHeight;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    final rect = Offset.zero & size;
    final path = shape.getOuterPath(rect);
    final stop = (fadeHeight / size.height).clamp(0.08, 0.45);
    final shader = LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: <Color>[highlightColor, highlightColor.withValues(alpha: 0)],
      stops: <double>[0, stop],
    ).createShader(rect);
    final paint =
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.0
          ..shader = shader;

    canvas.save();
    canvas.clipPath(path);
    canvas.drawPath(path, paint);
    canvas.restore();
  }

  @override
  bool shouldRepaint(_DuskGlassHighlightPainter oldDelegate) {
    return oldDelegate.shape != shape ||
        oldDelegate.highlightColor != highlightColor ||
        oldDelegate.fadeHeight != fadeHeight;
  }
}
