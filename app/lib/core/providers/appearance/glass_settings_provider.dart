import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kAppearanceGlassStyleKey = 'appearance.glass_style';
const String kAppearanceGlassOpacityKey = 'appearance.glass_opacity';
const String kAppearanceGlassBlurStrengthKey = 'appearance.glass_blur_strength';
const String kAppearanceGlassRefractionKey = 'appearance.glass_refraction';

/// Glass material style (`frosted` standard blur vs `liquid` specular/refractive).
enum GlassStyle { frosted, liquid }

@immutable
class GlassSettings {
  /// Default blur slider corresponding to exactly `12.0 px` in `GlassQuality.full`
  /// (`lerpDouble(8, 20, 1/3) == 12.0`).
  static const double defaultOpacity = 1.0;
  static const double defaultBlurStrength = 1.0 / 3.0;
  static const double defaultRefraction = 0.8;

  const GlassSettings({
    this.style = GlassStyle.frosted,
    this.quality = GlassQuality.full,
    this.opacity = defaultOpacity,
    this.blurStrength = defaultBlurStrength,
    this.refraction = defaultRefraction,
  });

  final GlassStyle style;
  final GlassQuality quality;

  /// Translucency slider (`0.0` = mostly opaque `0.95`, `1.0` = airy `100%`).
  final double opacity;

  /// Interpolates blur radius inside the allowed band for [quality].
  final double blurStrength;

  /// Refraction & chromatic aberration strength (used by `GlassStyle.liquid`).
  final double refraction;

  GlassSettings copyWith({
    GlassStyle? style,
    GlassQuality? quality,
    double? opacity,
    double? blurStrength,
    double? refraction,
  }) {
    return GlassSettings(
      style: style ?? this.style,
      quality: quality ?? this.quality,
      opacity: (opacity ?? this.opacity).clamp(0.0, 1.0),
      blurStrength: (blurStrength ?? this.blurStrength).clamp(0.0, 1.0),
      refraction: (refraction ?? this.refraction).clamp(0.0, 1.0),
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is GlassSettings &&
            runtimeType == other.runtimeType &&
            style == other.style &&
            quality == other.quality &&
            opacity == other.opacity &&
            blurStrength == other.blurStrength &&
            refraction == other.refraction;
  }

  @override
  int get hashCode =>
      Object.hash(style, quality, opacity, blurStrength, refraction);
}

class GlassSettingsNotifier extends Notifier<GlassSettings> {
  @override
  GlassSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const GlassSettings();
    }
    return GlassSettings(
      style: _parseStyle(prefs.getString(kAppearanceGlassStyleKey)),
      quality: _parseQuality(prefs.getString(kAppearanceGlassQualityKey)),
      opacity: (prefs.getDouble(kAppearanceGlassOpacityKey) ??
              GlassSettings.defaultOpacity)
          .clamp(0.0, 1.0),
      blurStrength: (prefs.getDouble(kAppearanceGlassBlurStrengthKey) ??
              GlassSettings.defaultBlurStrength)
          .clamp(0.0, 1.0),
      refraction: (prefs.getDouble(kAppearanceGlassRefractionKey) ??
              GlassSettings.defaultRefraction)
          .clamp(0.0, 1.0),
    );
  }

  Future<void> setStyle(GlassStyle style) async {
    if (state.style == style) return;
    state = state.copyWith(style: style);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceGlassStyleKey, style.name);
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'update_glass_style',
      summary: '切换玻璃风格为「${style == GlassStyle.liquid ? '液态玻璃' : '毛玻璃'}」',
      changedFields: const <String>['glass_style'],
    );
  }

  Future<void> setQuality(GlassQuality quality) async {
    if (state.quality == quality) return;
    state = state.copyWith(quality: quality);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kAppearanceGlassQualityKey, quality.name);
  }

  Future<void> setOpacity(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(opacity: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kAppearanceGlassOpacityKey, clamped);
  }

  Future<void> setBlurStrength(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(blurStrength: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kAppearanceGlassBlurStrengthKey, clamped);
  }

  Future<void> setRefraction(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(refraction: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kAppearanceGlassRefractionKey, clamped);
  }

  /// Resets opacity, blur strength, refraction, and quality to canonical defaults.
  Future<void> resetToDefaults() async {
    final next = state.copyWith(
      quality: GlassQuality.full,
      opacity: GlassSettings.defaultOpacity,
      blurStrength: GlassSettings.defaultBlurStrength,
      refraction: GlassSettings.defaultRefraction,
    );
    state = next;
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kAppearanceGlassQualityKey, next.quality.name);
    await prefs?.setDouble(kAppearanceGlassOpacityKey, next.opacity);
    await prefs?.setDouble(kAppearanceGlassBlurStrengthKey, next.blurStrength);
    await prefs?.setDouble(kAppearanceGlassRefractionKey, next.refraction);
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'reset_glass_settings',
      summary: '一键重置玻璃材质参数为默认（通透度 100% / 模糊 12.0px / 折射 80%）',
      changedFields: const <String>[
        'glass_quality',
        'glass_opacity',
        'glass_blur_strength',
        'glass_refraction',
      ],
    );
  }

  static GlassStyle _parseStyle(String? raw) {
    for (final s in GlassStyle.values) {
      if (s.name == raw) return s;
    }
    return GlassStyle.frosted;
  }

  static GlassQuality _parseQuality(String? raw) {
    for (final q in GlassQuality.values) {
      if (q.name == raw) return q;
    }
    return GlassQuality.full;
  }
}

final glassSettingsProvider =
    NotifierProvider<GlassSettingsNotifier, GlassSettings>(
      GlassSettingsNotifier.new,
    );

/// Runtime status of the Impeller analytical liquid-glass shader backend.
@immutable
class LiquidGlassBackendState {
  const LiquidGlassBackendState({
    required this.shaderFilterSupported,
    this.loadError,
  });

  final bool shaderFilterSupported;
  final String? loadError;

  bool get shaderReady => shaderFilterSupported && loadError == null;
}

/// Preloads the analytical SDF liquid-glass fragment shader when the active
/// rendering backend supports Impeller `ImageFilter.shader`.
class LiquidGlassBackendNotifier
    extends AsyncNotifier<LiquidGlassBackendState> {
  @override
  Future<LiquidGlassBackendState> build() async {
    final supported = ImageFilter.isShaderFilterSupported;
    if (!supported) {
      return const LiquidGlassBackendState(shaderFilterSupported: false);
    }
    await DuskLiquidShaderCache.ensureLoaded();
    return LiquidGlassBackendState(
      shaderFilterSupported: true,
      loadError: DuskLiquidShaderCache.loadError,
    );
  }
}

final liquidGlassBackendProvider =
    AsyncNotifierProvider<LiquidGlassBackendNotifier, LiquidGlassBackendState>(
      LiquidGlassBackendNotifier.new,
    );
