import 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
import 'package:dusk_tavern/core/providers/appearance/theme_settings_provider.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';

export 'package:dusk_tavern/core/providers/appearance/glass_settings_provider.dart';
export 'package:dusk_tavern/core/providers/appearance/motion_settings_provider.dart';
export 'package:dusk_tavern/core/providers/appearance/theme_settings_provider.dart';
export 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';

/// SharedPreferences key storing the user's selected [ThemeMode].
const String kAppearanceThemeModeKey = 'appearance.theme_mode';

/// SharedPreferences key storing the user's selected [GlassQuality].
const String kAppearanceGlassQualityKey = 'appearance.glass_quality';

/// Optional [SharedPreferences] instance injected once at startup.
///
/// Leaving this `null` keeps appearance settings in memory, which is safe in
/// isolated tests that do not configure platform storage.
final sharedPreferencesProvider = Provider<SharedPreferences?>((ref) => null);

/// User appearance preferences compatibility snapshot.
@immutable
class AppearanceState {
  const AppearanceState({
    this.themeMode = ThemeMode.dark,
    this.glassQuality = GlassQuality.full,
  });

  final ThemeMode themeMode;
  final GlassQuality glassQuality;

  AppearanceState copyWith({ThemeMode? themeMode, GlassQuality? glassQuality}) {
    return AppearanceState(
      themeMode: themeMode ?? this.themeMode,
      glassQuality: glassQuality ?? this.glassQuality,
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is AppearanceState &&
            runtimeType == other.runtimeType &&
            themeMode == other.themeMode &&
            glassQuality == other.glassQuality;
  }

  @override
  int get hashCode => Object.hash(themeMode, glassQuality);
}

/// Compatibility facade delegating to [themeSettingsProvider] and [glassSettingsProvider].
class AppearanceNotifier extends Notifier<AppearanceState> {
  @override
  AppearanceState build() {
    final theme = ref.watch(themeSettingsProvider);
    final glass = ref.watch(glassSettingsProvider);
    return AppearanceState(themeMode: theme.mode, glassQuality: glass.quality);
  }

  Future<void> setThemeMode(ThemeMode mode) =>
      ref.read(themeSettingsProvider.notifier).setThemeMode(mode);

  Future<void> setGlassQuality(GlassQuality quality) =>
      ref.read(glassSettingsProvider.notifier).setQuality(quality);
}

/// Global provider exposing appearance settings (compatibility facade).
final appearanceProvider =
    NotifierProvider<AppearanceNotifier, AppearanceState>(
      AppearanceNotifier.new,
    );
