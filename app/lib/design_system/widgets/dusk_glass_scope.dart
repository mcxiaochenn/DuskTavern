import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/widgets.dart';

/// Inherited configuration supplying live glass style, translucency, blur
/// strength, and refraction settings to descendant [DuskGlassSurface] widgets
/// without prop-drilling.
class DuskGlassScope extends InheritedWidget {
  const DuskGlassScope({
    super.key,
    required this.settings,
    required super.child,
  });

  final GlassSettings settings;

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
    return oldWidget.settings != settings;
  }
}
