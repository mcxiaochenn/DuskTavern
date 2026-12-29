import 'dart:async';
import 'dart:ui';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

const String kAppearanceGlassStyleKey = 'appearance.glass_style';
const String kAppearanceGlassOpacityKey = 'appearance.glass_opacity';
const String kAppearanceGlassBlurStrengthKey = 'appearance.glass_blur_strength';
const String kAppearanceGlassRefractionKey = 'appearance.glass_refraction';
const String kAppearanceGlassConfigVersionKey =
    'appearance.glass_config_version';

/// Current glass configuration schema version for one-shot preference migration.
const int kCurrentGlassConfigVersion = 2;

/// Glass material style (`frosted` standard blur vs `liquid` specular/refractive).
enum GlassStyle { frosted, liquid }

@immutable
class GlassSettings {
  /// Default iOS-calibrated translucency (`80%` clear: liquid blur `3.6 px`,
  /// frosted full blur `10.4 px`).
  static const double defaultOpacity = 0.80;

  /// Derived blur intensity for [defaultOpacity] (`1.0 - opacity = 0.20`).
  static const double defaultBlurStrength = 1.0 - defaultOpacity;

  /// Default iOS-calibrated liquid refraction strength (`55%`, developer-tunable).
  static const double defaultRefraction = 0.55;

  const GlassSettings({
    this.style = GlassStyle.frosted,
    this.quality = GlassQuality.full,
    this.opacity = defaultOpacity,
    this.refraction = defaultRefraction,
  });

  final GlassStyle style;
  final GlassQuality quality;

  /// Unified translucency slider (`0.0` = frosted/heavy blur, `1.0` = clear/light blur).
  final double opacity;

  /// Derived normalized blur intensity (`1.0 - opacity`), linked directly to
  /// [opacity] so clear glass uses lighter blur and dense frosted glass blurs more.
  double get blurStrength => (1.0 - opacity).clamp(0.0, 1.0);

  /// Refraction & chromatic aberration strength (used by `GlassStyle.liquid`,
  /// exposed under Developer Options).
  final double refraction;

  GlassSettings copyWith({
    GlassStyle? style,
    GlassQuality? quality,
    double? opacity,
    double? refraction,
  }) {
    return GlassSettings(
      style: style ?? this.style,
      quality: quality ?? this.quality,
      opacity: (opacity ?? this.opacity).clamp(0.0, 1.0),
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
            refraction == other.refraction;
  }

  @override
  int get hashCode => Object.hash(style, quality, opacity, refraction);
}

class GlassSettingsNotifier extends Notifier<GlassSettings> {
  static const double _legacyDefaultOpacity = 1.0;
  static const double _legacyDefaultBlurStrength = 1.0 / 3.0;
  static const double _legacyDefaultRefraction = 0.80;

  @override
  GlassSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const GlassSettings();
    }

    final storedVersion = prefs.getInt(kAppearanceGlassConfigVersionKey) ?? 1;
    final storedOpacity = prefs.getDouble(kAppearanceGlassOpacityKey);
    final storedBlur = prefs.getDouble(kAppearanceGlassBlurStrengthKey);
    final storedRefraction = prefs.getDouble(kAppearanceGlassRefractionKey);

    var resolvedOpacity = (storedOpacity ?? GlassSettings.defaultOpacity).clamp(
      0.0,
      1.0,
    );
    var resolvedRefraction =
        (storedRefraction ?? GlassSettings.defaultRefraction).clamp(0.0, 1.0);

    final hasLegacyKeys =
        storedOpacity != null || storedBlur != null || storedRefraction != null;

    if (storedVersion < kCurrentGlassConfigVersion && hasLegacyKeys) {
      final isLegacyDefaultOpacity =
          storedOpacity != null &&
          (storedOpacity - _legacyDefaultOpacity).abs() < 0.005 &&
          (storedBlur == null ||
              (storedBlur - _legacyDefaultBlurStrength).abs() < 0.02);
      if (isLegacyDefaultOpacity) {
        resolvedOpacity = GlassSettings.defaultOpacity;
        unawaited(prefs.setDouble(kAppearanceGlassOpacityKey, resolvedOpacity));
      }

      final isLegacyDefaultRefraction =
          storedRefraction != null &&
          (storedRefraction - _legacyDefaultRefraction).abs() < 0.005;
      if (isLegacyDefaultRefraction) {
        resolvedRefraction = GlassSettings.defaultRefraction;
        unawaited(
          prefs.setDouble(kAppearanceGlassRefractionKey, resolvedRefraction),
        );
      }

      if (storedBlur != null) {
        unawaited(prefs.remove(kAppearanceGlassBlurStrengthKey));
      }
      unawaited(
        prefs.setInt(
          kAppearanceGlassConfigVersionKey,
          kCurrentGlassConfigVersion,
        ),
      );
    }

    return GlassSettings(
      style: _parseStyle(prefs.getString(kAppearanceGlassStyleKey)),
      quality: _parseQuality(prefs.getString(kAppearanceGlassQualityKey)),
      opacity: resolvedOpacity,
      refraction: resolvedRefraction,
    );
  }

  Future<void> setStyle(GlassStyle style) async {
    if (state.style == style) return;
    state = state.copyWith(style: style);
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kAppearanceGlassStyleKey, style.name);
    await prefs?.setInt(
      kAppearanceGlassConfigVersionKey,
      kCurrentGlassConfigVersion,
    );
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
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kAppearanceGlassQualityKey, quality.name);
    await prefs?.setInt(
      kAppearanceGlassConfigVersionKey,
      kCurrentGlassConfigVersion,
    );
  }

  Future<void> setOpacity(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(opacity: clamped);
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setDouble(kAppearanceGlassOpacityKey, clamped);
    await prefs?.setInt(
      kAppearanceGlassConfigVersionKey,
      kCurrentGlassConfigVersion,
    );
  }

  Future<void> setRefraction(double value) async {
    final clamped = value.clamp(0.0, 1.0);
    state = state.copyWith(refraction: clamped);
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setDouble(kAppearanceGlassRefractionKey, clamped);
    await prefs?.setInt(
      kAppearanceGlassConfigVersionKey,
      kCurrentGlassConfigVersion,
    );
  }

  /// Resets developer-tunable liquid glass refraction to the canonical iOS default.
  Future<void> resetRefractionToDefault() async {
    await setRefraction(GlassSettings.defaultRefraction);
  }

  /// Resets translucency, refraction, and quality to canonical iOS defaults.
  Future<void> resetToDefaults() async {
    final next = state.copyWith(
      quality: GlassQuality.full,
      opacity: GlassSettings.defaultOpacity,
      refraction: GlassSettings.defaultRefraction,
    );
    state = next;
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kAppearanceGlassQualityKey, next.quality.name);
    await prefs?.setDouble(kAppearanceGlassOpacityKey, next.opacity);
    await prefs?.remove(kAppearanceGlassBlurStrengthKey);
    await prefs?.setDouble(kAppearanceGlassRefractionKey, next.refraction);
    await prefs?.setInt(
      kAppearanceGlassConfigVersionKey,
      kCurrentGlassConfigVersion,
    );
    recordClientAuditLog(
      ref,
      category: 'appearance',
      action: 'reset_glass_settings',
      summary: '一键重置玻璃材质参数为默认（通透度 80% / 默认折射 55%）',
      changedFields: const <String>[
        'glass_quality',
        'glass_opacity',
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
///
/// If unsupported or initialization fails, degrades silently to the compatible
/// highlight surface and records a diagnostic log entry for developer support.
class LiquidGlassBackendNotifier
    extends AsyncNotifier<LiquidGlassBackendState> {
  static bool _fallbackLoggedOnce = false;

  @visibleForTesting
  static void resetFallbackLogFlagForTest() => _fallbackLoggedOnce = false;

  @override
  Future<LiquidGlassBackendState> build() async {
    final supported = ImageFilter.isShaderFilterSupported;
    if (!supported) {
      if (!_fallbackLoggedOnce) {
        _fallbackLoggedOnce = true;
        logSilentDiagnostic(
          ref,
          category: 'system',
          action: 'liquid_glass_fallback',
          detail: '当前设备或图形后端不支持液态玻璃实时着色器，已自动静默回退至兼容玻璃效果',
          outcome: 'fallback',
          errorCode: 'SHADER_UNSUPPORTED',
        );
      }
      return const LiquidGlassBackendState(shaderFilterSupported: false);
    }
    await DuskLiquidShaderCache.ensureLoaded();
    if (!ref.mounted) {
      return LiquidGlassBackendState(
        shaderFilterSupported: true,
        loadError: DuskLiquidShaderCache.loadError,
      );
    }
    final err = DuskLiquidShaderCache.loadError;
    if (err != null && !_fallbackLoggedOnce) {
      _fallbackLoggedOnce = true;
      logSilentDiagnostic(
        ref,
        category: 'system',
        action: 'liquid_glass_fallback',
        detail: '液态玻璃着色器加载失败（$err），已自动静默回退至兼容玻璃效果',
        outcome: 'fallback',
        errorCode: 'SHADER_LOAD_FAILED',
      );
    }
    return LiquidGlassBackendState(shaderFilterSupported: true, loadError: err);
  }
}

final liquidGlassBackendProvider =
    AsyncNotifierProvider<LiquidGlassBackendNotifier, LiquidGlassBackendState>(
      LiquidGlassBackendNotifier.new,
    );
