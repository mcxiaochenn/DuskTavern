import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_colors.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kAppearanceColorSourceKey = 'appearance.color_source';
const String kAppearanceCustomSeedKey = 'appearance.custom_seed';
const String kAppearanceMonetVariantKey = 'appearance.monet_variant';
const String kAppearanceContrastLevelKey = 'appearance.contrast_level';
const String kAppearanceUiStyleKey = 'appearance.ui_style';

/// Color palette origin configured in Appearance → Theme.
enum DuskColorSource { dusklight, dynamicSystem, custom, wallpaper }

@immutable
class ThemeSettings {
  const ThemeSettings({
    this.mode = ThemeMode.dark,
    this.source = DuskColorSource.dusklight,
    this.customSeed = DuskDarkColors.brandPrimary,
    this.monetVariant = DynamicSchemeVariant.tonalSpot,
    this.contrastLevel = MonetContrastLevel.standard,
    this.uiStyle = UiStyleMode.mochi,
  });

  final ThemeMode mode;
  final DuskColorSource source;
  final Color customSeed;
  final DynamicSchemeVariant monetVariant;
  final MonetContrastLevel contrastLevel;
  final UiStyleMode uiStyle;

  ThemeSettings copyWith({
    ThemeMode? mode,
    DuskColorSource? source,
    Color? customSeed,
    DynamicSchemeVariant? monetVariant,
    MonetContrastLevel? contrastLevel,
    UiStyleMode? uiStyle,
  }) {
    return ThemeSettings(
      mode: mode ?? this.mode,
      source: source ?? this.source,
      customSeed: customSeed ?? this.customSeed,
      monetVariant: monetVariant ?? this.monetVariant,
      contrastLevel: contrastLevel ?? this.contrastLevel,
      uiStyle: uiStyle ?? this.uiStyle,
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is ThemeSettings &&
            runtimeType == other.runtimeType &&
            mode == other.mode &&
            source == other.source &&
            customSeed == other.customSeed &&
            monetVariant == other.monetVariant &&
            contrastLevel == other.contrastLevel &&
            uiStyle == other.uiStyle;
  }

  @override
  int get hashCode => Object.hash(
    mode,
    source,
    customSeed,
    monetVariant,
    contrastLevel,
    uiStyle,
  );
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
    final variantRaw = prefs.getString(kAppearanceMonetVariantKey);
    final contrastRaw = prefs.getString(kAppearanceContrastLevelKey);
    final uiStyleRaw = prefs.getString(kAppearanceUiStyleKey);
    return ThemeSettings(
      mode: _parseThemeMode(modeRaw),
      source: _parseColorSource(sourceRaw),
      customSeed:
          seedInt != null ? Color(seedInt) : DuskDarkColors.brandPrimary,
      monetVariant: _parseMonetVariant(variantRaw),
      contrastLevel: _parseContrastLevel(contrastRaw),
      uiStyle: _parseUiStyle(uiStyleRaw),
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
    if (state.customSeed == normalized &&
        state.source == DuskColorSource.custom) {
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

  Future<void> setMonetVariant(DynamicSchemeVariant variant) async {
    if (state.monetVariant == variant) return;
    state = state.copyWith(monetVariant: variant);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceMonetVariantKey, variant.name);
  }

  Future<void> setContrastLevel(MonetContrastLevel level) async {
    if (state.contrastLevel == level) return;
    state = state.copyWith(contrastLevel: level);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceContrastLevelKey, level.name);
  }

  Future<void> setUiStyle(UiStyleMode mode) async {
    if (state.uiStyle == mode) return;
    state = state.copyWith(uiStyle: mode);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceUiStyleKey, mode.name);
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'update_ui_style',
      summary:
          '热切换组件风格为「${mode == UiStyleMode.mochi ? 'Mochi' : 'Material 3'}」',
      changedFields: const <String>['ui_style'],
    );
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

  static DynamicSchemeVariant _parseMonetVariant(String? raw) {
    for (final v in DynamicSchemeVariant.values) {
      if (v.name == raw) return v;
    }
    return DynamicSchemeVariant.tonalSpot;
  }

  static MonetContrastLevel _parseContrastLevel(String? raw) {
    for (final c in MonetContrastLevel.values) {
      if (c.name == raw) return c;
    }
    return MonetContrastLevel.standard;
  }

  static UiStyleMode _parseUiStyle(String? raw) {
    for (final u in UiStyleMode.values) {
      if (u.name == raw) return u;
    }
    return UiStyleMode.mochi;
  }
}

final themeSettingsProvider =
    NotifierProvider<ThemeSettingsNotifier, ThemeSettings>(
      ThemeSettingsNotifier.new,
    );
