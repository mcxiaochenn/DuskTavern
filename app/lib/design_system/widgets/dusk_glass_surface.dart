import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_scope.dart';
import 'package:flutter/material.dart';

/// Glass material elevation tiers from `docs/DESIGN_SYSTEM.md` §5.1.
enum GlassTier { none, subtle, standard, heavy }

/// Rendering quality levels from `docs/DESIGN_SYSTEM.md` §5.2.
enum GlassQuality { full, balanced, lowOverhead }

/// Frosted & liquid glass container with 3-tier degradation, tunable
/// translucency/blur/refraction sliders, and `RepaintBoundary` isolation.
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

  /// Stronger 1.30x chroma boost used by FakeLiquid fallback on Skia/balanced.
  static const List<double> liquidSaturationBoostMatrix = <double>[
    1.23622,
    -0.21456,
    -0.02166,
    0,
    0,
    -0.06378,
    1.08544,
    -0.02166,
    0,
    0,
    -0.06378,
    -0.21456,
    1.27834,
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
    this.programOverride,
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
  final FragmentProgram? programOverride;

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

  /// Maps translucency slider (`0.0` opaque → `1.0` airy) to fill alpha for FakeLiquid
  /// fallback (Skia / balanced), staying significantly clearer than frosted glass.
  static double liquidFillAlphaFor(double opacitySlider, GlassQuality quality) {
    final t = opacitySlider.clamp(0.0, 1.0);
    if (quality == GlassQuality.lowOverhead) {
      return lerpDouble(0.96, 0.90, t)!;
    }
    return lerpDouble(0.52, 0.14, t)!;
  }

  /// Builds the [ImageFilter] for [tier] and [quality], or null when disabled.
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
    final sigma =
        style == GlassStyle.liquid
            ? (baseSigma * 0.55).clamp(4.0, baseSigma)
            : baseSigma;
    final blur = ImageFilter.blur(sigmaX: sigma, sigmaY: sigma);
    if (quality == GlassQuality.full) {
      final matrix =
          style == GlassStyle.liquid
              ? liquidSaturationBoostMatrix
              : saturationBoostMatrix;
      return ImageFilter.compose(
        outer: ColorFilter.matrix(matrix),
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
    final effectiveProgram = programOverride ?? scope?.liquidProgram;

    final sigma = blurSigmaFor(
      tier,
      effectiveQuality,
      blurStrength: effectiveBlurStrength,
    );
    final isLiquid =
        effectiveStyle == GlassStyle.liquid && tier != GlassTier.none;
    final useShaderLiquid =
        isLiquid &&
        effectiveQuality == GlassQuality.full &&
        effectiveProgram != null &&
        ImageFilter.isShaderFilterSupported;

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

    final resolvedBlurNorm =
        effectiveBlurStrength ??
        switch (tier) {
          GlassTier.subtle => 0.25,
          GlassTier.standard => 0.5,
          GlassTier.heavy => 0.8,
          GlassTier.none => 0.0,
        };

    final double resolvedAlpha =
        isLiquid
            ? liquidFillAlphaFor(effectiveOpacity, effectiveQuality)
            : fillAlphaFor(effectiveOpacity, effectiveQuality);

    final Color tintColor =
        fillColor ??
        (tier == GlassTier.none
            ? colors.surfaceElevated1
            : effectiveQuality == GlassQuality.lowOverhead
            ? colors.glassFillLowOverhead
            : tier == GlassTier.heavy
            ? colors.glassFillHeavy
            : colors.glassFill);

    Color resolvedFill;
    if (useShaderLiquid && fillColor == null) {
      // Single-pass shader applies tint directly so we avoid double opaque coating.
      resolvedFill = Colors.transparent;
    } else if (fillColor != null) {
      resolvedFill = fillColor!;
    } else if (tier == GlassTier.none) {
      resolvedFill = colors.surfaceElevated1;
    } else if (effectiveQuality == GlassQuality.lowOverhead) {
      resolvedFill = colors.glassFillLowOverhead;
    } else if (tier == GlassTier.heavy) {
      resolvedFill = colors.glassFillHeavy;
    } else {
      resolvedFill = colors.glassFill;
    }

    if (tier != GlassTier.none && fillColor == null && !useShaderLiquid) {
      if (scope != null || isLiquid) {
        resolvedFill = resolvedFill.withValues(alpha: resolvedAlpha);
      }
    }

    final content =
        padding == null ? child : Padding(padding: padding!, child: child);

    final highlightedContent =
        tier == GlassTier.none
            ? content
            : CustomPaint(
              foregroundPainter:
                  isLiquid
                      ? _LiquidRimPainter(
                        shape: clipShape,
                        highlightColor: colors.glassTopHighlight,
                        accentColor: colors.brandPrimary,
                        secondaryAccent: colors.semanticInfo,
                        isLight: isLight,
                        refraction: effectiveRefraction,
                        shaderActive: useShaderLiquid,
                      )
                      : _DuskGlassHighlightPainter(
                        shape: clipShape,
                        highlightColor: colors.glassTopHighlight,
                        fadeHeight: isPill ? 24 : effectiveRadius,
                      ),
              child: content,
            );

    final surface = DecoratedBox(
      decoration: ShapeDecoration(color: resolvedFill, shape: shape),
      child: highlightedContent,
    );

    Widget body;
    if (sigma <= 0) {
      body = ClipPath(clipper: DuskRadius.clipper(clipShape), child: surface);
    } else if (useShaderLiquid) {
      body = LayoutBuilder(
        builder: (context, constraints) {
          final double radiusRatio;
          if (isPill) {
            radiusRatio = 0.5;
          } else if (constraints.hasBoundedWidth &&
              constraints.hasBoundedHeight &&
              constraints.maxWidth.isFinite &&
              constraints.maxHeight.isFinite) {
            final minDim =
                constraints.maxWidth < constraints.maxHeight
                    ? constraints.maxWidth
                    : constraints.maxHeight;
            radiusRatio = (effectiveRadius / (minDim > 1.0 ? minDim : 1.0))
                .clamp(0.02, 0.5);
          } else {
            radiusRatio = 0.28;
          }
          final filter = _buildLiquidShaderFilter(
            program: effectiveProgram,
            radiusRatio: radiusRatio,
            refraction: effectiveRefraction,
            blurNorm: resolvedBlurNorm,
            opacity: effectiveOpacity,
            isLight: isLight,
            tint: tintColor,
          );
          return ClipPath(
            clipper: DuskRadius.clipper(clipShape),
            child: BackdropFilter(filter: filter, child: surface),
          );
        },
      );
    } else {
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
                shape: clipShape,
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

  static ImageFilter _buildLiquidShaderFilter({
    required FragmentProgram program,
    required double radiusRatio,
    required double refraction,
    required double blurNorm,
    required double opacity,
    required bool isLight,
    required Color tint,
  }) {
    final shader = program.fragmentShader();
    // uSize (indices 0, 1) is auto-populated by Impeller in physical pixels.
    shader.setFloat(2, radiusRatio.clamp(0.02, 0.5)); // uRadiusRatio
    shader.setFloat(3, refraction.clamp(0.0, 1.0)); // uRefraction
    shader.setFloat(4, blurNorm.clamp(0.0, 1.0)); // uBlurNorm
    shader.setFloat(5, opacity.clamp(0.0, 1.0)); // uOpacity
    shader.setFloat(6, (refraction * 0.85).clamp(0.0, 1.0)); // uChromatic
    shader.setFloat(7, isLight ? 1.0 : 0.0); // uIsLight
    shader.setFloat(8, tint.r); // uTint.r
    shader.setFloat(9, tint.g); // uTint.g
    shader.setFloat(10, tint.b); // uTint.b
    shader.setFloat(11, tint.a); // uTint.a

    return ImageFilter.shader(shader);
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

/// Specular rim & inner caustic painter for FakeLiquid fallback on Skia/balanced
/// backends, and crisp thin edge overlay when the Impeller shader is active.
class _LiquidRimPainter extends CustomPainter {
  const _LiquidRimPainter({
    required this.shape,
    required this.highlightColor,
    required this.accentColor,
    required this.secondaryAccent,
    required this.isLight,
    required this.refraction,
    required this.shaderActive,
  });

  final OutlinedBorder shape;
  final Color highlightColor;
  final Color accentColor;
  final Color secondaryAccent;
  final bool isLight;
  final double refraction;
  final bool shaderActive;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    final rect = Offset.zero & size;
    final path = shape.getOuterPath(rect);
    final strength = 0.35 + refraction.clamp(0.0, 1.0) * 0.65;

    canvas.save();
    canvas.clipPath(path);

    if (!shaderActive) {
      // Meniscus sheen simulating curved glass depth on Skia / balanced backends.
      final innerGlow =
          Paint()
            ..shader = LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: <Color>[
                highlightColor.withValues(
                  alpha: (isLight ? 0.56 : 0.28) * strength,
                ),
                Colors.transparent,
                secondaryAccent.withValues(
                  alpha: (isLight ? 0.10 : 0.14) * strength,
                ),
                accentColor.withValues(
                  alpha: (isLight ? 0.12 : 0.18) * strength,
                ),
              ],
              stops: const <double>[0.0, 0.40, 0.78, 1.0],
            ).createShader(rect);
      canvas.drawRect(rect, innerGlow);

      // Soft top specular band.
      final bandRect = Rect.fromLTWH(0, 0, size.width, size.height * 0.45);
      final bandPaint =
          Paint()
            ..shader = LinearGradient(
              begin: Alignment.topCenter,
              end: Alignment.bottomCenter,
              colors: <Color>[
                highlightColor.withValues(
                  alpha: (isLight ? 0.36 : 0.16) * strength,
                ),
                Colors.transparent,
              ],
            ).createShader(bandRect);
      canvas.drawRect(bandRect, bandPaint);

      // Subtle inner chromatic dispersion ring scaled by refraction slider.
      final chromaPaint =
          Paint()
            ..style = PaintingStyle.stroke
            ..strokeWidth = 2.6 * strength
            ..shader = LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: <Color>[
                secondaryAccent.withValues(alpha: 0.42 * strength),
                Colors.transparent,
                accentColor.withValues(alpha: 0.42 * strength),
              ],
              stops: const <double>[0.0, 0.5, 1.0],
            ).createShader(rect);
      canvas.drawPath(path, chromaPaint);
    }

    // Crisp outer specular rim (top-left bright + bottom-right bounce).
    final rimPaint =
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = shaderActive ? 1.1 : 1.7
          ..shader = LinearGradient(
            begin: Alignment.topLeft,
            end: Alignment.bottomRight,
            colors: <Color>[
              highlightColor.withValues(
                alpha:
                    shaderActive
                        ? (isLight ? 0.65 : 0.40)
                        : (isLight ? 0.96 : 0.72),
              ),
              highlightColor.withValues(alpha: isLight ? 0.16 : 0.08),
              highlightColor.withValues(
                alpha:
                    shaderActive
                        ? (isLight ? 0.35 : 0.24)
                        : (isLight ? 0.55 : 0.42) * strength,
              ),
            ],
            stops: const <double>[0.0, 0.48, 1.0],
          ).createShader(rect);
    canvas.drawPath(path, rimPaint);

    canvas.restore();
  }

  @override
  bool shouldRepaint(_LiquidRimPainter oldDelegate) {
    return oldDelegate.shape != shape ||
        oldDelegate.highlightColor != highlightColor ||
        oldDelegate.accentColor != accentColor ||
        oldDelegate.secondaryAccent != secondaryAccent ||
        oldDelegate.isLight != isLight ||
        oldDelegate.refraction != refraction ||
        oldDelegate.shaderActive != shaderActive;
  }
}
