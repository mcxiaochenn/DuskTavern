import 'dart:math' as math;
import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:flutter/material.dart';
import 'package:liquid_glass_renderer/liquid_glass_renderer.dart';

/// Glass material elevation tiers from `docs/DESIGN_SYSTEM.md` §5.1.
enum GlassTier { none, subtle, standard, heavy }

/// Rendering quality levels from `docs/DESIGN_SYSTEM.md` §5.2.
enum GlassQuality { full, balanced, lowOverhead }

/// Frosted & liquid glass container with 3-tier degradation, tunable
/// translucency/blur/refraction sliders, and `RepaintBoundary` isolation.
///
/// - `GlassStyle.frosted` uses standard `BackdropFilter` + `ImageFilter.blur`
///   (with Rec. 709 saturation boost in `full` quality).
/// - `GlassStyle.liquid` delegates to `liquid_glass_renderer`
///   (`LiquidGlass.withOwnLayer`) for real Impeller optical refraction in
///   `full` quality and lightweight `FakeGlass` in `balanced` quality or on
///   non-Impeller backends.
/// - `GlassQuality.lowOverhead`, `GlassTier.none`, and system
///   `disableAnimations` completely skip both `LiquidGlass` and
///   `BackdropFilter` nodes.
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

  /// Maps translucency slider (`0.0` opaque → `1.0` airy) to fill alpha for frosted glass.
  static double fillAlphaFor(double opacitySlider, GlassQuality quality) {
    final t = opacitySlider.clamp(0.0, 1.0);
    if (quality == GlassQuality.lowOverhead) {
      return lerpDouble(0.96, 0.90, t)!;
    }
    return lerpDouble(0.95, 0.35, t)!;
  }

  /// Builds the [LiquidGlassSettings] for `liquid_glass_renderer` from
  /// DuskTavern's tunable sliders and theme brightness.
  static LiquidGlassSettings liquidGlassSettingsFor({
    required Color tintColor,
    required double opacity,
    required double blurNorm,
    required double refraction,
    required bool isLight,
  }) {
    final opacityT = opacity.clamp(0.0, 1.0);
    final blurT = blurNorm.clamp(0.0, 1.0);
    final refrT = refraction.clamp(0.0, 1.0);

    final glassAlpha =
        lerpDouble(isLight ? 0.38 : 0.34, isLight ? 0.08 : 0.07, opacityT)!;

    return LiquidGlassSettings(
      glassColor: tintColor.withValues(alpha: glassAlpha),
      thickness: lerpDouble(8.0, 26.0, refrT)!,
      blur: lerpDouble(0.0, 8.5, blurT)!,
      refractiveIndex: lerpDouble(1.0, 1.42, refrT)!,
      chromaticAberration: lerpDouble(0.0, 0.14, refrT)!,
      lightAngle: 0.25 * math.pi,
      lightIntensity: isLight ? 0.62 : 0.58,
      ambientStrength: isLight ? 0.18 : 0.14,
      saturation: 1.28,
    );
  }

  /// Builds high-clarity convex lens [LiquidGlassSettings] for the interactive
  /// tab-bar scrubbing magnifier, smoothly interpolating optical thickness,
  /// refraction, and dispersion with [visibility] (`pressProgress`).
  static LiquidGlassSettings liquidLensSettingsFor({
    required double refraction,
    required bool isLight,
    double visibility = 1.0,
  }) {
    final refrT = refraction.clamp(0.0, 1.0);
    final visT = visibility.clamp(0.0, 1.0);
    final maxThickness = lerpDouble(14.0, 28.0, refrT)!;
    final maxRefractiveIndex = lerpDouble(1.20, 1.48, refrT)!;
    final maxDispersion = lerpDouble(0.14, 0.38, refrT)!;

    return LiquidGlassSettings(
      visibility: visT,
      glassColor:
          isLight
              ? Colors.white.withValues(alpha: 0.14 * visT)
              : Colors.white.withValues(alpha: 0.06 * visT),
      thickness: lerpDouble(0.0, maxThickness, visT)!,
      blur: lerpDouble(0.0, 0.55, visT)!,
      refractiveIndex: lerpDouble(1.0, maxRefractiveIndex, visT)!,
      chromaticAberration: lerpDouble(0.0, maxDispersion, visT)!,
      lightAngle: 0.25 * math.pi,
      lightIntensity: (isLight ? 0.84 : 0.92) * visT,
      ambientStrength: (isLight ? 0.24 : 0.22) * visT,
      saturation: lerpDouble(1.0, 1.35, visT)!,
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
        (scope != null ? scopeSettings.blurStrength : null);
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
    // `sdf.glsl` renders rounded-rectangle SDF and clamps `r` to half the
    // shortest side. Using `LiquidRoundedRectangle` directly (without any
    // mismatched outer ClipPath/ClipRRect) keeps the SDF edge, internal
    // anti-aliased clip, and drop shadow 100% pixel-aligned with zero jaggies.
    final LiquidShape liquidShape = LiquidRoundedRectangle(
      borderRadius: isPill ? 999.0 : effectiveRadius,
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
            GlassTier.subtle => 0.25,
            GlassTier.standard => 0.5,
            GlassTier.heavy => 0.8,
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
      );

      shadowShape = liquidShape;
      body = LiquidGlass.withOwnLayer(
        shape: liquidShape,
        settings: liquidSettings,
        fake: effectiveQuality != GlassQuality.full,
        clipBehavior: Clip.antiAlias,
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
