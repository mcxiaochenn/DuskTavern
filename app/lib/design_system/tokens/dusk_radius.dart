import 'dart:math' as math;

import 'package:flutter/rendering.dart';

/// Geometrically safe [ContinuousRectangleBorder] that clamps corner radii
/// against the rendered rect's dimensions so Flutter's superellipse path never
/// folds backwards into vertical straight edge artifacts on short cards.
class DuskSquircleBorder extends ContinuousRectangleBorder {
  const DuskSquircleBorder({super.side, super.borderRadius});

  BorderRadius _safeBorderRadiusFor(Rect rect, TextDirection? textDirection) {
    final resolved = borderRadius.resolve(textDirection);
    final inset = side.style == BorderStyle.none ? 0.0 : side.width;
    final safeW = math.max(0.0, rect.width - inset);
    final safeH = math.max(0.0, rect.height - inset);
    if (safeW <= 0 || safeH <= 0) {
      return BorderRadius.zero;
    }

    // Clamp each individual corner to the shorter axis, then proportionally
    // scale down any edge whose paired corners exceed the available length so
    // `top + tlY <= bottom - blY`, `top + trY <= bottom - brY`, etc.
    double tlX = resolved.topLeft.x.clamp(0.0, safeW);
    double tlY = resolved.topLeft.y.clamp(0.0, safeH);
    double trX = resolved.topRight.x.clamp(0.0, safeW);
    double trY = resolved.topRight.y.clamp(0.0, safeH);
    double blX = resolved.bottomLeft.x.clamp(0.0, safeW);
    double blY = resolved.bottomLeft.y.clamp(0.0, safeH);
    double brX = resolved.bottomRight.x.clamp(0.0, safeW);
    double brY = resolved.bottomRight.y.clamp(0.0, safeH);

    double scale = 1.0;
    void constrainSum(double sum, double limit) {
      if (sum > limit && sum > 0) {
        scale = math.min(scale, (limit * 0.998) / sum);
      }
    }

    constrainSum(tlX + trX, safeW);
    constrainSum(blX + brX, safeW);
    constrainSum(tlY + blY, safeH);
    constrainSum(trY + brY, safeH);

    if (scale < 1.0) {
      tlX *= scale;
      tlY *= scale;
      trX *= scale;
      trY *= scale;
      blX *= scale;
      blY *= scale;
      brX *= scale;
      brY *= scale;
    }

    return BorderRadius.only(
      topLeft: Radius.elliptical(tlX, tlY),
      topRight: Radius.elliptical(trX, trY),
      bottomLeft: Radius.elliptical(blX, blY),
      bottomRight: Radius.elliptical(brX, brY),
    );
  }

  ContinuousRectangleBorder _delegate(Rect rect, TextDirection? textDirection) {
    return ContinuousRectangleBorder(
      side: side,
      borderRadius: _safeBorderRadiusFor(rect, textDirection),
    );
  }

  @override
  Path getInnerPath(Rect rect, {TextDirection? textDirection}) {
    return _delegate(
      rect,
      textDirection,
    ).getInnerPath(rect, textDirection: textDirection);
  }

  @override
  Path getOuterPath(Rect rect, {TextDirection? textDirection}) {
    return _delegate(
      rect,
      textDirection,
    ).getOuterPath(rect, textDirection: textDirection);
  }

  @override
  void paint(Canvas canvas, Rect rect, {TextDirection? textDirection}) {
    _delegate(
      rect,
      textDirection,
    ).paint(canvas, rect, textDirection: textDirection);
  }

  @override
  DuskSquircleBorder copyWith({
    BorderSide? side,
    BorderRadiusGeometry? borderRadius,
  }) {
    return DuskSquircleBorder(
      side: side ?? this.side,
      borderRadius: borderRadius ?? this.borderRadius,
    );
  }

  @override
  ShapeBorder scale(double t) {
    return DuskSquircleBorder(
      side: side.scale(t),
      borderRadius: borderRadius * t,
    );
  }

  @override
  ShapeBorder? lerpFrom(ShapeBorder? a, double t) {
    if (a is ContinuousRectangleBorder) {
      return DuskSquircleBorder(
        side: BorderSide.lerp(a.side, side, t),
        borderRadius:
            BorderRadiusGeometry.lerp(a.borderRadius, borderRadius, t)!,
      );
    }
    return super.lerpFrom(a, t);
  }

  @override
  ShapeBorder? lerpTo(ShapeBorder? b, double t) {
    if (b is ContinuousRectangleBorder) {
      return DuskSquircleBorder(
        side: BorderSide.lerp(side, b.side, t),
        borderRadius:
            BorderRadiusGeometry.lerp(borderRadius, b.borderRadius, t)!,
      );
    }
    return super.lerpTo(b, t);
  }
}

/// Squircle and pill radius tokens from `docs/DESIGN_SYSTEM.md` §3.1.
abstract final class DuskRadius {
  static const double sm = 12.0;
  static const double md = 18.0;
  static const double lg = 24.0;
  static const double xl = 28.0;
  static const double pill = 9999.0;

  /// Flutter's [ContinuousRectangleBorder] has gentler curvature than
  /// [RoundedRectangleBorder], requiring ~2.3x radius for visual parity.
  static const double squircleFactor = 2.3;

  /// Builds a geometrically safe [ContinuousRectangleBorder] matching
  /// [visualRadius].
  static ContinuousRectangleBorder squircle(
    double visualRadius, {
    BorderSide side = BorderSide.none,
  }) {
    final radius =
        visualRadius <= 0
            ? BorderRadius.zero
            : BorderRadius.circular(visualRadius * squircleFactor);
    return DuskSquircleBorder(borderRadius: radius, side: side);
  }

  /// Builds a top-only squircle shape, used for bottom sheets.
  static ContinuousRectangleBorder squircleTop(
    double visualRadius, {
    BorderSide side = BorderSide.none,
  }) {
    final radius =
        visualRadius <= 0
            ? BorderRadius.zero
            : BorderRadius.vertical(
              top: Radius.circular(visualRadius * squircleFactor),
            );
    return DuskSquircleBorder(borderRadius: radius, side: side);
  }

  /// Builds an exact capsule shape for pill buttons and floating bars.
  static StadiumBorder pillShape({BorderSide side = BorderSide.none}) {
    return StadiumBorder(side: side);
  }

  /// Returns a [ShapeBorderClipper] aligned with [shape].
  static ShapeBorderClipper clipper(ShapeBorder shape) {
    return ShapeBorderClipper(shape: shape);
  }
}
