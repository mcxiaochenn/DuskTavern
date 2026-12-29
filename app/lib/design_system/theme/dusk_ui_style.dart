import 'dart:ui';

import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:flutter/material.dart';

/// Hot-switchable UI component design system mode.
///
/// - [mochi]: Mochi Design System (inspired by `feice11/mochi-compose`,
///   Apache-2.0): G2 continuous superellipse corners, spring-driven elastic
///   press feedback, soft rubber-band scrolling, and liquid-glass pills.
/// - [material3]: Standard Material Design 3 geometry, ripple feedback, and
///   tonal elevation hierarchy.
enum UiStyleMode { mochi, material3 }

/// Theme extension carrying hot-switchable UI design tokens & surface opacity
/// so every design-system widget updates live without restarting the app.
@immutable
class DuskUiStyleTheme extends ThemeExtension<DuskUiStyleTheme> {
  const DuskUiStyleTheme({
    this.mode = UiStyleMode.mochi,
    this.cardOpacity = 1.0,
    this.hasBackgroundImage = false,
  });

  final UiStyleMode mode;

  /// Applied to elevated cards when a custom wallpaper background is enabled.
  final double cardOpacity;

  /// True when an active wallpaper image is rendered behind scaffolds.
  final bool hasBackgroundImage;

  bool get isMochi => mode == UiStyleMode.mochi;
  bool get isMaterial3 => mode == UiStyleMode.material3;

  static DuskUiStyleTheme of(BuildContext context) {
    return Theme.of(context).extension<DuskUiStyleTheme>() ??
        const DuskUiStyleTheme();
  }

  /// Returns a G2 continuous superellipse shape in Mochi mode, or a standard
  /// circular rounded rectangle in Material 3 mode.
  OutlinedBorder cardShape(double radius, {BorderSide side = BorderSide.none}) {
    if (isMochi) {
      return DuskRadius.squircle(radius, side: side);
    }
    return RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(radius),
      side: side,
    );
  }

  /// Returns a top-only sheet shape matching the active UI style.
  OutlinedBorder sheetShape(
    double radius, {
    BorderSide side = BorderSide.none,
  }) {
    if (isMochi) {
      return DuskRadius.squircleTop(radius, side: side);
    }
    return RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(radius)),
      side: side,
    );
  }

  /// Resolves card background color with [cardOpacity] when wallpaper is active.
  Color resolveCardColor(Color baseColor) {
    if (!hasBackgroundImage) return baseColor;
    final alpha = (baseColor.a * cardOpacity).clamp(0.25, 1.0);
    return baseColor.withValues(alpha: alpha);
  }

  @override
  DuskUiStyleTheme copyWith({
    UiStyleMode? mode,
    double? cardOpacity,
    bool? hasBackgroundImage,
  }) {
    return DuskUiStyleTheme(
      mode: mode ?? this.mode,
      cardOpacity: (cardOpacity ?? this.cardOpacity).clamp(0.30, 1.0),
      hasBackgroundImage: hasBackgroundImage ?? this.hasBackgroundImage,
    );
  }

  @override
  DuskUiStyleTheme lerp(ThemeExtension<DuskUiStyleTheme>? other, double t) {
    if (other is! DuskUiStyleTheme) return this;
    return DuskUiStyleTheme(
      mode: t < 0.5 ? mode : other.mode,
      cardOpacity: lerpDouble(cardOpacity, other.cardOpacity, t)!,
      hasBackgroundImage:
          t < 0.5 ? hasBackgroundImage : other.hasBackgroundImage,
    );
  }
}

/// Global scroll behavior that eliminates Android 12+ `StretchingOverscrollIndicator`
/// non-uniform matrix distortion (which breaks `ImageFilter.shader` / `LiquidGlass`
/// sampling coordinates on overscroll) and adapts feel to [UiStyleMode].
class DuskScrollBehavior extends MaterialScrollBehavior {
  const DuskScrollBehavior({required this.uiStyle});

  final UiStyleMode uiStyle;

  @override
  ScrollPhysics getScrollPhysics(BuildContext context) {
    if (uiStyle == UiStyleMode.mochi) {
      return const BouncingScrollPhysics(
        parent: AlwaysScrollableScrollPhysics(),
      );
    }
    return const ClampingScrollPhysics(parent: AlwaysScrollableScrollPhysics());
  }

  @override
  Widget buildOverscrollIndicator(
    BuildContext context,
    Widget child,
    ScrollableDetails details,
  ) {
    // Mochi uses rubber-band BouncingScrollPhysics without stretching warp.
    if (uiStyle == UiStyleMode.mochi) {
      return child;
    }
    // Material 3 uses classic GlowingOverscrollIndicator instead of
    // StretchingOverscrollIndicator to prevent GPU shader warp artifacts.
    return GlowingOverscrollIndicator(
      axisDirection: details.direction,
      color: Theme.of(context).colorScheme.primary,
      child: child,
    );
  }
}
