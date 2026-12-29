import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';

const String kBackgroundSourceKey = 'appearance.bg_source';
const String kBackgroundLocalPathKey = 'appearance.bg_local_path';
const String kBackgroundCachedApiPathKey = 'appearance.bg_cached_api_path';
const String kBackgroundPrefetchedApiPathKey =
    'appearance.bg_prefetched_api_path';
const String kBackgroundAutoRotateColdStartKey =
    'appearance.bg_auto_rotate_cold_start';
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
///
/// Both built-in providers expose dedicated portrait (`/pe`) and landscape
/// (`/pc`) endpoints so mobile devices reliably receive portrait wallpapers
/// instead of desktop landscape images.
enum WallpaperApiPreset {
  loliApi(
    'LoliAPI 二次元随机',
    portraitUrl: 'https://www.loliapi.com/acg/pe/',
    landscapeUrl: 'https://www.loliapi.com/acg/pc/',
  ),
  ypppApi(
    'YPPP 二次元随机',
    portraitUrl: 'https://api.yppp.net/pe',
    landscapeUrl: 'https://api.yppp.net/pc',
  ),
  custom('自定义壁纸地址', portraitUrl: '', landscapeUrl: '');

  const WallpaperApiPreset(
    this.label, {
    required this.portraitUrl,
    required this.landscapeUrl,
  });

  final String label;
  final String portraitUrl;
  final String landscapeUrl;

  /// Default URL matching the current platform's natural orientation.
  String get defaultUrl =>
      resolveUrl(preferPortrait: defaultPreferPortraitWallpaper);

  String resolveUrl({required bool preferPortrait}) {
    return preferPortrait ? portraitUrl : landscapeUrl;
  }
}

/// Whether the current platform should default to portrait wallpaper endpoints.
bool get defaultPreferPortraitWallpaper {
  if (kIsWeb) return false;
  return Platform.isAndroid || Platform.isIOS;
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
  rotatedFromPrefetch,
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

/// Foreground wallpaper download indicator state.
///
/// Shown on the UI overlay only when a fresh wallpaper is needed immediately
/// while the prefetch slot is empty — keeping the previous wallpaper visible
/// until the new image finishes downloading.
@immutable
class WallpaperDownloadState {
  const WallpaperDownloadState({
    this.isDownloading = false,
    this.progress,
    this.label,
  });

  final bool isDownloading;

  /// Fractional progress in `[0.0, 1.0]`, or `null` when content-length is
  /// unknown (indeterminate progress bar).
  final double? progress;
  final String? label;

  static const idle = WallpaperDownloadState();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is WallpaperDownloadState &&
            runtimeType == other.runtimeType &&
            isDownloading == other.isDownloading &&
            progress == other.progress &&
            label == other.label;
  }

  @override
  int get hashCode => Object.hash(isDownloading, progress, label);
}

class WallpaperDownloadStateNotifier extends Notifier<WallpaperDownloadState> {
  @override
  WallpaperDownloadState build() => WallpaperDownloadState.idle;

  void start({String label = '正在获取新壁纸…'}) {
    state = WallpaperDownloadState(
      isDownloading: true,
      progress: 0.0,
      label: label,
    );
  }

  void updateProgress(double? progress) {
    if (!state.isDownloading) return;
    state = WallpaperDownloadState(
      isDownloading: true,
      progress: progress?.clamp(0.0, 1.0),
      label: state.label,
    );
  }

  void finish() {
    state = WallpaperDownloadState.idle;
  }
}

final wallpaperDownloadStateProvider =
    NotifierProvider<WallpaperDownloadStateNotifier, WallpaperDownloadState>(
      WallpaperDownloadStateNotifier.new,
    );

@immutable
class BackgroundSettings {
  static const double defaultOverlayOpacity = 0.35;
  static const double defaultBlurSigma = 0.0;
  static const double defaultCardOpacity = 0.88;

  const BackgroundSettings({
    this.source = BackgroundSource.none,
    this.localImagePath,
    this.cachedApiImagePath,
    this.prefetchedApiImagePath,
    this.autoRotateOnColdStart = true,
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

  /// Pre-downloaded next wallpaper ready for 0ms instant rotation on next cold
  /// start or manual refresh.
  final String? prefetchedApiImagePath;

  /// Whether cold start automatically rotates to the prefetched wallpaper and
  /// queues the next prefetch in the background.
  final bool autoRotateOnColdStart;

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

  bool get hasPrefetchedImage {
    final path = prefetchedApiImagePath;
    return path != null && path.isNotEmpty;
  }

  String resolveApiUrl({bool? preferPortrait}) {
    final portrait = preferPortrait ?? defaultPreferPortraitWallpaper;
    return apiPreset == WallpaperApiPreset.custom
        ? customApiUrl.trim()
        : apiPreset.resolveUrl(preferPortrait: portrait);
  }

  String get effectiveApiUrl => resolveApiUrl();

  BackgroundSettings copyWith({
    BackgroundSource? source,
    String? localImagePath,
    bool clearLocalImagePath = false,
    String? cachedApiImagePath,
    bool clearCachedApiImagePath = false,
    String? prefetchedApiImagePath,
    bool clearPrefetchedApiImagePath = false,
    bool? autoRotateOnColdStart,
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
      prefetchedApiImagePath:
          clearPrefetchedApiImagePath
              ? null
              : (prefetchedApiImagePath ?? this.prefetchedApiImagePath),
      autoRotateOnColdStart:
          autoRotateOnColdStart ?? this.autoRotateOnColdStart,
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
            prefetchedApiImagePath == other.prefetchedApiImagePath &&
            autoRotateOnColdStart == other.autoRotateOnColdStart &&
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
    prefetchedApiImagePath,
    autoRotateOnColdStart,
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

typedef WallpaperProgressCallback = void Function(double? progress);

/// Downloads and caches wallpapers from direct image endpoints or JSON APIs
/// with strict HTTPS, private-IP SSRF, size-cap, total-timeout, and magic-byte guards.
class WallpaperFetcher {
  const WallpaperFetcher();

  static const int maxWallpaperBytes = 16 * 1024 * 1024; // 16 MiB
  static const Duration totalRequestTimeout = Duration(seconds: 25);

  static const String mobileUserAgent =
      'Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 '
      '(KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36 DuskTavern/0.2.0';
  static const String desktopUserAgent =
      'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 '
      '(KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36 DuskTavern/0.2.0';

  /// Validates that [uri] uses `https://` and does not target loopback,
  /// link-local, or private network hosts (SSRF / HTTP downgrade guard).
  static void validateSafeWallpaperUri(Uri uri) {
    if (uri.scheme.toLowerCase() != 'https') {
      throw const FormatException('仅支持安全的 HTTPS 壁纸链接');
    }
    final host = uri.host.trim().toLowerCase();
    if (host.isEmpty ||
        host == 'localhost' ||
        host.endsWith('.localhost') ||
        host.endsWith('.local') ||
        host.endsWith('.internal')) {
      throw const FormatException('不允许访问本地或内网壁纸地址');
    }
    final parsedIp = InternetAddress.tryParse(host);
    if (parsedIp != null && _isPrivateOrReservedIp(parsedIp)) {
      throw const FormatException('不允许访问内网或保留地址');
    }
  }

  static bool _isPrivateOrReservedIp(InternetAddress addr) {
    if (addr.isLoopback || addr.isLinkLocal || addr.isMulticast) {
      return true;
    }
    final raw = addr.rawAddress;
    if (addr.type == InternetAddressType.IPv4 && raw.length == 4) {
      final a = raw[0];
      final b = raw[1];
      if (a == 0 || a == 10 || a == 127) return true;
      if (a == 100 && b >= 64 && b <= 127) return true; // CGNAT 100.64.0.0/10
      if (a == 169 && b == 254) return true; // Link-local / cloud metadata
      if (a == 172 && b >= 16 && b <= 31) return true; // RFC1918
      if (a == 192 && b == 168) return true; // RFC1918
      if (a >= 224) return true;
    } else if (addr.type == InternetAddressType.IPv6 && raw.length == 16) {
      final first = raw[0];
      // fc00::/7 (unique local), fe80::/10 (link local), :: (unspecified)
      if ((first & 0xFE) == 0xFC) return true;
      if (first == 0xFE && (raw[1] & 0xC0) == 0x80) return true;
      if (raw.every((byte) => byte == 0)) return true;
      // IPv4-mapped IPv6 ::ffff:a.b.c.d
      final isV4Mapped =
          raw.sublist(0, 10).every((byte) => byte == 0) &&
          raw[10] == 0xFF &&
          raw[11] == 0xFF;
      if (isV4Mapped) {
        final mapped = InternetAddress.fromRawAddress(
          Uint8List.fromList(raw.sublist(12, 16)),
        );
        return _isPrivateOrReservedIp(mapped);
      }
    }
    return false;
  }

  /// Verifies standard raster image magic bytes (PNG/JPEG/WebP/GIF/BM/AVIF/HEIF).
  static bool hasValidImageMagic(Uint8List bytes) {
    if (bytes.length < 12) return false;
    // PNG
    if (bytes[0] == 0x89 &&
        bytes[1] == 0x50 &&
        bytes[2] == 0x4E &&
        bytes[3] == 0x47) {
      return true;
    }
    // JPEG
    if (bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF) {
      return true;
    }
    // GIF87a / GIF89a
    if (bytes[0] == 0x47 &&
        bytes[1] == 0x49 &&
        bytes[2] == 0x46 &&
        bytes[3] == 0x38) {
      return true;
    }
    // WebP (RIFF....WEBP)
    if (bytes[0] == 0x52 &&
        bytes[1] == 0x49 &&
        bytes[2] == 0x46 &&
        bytes[3] == 0x46 &&
        bytes[8] == 0x57 &&
        bytes[9] == 0x45 &&
        bytes[10] == 0x42 &&
        bytes[11] == 0x50) {
      return true;
    }
    // ISO BMFF (AVIF / HEIC / HEIF: ....ftyp)
    if (bytes[4] == 0x66 &&
        bytes[5] == 0x74 &&
        bytes[6] == 0x79 &&
        bytes[7] == 0x70) {
      return true;
    }
    return false;
  }

  Future<Uint8List> fetchImageBytes(
    Uri uri, {
    bool preferPortrait = true,
    WallpaperProgressCallback? onProgress,
  }) async {
    validateSafeWallpaperUri(uri);
    final client =
        HttpClient()..connectionTimeout = const Duration(seconds: 12);
    try {
      return await _downloadWithRedirects(
        client,
        uri,
        remainingHops: 5,
        preferPortrait: preferPortrait,
        onProgress: onProgress,
      ).timeout(totalRequestTimeout);
    } finally {
      client.close(force: true);
    }
  }

  Future<Uint8List> _downloadWithRedirects(
    HttpClient client,
    Uri uri, {
    required int remainingHops,
    required bool preferPortrait,
    WallpaperProgressCallback? onProgress,
  }) async {
    validateSafeWallpaperUri(uri);
    final resolvedAddrs = await InternetAddress.lookup(uri.host);
    if (resolvedAddrs.isEmpty || resolvedAddrs.any(_isPrivateOrReservedIp)) {
      throw const FormatException('壁纸地址解析到不允许的网络范围');
    }

    final request = await client.getUrl(uri);
    request.headers.set(
      HttpHeaders.userAgentHeader,
      preferPortrait ? mobileUserAgent : desktopUserAgent,
    );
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
        validateSafeWallpaperUri(nextUri);
        return _downloadWithRedirects(
          client,
          nextUri,
          remainingHops: remainingHops - 1,
          preferPortrait: preferPortrait,
          onProgress: onProgress,
        );
      }
    }

    if (response.statusCode < 200 || response.statusCode >= 300) {
      await response.drain<void>();
      throw HttpException('壁纸接口返回状态码 ${response.statusCode}', uri: uri);
    }

    final contentType =
        response.headers.contentType?.mimeType.toLowerCase() ?? '';
    final isJsonResponse = contentType.contains('json');
    final totalBytes = response.contentLength;
    if (totalBytes > maxWallpaperBytes) {
      await response.drain<void>();
      throw const FormatException('壁纸文件体积过大，已取消下载');
    }
    final builder = BytesBuilder(copy: false);
    var receivedBytes = 0;

    if (!isJsonResponse && onProgress != null) {
      onProgress(totalBytes > 0 ? 0.0 : null);
    }

    await for (final chunk in response) {
      receivedBytes += chunk.length;
      if (receivedBytes > maxWallpaperBytes) {
        throw const FormatException('壁纸文件体积过大，已取消下载');
      }
      builder.add(chunk);
      if (!isJsonResponse && onProgress != null) {
        if (totalBytes > 0) {
          onProgress((receivedBytes / totalBytes).clamp(0.0, 1.0));
        } else {
          onProgress(null);
        }
      }
    }

    final bytes = builder.takeBytes();
    if (isJsonResponse ||
        (bytes.isNotEmpty && (bytes.first == 0x7B || bytes.first == 0x5B))) {
      final decoded = jsonDecode(utf8.decode(bytes));
      final extracted = extractImageUrlFromJson(decoded);
      if (extracted != null && remainingHops > 0) {
        final imageUri = uri.resolve(extracted);
        validateSafeWallpaperUri(imageUri);
        return _downloadWithRedirects(
          client,
          imageUri,
          remainingHops: remainingHops - 1,
          preferPortrait: preferPortrait,
          onProgress: onProgress,
        );
      }
    }
    if (bytes.length < 128 || !hasValidImageMagic(bytes)) {
      throw const FormatException('返回内容不是有效图片格式');
    }
    onProgress?.call(1.0);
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
        'acgurl',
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

/// Overridable wallpaper cache directory resolver (mockable in unit tests).
typedef WallpaperCacheDirResolver = Future<Directory> Function();

final wallpaperCacheDirProvider = Provider<WallpaperCacheDirResolver>((ref) {
  return () async {
    final base = await getApplicationSupportDirectory();
    final dir = Directory('${base.path}${Platform.pathSeparator}wallpapers');
    if (!await dir.exists()) {
      await dir.create(recursive: true);
    }
    return dir;
  };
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
  static final Random _nonceRandom = Random();
  bool _coldStartHandled = false;
  bool _prefetchInFlight = false;
  int _fetchGeneration = 0;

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
      prefetchedApiImagePath: prefs.getString(kBackgroundPrefetchedApiPathKey),
      autoRotateOnColdStart:
          prefs.getBool(kBackgroundAutoRotateColdStartKey) ?? true,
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
    _fetchGeneration += 1;
    state = state.copyWith(source: source);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackgroundSourceKey, source.name);
    if (!ref.mounted) return;
    if (source == BackgroundSource.none &&
        ref.read(themeSettingsProvider).source == DuskColorSource.wallpaper) {
      await ref
          .read(themeSettingsProvider.notifier)
          .setColorSource(DuskColorSource.dusklight);
    }
  }

  Future<void> setAutoRotateOnColdStart(bool enabled) async {
    if (state.autoRotateOnColdStart == enabled) return;
    state = state.copyWith(autoRotateOnColdStart: enabled);
    await ref
        .read(sharedPreferencesProvider)
        ?.setBool(kBackgroundAutoRotateColdStartKey, enabled);
  }

  Future<void> setApiPreset(WallpaperApiPreset preset) async {
    if (state.apiPreset == preset) return;
    _fetchGeneration += 1;
    await _invalidatePrefetchSlot();
    if (!ref.mounted) return;
    state = state.copyWith(apiPreset: preset);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kBackgroundApiPresetKey, preset.name);
  }

  Future<void> setCustomApiUrl(String url) async {
    final trimmed = url.trim();
    if (trimmed != state.customApiUrl) {
      _fetchGeneration += 1;
      await _invalidatePrefetchSlot();
      if (!ref.mounted) return;
    }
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
    await _cleanupOldFiles(
      dir,
      keepPaths: <String>{target.path},
      prefix: 'local_',
    );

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

  /// Idempotent cold-start hook called once per app launch.
  ///
  /// - If a prefetched wallpaper is ready: promotes it to the active slot in
  ///   0ms, cleans up the replaced file, and silently prefetches the next one.
  /// - If the prefetch slot is empty: keeps the previous wallpaper visible
  ///   while showing a foreground download progress bar (when allowed by the
  ///   network policy), swaps immediately upon completion, then prefetches the
  ///   next wallpaper in the background.
  Future<void> onAppColdStart({bool? preferPortrait}) async {
    if (_coldStartHandled) return;
    _coldStartHandled = true;

    if (state.source != BackgroundSource.apiDynamic ||
        !state.autoRotateOnColdStart) {
      return;
    }

    final portrait = preferPortrait ?? defaultPreferPortraitWallpaper;
    if (state.hasPrefetchedImage) {
      await _promotePrefetchedWallpaper();
      unawaited(
        prefetchNextWallpaperSilently(
          preferPortrait: portrait,
          allowOnCellularOnlyIfPolicyAllows: true,
        ),
      );
      return;
    }

    // Prefetch slot is empty — check if background auto-fetch is permitted.
    final canAutoFetch = await _canSilentNetworkFetch(
      bypassNonWifiPrompt: false,
    );
    if (!canAutoFetch) {
      // Keep the existing cached wallpaper without interrupting startup.
      return;
    }

    await _downloadAndActivateWallpaper(
      preferPortrait: portrait,
      showProgressOverlay: true,
      progressLabel: '正在获取新壁纸…',
      alsoPrefetchNext: true,
      bypassNonWifiForPrefetch: false,
    );
  }

  /// Fetches or rotates to a fresh wallpaper from the configured API endpoint.
  ///
  /// - When [preferInstantPrefetch] is true and a prefetched image is ready,
  ///   rotates to it in 0ms and silently refills the prefetch slot.
  /// - Otherwise keeps the current wallpaper visible, displays the foreground
  ///   download progress bar, swaps upon completion, and prefetches a second
  ///   image in the background so the next cold start is instant.
  Future<WallpaperFetchResult> fetchApiWallpaper({
    bool bypassNonWifiPrompt = false,
    bool preferInstantPrefetch = true,
    bool? preferPortrait,
  }) async {
    final portrait = preferPortrait ?? defaultPreferPortraitWallpaper;
    final rawUrl = state.resolveApiUrl(preferPortrait: portrait);
    final uri = Uri.tryParse(rawUrl);
    if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http')) {
      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.invalidEndpoint,
        message: '请输入有效的壁纸链接（以 http:// 或 https:// 开头）',
      );
    }

    if (preferInstantPrefetch && state.hasPrefetchedImage) {
      await _promotePrefetchedWallpaper();
      unawaited(
        prefetchNextWallpaperSilently(
          preferPortrait: portrait,
          allowOnCellularOnlyIfPolicyAllows: !bypassNonWifiPrompt,
          bypassNonWifiPrompt: bypassNonWifiPrompt,
        ),
      );
      recordClientAuditLog(
        ref,
        category: 'appearance',
        action: 'rotate_wallpaper',
        summary: '已切换至预存壁纸并后台预存下一张（来源：${state.apiPreset.label}）',
        changedFields: const <String>['bg_cached_api_path'],
      );
      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.rotatedFromPrefetch,
        message: '已切换为预存壁纸，正在后台预存下一张',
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

    return _downloadAndActivateWallpaper(
      preferPortrait: portrait,
      showProgressOverlay: true,
      progressLabel: '正在下载新壁纸…',
      alsoPrefetchNext: true,
      bypassNonWifiForPrefetch: bypassNonWifiPrompt,
    );
  }

  /// Silently downloads one wallpaper into the prefetch slot when empty.
  Future<bool> prefetchNextWallpaperSilently({
    bool? preferPortrait,
    bool allowOnCellularOnlyIfPolicyAllows = true,
    bool bypassNonWifiPrompt = false,
  }) async {
    if (_prefetchInFlight || state.hasPrefetchedImage) return false;
    final portrait = preferPortrait ?? defaultPreferPortraitWallpaper;
    final rawUrl = state.resolveApiUrl(preferPortrait: portrait);
    final baseUri = Uri.tryParse(rawUrl);
    if (baseUri == null || baseUri.scheme.toLowerCase() != 'https') {
      return false;
    }

    if (allowOnCellularOnlyIfPolicyAllows) {
      final allowed = await _canSilentNetworkFetch(
        bypassNonWifiPrompt: bypassNonWifiPrompt,
      );
      if (!ref.mounted || !allowed) return false;
    }

    final gen = _fetchGeneration;
    _prefetchInFlight = true;
    try {
      final currentBytesLen = await _existingFileLength(
        state.cachedApiImagePath,
      );
      final bytes = await _fetchDistinctBytes(
        baseUri,
        preferPortrait: portrait,
        avoidLength: currentBytesLen,
      );
      if (!ref.mounted || gen != _fetchGeneration) return false;

      final dir = await _wallpaperCacheDir();
      final targetPath =
          '${dir.path}${Platform.pathSeparator}api_wallpaper_${DateTime.now().millisecondsSinceEpoch}_next.img';
      await _atomicWriteBytes(targetPath, bytes);
      if (!ref.mounted || gen != _fetchGeneration) {
        try {
          await File(targetPath).delete();
        } catch (_) {}
        return false;
      }

      final keep = <String>{targetPath};
      if (state.cachedApiImagePath != null) {
        keep.add(state.cachedApiImagePath!);
      }
      await _cleanupOldFiles(dir, keepPaths: keep, prefix: 'api_');
      if (!ref.mounted || gen != _fetchGeneration) return false;

      state = state.copyWith(prefetchedApiImagePath: targetPath);
      await ref
          .read(sharedPreferencesProvider)
          ?.setString(kBackgroundPrefetchedApiPathKey, targetPath);
      return true;
    } catch (_) {
      return false;
    } finally {
      _prefetchInFlight = false;
    }
  }

  Future<WallpaperFetchResult> _downloadAndActivateWallpaper({
    required bool preferPortrait,
    required bool showProgressOverlay,
    required String progressLabel,
    required bool alsoPrefetchNext,
    required bool bypassNonWifiForPrefetch,
  }) async {
    final rawUrl = state.resolveApiUrl(preferPortrait: preferPortrait);
    final baseUri = Uri.tryParse(rawUrl);
    if (baseUri == null || baseUri.scheme.toLowerCase() != 'https') {
      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.invalidEndpoint,
        message: '请输入有效的 HTTPS 壁纸链接（以 https:// 开头）',
      );
    }

    final gen = _fetchGeneration;
    final downloadNotifier = ref.read(wallpaperDownloadStateProvider.notifier);
    if (showProgressOverlay) {
      downloadNotifier.start(label: progressLabel);
    }

    try {
      final bytes = await ref
          .read(wallpaperFetcherProvider)
          .fetchImageBytes(
            _appendCacheBust(baseUri),
            preferPortrait: preferPortrait,
            onProgress:
                showProgressOverlay
                    ? (p) {
                      if (ref.mounted) downloadNotifier.updateProgress(p);
                    }
                    : null,
          );
      if (!ref.mounted || gen != _fetchGeneration) {
        return const WallpaperFetchResult(
          outcome: WallpaperFetchOutcome.failed,
          message: '壁纸设置已变更，本次下载已取消。',
        );
      }

      final dir = await _wallpaperCacheDir();
      final targetPath =
          '${dir.path}${Platform.pathSeparator}api_wallpaper_${DateTime.now().millisecondsSinceEpoch}.img';
      await _atomicWriteBytes(targetPath, bytes);
      if (!ref.mounted || gen != _fetchGeneration) {
        try {
          await File(targetPath).delete();
        } catch (_) {}
        return const WallpaperFetchResult(
          outcome: WallpaperFetchOutcome.failed,
          message: '壁纸设置已变更，本次下载已取消。',
        );
      }

      final keep = <String>{targetPath};
      if (state.prefetchedApiImagePath != null) {
        keep.add(state.prefetchedApiImagePath!);
      }
      await _cleanupOldFiles(dir, keepPaths: keep, prefix: 'api_');
      if (!ref.mounted || gen != _fetchGeneration) {
        return const WallpaperFetchResult(
          outcome: WallpaperFetchOutcome.failed,
          message: '壁纸设置已变更，本次下载已取消。',
        );
      }

      state = state.copyWith(
        source: BackgroundSource.apiDynamic,
        cachedApiImagePath: targetPath,
      );
      final prefs = ref.read(sharedPreferencesProvider);
      await prefs?.setString(
        kBackgroundSourceKey,
        BackgroundSource.apiDynamic.name,
      );
      await prefs?.setString(kBackgroundCachedApiPathKey, targetPath);

      if (ref.mounted && state.extractColorFromWallpaper) {
        await extractSeedFromCurrentWallpaper();
      }
      recordClientAuditLog(
        ref,
        category: 'appearance',
        action: 'fetch_wallpaper',
        summary: '更新动态壁纸缓存（来源：${state.apiPreset.label}）',
        changedFields: const <String>['bg_cached_api_path'],
      );

      if (ref.mounted && alsoPrefetchNext && !state.hasPrefetchedImage) {
        unawaited(
          prefetchNextWallpaperSilently(
            preferPortrait: preferPortrait,
            allowOnCellularOnlyIfPolicyAllows: !bypassNonWifiForPrefetch,
            bypassNonWifiPrompt: bypassNonWifiForPrefetch,
          ),
        );
      }

      return const WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.fetched,
        message: '已更新并缓存新壁纸',
      );
    } catch (e) {
      logSilentDiagnostic(
        ref,
        category: 'appearance',
        action: 'fetch_wallpaper',
        detail: '获取壁纸失败：$e',
        outcome: 'error',
      );
      return WallpaperFetchResult(
        outcome: WallpaperFetchOutcome.failed,
        message: formatUserFriendlyError(
          e,
          fallback: '获取壁纸失败，请检查网络连接或壁纸地址后重试。',
        ),
      );
    } finally {
      if (showProgressOverlay && ref.mounted) {
        downloadNotifier.finish();
      }
    }
  }

  Future<void> _atomicWriteBytes(String finalPath, Uint8List bytes) async {
    final tmpPath =
        '$finalPath.tmp.${DateTime.now().microsecondsSinceEpoch}_${_nonceRandom.nextInt(1 << 20)}';
    final tmpFile = File(tmpPath);
    try {
      await tmpFile.writeAsBytes(bytes, flush: true);
      await tmpFile.rename(finalPath);
    } catch (_) {
      try {
        if (await tmpFile.exists()) {
          await tmpFile.delete();
        }
      } catch (_) {}
      rethrow;
    }
  }

  Future<void> _promotePrefetchedWallpaper() async {
    final nextPath = state.prefetchedApiImagePath;
    if (nextPath == null || nextPath.isEmpty) {
      return;
    }
    if (!await File(nextPath).exists()) {
      if (ref.mounted) {
        state = state.copyWith(clearPrefetchedApiImagePath: true);
        await ref
            .read(sharedPreferencesProvider)
            ?.remove(kBackgroundPrefetchedApiPathKey);
      }
      return;
    }
    if (!ref.mounted) return;

    state = state.copyWith(
      source: BackgroundSource.apiDynamic,
      cachedApiImagePath: nextPath,
      clearPrefetchedApiImagePath: true,
    );
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(
      kBackgroundSourceKey,
      BackgroundSource.apiDynamic.name,
    );
    await prefs?.setString(kBackgroundCachedApiPathKey, nextPath);
    await prefs?.remove(kBackgroundPrefetchedApiPathKey);

    try {
      final dir = await _wallpaperCacheDir();
      await _cleanupOldFiles(
        dir,
        keepPaths: <String>{nextPath},
        prefix: 'api_',
      );
    } catch (_) {}

    if (ref.mounted && state.extractColorFromWallpaper) {
      unawaited(extractSeedFromCurrentWallpaper());
    }
  }

  Future<bool> _canSilentNetworkFetch({
    required bool bypassNonWifiPrompt,
  }) async {
    final transport =
        await ref.read(platformBridgeProvider).getNetworkTransport();
    if (transport == NetworkTransportType.none) return false;
    if (transport == NetworkTransportType.cellular && !bypassNonWifiPrompt) {
      return state.nonWifiPolicy == NonWifiWallpaperPolicy.allow;
    }
    return true;
  }

  Future<Uint8List> _fetchDistinctBytes(
    Uri baseUri, {
    required bool preferPortrait,
    required int? avoidLength,
  }) async {
    final fetcher = ref.read(wallpaperFetcherProvider);
    Uint8List bytes = await fetcher.fetchImageBytes(
      _appendCacheBust(baseUri),
      preferPortrait: preferPortrait,
    );
    if (avoidLength != null && bytes.length == avoidLength) {
      // Retry once with a fresh nonce if CDN returned the exact same image.
      bytes = await fetcher.fetchImageBytes(
        _appendCacheBust(baseUri),
        preferPortrait: preferPortrait,
      );
    }
    return bytes;
  }

  Uri _appendCacheBust(Uri base) {
    final params = Map<String, String>.from(base.queryParameters);
    params['_r'] =
        '${DateTime.now().microsecondsSinceEpoch}_${_nonceRandom.nextInt(1 << 20)}';
    return base.replace(queryParameters: params);
  }

  Future<int?> _existingFileLength(String? path) async {
    if (path == null || path.isEmpty) return null;
    final file = File(path);
    try {
      if (!await file.exists()) return null;
      return await file.length();
    } catch (_) {
      return null;
    }
  }

  Future<void> _invalidatePrefetchSlot() async {
    final oldPrefetch = state.prefetchedApiImagePath;
    if (oldPrefetch == null || oldPrefetch.isEmpty) return;
    state = state.copyWith(clearPrefetchedApiImagePath: true);
    await ref
        .read(sharedPreferencesProvider)
        ?.remove(kBackgroundPrefetchedApiPathKey);
    try {
      final file = File(oldPrefetch);
      if (await file.exists()) {
        await file.delete();
      }
    } catch (_) {}
  }

  /// Extracts a Monet seed color from the currently active wallpaper image.
  Future<Color?> extractSeedFromCurrentWallpaper() async {
    final path = state.activeImagePath;
    if (path == null || path.isEmpty) return null;
    try {
      final seed = await ref.read(wallpaperColorExtractorProvider)(path);
      if (!ref.mounted || seed == null) return null;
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
    _fetchGeneration += 1;
    try {
      final dir = await _wallpaperCacheDir();
      if (await dir.exists()) {
        await dir.delete(recursive: true);
      }
    } catch (_) {
      // Ignore cleanup errors on locked files.
    }
    if (!ref.mounted) return;
    state = state.copyWith(
      source: BackgroundSource.none,
      clearLocalImagePath: true,
      clearCachedApiImagePath: true,
      clearPrefetchedApiImagePath: true,
      clearExtractedSeed: true,
    );
    final prefs = ref.read(sharedPreferencesProvider);
    await prefs?.setString(kBackgroundSourceKey, BackgroundSource.none.name);
    await prefs?.remove(kBackgroundLocalPathKey);
    await prefs?.remove(kBackgroundCachedApiPathKey);
    await prefs?.remove(kBackgroundPrefetchedApiPathKey);
    await prefs?.remove(kBackgroundExtractedSeedKey);
    if (!ref.mounted) return;
    if (ref.read(themeSettingsProvider).source == DuskColorSource.wallpaper) {
      await ref
          .read(themeSettingsProvider.notifier)
          .setColorSource(DuskColorSource.dusklight);
    }
  }

  Future<Directory> _wallpaperCacheDir() {
    return ref.read(wallpaperCacheDirProvider)();
  }

  Future<void> _cleanupOldFiles(
    Directory dir, {
    required Set<String> keepPaths,
    required String prefix,
  }) async {
    try {
      await for (final entity in dir.list()) {
        if (entity is File &&
            !keepPaths.contains(entity.path) &&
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
