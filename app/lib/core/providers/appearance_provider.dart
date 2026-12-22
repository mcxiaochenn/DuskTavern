import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// SharedPreferences key storing the user's selected [ThemeMode].
const String kAppearanceThemeModeKey = 'appearance.theme_mode';

/// SharedPreferences key storing the user's selected [GlassQuality].
const String kAppearanceGlassQualityKey = 'appearance.glass_quality';

/// Optional [SharedPreferences] instance injected once at startup.
///
/// Leaving this `null` keeps appearance settings in memory, which is safe in
/// isolated tests that do not configure platform storage.
final sharedPreferencesProvider = Provider<SharedPreferences?>((ref) => null);

/// User appearance preferences persisted across launches.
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

/// Hand-written Riverpod 3.x notifier managing theme and glass quality.
class AppearanceNotifier extends Notifier<AppearanceState> {
  @override
  AppearanceState build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const AppearanceState();
    }
    return AppearanceState(
      themeMode: _parseThemeMode(prefs.getString(kAppearanceThemeModeKey)),
      glassQuality: _parseGlassQuality(
        prefs.getString(kAppearanceGlassQualityKey),
      ),
    );
  }

  Future<void> setThemeMode(ThemeMode mode) async {
    state = state.copyWith(themeMode: mode);
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kAppearanceThemeModeKey, mode.name);
  }

  Future<void> setGlassQuality(GlassQuality quality) async {
    state = state.copyWith(glassQuality: quality);
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kAppearanceGlassQualityKey, quality.name);
  }

  static ThemeMode _parseThemeMode(String? raw) {
    for (final mode in ThemeMode.values) {
      if (mode.name == raw) {
        return mode;
      }
    }
    return ThemeMode.dark;
  }

  static GlassQuality _parseGlassQuality(String? raw) {
    for (final quality in GlassQuality.values) {
      if (quality.name == raw) {
        return quality;
      }
    }
    return GlassQuality.full;
  }
}

/// Global provider exposing appearance settings.
final appearanceProvider =
    NotifierProvider<AppearanceNotifier, AppearanceState>(
      AppearanceNotifier.new,
    );
