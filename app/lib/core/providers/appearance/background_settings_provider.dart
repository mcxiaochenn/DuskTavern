import 'dart:convert';
import 'dart:io';

import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';

const String kBackgroundSourceKey = 'appearance.bg_source';
const String kBackgroundLocalPathKey = 'appearance.bg_local_path';
const String kBackgroundCachedApiPathKey = 'appearance.bg_cached_api_path';
const String kBackgroundApiPresetKey = 'appearance.bg_api_preset';
const String kBackgroundCustomApiUrlKey = 'appearance.bg_custom_api_url';
const String kBackgroundNonWifiPolicyKey = 'appearance.bg_non_wifi_policy';
const String kBackgroundOverlayOpacityKey = 'appearance.bg_overlay_opacity';
const String kBackgroundBlurSigmaKey = 'appearance.bg_blur_sigma';
const String kBackgroundCardOpacityKey = 'appearance.bg_card_opacity';
const String kBackgroundExtractColorKey = 'appearance.bg_extract_color';
const String kBackgroundExtractedSeedKey = 'appearance.bg_extracted_seed';

/// Background wallpaper source. Defaults to [none] (disabled).
enum BackgroundSource { none, localFile, apiDynamic }

/// Built-in ACG random wallpaper API presets plus custom endpoint option.
enum WallpaperApiPreset {
  loliApi('LoliAPI 二次元随机', 'https://www.loliapi.com/acg/'),
  ypppApi('YPPP 二次元随机', 'https://api.yppp.net/api'),
  custom('自定义 API 端点', '');

  const WallpaperApiPreset(this.label, this.defaultUrl);

  final String label;
  final String defaultUrl;
}

/// Mobile-data reminder policy when fetching a fresh wallpaper from API.
enum NonWifiWallpaperPolicy {
  ask('每次非 Wi-Fi 询问'),
  allow('允许移动网络自动获取'),
  wifiOnly('仅 Wi-Fi 获取（非 Wi-Fi 用缓存）');

  const NonWifiWallpaperPolicy(this.label);

  final String label;
}

enum WallpaperFetchOutcome {
  fetched,
  usedCacheWifiOnly,
  requiresNonWifiConsent,
  noNetwork,
  invalidEndpoint,
  failed,
}

@immutable
class WallpaperFetchResult {
  const WallpaperFetchResult({required this.outcome, this.message});

  final WallpaperFetchOutcome outcome;
  final String? message;
}

@immutable
class BackgroundSettings {
  static const double defaultOverlayOpacity = 0.35;
  static const double defaultBlurSigma = 0.0;
  static const double defaultCardOpacity = 0.88;

  const BackgroundSettings({
    this.source = BackgroundSource.none,
    this.localImagePath,
    this.cachedApiImagePath,
    this.apiPreset = WallpaperApiPreset.loliApi,
    this.customApiUrl = '',
    this.nonWifiPolicy = NonWifiWallpaperPolicy.ask,
    this.overlayOpacity = defaultOverlayOpacity,
    this.blurSigma = defaultBlurSigma,
    this.cardOpacity = defaultCardOpacity,
    this.extractColorFromWallpaper = false,
    this.extractedSeedColor,
  });

  final BackgroundSource source;
  final String? localImagePath;
  final String? cachedApiImagePath;
  final WallpaperApiPreset apiPreset;
  final String customApiUrl;
  final NonWifiWallpaperPolicy nonWifiPolicy;

  /// Background dim/tint overlay opacity (`0.0–0.85`).
  final double overlayOpacity;

  /// Background Gaussian blur sigma (`0.0–25.0`).
  final double blurSigma;

  /// Elevated card background opacity (`0.35–1.0`) when wallpaper is active.
  final double cardOpacity;

  /// Whether to extract a Monet seed color from the active wallpaper image.
  final bool extractColorFromWallpaper;
  final Color? extractedSeedColor;

  /// Active local file path to display, or null when disabled / unavailable.
  String? get activeImagePath {
    return switch (source) {
      BackgroundSource.none => null,
      BackgroundSource.localFile => localImagePath,
      BackgroundSource.apiDynamic => cachedApiImagePath,
    };
  }

  bool get hasActiveImage {
    final path = activeImagePath;
    return path != null && path.isNotEmpty;
  }

  String get effectiveApiUrl {
    return apiPreset == WallpaperApiPreset.custom
        ? customApiUrl.trim()
        : apiPreset.defaultUrl;
  }

  BackgroundSettings copyWith({
    BackgroundSource? source,
    String? localImagePath,
    bool clearLocalImagePath = false,
    String? cachedApiImagePath,
    bool clearCachedApiImagePath = false,
    WallpaperApiPreset? apiPreset,
    String? customApiUrl,
    NonWifiWallpaperPolicy? nonWifiPolicy,
    double? overlayOpacity,
    double? blurSigma,
    double? cardOpacity,
    bool? extractColorFromWallpaper,
    Color? extractedSeedColor,
    bool clearExtractedSeed = false,
  }) {
    return BackgroundSettings(
      source: source ?? this.source,
      localImagePath:
          clearLocalImagePath ? null : (localImagePath ?? this.localImagePath),
      cachedApiImagePath:
          clearCachedApiImagePath
              ? null
              : (cachedApiImagePath ?? this.cachedApiImagePath),
      apiPreset: apiPreset ?? this.apiPreset,
      customApiUrl: customApiUrl ?? this.customApiUrl,
      nonWifiPolicy: nonWifiPolicy ?? this.nonWifiPolicy,
      overlayOpacity: (overlayOpacity ?? this.overlayOpacity).clamp(0.0, 0.85),
      blurSigma: (blurSigma ?? this.blurSigma).clamp(0.0, 25.0),
      cardOpacity: (cardOpacity ?? this.cardOpacity).clamp(0.35, 1.0),
      extractColorFromWallpaper:
          extractColorFromWallpaper ?? this.extractColorFromWallpaper,
      extractedSeedColor:
          clearExtractedSeed
              ? null
              : (extractedSeedColor ?? this.extractedSeedColor),
    );
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is BackgroundSettings &&
            runtimeType == other.runtimeType &&
            source == other.source &&
            localImagePath == other.localImagePath &&
            cachedApiImagePath == other.cachedApiImagePath &&
            apiPreset == other.apiPreset &&
            customApiUrl == other.customApiUrl &&
            nonWifiPolicy == other.nonWifiPolicy &&
            overlayOpacity == other.overlayOpacity &&
            blurSigma == other.blurSigma &&
            cardOpacity == other.cardOpacity &&
            extractColorFromWallpaper == other.extractColorFromWallpaper &&
            extractedSeedColor == other.extractedSeedColor;
  }

  @override
  int get hashCode => Object.hash(
    source,
    localImagePath,
    cachedApiImagePath,
    apiPreset,
    customApiUrl,
    nonWifiPolicy,
    overlayOpacity,
    blurSigma,
    cardOpacity,
    extractColorFromWallpaper,
    extractedSeedColor,
  );
}

/// Downloads and caches wallpapers from direct image endpoints or JSON APIs.
class WallpaperFetcher {
  const WallpaperFetcher();

  Future<Uint8List> fetchImageBytes(Uri uri) async {
    final client =
        HttpClient()..connectionTimeout = const Duration(seconds: 12);
    try {
      return await _downloadWithRedirects(client, uri, remainingHops: 5);
    } finally {
      client.close(force: true);
    }
  }

  Future<Uint8List> _downloadWithRedirects(
    HttpClient client,
    Uri uri, {
    required int remainingHops,
  }) async {
    final request = await client.getUrl(uri);
    request.headers.set(HttpHeaders.userAgentHeader, 'DuskTavern/0.2.0');
    request.headers.set(
      HttpHeaders.acceptHeader,
      'image/*,application/json;q=0.9,*/*;q=0.8',
    );
    request.followRedirects = false;
    final response = await request.close();

    if (response.isRedirect && remainingHops > 0) {
      final location = response.headers.value(HttpHeaders.locationHeader);
      await response.drain<void>();
      if (location != null && location.isNotEmpty) {
        final nextUri = uri.resolve(location);
        return _downloadWithRedirects(
          client,
          nextUri,
          remainingHops: remainingHops - 1,
        );
      }
    }

    if (response.statusCode < 200 || response.statusCode >= 300) {
      await response.drain<void>();
      throw HttpException('壁纸接口返回状态码 ${response.statusCode}', uri: uri);
    }

    final bytes = await consolidateHttpClientResponseBytes(response);
    final contentType =
        response.headers.contentType?.mimeType.toLowerCase() ?? '';
    if (contentType.contains('json') ||
        (bytes.isNotEmpty && (bytes.first == 0x7B || bytes.first == 0x5B))) {
      final decoded = jsonDecode(utf8.decode(bytes));
      final extracted = extractImageUrlFromJson(decoded);
      if (extracted != null && remainingHops > 0) {
        final imageUri = uri.resolve(extracted);
        return _downloadWithRedirects(
          client,
          imageUri,
          remainingHops: remainingHops - 1,
        );
      }
    }
    if (bytes.length < 128) {
      throw const FormatException('返回内容过小，不是有效图片');
    }
    return bytes;
  }

  /// Extracts a plausible image URL from common wallpaper JSON response shapes.
  static String? extractImageUrlFromJson(dynamic node) {
    if (node is String &&
        (node.startsWith('http://') || node.startsWith('https://'))) {
      return node;
    }
    if (node is Map) {
      const priorityKeys = <String>[
        'imgurl',
        'url',
        'pic',
        'image',
        'img',
        'src',
        'link',
      ];
      for (final key in priorityKeys) {
        final value = node[key];
        if (value is String &&
            (value.startsWith('http://') || value.startsWith('https://'))) {
          return value;
        }
      }
      for (final value in node.values) {
        final nested = extractImageUrlFromJson(value);
        if (nested != null) return nested;
      }
    }
    if (node is List) {
      for (final item in node) {
        final nested = extractImageUrlFromJson(item);
        if (nested != null) return nested;
      }
    }
    return null;
  }
}

final wallpaperFetcherProvider = Provider<WallpaperFetcher>((ref) {
  return const WallpaperFetcher();
});

/// Overridable seed color extractor (mockable in tests).
typedef WallpaperColorExtractor = Future<Color?> Function(String filePath);

final wallpaperColorExtractorProvider = Provider<WallpaperColorExtractor>((
  ref,
) {
  return (String filePath) async {
    final file = File(filePath);
    if (!await file.exists()) return null;
    final scheme = await ColorScheme.fromImageProvider(
      provider: FileImage(file),
      brightness: Brightness.dark,
    );
    return scheme.primary;
  };
});

class BackgroundSettingsNotifier extends Notifier<BackgroundSettings> {
  @override
  BackgroundSettings build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    if (prefs == null) {
      return const BackgroundSettings();
    }
    final seedInt = prefs.getInt(kBackgroundExtractedSeedKey);
    return BackgroundSettings(
      source: _parseSource(prefs.getString(kBackgroundSourceKey)),
      localImagePath: prefs.getString(kBackgroundLocalPathKey),
      cachedApiImagePath: prefs.getString(kBackgroundCachedApiPathKey),
      apiPreset: _parseApiPreset(prefs.getString(kBackgroundApiPresetKey)),
      customApiUrl: prefs.getString(kBackgroundCustomApiUrlKey) ?? '',
      nonWifiPolicy: _parseNonWifiPolicy(
        prefs.getString(kBackgroundNonWifiPolicyKey),
      ),
      overlayOpacity: (prefs.getDouble(kBackgroundOverlayOpacityKey) ??
              BackgroundSettings.defaultOverlayOpacity)
          .clamp(0.0, 0.85),
      blurSigma: (prefs.getDouble(kBackgroundBlurSigmaKey) ??
              BackgroundSettings.defaultBlurSigma)
          .clamp(0.0, 25.0),
      cardOpacity: (prefs.getDouble(kBackgroundCardOpacityKey) ??
              BackgroundSettings.defaultCardOpacity)
          .clamp(0.35, 1.0),
      extractColorFromWallpaper:
          prefs.getBool(kBackgroundExtractColorKey) ?? false,
      extractedSeedColor: seedInt != null ? Color(seedInt) : null,
    );
  }

  Future<void> setSource(BackgroundSource source) async {
    if (state.source == source) return;
    state = state.copyWith(source: source);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackgroundSourceKey, source.name);
    if (source == BackgroundSource.none &&
        ref.read(themeSettingsProvider).source == DuskColorSource.wallpaper) {
      await ref
          .read(themeSettingsProvider.notifier)
          .setColorSource(DuskColorSource.dusklight);
    }
  }

  Future<void> setApiPreset(WallpaperApiPreset preset) async {
    if (state.apiPreset == preset) return;
    state = state.copyWith(apiPreset: preset);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackgroundApiPresetKey, preset.name);
  }

  Future<void> setCustomApiUrl(String url) async {
    final trimmed = url.trim();
    state = state.copyWith(customApiUrl: trimmed);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackgroundCustomApiUrlKey, trimmed);
  }

  Future<void> setNonWifiPolicy(NonWifiWallpaperPolicy policy) async {
    if (state.nonWifiPolicy == policy) return;
    state = state.copyWith(nonWifiPolicy: policy);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackgroundNonWifiPolicyKey, policy.name);
  }

  Future<void> setOverlayOpacity(double value) async {
    final clamped = value.clamp(0.0, 0.85);
    state = state.copyWith(overlayOpacity: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kBackgroundOverlayOpacityKey, clamped);
  }

  Future<void> setBlurSigma(double value) async {
    final clamped = value.clamp(0.0, 25.0);
    state = state.copyWith(blurSigma: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kBackgroundBlurSigmaKey, clamped);
  }

  Future<void> setCardOpacity(double value) async {
    final clamped = value.clamp(0.35, 1.0);
    state = state.copyWith(cardOpacity: clamped);
    await ref
        .read(sharedPreferencesProvider)
        ?.setDouble(kBackgroundCardOpacityKey, clamped);
  }

  Future<void> setExtractColorFromWallpaper(bool enabled) async {
    state = state.copyWith(extractColorFromWallpaper: enabled);
    await ref
        .read(sharedPreferencesProvider)
        ?.setBool(kBackgroundExtractColorKey, enabled);
    if (enabled) {
      await extractSeedFromCurrentWallpaper();
      await ref
          .read(themeSettingsProvider.notifier)
          .setColorSource(DuskColorSource.wallpaper);
    } else if (ref.read(themeSettingsProvider).source ==
        DuskColorSource.wallpaper) {
      await ref
          .read(themeSettingsProvider.notifier)
          .setColorSource(DuskColorSource.dusklight);
    }
  }

  /// Copies a user-selected local image into app support cache for stability.
  Future<bool> setLocalWallpaperFromFile(String sourcePath) async {
    final src = File(sourcePath);
    if (!await src.exists()) return false;
    final dir = await _wallpaperCacheDir();
    final target = File(
      '${dir.path}${Platform.pathSeparator}local_wallpaper_${DateTime.now().millisecondsSinceEpoch}.img',
    );
    await src.copy(target.path);
    await _cleanupOldFiles(dir, keepPath: target.path, prefix: 'local_');

    state = state.copyWith(
      source: BackgroundSource.localFile,
      localImagePath: target.path,
    );
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(
      kBackgroundSourceKey,
      BackgroundSource.localFile.name,
    );
    await prefs?.setString(kBackgroundLocalPathKey, target.path);

    if (state.extractColorFromWallpaper) {
      await extractSeedFromCurrentWallpaper();
    }
    return true;
  }

  /// Fetches a fresh wallpaper from the configured API endpoint, honoring
  /// non-Wi-Fi network policy unless [bypassNonWifiPrompt] is true.
  Future<WallpaperFetchResult> fetchApiWallpaper({
    bool bypassNonWifiPrompt = false,
  }) async {
    final rawUrl = state.effectiveApiUrl;
    final uri = Uri.tryParse(rawUrl);
    if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http')) {
      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.invalidEndpoint,
        message: '请输入有效的 HTTP/HTTPS 壁纸接口地址',
      );
    }

    final transport =
        await ref.read(platformBridgeProvider).getNetworkTransport();
    if (transport == NetworkTransportType.none) {
      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.noNetwork,
        message: '当前无网络连接，将继续使用本地缓存壁纸',
      );
    }
    if (transport == NetworkTransportType.cellular && !bypassNonWifiPrompt) {
      switch (state.nonWifiPolicy) {
        case NonWifiWallpaperPolicy.ask:
          return const WallpaperFetchResult(
            outcome: WallpaperFetchOutcome.requiresNonWifiConsent,
            message: '当前处于移动数据网络，是否联网获取新壁纸？',
          );
        case NonWifiWallpaperPolicy.wifiOnly:
          return const WallpaperFetchResult(
            outcome: WallpaperFetchOutcome.usedCacheWifiOnly,
            message: '当前为移动网络，已按「仅 Wi-Fi」策略沿用本地缓存',
          );
        case NonWifiWallpaperPolicy.allow:
          break;
      }
    }

    try {
      final bytes = await ref
          .read(wallpaperFetcherProvider)
          .fetchImageBytes(uri);
      final dir = await _wallpaperCacheDir();
      final target = File(
        '${dir.path}${Platform.pathSeparator}api_wallpaper_${DateTime.now().millisecondsSinceEpoch}.img',
      );
      await target.writeAsBytes(bytes, flush: true);
      await _cleanupOldFiles(dir, keepPath: target.path, prefix: 'api_');

      state = state.copyWith(
        source: BackgroundSource.apiDynamic,
        cachedApiImagePath: target.path,
      );
      final prefs = ref.read(sharedPreferencesProvider);
      await prefs?.setString(
        kBackgroundSourceKey,
        BackgroundSource.apiDynamic.name,
      );
      await prefs?.setString(kBackgroundCachedApiPathKey, target.path);

      if (state.extractColorFromWallpaper) {
        await extractSeedFromCurrentWallpaper();
      }
      recordClientAuditLog(
        ref,
        category: 'appearance',
        action: 'fetch_wallpaper',
        summary: '更新动态壁纸缓存（来源：${state.apiPreset.label}）',
        changedFields: const <String>['bg_cached_api_path'],
      );
      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.fetched,
        message: '已更新并缓存新壁纸',
      );
    } catch (e) {
      return WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.failed,
        message: '获取壁纸失败：$e',
      );
    }
  }

  /// Extracts a Monet seed color from the currently active wallpaper image.
  Future<Color?> extractSeedFromCurrentWallpaper() async {
    final path = state.activeImagePath;
    if (path == null || path.isEmpty) return null;
    try {
      final seed = await ref.read(wallpaperColorExtractorProvider)(path);
      if (seed == null) return null;
      final normalized = seed.withValues(alpha: 1.0);
      state = state.copyWith(extractedSeedColor: normalized);
      await ref
          .read(sharedPreferencesProvider)
          ?.setInt(kBackgroundExtractedSeedKey, normalized.toARGB32());
      return normalized;
    } catch (_) {
      return null;
    }
  }

  /// Clears cached wallpaper files and resets to disabled background.
  Future<void> clearWallpaperCache() async {
    try {
      final dir = await _wallpaperCacheDir();
      if (await dir.exists()) {
        await dir.delete(recursive: true);
      }
    } catch (_) {
      // Ignore cleanup errors on locked files.
    }
    state = state.copyWith(
      source: BackgroundSource.none,
      clearLocalImagePath: true,
      clearCachedApiImagePath: true,
      clearExtractedSeed: true,
    );
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kBackgroundSourceKey, BackgroundSource.none.name);
    await prefs?.remove(kBackgroundLocalPathKey);
    await prefs?.remove(kBackgroundCachedApiPathKey);
    await prefs?.remove(kBackgroundExtractedSeedKey);
  }

  Future<Directory> _wallpaperCacheDir() async {
    final base = await getApplicationSupportDirectory();
    final dir = Directory('${base.path}${Platform.pathSeparator}wallpapers');
    if (!await dir.exists()) {
      await dir.create(recursive: true);
    }
    return dir;
  }

  Future<void> _cleanupOldFiles(
    Directory dir, {
    required String keepPath,
    required String prefix,
  }) async {
    try {
      await for (final entity in dir.list()) {
        if (entity is File &&
            entity.path != keepPath &&
            entity.uri.pathSegments.last.startsWith(prefix)) {
          await entity.delete();
        }
      }
    } catch (_) {}
  }

  static BackgroundSource _parseSource(String? raw) {
    for (final s in BackgroundSource.values) {
      if (s.name == raw) return s;
    }
    return BackgroundSource.none;
  }

  static WallpaperApiPreset _parseApiPreset(String? raw) {
    for (final p in WallpaperApiPreset.values) {
      if (p.name == raw) return p;
    }
    return WallpaperApiPreset.loliApi;
  }

  static NonWifiWallpaperPolicy _parseNonWifiPolicy(String? raw) {
    for (final p in NonWifiWallpaperPolicy.values) {
      if (p.name == raw) return p;
    }
    return NonWifiWallpaperPolicy.ask;
  }
}

final backgroundSettingsProvider =
    NotifierProvider<BackgroundSettingsNotifier, BackgroundSettings>(
      BackgroundSettingsNotifier.new,
    );
