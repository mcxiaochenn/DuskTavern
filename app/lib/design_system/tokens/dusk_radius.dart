import 'package:flutter/rendering.dart';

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

  /// Builds a [ContinuousRectangleBorder] matching [visualRadius].
  static ContinuousRectangleBorder squircle(
    double visualRadius, {
    BorderSide side = BorderSide.none,
  }) {
    final radius =
        visualRadius <= 0
            ? BorderRadius.zero
            : BorderRadius.circular(visualRadius * squircleFactor);
    return ContinuousRectangleBorder(borderRadius: radius, side: side);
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
    return ContinuousRectangleBorder(borderRadius: radius, side: side);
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
