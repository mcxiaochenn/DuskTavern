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

  /// Maps translucency slider (`0.0` opaque → `1.0` airy) to fill alpha.
  static double fillAlphaFor(double opacitySlider, GlassQuality quality) {
    final t = opacitySlider.clamp(0.0, 1.0);
    if (quality == GlassQuality.lowOverhead) {
      return lerpDouble(0.96, 0.90, t)!;
    }
    return lerpDouble(0.95, 0.35, t)!;
  }

  /// Builds the [ImageFilter] for [tier] and [quality], or null when disabled.
  static ImageFilter? imageFilterFor(
    GlassTier tier,
    GlassQuality quality, {
    GlassStyle style = GlassStyle.frosted,
    double? blurStrength,
  }) {
    final sigma = blurSigmaFor(tier, quality, blurStrength: blurStrength);
    if (sigma <= 0) {
      return null;
    }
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

    Color resolvedFill;
    if (fillColor != null) {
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

    if (tier != GlassTier.none && fillColor == null && scope != null) {
      resolvedFill = resolvedFill.withValues(
        alpha: fillAlphaFor(effectiveOpacity, effectiveQuality),
      );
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
                        isLight: isLight,
                        refraction: effectiveRefraction,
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
          final w =
              constraints.hasBoundedWidth && constraints.maxWidth.isFinite
                  ? constraints.maxWidth
                  : 320.0;
          final h =
              constraints.hasBoundedHeight && constraints.maxHeight.isFinite
                  ? constraints.maxHeight
                  : 64.0;
          final filter = _buildLiquidShaderFilter(
            program: effectiveProgram,
            sigma: sigma,
            width: w,
            height: h,
            radius: isPill ? h * 0.5 : effectiveRadius,
            refraction: effectiveRefraction,
            tint: resolvedFill,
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
    required double sigma,
    required double width,
    required double height,
    required double radius,
    required double refraction,
    required Color tint,
  }) {
    final shader = program.fragmentShader();
    // uSize (0,1) is auto-populated by ImageFilter.shader; set remaining uniforms.
    shader.setFloat(2, 0.0); // uOrigin.x
    shader.setFloat(3, 0.0); // uOrigin.y
    shader.setFloat(4, width.clamp(2.0, 4096.0)); // uRectSize.x
    shader.setFloat(5, height.clamp(2.0, 4096.0)); // uRectSize.y
    shader.setFloat(6, radius.clamp(1.0, 200.0)); // uRadius
    shader.setFloat(7, refraction.clamp(0.0, 1.0)); // uRefraction
    shader.setFloat(8, (height * 0.28).clamp(10.0, 28.0)); // uThickness
    shader.setFloat(9, refraction * 0.65); // uChromatic
    shader.setFloat(10, -0.6); // uLightDir.x
    shader.setFloat(11, -0.8); // uLightDir.y
    shader.setFloat(12, tint.r);
    shader.setFloat(13, tint.g);
    shader.setFloat(14, tint.b);
    shader.setFloat(15, tint.a);

    final blur = ImageFilter.blur(sigmaX: sigma, sigmaY: sigma);
    return ImageFilter.compose(outer: ImageFilter.shader(shader), inner: blur);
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

/// FakeLiquid specular rim & inner glow painter for Skia/balanced platforms.
class _LiquidRimPainter extends CustomPainter {
  const _LiquidRimPainter({
    required this.shape,
    required this.highlightColor,
    required this.accentColor,
    required this.isLight,
    required this.refraction,
  });

  final OutlinedBorder shape;
  final Color highlightColor;
  final Color accentColor;
  final bool isLight;
  final double refraction;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) {
      return;
    }
    final rect = Offset.zero & size;
    final path = shape.getOuterPath(rect);

    canvas.save();
    canvas.clipPath(path);

    // Subtle inner top-left sheen simulating curved liquid meniscus.
    final innerGlow =
        Paint()
          ..shader = LinearGradient(
            begin: Alignment.topLeft,
            end: Alignment.bottomRight,
            colors: <Color>[
              highlightColor.withValues(
                alpha: (isLight ? 0.42 : 0.20) * (0.5 + refraction * 0.5),
              ),
              Colors.transparent,
              accentColor.withValues(alpha: isLight ? 0.05 : 0.08),
            ],
            stops: const <double>[0.0, 0.48, 1.0],
          ).createShader(rect);
    canvas.drawRect(rect, innerGlow);

    // 1.5px diagonal specular rim stroke.
    final rimPaint =
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5
          ..shader = LinearGradient(
            begin: Alignment.topLeft,
            end: Alignment.bottomRight,
            colors: <Color>[
              highlightColor.withValues(alpha: isLight ? 0.92 : 0.52),
              highlightColor.withValues(alpha: isLight ? 0.14 : 0.06),
              accentColor.withValues(alpha: isLight ? 0.22 : 0.28),
            ],
            stops: const <double>[0.0, 0.5, 1.0],
          ).createShader(rect);
    canvas.drawPath(path, rimPaint);

    canvas.restore();
  }

  @override
  bool shouldRepaint(_LiquidRimPainter oldDelegate) {
    return oldDelegate.shape != shape ||
        oldDelegate.highlightColor != highlightColor ||
        oldDelegate.accentColor != accentColor ||
        oldDelegate.isLight != isLight ||
        oldDelegate.refraction != refraction;
  }
}
