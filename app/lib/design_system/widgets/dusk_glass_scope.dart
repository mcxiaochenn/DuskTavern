import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/widgets.dart';

/// Inherited configuration supplying live glass style, translucency, blur
/// strength, refraction, and optional compiled Impeller fragment program to
/// descendant [DuskGlassSurface] widgets without prop-drilling.
class DuskGlassScope extends InheritedWidget {
  const DuskGlassScope({
    super.key,
    required this.settings,
    this.liquidProgram,
    required super.child,
  });

  final GlassSettings settings;
  final FragmentProgram? liquidProgram;

  static DuskGlassScope? maybeOf(BuildContext context) {
    return context.dependOnInheritedWidgetOfExactType<DuskGlassScope>();
  }

  static GlassSettings settingsOf(
    BuildContext context, {
    GlassQuality? fallbackQuality,
  }) {
    final scope = maybeOf(context);
    if (scope != null) {
      return scope.settings;
    }
    return GlassSettings(quality: fallbackQuality ?? GlassQuality.full);
  }

  @override
  bool updateShouldNotify(DuskGlassScope oldWidget) {
    return oldWidget.settings != settings ||
        oldWidget.liquidProgram != liquidProgram;
  }
}
