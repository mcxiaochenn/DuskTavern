import 'package:flutter/material.dart';

/// User-configurable motion intensity level.
enum MotionLevel { full, reduced, off }

/// Navigation back-gesture behavior.
enum BackGestureMode { iosSwipe, predictive, system }

/// Horizontal drag initiation width for [BackGestureMode.iosSwipe].
enum SwipeBackZone { edge, wide }

/// Shared Dusklight animation durations, curves, and spring physics.
abstract final class DuskMotion {
  static const Duration short = Duration(milliseconds: 160);
  static const Duration medium = Duration(milliseconds: 240);
  static const Duration long = Duration(milliseconds: 320);
  static const Duration reducedFade = Duration(milliseconds: 110);

  static const Curve emphasized = Cubic(0.2, 0.0, 0.0, 1.0);
  static const Curve decelerate = Curves.easeOutCubic;
  static const Curve standard = Curves.easeInOutCubic;

  static const SpringDescription gentleSpring = SpringDescription(
    mass: 1.0,
    stiffness: 240.0,
    damping: 26.0,
  );

  static const SpringDescription snappySpring = SpringDescription(
    mass: 1.0,
    stiffness: 380.0,
    damping: 30.0,
  );

  /// Resolves the effective [MotionLevel], honoring OS `disableAnimations`.
  static MotionLevel effectiveLevel(
    BuildContext context,
    MotionLevel configured,
  ) {
    final disable = MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    if (disable && configured == MotionLevel.full) {
      return MotionLevel.reduced;
    }
    return configured;
  }

  /// Resolves duration scaled for [level].
  static Duration durationFor(Duration base, MotionLevel level) {
    return switch (level) {
      MotionLevel.full => base,
      MotionLevel.reduced => Duration(
        milliseconds: base.inMilliseconds.clamp(0, 120),
      ),
      MotionLevel.off => Duration.zero,
    };
  }
}
