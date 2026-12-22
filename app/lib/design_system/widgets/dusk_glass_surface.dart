import 'dart:ui';

import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:flutter/material.dart';

/// Glass material elevation tiers from `docs/DESIGN_SYSTEM.md` §5.1.
enum GlassTier { none, subtle, standard, heavy }

/// Rendering quality levels from `docs/DESIGN_SYSTEM.md` §5.2.
enum GlassQuality { full, balanced, lowOverhead }

/// Rec. 709 saturation matrix boosting blurred backdrop chroma by 1.15x.
const List<double> _kSaturationBoostMatrix = <double>[
  1.11811, -0.10728, -0.01083, 0, 0, //
  -0.03189, 1.04272, -0.01083, 0, 0, //
  -0.03189, -0.10728, 1.13917, 0, 0, //
  0, 0, 0, 1, 0, //
];

/// Frosted glass container with 3-tier degradation and repaint boundary.
class DuskGlassSurface extends StatelessWidget {
  const DuskGlassSurface({
    super.key,
    required this.child,
    this.tier = GlassTier.standard,
    required this.quality,
    this.borderRadius,
    this.isPill = false,
    this.padding,
    this.fillColor,
    this.borderColor,
    this.showShadow = true,
  });

  final Widget child;
  final GlassTier tier;
  final GlassQuality quality;
  final double? borderRadius;
  final bool isPill;
  final EdgeInsetsGeometry? padding;
  final Color? fillColor;
  final Color? borderColor;
  final bool showShadow;

  /// Returns the blur sigma for [tier] and [quality] per `DESIGN_SYSTEM.md` §5.
  static double blurSigmaFor(GlassTier tier, GlassQuality quality) {
    if (tier == GlassTier.none || quality == GlassQuality.lowOverhead) {
      return 0;
    }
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

  /// Builds the [ImageFilter] for [tier] and [quality], or null when disabled.
  static ImageFilter? imageFilterFor(GlassTier tier, GlassQuality quality) {
    final sigma = blurSigmaFor(tier, quality);
    if (sigma <= 0) {
      return null;
    }
    final blur = ImageFilter.blur(sigmaX: sigma, sigmaY: sigma);
    if (quality == GlassQuality.full) {
      return ImageFilter.compose(
        outer: const ColorFilter.matrix(_kSaturationBoostMatrix),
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
    final effectiveQuality =
        disableAnimations ? GlassQuality.lowOverhead : quality;
    final filter = imageFilterFor(tier, effectiveQuality);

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
        isPill
            ? DuskRadius.pillShape()
            : DuskRadius.squircle(effectiveRadius);

    final resolvedFill =
        fillColor ??
        switch (tier) {
          GlassTier.none => colors.surfaceElevated1,
          GlassTier.heavy =>
            effectiveQuality == GlassQuality.lowOverhead
                ? colors.glassFillLowOverhead
                : colors.glassFillHeavy,
          GlassTier.subtle || GlassTier.standard =>
            effectiveQuality == GlassQuality.lowOverhead
                ? colors.glassFillLowOverhead
                : colors.glassFill,
        };

    final content =
        padding == null ? child : Padding(padding: padding!, child: child);

    final highlightedContent =
        tier == GlassTier.none
            ? content
            : CustomPaint(
              foregroundPainter: _DuskGlassHighlightPainter(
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

    final clippedBody = ClipPath(
      clipper: DuskRadius.clipper(clipShape),
      child:
          filter == null
              ? surface
              : BackdropFilter(filter: filter, child: surface),
    );

    final decorated =
        !showShadow || tier == GlassTier.none
            ? clippedBody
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
              child: clippedBody,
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
    final paint =
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.0
          ..shader = LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: <Color>[
              highlightColor,
              highlightColor.withValues(alpha: 0),
            ],
            stops: <double>[0, stop],
          ).createShader(rect);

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
