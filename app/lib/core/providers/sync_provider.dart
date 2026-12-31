import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/conflict_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/lifecycle.dart' as rust_lifecycle;
import 'package:dusk_tavern/src/rust/api/sync.dart' as rust_sync;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// SharedPreferences key storing ONLY non-sensitive sync endpoint configuration
/// and auto-sync preferences. Secrets are NEVER stored here or in `vault/`.
const String kSyncConfigPrefsKey = 'settings.sync_config.v1';

/// Default local sync configuration slot identifier.
const String kDefaultSyncProfileId = 'default';

/// Quick preset providers offered in the sync settings screen.
enum SyncTemplateId {
  jianguoyun,
  nextcloud,
  alist,
  cloudflareR2,
  minio,
  aliyunOss,
  awsS3,
}

/// Non-sensitive endpoint preset template for quick configuration.
@immutable
class SyncEndpointTemplate {
  const SyncEndpointTemplate({
    required this.id,
    required this.label,
    required this.protocol,
    required this.endpoint,
    required this.rootPrefix,
    required this.pathStyle,
    required this.authScheme,
    this.region,
    this.bucket,
    this.helperHint,
  });

  final SyncTemplateId id;
  final String label;
  final SyncProtocolDto protocol;
  final String endpoint;
  final String rootPrefix;
  final bool pathStyle;
  final WebDavAuthSchemeDto authScheme;
  final String? region;
  final String? bucket;
  final String? helperHint;
}

/// Built-in quick templates for common WebDAV and S3-compatible services.
const List<SyncEndpointTemplate> kSyncEndpointTemplates =
    <SyncEndpointTemplate>[
      SyncEndpointTemplate(
        id: SyncTemplateId.jianguoyun,
        label: '坚果云 WebDAV',
        protocol: SyncProtocolDto.webDav,
        endpoint: 'https://dav.jianguoyun.com/dav/',
        rootPrefix: 'DuskTavern',
        pathStyle: false,
        authScheme: WebDavAuthSchemeDto.basic,
        helperHint: '请使用坚果云账户安全设置中生成的应用密码。',
      ),
      SyncEndpointTemplate(
        id: SyncTemplateId.nextcloud,
        label: 'Nextcloud',
        protocol: SyncProtocolDto.webDav,
        endpoint: 'https://your-nextcloud.example/remote.php/dav/files/user/',
        rootPrefix: 'DuskTavern',
        pathStyle: false,
        authScheme: WebDavAuthSchemeDto.basic,
        helperHint: '请替换为你的服务地址与用户名，推荐使用应用专用密码。',
      ),
      SyncEndpointTemplate(
        id: SyncTemplateId.alist,
        label: 'Alist',
        protocol: SyncProtocolDto.webDav,
        endpoint: 'https://your-alist.example/dav/',
        rootPrefix: 'DuskTavern',
        pathStyle: false,
        authScheme: WebDavAuthSchemeDto.basic,
        helperHint: '请确认 Alist 账号已开启对应目录的读写权限。',
      ),
      SyncEndpointTemplate(
        id: SyncTemplateId.cloudflareR2,
        label: 'Cloudflare R2',
        protocol: SyncProtocolDto.s3,
        endpoint: 'https://<account-id>.r2.cloudflarestorage.com',
        rootPrefix: 'DuskTavern',
        pathStyle: true,
        authScheme: WebDavAuthSchemeDto.basic,
        region: 'auto',
        bucket: '',
        helperHint: '请将 <account-id> 替换为你的 Cloudflare 账户标识，并填写存储桶名称。',
      ),
      SyncEndpointTemplate(
        id: SyncTemplateId.minio,
        label: 'MinIO',
        protocol: SyncProtocolDto.s3,
        endpoint: 'https://your-minio.example:9000',
        rootPrefix: 'DuskTavern',
        pathStyle: true,
        authScheme: WebDavAuthSchemeDto.basic,
        region: 'us-east-1',
        bucket: '',
        helperHint: '自建 MinIO 通常需要开启路径模式访问。',
      ),
      SyncEndpointTemplate(
        id: SyncTemplateId.aliyunOss,
        label: '阿里云 OSS',
        protocol: SyncProtocolDto.s3,
        endpoint: 'https://oss-cn-hangzhou.aliyuncs.com',
        rootPrefix: 'DuskTavern',
        pathStyle: false,
        authScheme: WebDavAuthSchemeDto.basic,
        region: 'oss-cn-hangzhou',
        bucket: '',
        helperHint: '请按存储桶所在地域修改服务端点与地域标识。',
      ),
      SyncEndpointTemplate(
        id: SyncTemplateId.awsS3,
        label: '通用 AWS S3',
        protocol: SyncProtocolDto.s3,
        endpoint: 'https://s3.us-east-1.amazonaws.com',
        rootPrefix: 'DuskTavern',
        pathStyle: false,
        authScheme: WebDavAuthSchemeDto.basic,
        region: 'us-east-1',
        bucket: '',
        helperHint: '适用于 AWS S3 及兼容接口的对象存储服务。',
      ),
    ];

/// Returns the default human-readable name for the current device platform.
String defaultLocalDeviceName() {
  if (kIsWeb) {
    return '网页端设备';
  }
  if (Platform.isAndroid) {
    return 'Android 设备';
  }
  if (Platform.isIOS) {
    return 'iOS 设备';
  }
  if (Platform.isWindows) {
    return 'Windows 设备';
  }
  if (Platform.isLinux) {
    return 'Linux 设备';
  }
  if (Platform.isMacOS) {
    return 'macOS 设备';
  }
  return '本机设备';
}

/// Non-sensitive persisted configuration for multi-device sync.
///
/// Passwords and S3 SecretAccessKey are NEVER represented on this class.
@immutable
class SyncSettingsConfig {
  const SyncSettingsConfig({
    this.profileId = kDefaultSyncProfileId,
    this.templateId,
    this.protocol = SyncProtocolDto.webDav,
    this.endpoint = '',
    this.rootPrefix = 'DuskTavern',
    this.usernameOrAccessKeyId = '',
    this.authScheme = WebDavAuthSchemeDto.basic,
    this.region,
    this.bucket,
    this.pathStyle = false,
    this.deviceName = '',
    this.autoSyncOnStartup = false,
    this.autoSyncAfterReply = false,
    this.lastCapabilityMode,
    this.lastSyncedAt,
  });

  final String profileId;
  final SyncTemplateId? templateId;
  final SyncProtocolDto protocol;
  final String endpoint;
  final String rootPrefix;
  final String usernameOrAccessKeyId;
  final WebDavAuthSchemeDto authScheme;
  final String? region;
  final String? bucket;
  final bool pathStyle;
  final String deviceName;
  final bool autoSyncOnStartup;
  final bool autoSyncAfterReply;
  final SyncConcurrencyModeDto? lastCapabilityMode;
  final String? lastSyncedAt;

  static const Object _unset = Object();

  String get effectiveDeviceName {
    final trimmed = deviceName.trim();
    return trimmed.isEmpty ? defaultLocalDeviceName() : trimmed;
  }

  String get endpointFingerprint {
    final r = (region ?? '').trim();
    final b = (bucket ?? '').trim();
    return [
      profileId.trim(),
      protocol.name,
      endpoint.trim(),
      rootPrefix.trim(),
      usernameOrAccessKeyId.trim(),
      authScheme.name,
      r,
      b,
      pathStyle.toString(),
    ].join('\x00');
  }

  /// True when both configs point to the exact same remote endpoint identity.
  bool sameEndpointAs(SyncSettingsConfig other) =>
      endpointFingerprint == other.endpointFingerprint;

  /// True when enough non-secret endpoint fields are filled to attempt a probe or sync.
  bool get isConfigured {
    if (endpoint.trim().isEmpty) {
      return false;
    }
    if (protocol == SyncProtocolDto.s3 &&
        (bucket == null || bucket!.trim().isEmpty)) {
      return false;
    }
    return true;
  }

  SyncSettingsConfig applyTemplate(SyncEndpointTemplate template) {
    return copyWith(
      templateId: template.id,
      protocol: template.protocol,
      endpoint: template.endpoint,
      rootPrefix: template.rootPrefix,
      pathStyle: template.pathStyle,
      authScheme: template.authScheme,
      region: template.region,
      bucket: template.bucket,
      lastCapabilityMode: null,
    );
  }

  SyncEndpointDto toEndpointDto() {
    final trimmedBucket = bucket?.trim();
    final trimmedRegion = region?.trim();
    final trimmedPrefix = rootPrefix.trim();
    return SyncEndpointDto(
      protocol: protocol,
      endpoint: endpoint.trim(),
      rootPrefix: trimmedPrefix.isEmpty ? 'DuskTavern' : trimmedPrefix,
      usernameOrAccessKeyId: usernameOrAccessKeyId.trim(),
      authScheme: authScheme,
      region:
          (trimmedRegion == null || trimmedRegion.isEmpty)
              ? null
              : trimmedRegion,
      bucket:
          (trimmedBucket == null || trimmedBucket.isEmpty)
              ? null
              : trimmedBucket,
      pathStyle: pathStyle,
    );
  }

  SyncSettingsConfig copyWith({
    String? profileId,
    Object? templateId = _unset,
    SyncProtocolDto? protocol,
    String? endpoint,
    String? rootPrefix,
    String? usernameOrAccessKeyId,
    WebDavAuthSchemeDto? authScheme,
    Object? region = _unset,
    Object? bucket = _unset,
    bool? pathStyle,
    String? deviceName,
    bool? autoSyncOnStartup,
    bool? autoSyncAfterReply,
    Object? lastCapabilityMode = _unset,
    Object? lastSyncedAt = _unset,
  }) {
    return SyncSettingsConfig(
      profileId: profileId ?? this.profileId,
      templateId:
          identical(templateId, _unset)
              ? this.templateId
              : templateId as SyncTemplateId?,
      protocol: protocol ?? this.protocol,
      endpoint: endpoint ?? this.endpoint,
      rootPrefix: rootPrefix ?? this.rootPrefix,
      usernameOrAccessKeyId:
          usernameOrAccessKeyId ?? this.usernameOrAccessKeyId,
      authScheme: authScheme ?? this.authScheme,
      region: identical(region, _unset) ? this.region : region as String?,
      bucket: identical(bucket, _unset) ? this.bucket : bucket as String?,
      pathStyle: pathStyle ?? this.pathStyle,
      deviceName: deviceName ?? this.deviceName,
      autoSyncOnStartup: autoSyncOnStartup ?? this.autoSyncOnStartup,
      autoSyncAfterReply: autoSyncAfterReply ?? this.autoSyncAfterReply,
      lastCapabilityMode:
          identical(lastCapabilityMode, _unset)
              ? this.lastCapabilityMode
              : lastCapabilityMode as SyncConcurrencyModeDto?,
      lastSyncedAt:
          identical(lastSyncedAt, _unset)
              ? this.lastSyncedAt
              : lastSyncedAt as String?,
    );
  }

  /// Serializes strictly non-sensitive sync settings to JSON.
  Map<String, Object?> toJson() {
    return <String, Object?>{
      'profile_id': profileId,
      'template_id': templateId?.name,
      'protocol': protocol.name,
      'endpoint': endpoint.trim(),
      'root_prefix': rootPrefix.trim(),
      'username_or_access_key_id': usernameOrAccessKeyId.trim(),
      'auth_scheme': authScheme.name,
      'region': region?.trim(),
      'bucket': bucket?.trim(),
      'path_style': pathStyle,
      'device_name': deviceName.trim(),
      'auto_sync_on_startup': autoSyncOnStartup,
      'auto_sync_after_reply': autoSyncAfterReply,
      'last_capability_mode': lastCapabilityMode?.name,
      'last_synced_at': lastSyncedAt,
    };
  }

  static SyncSettingsConfig fromJson(Map<String, dynamic> map) {
    final protocolName = map['protocol'];
    final authName = map['auth_scheme'];
    final templateName = map['template_id'];
    final modeName = map['last_capability_mode'];

    SyncProtocolDto protocol = SyncProtocolDto.webDav;
    for (final value in SyncProtocolDto.values) {
      if (value.name == protocolName) {
        protocol = value;
        break;
      }
    }

    WebDavAuthSchemeDto authScheme = WebDavAuthSchemeDto.basic;
    for (final value in WebDavAuthSchemeDto.values) {
      if (value.name == authName) {
        authScheme = value;
        break;
      }
    }

    SyncTemplateId? templateId;
    for (final value in SyncTemplateId.values) {
      if (value.name == templateName) {
        templateId = value;
        break;
      }
    }

    SyncConcurrencyModeDto? mode;
    for (final value in SyncConcurrencyModeDto.values) {
      if (value.name == modeName) {
        mode = value;
        break;
      }
    }

    return SyncSettingsConfig(
      profileId:
          (map['profile_id'] is String &&
                  (map['profile_id'] as String).trim().isNotEmpty)
              ? (map['profile_id'] as String).trim()
              : kDefaultSyncProfileId,
      templateId: templateId,
      protocol: protocol,
      endpoint: map['endpoint'] is String ? map['endpoint'] as String : '',
      rootPrefix:
          (map['root_prefix'] is String &&
                  (map['root_prefix'] as String).trim().isNotEmpty)
              ? map['root_prefix'] as String
              : 'DuskTavern',
      usernameOrAccessKeyId:
          map['username_or_access_key_id'] is String
              ? map['username_or_access_key_id'] as String
              : '',
      authScheme: authScheme,
      region: map['region'] is String ? map['region'] as String : null,
      bucket: map['bucket'] is String ? map['bucket'] as String : null,
      pathStyle: map['path_style'] is bool ? map['path_style'] as bool : false,
      deviceName:
          map['device_name'] is String ? map['device_name'] as String : '',
      autoSyncOnStartup:
          map['auto_sync_on_startup'] is bool
              ? map['auto_sync_on_startup'] as bool
              : false,
      autoSyncAfterReply:
          map['auto_sync_after_reply'] is bool
              ? map['auto_sync_after_reply'] as bool
              : false,
      lastCapabilityMode: mode,
      lastSyncedAt:
          map['last_synced_at'] is String
              ? map['last_synced_at'] as String
              : null,
    );
  }
}

/// High-level phase displayed by the sync progress card.
enum SyncRunPhase {
  idle,
  scanning,
  pulling,
  pushing,
  reindexing,
  finished,
  cancelled,
  error,
}

/// Summary statistics retained after a sync pass completes.
@immutable
class SyncRunStats {
  const SyncRunStats({
    required this.pulledBlobs,
    required this.pushedBlobs,
    required this.skippedBlobs,
    required this.pulledEntities,
    required this.pushedEntities,
    required this.mergedChats,
    required this.conflictsCreated,
    required this.gcDeleted,
    required this.fullReconcileTriggered,
    required this.readOnlyMode,
    required this.durationMs,
  });

  final int pulledBlobs;
  final int pushedBlobs;
  final int skippedBlobs;
  final int pulledEntities;
  final int pushedEntities;
  final int mergedChats;
  final int conflictsCreated;
  final int gcDeleted;
  final bool fullReconcileTriggered;
  final bool readOnlyMode;
  final int durationMs;

  factory SyncRunStats.fromSummary(SyncRunSummaryDto summary, int durationMs) {
    return SyncRunStats(
      pulledBlobs: summary.pulledBlobs,
      pushedBlobs: summary.pushedBlobs,
      skippedBlobs: summary.skippedBlobs,
      pulledEntities: summary.pulledEntities,
      pushedEntities: summary.pushedEntities,
      mergedChats: summary.mergedChats,
      conflictsCreated: summary.conflictsCreated,
      gcDeleted: summary.gcDeleted,
      fullReconcileTriggered: summary.fullReconcileTriggered,
      readOnlyMode: summary.readOnlyMode,
      durationMs: durationMs,
    );
  }
}

/// Immutable state for the sync controller and settings screen.
@immutable
class SyncControllerState {
  const SyncControllerState({
    this.config = const SyncSettingsConfig(),
    this.hasSecret = false,
    this.isProbing = false,
    this.probeCapability,
    this.probeErrorMessage,
    this.phase = SyncRunPhase.idle,
    this.activeJobId,
    this.done = 0,
    this.total = 0,
    this.currentPath,
    this.detectedConflicts = 0,
    this.lastStats,
    this.lastErrorMessage,
  });

  final SyncSettingsConfig config;
  final bool hasSecret;
  final bool isProbing;
  final BackendCapabilityDto? probeCapability;
  final String? probeErrorMessage;
  final SyncRunPhase phase;
  final String? activeJobId;
  final int done;
  final int total;
  final String? currentPath;
  final int detectedConflicts;
  final SyncRunStats? lastStats;
  final String? lastErrorMessage;

  static const Object _unset = Object();

  bool get isRunning =>
      phase == SyncRunPhase.scanning ||
      phase == SyncRunPhase.pulling ||
      phase == SyncRunPhase.pushing ||
      phase == SyncRunPhase.reindexing;

  double? get progressRatio =>
      total > 0 ? (done / total).clamp(0.0, 1.0) : null;

  SyncControllerState copyWith({
    SyncSettingsConfig? config,
    bool? hasSecret,
    bool? isProbing,
    Object? probeCapability = _unset,
    Object? probeErrorMessage = _unset,
    SyncRunPhase? phase,
    Object? activeJobId = _unset,
    int? done,
    int? total,
    Object? currentPath = _unset,
    int? detectedConflicts,
    Object? lastStats = _unset,
    Object? lastErrorMessage = _unset,
  }) {
    return SyncControllerState(
      config: config ?? this.config,
      hasSecret: hasSecret ?? this.hasSecret,
      isProbing: isProbing ?? this.isProbing,
      probeCapability:
          identical(probeCapability, _unset)
              ? this.probeCapability
              : probeCapability as BackendCapabilityDto?,
      probeErrorMessage:
          identical(probeErrorMessage, _unset)
              ? this.probeErrorMessage
              : probeErrorMessage as String?,
      phase: phase ?? this.phase,
      activeJobId:
          identical(activeJobId, _unset)
              ? this.activeJobId
              : activeJobId as String?,
      done: done ?? this.done,
      total: total ?? this.total,
      currentPath:
          identical(currentPath, _unset)
              ? this.currentPath
              : currentPath as String?,
      detectedConflicts: detectedConflicts ?? this.detectedConflicts,
      lastStats:
          identical(lastStats, _unset)
              ? this.lastStats
              : lastStats as SyncRunStats?,
      lastErrorMessage:
          identical(lastErrorMessage, _unset)
              ? this.lastErrorMessage
              : lastErrorMessage as String?,
    );
  }
}

/// Formats a probed backend capability mode into plain user-facing copy.
(String label, bool isStandardMode) formatCapabilityBadge(
  SyncConcurrencyModeDto mode,
) {
  return switch (mode) {
    SyncConcurrencyModeDto.nativeCas => ('已就绪 · 标准模式', true),
    SyncConcurrencyModeDto.immutableManifestLog => ('已就绪 · 兼容安全模式', false),
    SyncConcurrencyModeDto.singleWriterReadOnly => ('已连接 · 只读保护模式', false),
  };
}

/// Human-readable phase label shown in the sync progress card.
String formatSyncPhaseLabel(SyncRunPhase phase) {
  return switch (phase) {
    SyncRunPhase.idle => '待同步',
    SyncRunPhase.scanning => '正在检查数据变化…',
    SyncRunPhase.pulling => '正在接收远端更新…',
    SyncRunPhase.pushing => '正在上传本地更新…',
    SyncRunPhase.reindexing => '正在整理本地目录…',
    SyncRunPhase.finished => '同步已完成',
    SyncRunPhase.cancelled => '已取消同步',
    SyncRunPhase.error => '同步未能完成',
  };
}

/// Formats elapsed sync duration using plain seconds without engineering units.
String formatSyncDuration(int durationMs) {
  if (durationMs < 1000) {
    return '不到 1 秒';
  }
  return '${(durationMs / 1000).toStringAsFixed(1)} 秒';
}

/// Formats an ISO/RFC 3339 timestamp string into local `YYYY-MM-DD HH:mm`.
String formatSyncTimestampLabel(String iso) {
  final parsed = DateTime.tryParse(iso)?.toLocal();
  if (parsed == null) {
    return iso;
  }
  String two(int n) => n.toString().padLeft(2, '0');
  return '${parsed.year}-${two(parsed.month)}-${two(parsed.day)} '
      '${two(parsed.hour)}:${two(parsed.minute)}';
}

/// Overridable Rust FFI gateway for sync operations (mockable in tests).
abstract class SyncRepository {
  Future<BackendCapabilityDto> probeSyncBackend({
    required SyncEndpointDto config,
    required String secret,
  });

  Stream<SyncProgressEventDto> startSync(SyncRunRequestDto req);

  Future<bool> cancelJob(String jobId);

  Future<List<SyncDeviceDto>> listSyncDevices({
    SyncEndpointDto? config,
    String? secret,
  });

  Future<BigInt> revokeSyncDevice({
    required SyncEndpointDto config,
    required String secret,
    required String deviceId,
  });
}

/// Production [SyncRepository] delegating all network and sync work to Rust.
class RustSyncRepository implements SyncRepository {
  const RustSyncRepository();

  @override
  Future<BackendCapabilityDto> probeSyncBackend({
    required SyncEndpointDto config,
    required String secret,
  }) => rust_sync.probeSyncBackend(config: config, secret: secret);

  @override
  Stream<SyncProgressEventDto> startSync(SyncRunRequestDto req) =>
      rust_sync.startSync(req: req);

  @override
  Future<bool> cancelJob(String jobId) =>
      rust_lifecycle.cancelJob(jobId: jobId);

  @override
  Future<List<SyncDeviceDto>> listSyncDevices({
    SyncEndpointDto? config,
    String? secret,
  }) => rust_sync.listSyncDevices(config: config, secret: secret);

  @override
  Future<BigInt> revokeSyncDevice({
    required SyncEndpointDto config,
    required String secret,
    required String deviceId,
  }) => rust_sync.revokeSyncDevice(
    config: config,
    secret: secret,
    deviceId: deviceId,
  );
}

/// Overridable repository provider for sync operations.
final syncRepositoryProvider = Provider<SyncRepository>((ref) {
  return const RustSyncRepository();
});

/// Debounce window before triggering background auto-sync after a reply completes.
final syncPostReplyDebounceDurationProvider = Provider<Duration>((ref) {
  return const Duration(seconds: 15);
});

/// Hand-written Riverpod 3.x notifier managing sync settings, credential slot
/// hydration, capability probing, live progress streaming, and auto-sync hooks.
class SyncControllerNotifier extends Notifier<SyncControllerState> {
  StreamSubscription<SyncProgressEventDto>? _streamSub;
  Completer<void>? _activeCompleter;
  Timer? _postReplyDebounceTimer;
  SyncRepository? _activeRepoForDispose;
  String? _activeJobIdForDispose;
  bool _isStartingSync = false;
  bool _isStartingProbe = false;
  bool _cancelRequestedBeforeJobId = false;
  bool _startupSyncTriggered = false;
  int _secretMutationVersion = 0;
  String? _lastProbedFingerprint;
  SyncConcurrencyModeDto? _lastProbedMode;

  @override
  SyncControllerState build() {
    ref.onDispose(_disposeResources);
    final config = _loadConfigFromPrefs();
    // Always hydrate: a stored secret can outlive an incomplete endpoint configuration, and
    // hiding it would strand the "clear stored secret" entry.
    unawaited(_hydrateHasSecret(config.profileId));
    return SyncControllerState(config: config);
  }

  void _disposeResources() {
    _postReplyDebounceTimer?.cancel();
    _postReplyDebounceTimer = null;
    final sub = _streamSub;
    _streamSub = null;
    if (sub != null) {
      unawaited(sub.cancel());
    }
    final repo = _activeRepoForDispose;
    final jobId = _activeJobIdForDispose;
    _activeRepoForDispose = null;
    _activeJobIdForDispose = null;
    if (repo != null && jobId != null && jobId.isNotEmpty) {
      unawaited(repo.cancelJob(jobId).catchError((_) => false));
    }
    final pendingCompleter = _activeCompleter;
    _activeCompleter = null;
    if (pendingCompleter != null && !pendingCompleter.isCompleted) {
      pendingCompleter.complete();
    }
    _isStartingSync = false;
    _isStartingProbe = false;
    _cancelRequestedBeforeJobId = false;
  }

  SyncSettingsConfig _loadConfigFromPrefs() {
    final prefs = ref.read(sharedPreferencesProvider);
    if (prefs == null) {
      return const SyncSettingsConfig();
    }
    final raw = prefs.getString(kSyncConfigPrefsKey);
    if (raw == null || raw.trim().isEmpty) {
      return const SyncSettingsConfig();
    }
    try {
      final decoded = jsonDecode(raw);
      if (decoded is Map<String, dynamic>) {
        return SyncSettingsConfig.fromJson(decoded);
      }
      if (decoded is Map) {
        final mapped = <String, dynamic>{};
        for (final entry in decoded.entries) {
          if (entry.key is String) {
            mapped[entry.key as String] = entry.value;
          }
        }
        return SyncSettingsConfig.fromJson(mapped);
      }
    } catch (_) {
      // Ignore malformed stored configuration and fall back to defaults.
    }
    return const SyncSettingsConfig();
  }

  Future<void> _persistConfig(SyncSettingsConfig config) async {
    final prefs = ref.read(sharedPreferencesProvider);
    if (prefs == null) {
      return;
    }
    await prefs.setString(kSyncConfigPrefsKey, jsonEncode(config.toJson()));
  }

  Future<void> _hydrateHasSecret(String profileId) async {
    final versionAtStart = _secretMutationVersion;
    try {
      final store = ref.read(credentialStoreProvider);
      final hasSecret = await store.hasSyncSecret(profileId);
      if (ref.mounted && versionAtStart == _secretMutationVersion) {
        state = state.copyWith(hasSecret: hasSecret);
      }
    } catch (err) {
      if (!ref.mounted) {
        return;
      }
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'hydrate_secret_flag',
        detail: '无法读取同步密钥状态：${err.runtimeType}',
        outcome: 'fallback',
      );
    }
  }

  /// Refreshes the secret presence indicator from platform secure storage.
  Future<void> refreshSecretStatus() =>
      _hydrateHasSecret(state.config.profileId);

  /// Clears transient probe badge/error state when the user switches templates.
  void clearProbeFeedback() {
    _lastProbedFingerprint = null;
    _lastProbedMode = null;
    state = state.copyWith(probeCapability: null, probeErrorMessage: null);
  }

  /// Deletes the stored sync secret without modifying or validating draft fields.
  Future<void> clearSecret() async {
    final profileId = state.config.profileId;
    final store = ref.read(credentialStoreProvider);
    _secretMutationVersion++;
    await store.deleteSyncSecret(profileId);
    if (!ref.mounted) {
      return;
    }
    state = state.copyWith(hasSecret: false, probeErrorMessage: null);
  }

  /// Persists non-secret endpoint settings to `SharedPreferences` and stores or
  /// clears the sync secret exclusively inside [SecretStorageBackend].
  Future<void> saveConfig(
    SyncSettingsConfig next, {
    String? secret,
    bool clearSecret = false,
  }) async {
    final normalizedEndpoint =
        next.endpoint.trim().isEmpty
            ? ''
            : CredentialStore.validateSyncEndpointUrl(next.endpoint);
    if (next.protocol == SyncProtocolDto.s3 &&
        normalizedEndpoint.isNotEmpty &&
        (next.bucket == null || next.bucket!.trim().isEmpty)) {
      throw ArgumentError('请填写存储桶名称');
    }

    final previous = state.config;
    var cleanConfig = next.copyWith(
      endpoint: normalizedEndpoint,
      rootPrefix:
          next.rootPrefix.trim().isEmpty
              ? 'DuskTavern'
              : next.rootPrefix.trim(),
      usernameOrAccessKeyId: next.usernameOrAccessKeyId.trim(),
      region:
          (next.region == null || next.region!.trim().isEmpty)
              ? null
              : next.region!.trim(),
      bucket:
          (next.bucket == null || next.bucket!.trim().isEmpty)
              ? null
              : next.bucket!.trim(),
      deviceName: next.deviceName.trim(),
    );

    final sameAsSaved = cleanConfig.sameEndpointAs(previous);
    final matchesLastProbe =
        _lastProbedFingerprint == cleanConfig.endpointFingerprint;
    if (!sameAsSaved) {
      // The endpoint changed, so the previous "last synced" timestamp belongs to
      // another service and must never be shown next to the newly selected one,
      // even when a probe for the new endpoint has just succeeded.
      cleanConfig = cleanConfig.copyWith(lastSyncedAt: null);
    }

    BackendCapabilityDto? nextProbeCapability;
    if (sameAsSaved) {
      nextProbeCapability = state.probeCapability;
    } else if (matchesLastProbe && _lastProbedMode != null) {
      cleanConfig = cleanConfig.copyWith(lastCapabilityMode: _lastProbedMode);
      nextProbeCapability = state.probeCapability;
    } else {
      // Neither the persisted badge nor a pending probe describes the newly
      // selected endpoint any more.
      cleanConfig = cleanConfig.copyWith(lastCapabilityMode: null);
      nextProbeCapability = null;
      _lastProbedFingerprint = null;
      _lastProbedMode = null;
    }

    final store = ref.read(credentialStoreProvider);
    final prefs = ref.read(sharedPreferencesProvider);
    if (clearSecret) {
      _secretMutationVersion++;
      await store.deleteSyncSecret(cleanConfig.profileId);
    } else if (secret != null && secret.trim().isNotEmpty) {
      _secretMutationVersion++;
      await store.writeSyncSecret(cleanConfig.profileId, secret.trim());
    }
    if (!ref.mounted) {
      return;
    }

    if (prefs != null) {
      await prefs.setString(
        kSyncConfigPrefsKey,
        jsonEncode(cleanConfig.toJson()),
      );
    }
    if (!ref.mounted) {
      return;
    }

    final hasSecret = await store.hasSyncSecret(cleanConfig.profileId);
    if (!ref.mounted) {
      return;
    }
    state = state.copyWith(
      config: cleanConfig,
      hasSecret: hasSecret,
      probeCapability: nextProbeCapability,
      probeErrorMessage: null,
    );
  }

  /// Updates automatic sync switches without touching stored credentials.
  Future<void> updateAutoSync({bool? onStartup, bool? afterReply}) async {
    final updated = state.config.copyWith(
      autoSyncOnStartup: onStartup ?? state.config.autoSyncOnStartup,
      autoSyncAfterReply: afterReply ?? state.config.autoSyncAfterReply,
    );
    await _persistConfig(updated);
    if (ref.mounted) {
      state = state.copyWith(config: updated);
    }
  }

  /// Probes remote endpoint concurrency capability and updates friendly status badge.
  ///
  /// Only persists `lastCapabilityMode` onto `state.config` when [draftConfig]
  /// matches the currently saved endpoint identity; draft probe results remain
  /// transient until that exact configuration is saved.
  Future<BackendCapabilityDto?> probeConnection({
    SyncSettingsConfig? draftConfig,
    String? draftSecret,
  }) async {
    if (state.isProbing || _isStartingProbe) {
      return null;
    }
    final targetConfig = draftConfig ?? state.config;
    if (targetConfig.endpoint.trim().isEmpty) {
      state = state.copyWith(probeErrorMessage: '请先填写同步服务地址。');
      return null;
    }
    try {
      CredentialStore.validateSyncEndpointUrl(targetConfig.endpoint);
    } catch (err) {
      state = state.copyWith(
        probeErrorMessage: formatUserFriendlyError(
          err,
          fallback: '同步服务地址格式不正确，请检查后重试。',
        ),
      );
      return null;
    }
    if (targetConfig.protocol == SyncProtocolDto.s3 &&
        (targetConfig.bucket == null || targetConfig.bucket!.trim().isEmpty)) {
      state = state.copyWith(probeErrorMessage: '请先填写存储桶名称。');
      return null;
    }

    _isStartingProbe = true;
    final store = ref.read(credentialStoreProvider);
    final repo = ref.read(syncRepositoryProvider);
    final prefs = ref.read(sharedPreferencesProvider);

    final trimmedDraftSecret = draftSecret?.trim() ?? '';
    String? resolvedSecret;
    try {
      if (trimmedDraftSecret.isNotEmpty) {
        resolvedSecret = trimmedDraftSecret;
      } else {
        resolvedSecret = await store.readSyncSecret(targetConfig.profileId);
      }
    } catch (err) {
      _isStartingProbe = false;
      if (!ref.mounted) {
        return null;
      }
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'probe_read_secret',
        detail: '探测时读取同步密钥失败：${err.runtimeType}',
        outcome: 'error',
      );
      state = state.copyWith(probeErrorMessage: '无法读取本机安全存储中的同步密钥，请重新填写后重试。');
      return null;
    }
    if (!ref.mounted) {
      _isStartingProbe = false;
      return null;
    }
    if (resolvedSecret == null || resolvedSecret.isEmpty) {
      _isStartingProbe = false;
      state = state.copyWith(probeErrorMessage: '请先填写访问密钥或应用密码。');
      return null;
    }

    state = state.copyWith(
      isProbing: true,
      probeCapability: null,
      probeErrorMessage: null,
    );

    try {
      final cap = await repo.probeSyncBackend(
        config: targetConfig.toEndpointDto(),
        secret: resolvedSecret,
      );
      if (!ref.mounted) {
        return cap;
      }
      final targetFingerprint = targetConfig.endpointFingerprint;
      _lastProbedFingerprint = targetFingerprint;
      _lastProbedMode = cap.recommendedMode;

      final matchesSaved = targetConfig.sameEndpointAs(state.config);
      if (matchesSaved) {
        final persisted = state.config.copyWith(
          lastCapabilityMode: cap.recommendedMode,
        );
        if (prefs != null) {
          await prefs.setString(
            kSyncConfigPrefsKey,
            jsonEncode(persisted.toJson()),
          );
        }
        if (!ref.mounted) {
          return cap;
        }
        state = state.copyWith(
          config: persisted,
          isProbing: false,
          probeCapability: cap,
          probeErrorMessage: null,
        );
      } else {
        state = state.copyWith(
          isProbing: false,
          probeCapability: cap,
          probeErrorMessage: null,
        );
      }
      return cap;
    } catch (err) {
      if (!ref.mounted) {
        return null;
      }
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'probe_connection',
        detail: '同步连接探测失败：${err.runtimeType}',
        outcome: 'error',
      );
      state = state.copyWith(
        isProbing: false,
        probeCapability: null,
        probeErrorMessage: formatUserFriendlyError(
          err,
          fallback: '连接同步服务失败，请检查地址、网络与密钥后重试。',
        ),
      );
      return null;
    } finally {
      _isStartingProbe = false;
    }
  }

  /// Starts an incremental sync pass and streams live progress events.
  Future<void> startManualSync({bool silent = false}) async {
    if (state.isRunning || _isStartingSync) {
      return;
    }
    final config = state.config;
    if (!config.isConfigured) {
      if (!silent) {
        state = state.copyWith(
          phase: SyncRunPhase.error,
          lastErrorMessage: '请先完成同步服务地址与配置后再开始同步。',
        );
      }
      return;
    }

    _isStartingSync = true;
    _cancelRequestedBeforeJobId = false;

    final store = ref.read(credentialStoreProvider);
    final repo = ref.read(syncRepositoryProvider);
    final prefs = ref.read(sharedPreferencesProvider);

    String? secret;
    try {
      secret = await store.readSyncSecret(config.profileId);
    } catch (err) {
      _isStartingSync = false;
      if (!ref.mounted) {
        return;
      }
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'read_secret',
        detail: '读取同步密钥失败：${err.runtimeType}',
        outcome: 'error',
      );
      if (!silent) {
        state = state.copyWith(
          phase: SyncRunPhase.error,
          lastErrorMessage: '无法读取本机安全存储中的同步密钥，请重新保存后再试。',
        );
      }
      return;
    }

    if (!ref.mounted) {
      _isStartingSync = false;
      return;
    }

    if (secret == null || secret.isEmpty) {
      _isStartingSync = false;
      if (!silent) {
        state = state.copyWith(
          phase: SyncRunPhase.error,
          lastErrorMessage: '尚未保存同步密钥，请先填写并保存。',
        );
      }
      return;
    }

    final previousSub = _streamSub;
    _streamSub = null;
    await previousSub?.cancel();
    if (!ref.mounted) {
      _isStartingSync = false;
      return;
    }

    _activeRepoForDispose = repo;
    _activeJobIdForDispose = null;
    final stopwatch = Stopwatch()..start();
    final completer = Completer<void>();
    _activeCompleter = completer;

    state = state.copyWith(
      phase: SyncRunPhase.scanning,
      activeJobId: null,
      done: 0,
      total: 0,
      currentPath: null,
      detectedConflicts: 0,
      lastErrorMessage: null,
    );

    StreamSubscription<SyncProgressEventDto>? sub;
    var finished = false;

    void finish() {
      if (finished) {
        return;
      }
      finished = true;
      stopwatch.stop();
      final subToCancel = sub;
      sub = null;
      if (subToCancel != null) {
        unawaited(subToCancel.cancel());
      }
      if (subToCancel == null || identical(_streamSub, subToCancel)) {
        _streamSub = null;
        _activeRepoForDispose = null;
        _activeJobIdForDispose = null;
        _isStartingSync = false;
        _cancelRequestedBeforeJobId = false;
      }
      if (identical(_activeCompleter, completer)) {
        _activeCompleter = null;
      }
      if (!completer.isCompleted) {
        completer.complete();
      }
    }

    try {
      final req = SyncRunRequestDto(
        endpoint: config.toEndpointDto(),
        secret: secret,
        deviceName: config.effectiveDeviceName,
        // Never use a transient draft probe capability for the saved endpoint.
        concurrencyMode: config.lastCapabilityMode,
      );
      sub = repo
          .startSync(req)
          .listen(
            (event) {
              if (finished || !ref.mounted) {
                return;
              }
              final isTerminal =
                  event.kind == SyncProgressKindDto.finished ||
                  event.kind == SyncProgressKindDto.cancelled ||
                  event.kind == SyncProgressKindDto.error;
              if (event.jobId.isNotEmpty) {
                _activeJobIdForDispose = event.jobId;
                if (_cancelRequestedBeforeJobId) {
                  _cancelRequestedBeforeJobId = false;
                  if (!isTerminal) {
                    unawaited(
                      repo.cancelJob(event.jobId).catchError((_) => false),
                    );
                  }
                }
              }
              switch (event.kind) {
                case SyncProgressKindDto.scanning:
                  state = state.copyWith(
                    phase: SyncRunPhase.scanning,
                    activeJobId: event.jobId.isEmpty ? null : event.jobId,
                    done: event.done,
                    total: event.total,
                    currentPath: event.path,
                  );
                case SyncProgressKindDto.pulling:
                  state = state.copyWith(
                    phase: SyncRunPhase.pulling,
                    activeJobId: event.jobId.isEmpty ? null : event.jobId,
                    done: event.done,
                    total: event.total,
                    currentPath: event.path,
                  );
                case SyncProgressKindDto.pushing:
                  state = state.copyWith(
                    phase: SyncRunPhase.pushing,
                    activeJobId: event.jobId.isEmpty ? null : event.jobId,
                    done: event.done,
                    total: event.total,
                    currentPath: event.path,
                  );
                case SyncProgressKindDto.conflictDetected:
                  state = state.copyWith(
                    detectedConflicts: state.detectedConflicts + 1,
                    currentPath: event.conflictFile ?? event.path,
                  );
                case SyncProgressKindDto.reindexing:
                  state = state.copyWith(
                    phase: SyncRunPhase.reindexing,
                    activeJobId: event.jobId.isEmpty ? null : event.jobId,
                    done: event.done,
                    total: event.total,
                    currentPath: event.path,
                  );
                case SyncProgressKindDto.finished:
                  final summary = event.summary;
                  final stats =
                      summary == null
                          ? null
                          : SyncRunStats.fromSummary(
                            summary,
                            stopwatch.elapsedMilliseconds,
                          );
                  final finishedAt = DateTime.now().toUtc().toIso8601String();
                  final sameEndpoint = state.config.sameEndpointAs(config);
                  final nextConfig =
                      sameEndpoint
                          ? state.config.copyWith(lastSyncedAt: finishedAt)
                          : state.config;
                  if (sameEndpoint && prefs != null) {
                    unawaited(
                      prefs.setString(
                        kSyncConfigPrefsKey,
                        jsonEncode(nextConfig.toJson()),
                      ),
                    );
                  }
                  state = state.copyWith(
                    config: nextConfig,
                    phase: SyncRunPhase.finished,
                    activeJobId: null,
                    done: event.total > 0 ? event.total : event.done,
                    total: event.total,
                    currentPath: null,
                    detectedConflicts:
                        summary?.conflictsCreated ?? state.detectedConflicts,
                    lastStats: stats,
                    lastErrorMessage: null,
                  );
                  ref.invalidate(syncDevicesProvider);
                  ref.invalidate(conflictListProvider);
                  ref.invalidate(conflictOriginChatsProvider);
                  ref.invalidate(galleryProvider);
                  ref.invalidate(worldInfoListProvider);
                  ref.invalidate(presetListProvider);
                  ref.invalidate(personaListProvider);
                  ref.invalidate(chatListProvider);
                  ref.invalidate(groupChatListProvider);
                  finish();
                case SyncProgressKindDto.cancelled:
                  state = state.copyWith(
                    phase: SyncRunPhase.cancelled,
                    activeJobId: null,
                    currentPath: null,
                    lastErrorMessage: null,
                  );
                  finish();
                case SyncProgressKindDto.error:
                  final rawErr = event.error;
                  logSilentDiagnostic(
                    ref,
                    category: 'sync',
                    action: 'run_sync',
                    detail:
                        rawErr != null
                            ? '${rawErr.code.name}: ${rawErr.detail}'
                            : '同步任务返回未知错误',
                    outcome: 'error',
                    errorCode: rawErr?.code.name,
                  );
                  state = state.copyWith(
                    phase: SyncRunPhase.error,
                    activeJobId: null,
                    currentPath: null,
                    lastErrorMessage:
                        rawErr != null
                            ? formatUserFriendlyError(
                              rawErr,
                              fallback: '同步未能完成，请检查网络与服务配置后重试。',
                            )
                            : '同步未能完成，请稍后重试。',
                  );
                  finish();
              }
            },
            onError: (Object err, StackTrace _) {
              if (finished) {
                return;
              }
              if (ref.mounted) {
                logSilentDiagnostic(
                  ref,
                  category: 'sync',
                  action: 'run_sync_stream',
                  detail: '同步进度流中断：${err.runtimeType}',
                  outcome: 'error',
                );
                state = state.copyWith(
                  phase: SyncRunPhase.error,
                  activeJobId: null,
                  currentPath: null,
                  lastErrorMessage: formatUserFriendlyError(
                    err,
                    fallback: '同步进度连接中断，请稍后重试。',
                  ),
                );
              }
              finish();
            },
            onDone: () {
              if (!finished && ref.mounted && state.isRunning) {
                state = state.copyWith(
                  phase: SyncRunPhase.idle,
                  activeJobId: null,
                  currentPath: null,
                );
              }
              finish();
            },
            cancelOnError: true,
          );
      _streamSub = sub;
    } catch (err) {
      if (ref.mounted) {
        logSilentDiagnostic(
          ref,
          category: 'sync',
          action: 'open_sync_stream',
          detail: '无法启动同步任务：${err.runtimeType}',
          outcome: 'error',
        );
        state = state.copyWith(
          phase: SyncRunPhase.error,
          activeJobId: null,
          currentPath: null,
          lastErrorMessage: formatUserFriendlyError(
            err,
            fallback: '无法启动同步任务，请稍后重试。',
          ),
        );
      }
      finish();
    }

    await completer.future;
  }

  /// Cooperatively cancels the active sync job by `jobId`.
  Future<bool> cancelActiveSync() async {
    final jobId = state.activeJobId ?? _activeJobIdForDispose;
    if (jobId == null || jobId.isEmpty) {
      if (state.isRunning || _isStartingSync) {
        _cancelRequestedBeforeJobId = true;
        return true;
      }
      return false;
    }
    try {
      return await ref.read(syncRepositoryProvider).cancelJob(jobId);
    } catch (err) {
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'cancel_sync',
        detail: '取消同步任务失败：${err.runtimeType}',
        outcome: 'error',
      );
      return false;
    }
  }

  /// Schedules a debounced background incremental sync after a reply is saved.
  void schedulePostReplySync() {
    if (!state.config.autoSyncAfterReply || !state.config.isConfigured) {
      return;
    }
    _postReplyDebounceTimer?.cancel();
    final delay = ref.read(syncPostReplyDebounceDurationProvider);
    _postReplyDebounceTimer = Timer(delay, () {
      if (!ref.mounted) {
        return;
      }
      unawaited(startManualSync(silent: true));
    });
  }

  /// Triggers a one-time silent background sync during app startup when enabled.
  Future<void> triggerStartupSync() async {
    if (_startupSyncTriggered) {
      return;
    }
    _startupSyncTriggered = true;
    if (!state.config.autoSyncOnStartup || !state.config.isConfigured) {
      return;
    }
    await startManualSync(silent: true);
  }
}

/// Global provider managing sync endpoint configuration, capability probes,
/// live progress stream, and automatic sync scheduling.
final syncControllerProvider =
    NotifierProvider<SyncControllerNotifier, SyncControllerState>(
      SyncControllerNotifier.new,
    );

/// Hand-written Riverpod 3.x async notifier backing the synced device list.
class SyncDevicesNotifier extends AsyncNotifier<List<SyncDeviceDto>> {
  @override
  Future<List<SyncDeviceDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(syncRepositoryProvider);
    final store = ref.watch(credentialStoreProvider);
    final endpointKey = ref.watch(
      syncControllerProvider.select((s) => s.config.endpointFingerprint),
    );
    ref.watch(syncControllerProvider.select((s) => s.hasSecret));
    final config = ref.read(syncControllerProvider).config;
    // Keep dependency alive even when returning early.
    if (endpointKey.isEmpty || !config.isConfigured) {
      return repo.listSyncDevices();
    }
    String? secret;
    try {
      secret = await store.readSyncSecret(config.profileId);
    } catch (err) {
      if (ref.mounted) {
        logSilentDiagnostic(
          ref,
          category: 'sync',
          action: 'list_devices_read_secret',
          detail: '读取同步密钥失败，已回退本地设备记录：${err.runtimeType}',
          outcome: 'fallback',
        );
      }
      return repo.listSyncDevices();
    }
    if (!ref.mounted) {
      return const <SyncDeviceDto>[];
    }
    if (secret == null || secret.isEmpty) {
      return repo.listSyncDevices();
    }
    try {
      return await repo.listSyncDevices(
        config: config.toEndpointDto(),
        secret: secret,
      );
    } catch (err) {
      if (ref.mounted) {
        logSilentDiagnostic(
          ref,
          category: 'sync',
          action: 'list_remote_devices',
          detail: '获取远端设备列表失败，已回退本地记录：${err.runtimeType}',
          outcome: 'fallback',
        );
      }
      return repo.listSyncDevices();
    }
  }

  /// Reloads known synced devices (remote when configured, otherwise local).
  Future<void> refresh() async {
    ref.invalidateSelf();
    await future;
  }

  /// Revokes a lost/offline device remotely and locally, returning new epoch.
  Future<int> revokeDevice(String deviceId) async {
    final config = ref.read(syncControllerProvider).config;
    if (!config.isConfigured) {
      throw ArgumentError('请先配置同步服务后再移除设备。');
    }
    final store = ref.read(credentialStoreProvider);
    final repo = ref.read(syncRepositoryProvider);
    final secret = await store.readSyncSecret(config.profileId);
    if (!ref.mounted) {
      return 0;
    }
    if (secret == null || secret.isEmpty) {
      throw ArgumentError('尚未保存同步密钥，无法执行设备移除。');
    }
    final newEpoch = await repo.revokeSyncDevice(
      config: config.toEndpointDto(),
      secret: secret,
      deviceId: deviceId,
    );
    if (ref.mounted) {
      await refresh();
    }
    return newEpoch.toInt();
  }
}

/// Provider exposing active and revoked synced devices.
final syncDevicesProvider =
    AsyncNotifierProvider<SyncDevicesNotifier, List<SyncDeviceDto>>(
      SyncDevicesNotifier.new,
    );
