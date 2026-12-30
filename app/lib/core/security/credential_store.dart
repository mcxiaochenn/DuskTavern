import 'dart:convert';
import 'dart:math';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// SharedPreferences key storing ONLY non-sensitive LLM provider profile
/// metadata (`id`, `name`, `providerKind`, `baseUrl`, `defaultModelId`,
/// `isDefault`). API keys are NEVER written here or into `vault/`.
const String kProviderProfilesMetaKey = 'settings.provider_profiles.v1';

const String _kSecretKeyPrefix = 'dusk.provider.api_key.';
const String _kSyncSecretKeyPrefix = 'dusk.sync.secret.';

/// Non-sensitive metadata for a configured LLM provider endpoint.
///
/// The actual API key lives exclusively in platform secure storage
/// (Android Keystore / Windows DPAPI / Linux libsecret) keyed by [id].
@immutable
class ProviderProfile {
  const ProviderProfile({
    required this.id,
    required this.name,
    required this.providerKind,
    required this.baseUrl,
    required this.defaultModelId,
    this.isDefault = false,
    this.hasApiKey = false,
  });

  final String id;
  final String name;
  final LlmProviderKindDto providerKind;
  final String baseUrl;
  final String defaultModelId;
  final bool isDefault;

  /// Runtime indicator hydrated from [SecretStorageBackend]; never serialized
  /// with any secret material.
  final bool hasApiKey;

  ProviderProfile copyWith({
    String? id,
    String? name,
    LlmProviderKindDto? providerKind,
    String? baseUrl,
    String? defaultModelId,
    bool? isDefault,
    bool? hasApiKey,
  }) {
    return ProviderProfile(
      id: id ?? this.id,
      name: name ?? this.name,
      providerKind: providerKind ?? this.providerKind,
      baseUrl: baseUrl ?? this.baseUrl,
      defaultModelId: defaultModelId ?? this.defaultModelId,
      isDefault: isDefault ?? this.isDefault,
      hasApiKey: hasApiKey ?? this.hasApiKey,
    );
  }

  /// Serializes strictly non-sensitive fields for local preferences storage.
  Map<String, Object?> toMetadataJson() {
    return <String, Object?>{
      'id': id,
      'name': name,
      'provider_kind': providerKind.name,
      'base_url': baseUrl,
      'default_model_id': defaultModelId,
      'is_default': isDefault,
    };
  }

  static ProviderProfile? fromMetadataJson(Object? raw) {
    if (raw is! Map<String, Object?>) {
      if (raw is! Map) {
        return null;
      }
      final mapped = <String, Object?>{};
      for (final entry in raw.entries) {
        if (entry.key is String) {
          mapped[entry.key as String] = entry.value;
        }
      }
      return fromMetadataJson(mapped);
    }

    final id = raw['id'];
    final name = raw['name'];
    final kindRaw = raw['provider_kind'];
    final baseUrl = raw['base_url'];
    final defaultModelId = raw['default_model_id'];
    final isDefault = raw['is_default'];

    if (id is! String ||
        id.trim().isEmpty ||
        name is! String ||
        name.trim().isEmpty ||
        baseUrl is! String ||
        baseUrl.trim().isEmpty ||
        defaultModelId is! String ||
        defaultModelId.trim().isEmpty) {
      return null;
    }

    final kind = _parseProviderKind(kindRaw is String ? kindRaw : null);
    return ProviderProfile(
      id: id.trim(),
      name: name.trim(),
      providerKind: kind,
      baseUrl: baseUrl.trim(),
      defaultModelId: defaultModelId.trim(),
      isDefault: isDefault is bool ? isDefault : false,
    );
  }

  static LlmProviderKindDto _parseProviderKind(String? raw) {
    for (final kind in LlmProviderKindDto.values) {
      if (kind.name == raw) {
        return kind;
      }
    }
    return LlmProviderKindDto.openAiCompatible;
  }

  /// Recommended default endpoint URL for each provider protocol.
  static String defaultBaseUrlFor(LlmProviderKindDto kind) {
    return switch (kind) {
      LlmProviderKindDto.openAiCompatible => 'https://api.openai.com/v1',
      LlmProviderKindDto.gemini => 'https://generativelanguage.googleapis.com',
      LlmProviderKindDto.claude => 'https://api.anthropic.com',
    };
  }

  /// Recommended default model ID hint for each provider protocol.
  static String defaultModelHintFor(LlmProviderKindDto kind) {
    return switch (kind) {
      LlmProviderKindDto.openAiCompatible => 'gpt-4o-mini',
      LlmProviderKindDto.gemini => 'gemini-2.5-flash',
      LlmProviderKindDto.claude => 'claude-sonnet-4-20250514',
    };
  }

  /// Human-readable Chinese label for each provider protocol.
  static String protocolLabelFor(LlmProviderKindDto kind) {
    return switch (kind) {
      LlmProviderKindDto.openAiCompatible => 'OpenAI 兼容',
      LlmProviderKindDto.gemini => 'Google Gemini',
      LlmProviderKindDto.claude => 'Anthropic Claude',
    };
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is ProviderProfile &&
            runtimeType == other.runtimeType &&
            id == other.id &&
            name == other.name &&
            providerKind == other.providerKind &&
            baseUrl == other.baseUrl &&
            defaultModelId == other.defaultModelId &&
            isDefault == other.isDefault &&
            hasApiKey == other.hasApiKey;
  }

  @override
  int get hashCode => Object.hash(
    id,
    name,
    providerKind,
    baseUrl,
    defaultModelId,
    isDefault,
    hasApiKey,
  );

  @override
  String toString() {
    return 'ProviderProfile(id: $id, name: $name, kind: ${providerKind.name}, '
        'isDefault: $isDefault, hasApiKey: $hasApiKey)';
  }
}

/// Abstract platform secret storage backend so pure Dart VM tests never touch
/// OS keychains or platform channels.
abstract class SecretStorageBackend {
  Future<String?> read(String key);

  Future<void> write(String key, String value);

  Future<void> delete(String key);
}

/// Production [SecretStorageBackend] backed by `flutter_secure_storage`.
class FlutterSecureSecretBackend implements SecretStorageBackend {
  FlutterSecureSecretBackend({FlutterSecureStorage? storage})
    : _storage =
          storage ??
          const FlutterSecureStorage(
            aOptions: AndroidOptions(
              encryptedSharedPreferences: true,
              resetOnError: true,
            ),
          );

  final FlutterSecureStorage _storage;

  @override
  Future<String?> read(String key) => _storage.read(key: key);

  @override
  Future<void> write(String key, String value) =>
      _storage.write(key: key, value: value);

  @override
  Future<void> delete(String key) => _storage.delete(key: key);
}

/// In-memory [SecretStorageBackend] intended for isolated unit/widget tests.
class InMemorySecretBackend implements SecretStorageBackend {
  InMemorySecretBackend([Map<String, String>? initialValues])
    : _values = Map<String, String>.from(initialValues ?? const {});

  final Map<String, String> _values;

  Map<String, String> get debugSnapshot =>
      Map<String, String>.unmodifiable(_values);

  @override
  Future<String?> read(String key) async => _values[key];

  @override
  Future<void> write(String key, String value) async {
    _values[key] = value;
  }

  @override
  Future<void> delete(String key) async {
    _values.remove(key);
  }
}

/// Secure manager splitting non-sensitive [ProviderProfile] metadata
/// (`SharedPreferences`) from secret API keys (`SecretStorageBackend`).
///
/// Strictly enforces AGENTS.md §3.3: credentials are NEVER written to `vault/`
/// or serialized into syncable files or logs.
class CredentialStore {
  CredentialStore({
    required SecretStorageBackend secretBackend,
    SharedPreferences? preferences,
  }) : _secretBackend = secretBackend,
       _preferences = preferences;

  final SecretStorageBackend _secretBackend;
  final SharedPreferences? _preferences;

  /// Fallback metadata list used only when [SharedPreferences] is omitted in
  /// isolated tests.
  List<ProviderProfile> _memoryProfiles = const <ProviderProfile>[];

  static String secretKeyFor(String profileId) =>
      '$_kSecretKeyPrefix${profileId.trim()}';

  /// Secure storage key for a sync endpoint credential.
  ///
  /// Uses the `dusk.sync.secret.` prefix and `sync_secret_<profile_id>` slot.
  static String syncSecretKeyFor(String profileId) {
    final trimmed = profileId.trim();
    final slot =
        trimmed.startsWith('sync_secret_') ? trimmed : 'sync_secret_$trimmed';
    return '$_kSyncSecretKeyPrefix$slot';
  }

  /// Validates a sync server endpoint URL so credentials are never embedded in
  /// userinfo, query strings, or URL fragments.
  static String validateSyncEndpointUrl(String rawUrl) {
    final trimmed = rawUrl.trim();
    if (trimmed.isEmpty) {
      throw ArgumentError.value(rawUrl, 'endpoint', '同步服务地址不能为空');
    }
    final uri = Uri.tryParse(trimmed);
    if (uri == null ||
        (uri.scheme != 'http' && uri.scheme != 'https') ||
        uri.host.isEmpty) {
      throw ArgumentError.value(
        rawUrl,
        'endpoint',
        '请输入合法的 http:// 或 https:// 同步服务地址',
      );
    }
    if (uri.userInfo.isNotEmpty) {
      throw ArgumentError.value(rawUrl, 'endpoint', '同步地址中禁止包含账号或密码');
    }
    if (uri.hasQuery || uri.query.isNotEmpty) {
      throw ArgumentError.value(
        rawUrl,
        'endpoint',
        '同步地址禁止携带查询参数，请将密钥填写在专用密钥框中',
      );
    }
    if (uri.hasFragment || uri.fragment.isNotEmpty) {
      throw ArgumentError.value(rawUrl, 'endpoint', '同步地址禁止包含 URL 片段');
    }
    return trimmed;
  }

  /// Reads a sync secret (WebDAV password or S3 SecretAccessKey) from platform
  /// secure storage. Never touches `SharedPreferences` or `vault/`.
  Future<String?> readSyncSecret(String profileId) async {
    final trimmed = profileId.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final secret = await _secretBackend.read(syncSecretKeyFor(trimmed));
    if (secret == null || secret.trim().isEmpty) {
      return null;
    }
    return secret.trim();
  }

  /// Writes or clears a sync secret exclusively in platform secure storage.
  Future<void> writeSyncSecret(String profileId, String secret) async {
    final trimmedId = profileId.trim();
    if (trimmedId.isEmpty) {
      throw ArgumentError.value(profileId, 'profileId', '同步配置标识不能为空');
    }
    final trimmedSecret = secret.trim();
    final key = syncSecretKeyFor(trimmedId);
    if (trimmedSecret.isEmpty) {
      await _secretBackend.delete(key);
      return;
    }
    await _secretBackend.write(key, trimmedSecret);
  }

  /// Deletes the stored sync secret for [profileId].
  Future<void> deleteSyncSecret(String profileId) async {
    final trimmed = profileId.trim();
    if (trimmed.isEmpty) {
      return;
    }
    await _secretBackend.delete(syncSecretKeyFor(trimmed));
  }

  /// Returns `true` when a non-empty sync secret exists in secure storage.
  Future<bool> hasSyncSecret(String profileId) async {
    final secret = await readSyncSecret(profileId);
    return secret != null;
  }

  /// Validates and normalizes an HTTP/HTTPS base URL without embedded userinfo,
  /// query string parameters, or URL fragments.
  static String validateBaseUrl(String rawUrl) {
    final trimmed = rawUrl.trim();
    if (trimmed.isEmpty) {
      throw ArgumentError.value(rawUrl, 'baseUrl', 'API 地址不能为空');
    }
    final uri = Uri.tryParse(trimmed);
    if (uri == null ||
        (uri.scheme != 'http' && uri.scheme != 'https') ||
        uri.host.isEmpty) {
      throw ArgumentError.value(
        rawUrl,
        'baseUrl',
        '请输入合法的 http:// 或 https:// API 地址',
      );
    }
    if (uri.userInfo.isNotEmpty) {
      throw ArgumentError.value(rawUrl, 'baseUrl', 'API 地址中禁止包含明文凭据（userinfo）');
    }
    if (uri.hasQuery || uri.query.isNotEmpty) {
      throw ArgumentError.value(
        rawUrl,
        'baseUrl',
        'Base URL 禁止携带查询参数（请将 API Key 填写在专用密钥框中）',
      );
    }
    if (uri.hasFragment || uri.fragment.isNotEmpty) {
      throw ArgumentError.value(rawUrl, 'baseUrl', 'Base URL 禁止包含 URL 片段（#）');
    }
    return trimmed;
  }

  /// Generates a unique local profile identifier without external dependencies.
  static String generateProfileId() {
    final nowMicros = DateTime.now()
        .toUtc()
        .microsecondsSinceEpoch
        .toRadixString(16);
    final rng = Random.secure();
    final suffix =
        List<String>.generate(
          4,
          (_) => rng.nextInt(0x10000).toRadixString(16).padLeft(4, '0'),
        ).join();
    return 'prof_$nowMicros$suffix';
  }

  /// Lists all configured provider profiles with runtime [ProviderProfile.hasApiKey]
  /// flags hydrated from secure storage.
  Future<List<ProviderProfile>> listProfiles() async {
    final rawProfiles = _loadMetadata();
    final hydrated = <ProviderProfile>[];
    for (final profile in rawProfiles) {
      final secret = await _secretBackend.read(secretKeyFor(profile.id));
      final hasKey = secret != null && secret.trim().isNotEmpty;
      hydrated.add(profile.copyWith(hasApiKey: hasKey));
    }
    hydrated.sort((a, b) {
      if (a.isDefault != b.isDefault) {
        return a.isDefault ? -1 : 1;
      }
      return a.name.toLowerCase().compareTo(b.name.toLowerCase());
    });
    return List<ProviderProfile>.unmodifiable(hydrated);
  }

  /// Returns the currently active default provider profile, if any.
  Future<ProviderProfile?> getDefaultProfile() async {
    final profiles = await listProfiles();
    if (profiles.isEmpty) {
      return null;
    }
    for (final profile in profiles) {
      if (profile.isDefault) {
        return profile;
      }
    }
    return profiles.first;
  }

  /// Reads the API key for [profileId] transiently from platform secure storage.
  Future<String?> readApiKey(String profileId) async {
    final trimmed = profileId.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final secret = await _secretBackend.read(secretKeyFor(trimmed));
    if (secret == null || secret.trim().isEmpty) {
      return null;
    }
    return secret.trim();
  }

  /// Creates or updates a provider profile.
  ///
  /// - When [clearApiKey] is `true`, deletes any stored API key for this profile.
  /// - Otherwise, when [apiKey] is non-empty, writes the trimmed key into
  ///   platform secure storage.
  /// - When [apiKey] is `null` or empty and [clearApiKey] is `false`, any
  ///   previously saved API key is preserved untouched.
  Future<ProviderProfile> saveProfile(
    ProviderProfile profile, {
    String? apiKey,
    bool clearApiKey = false,
  }) async {
    final trimmedName = profile.name.trim();
    if (trimmedName.isEmpty) {
      throw ArgumentError.value(profile.name, 'name', '配置名称不能为空');
    }
    final normalizedUrl = validateBaseUrl(profile.baseUrl);
    final trimmedModel = profile.defaultModelId.trim();
    if (trimmedModel.isEmpty) {
      throw ArgumentError.value(
        profile.defaultModelId,
        'defaultModelId',
        '默认模型名称不能为空',
      );
    }

    final resolvedId =
        profile.id.trim().isEmpty ? generateProfileId() : profile.id.trim();

    final existing = _loadMetadata();
    final isFirst = existing.isEmpty;
    final wantsDefault = profile.isDefault || isFirst;

    final updatedList = <ProviderProfile>[];
    var replaced = false;

    for (final item in existing) {
      if (item.id == resolvedId) {
        updatedList.add(
          ProviderProfile(
            id: resolvedId,
            name: trimmedName,
            providerKind: profile.providerKind,
            baseUrl: normalizedUrl,
            defaultModelId: trimmedModel,
            isDefault: wantsDefault,
          ),
        );
        replaced = true;
      } else {
        updatedList.add(wantsDefault ? item.copyWith(isDefault: false) : item);
      }
    }

    if (!replaced) {
      updatedList.add(
        ProviderProfile(
          id: resolvedId,
          name: trimmedName,
          providerKind: profile.providerKind,
          baseUrl: normalizedUrl,
          defaultModelId: trimmedModel,
          isDefault: wantsDefault,
        ),
      );
    }

    // Ensure at least one default exists if all were cleared.
    if (updatedList.isNotEmpty && !updatedList.any((p) => p.isDefault)) {
      updatedList[0] = updatedList[0].copyWith(isDefault: true);
    }

    final secretKey = secretKeyFor(resolvedId);
    if (clearApiKey) {
      await _secretBackend.delete(secretKey);
    } else if (apiKey != null && apiKey.trim().isNotEmpty) {
      await _secretBackend.write(secretKey, apiKey.trim());
    }

    await _persistMetadata(updatedList);

    final storedSecret = await _secretBackend.read(secretKey);
    final saved = updatedList.firstWhere((p) => p.id == resolvedId);
    return saved.copyWith(
      hasApiKey: storedSecret != null && storedSecret.trim().isNotEmpty,
    );
  }

  /// Marks [profileId] as the sole default provider profile.
  Future<void> setDefaultProfile(String profileId) async {
    final trimmed = profileId.trim();
    final existing = _loadMetadata();
    if (!existing.any((p) => p.id == trimmed)) {
      return;
    }
    final updated = [
      for (final item in existing) item.copyWith(isDefault: item.id == trimmed),
    ];
    await _persistMetadata(updated);
  }

  /// Deletes both the secure API key and non-sensitive metadata for [profileId].
  Future<void> deleteProfile(String profileId) async {
    final trimmed = profileId.trim();
    if (trimmed.isEmpty) {
      return;
    }
    await _secretBackend.delete(secretKeyFor(trimmed));
    final remaining = _loadMetadata()
        .where((p) => p.id != trimmed)
        .toList(growable: true);
    if (remaining.isNotEmpty && !remaining.any((p) => p.isDefault)) {
      remaining[0] = remaining[0].copyWith(isDefault: true);
    }
    await _persistMetadata(remaining);
  }

  List<ProviderProfile> _loadMetadata() {
    final prefs = _preferences;
    if (prefs == null) {
      return List<ProviderProfile>.from(_memoryProfiles);
    }
    final raw = prefs.getString(kProviderProfilesMetaKey);
    if (raw == null || raw.trim().isEmpty) {
      return <ProviderProfile>[];
    }
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! List) {
        return <ProviderProfile>[];
      }
      final profiles = <ProviderProfile>[];
      for (final item in decoded) {
        final parsed = ProviderProfile.fromMetadataJson(item);
        if (parsed != null) {
          profiles.add(parsed);
        }
      }
      return profiles;
    } catch (_) {
      return <ProviderProfile>[];
    }
  }

  Future<void> _persistMetadata(List<ProviderProfile> profiles) async {
    final cleanList = List<ProviderProfile>.unmodifiable(
      profiles.map((p) => p.copyWith(hasApiKey: false)),
    );
    final prefs = _preferences;
    if (prefs == null) {
      _memoryProfiles = cleanList;
      return;
    }
    final encoded = jsonEncode(
      cleanList.map((p) => p.toMetadataJson()).toList(growable: false),
    );
    await prefs.setString(kProviderProfilesMetaKey, encoded);
  }
}

/// Overridable platform secret storage backend provider.
final secretStorageBackendProvider = Provider<SecretStorageBackend>((ref) {
  return FlutterSecureSecretBackend();
});

/// Global [CredentialStore] combining `SharedPreferences` metadata with
/// platform secure storage for API keys.
final credentialStoreProvider = Provider<CredentialStore>((ref) {
  final prefs = ref.watch(sharedPreferencesProvider);
  final secretBackend = ref.watch(secretStorageBackendProvider);
  return CredentialStore(secretBackend: secretBackend, preferences: prefs);
});
