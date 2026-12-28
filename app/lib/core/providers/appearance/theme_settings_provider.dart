import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_colors.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kAppearanceColorSourceKey = 'appearance.color_source';
const String kAppearanceCustomSeedKey = 'appearance.custom_seed';

/// Color palette origin configured in Appearance → Theme.
enum DuskColorSource { dusklight, dynamicSystem, custom }

@immutable
class ThemeSettings {
  const ThemeSettings({
    this.mode = ThemeMode.dark,
    this.source = DuskColorSource.dusklight,
    this.customSeed = DuskDarkColors.brandPrimary,
  });

  final ThemeMode mode;
  final DuskColorSource source;
  final Color customSeed;

  ThemeSettings copyWith({
    ThemeMode? mode,
    DuskColorSource? source,
    Color? customSeed,
  }) {
    return ThemeSettings(
      mode: mode ?? this.mode,
      source: source ?? this.source,
      customSeed: customSeed ?? this.customSeed,
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is ThemeSettings &&
            runtimeType == other.runtimeType &&
            mode == other.mode &&
            source == other.source &&
            customSeed == other.customSeed;
  }

  @override
  int get hashCode => Object.hash(mode, source, customSeed);
}

class ThemeSettingsNotifier extends Notifier<ThemeSettings> {
  @override
  ThemeSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const ThemeSettings();
    }
    final modeRaw = prefs.getString(kAppearanceThemeModeKey);
    final sourceRaw = prefs.getString(kAppearanceColorSourceKey);
    final seedInt = prefs.getInt(kAppearanceCustomSeedKey);
    return ThemeSettings(
      mode: _parseThemeMode(modeRaw),
      source: _parseColorSource(sourceRaw),
      customSeed:
          seedInt != null ? Color(seedInt) : DuskDarkColors.brandPrimary,
    );
  }

  Future<void> setThemeMode(ThemeMode mode) async {
    if (state.mode == mode) {
      return;
    }
    state = state.copyWith(mode: mode);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceThemeModeKey, mode.name);
    final label = switch (mode) {
      ThemeMode.dark => '深色',
      ThemeMode.light => '浅色',
      ThemeMode.system => '跟随系统',
    };
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'update_theme',
      summary: '切换主题模式为「$label」',
      changedFields: const <String>['theme_mode'],
    );
  }

  Future<void> setColorSource(DuskColorSource source) async {
    if (state.source == source) {
      return;
    }
    state = state.copyWith(source: source);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceColorSourceKey, source.name);
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'update_color_source',
      summary: '切换配色来源为「${source.name}」',
      changedFields: const <String>['color_source'],
    );
  }

  Future<void> setCustomSeed(Color seed) async {
    final normalized = seed.withValues(alpha: 1.0);
    if (state.customSeed == normalized) {
      return;
    }
    state = state.copyWith(
      source: DuskColorSource.custom,
      customSeed: normalized,
    );
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(
      kAppearanceColorSourceKey,
      DuskColorSource.custom.name,
    );
    await prefs?.setInt(kAppearanceCustomSeedKey, normalized.toARGB32());
  }

  static ThemeMode _parseThemeMode(String? raw) {
    for (final m in ThemeMode.values) {
      if (m.name == raw) return m;
    }
    return ThemeMode.dark;
  }

  static DuskColorSource _parseColorSource(String? raw) {
    for (final s in DuskColorSource.values) {
      if (s.name == raw) return s;
    }
    return DuskColorSource.dusklight;
  }
}

final themeSettingsProvider =
    NotifierProvider<ThemeSettingsNotifier, ThemeSettings>(
      ThemeSettingsNotifier.new,
    );
