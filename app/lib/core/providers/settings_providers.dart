import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/providers.dart' as rust_providers;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Overridable Rust FFI gateway for Personas and local index maintenance.
abstract class SettingsRepository {
  Future<List<PersonaDto>> listPersonas();

  Future<PersonaDto> upsertPersona(PersonaDto dto);

  Future<void> deletePersona(String id);

  Future<RebuildStatsDto> rebuildLocalIndex();
}

/// Production [SettingsRepository] delegating to Rust `dusk_core` via FRB.
class RustSettingsRepository implements SettingsRepository {
  const RustSettingsRepository();

  @override
  Future<List<PersonaDto>> listPersonas() => rust_entities.listPersonas();

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) =>
      rust_entities.upsertPersona(dto: dto);

  @override
  Future<void> deletePersona(String id) => rust_entities.deletePersona(id: id);

  @override
  Future<RebuildStatsDto> rebuildLocalIndex() =>
      rust_entities.rebuildLocalIndex();
}

/// Overridable repository provider for Persona and index diagnostics operations.
final settingsRepositoryProvider = Provider<SettingsRepository>((ref) {
  return const RustSettingsRepository();
});

/// Overridable Rust FFI gateway for LLM discovery, API key verification,
/// and public Hitokoto quote loading (keeps all network calls in Rust).
abstract class ProviderProbeGateway {
  Future<ListModelsResultDto> listModels(ProviderProbeRequestDto req);

  Future<ProviderVerifyResultDto> verifyConnection(ProviderProbeRequestDto req);

  Future<HitokotoQuoteDto> fetchHitokoto();
}

/// Production [ProviderProbeGateway] backed by Rust `dusk_core`.
class RustProviderProbeGateway implements ProviderProbeGateway {
  const RustProviderProbeGateway();

  @override
  Future<ListModelsResultDto> listModels(ProviderProbeRequestDto req) =>
      rust_providers.listProviderModels(req: req);

  @override
  Future<ProviderVerifyResultDto> verifyConnection(
    ProviderProbeRequestDto req,
  ) => rust_providers.verifyProviderConnection(req: req);

  @override
  Future<HitokotoQuoteDto> fetchHitokoto() =>
      rust_providers.fetchHitokotoQuote();
}

/// Overridable provider exposing [ProviderProbeGateway] for UI & tests.
final providerProbeGatewayProvider = Provider<ProviderProbeGateway>((ref) {
  return const RustProviderProbeGateway();
});

/// Hand-written Riverpod 3.x async notifier backing User Personas.
class PersonaListNotifier extends AsyncNotifier<List<PersonaDto>> {
  @override
  Future<List<PersonaDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(settingsRepositoryProvider);
    return repo.listPersonas();
  }

  /// Reloads personas from `vault/personas/`.
  Future<void> refresh() async {
    try {
      await ensureCoreReadyForRefresh(ref);
    } catch (error, stackTrace) {
      if (!ref.mounted) {
        return;
      }
      state = AsyncError(error, stackTrace);
      return;
    }
    if (!ref.mounted) {
      return;
    }
    final repo = ref.read(settingsRepositoryProvider);
    final next = await AsyncValue.guard(() => repo.listPersonas());
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Creates or updates a User Persona and refreshes the list.
  Future<PersonaDto> savePersona(PersonaDto dto) async {
    final repo = ref.read(settingsRepositoryProvider);
    final saved = await repo.upsertPersona(dto);
    await refresh();
    return saved;
  }

  /// Marks [persona] as the sole default persona.
  Future<PersonaDto> setDefaultPersona(PersonaDto persona) {
    return savePersona(
      PersonaDto(
        id: persona.id,
        name: persona.name,
        avatarBlob: persona.avatarBlob,
        description: persona.description,
        injectionPosition: persona.injectionPosition,
        injectionDepth: persona.injectionDepth,
        isDefault: true,
        updatedAt: persona.updatedAt,
      ),
    );
  }

  /// Soft-deletes a User Persona and refreshes the list.
  Future<void> removePersona(String id) async {
    final repo = ref.read(settingsRepositoryProvider);
    await repo.deletePersona(id);
    await refresh();
  }
}

/// Global provider for User Personas.
final personaListProvider =
    AsyncNotifierProvider<PersonaListNotifier, List<PersonaDto>>(
      PersonaListNotifier.new,
    );

/// Hand-written Riverpod 3.x async notifier backing LLM Provider Profiles.
///
/// Non-sensitive metadata lives in `SharedPreferences`; secret API keys live
/// exclusively in [CredentialStore]'s secure backend and are never exposed in
/// [ProviderProfile] state objects.
class ProviderProfilesNotifier extends AsyncNotifier<List<ProviderProfile>> {
  @override
  Future<List<ProviderProfile>> build() async {
    final store = ref.watch(credentialStoreProvider);
    return store.listProfiles();
  }

  /// Reloads profiles and re-hydrates key-presence indicators.
  Future<void> refresh() async {
    final store = ref.read(credentialStoreProvider);
    state = await AsyncValue.guard(() => store.listProfiles());
  }

  /// Creates or updates a provider profile and optionally writes/clears its
  /// secret API key in platform secure storage.
  Future<ProviderProfile> saveProfile(
    ProviderProfile profile, {
    String? apiKey,
    bool clearApiKey = false,
  }) async {
    final isCreate = profile.id.trim().isEmpty;
    final store = ref.read(credentialStoreProvider);
    final saved = await store.saveProfile(
      profile,
      apiKey: apiKey,
      clearApiKey: clearApiKey,
    );
    await refresh();
    final keyTouched =
        clearApiKey || (apiKey != null && apiKey.trim().isNotEmpty);
    recordClientAuditLog(
      ref,
      category: 'provider',
      action: isCreate ? 'create' : 'update',
      targetId: saved.id,
      summary:
          '${isCreate ? '新增' : '更新'}模型端点「${saved.name}」（模型：${saved.defaultModelId}）',
      changedFields: <String>[
        'name',
        'base_url',
        'model_id',
        if (keyTouched) 'api_key',
      ],
    );
    return saved;
  }

  /// Marks [profileId] as the default LLM provider profile.
  Future<void> setDefault(String profileId) async {
    final store = ref.read(credentialStoreProvider);
    await store.setDefaultProfile(profileId);
    await refresh();
    recordClientAuditLog(
      ref,
      category: 'provider',
      action: 'set_default',
      targetId: profileId,
      summary: '切换默认模型端点',
      changedFields: const <String>['is_default'],
    );
  }

  /// Deletes a provider profile and wipes its secret API key from secure storage.
  Future<void> deleteProfile(String profileId) async {
    final store = ref.read(credentialStoreProvider);
    await store.deleteProfile(profileId);
    await refresh();
    recordClientAuditLog(
      ref,
      category: 'provider',
      action: 'delete',
      targetId: profileId,
      summary: '删除模型端点配置',
      changedFields: const <String>['deleted'],
    );
  }

  /// Reads the API key transiently for runtime FFI injection.
  Future<String?> readApiKey(String profileId) {
    final store = ref.read(credentialStoreProvider);
    return store.readApiKey(profileId);
  }
}

/// Global provider for configured LLM provider profiles.
final providerProfilesProvider =
    AsyncNotifierProvider<ProviderProfilesNotifier, List<ProviderProfile>>(
      ProviderProfilesNotifier.new,
    );

/// Rebuilds `local/index.db` from `vault/` via Rust and invalidates derived
/// index-backed providers so UI lists reflect the rebuilt index immediately.
Future<RebuildStatsDto> triggerRebuildLocalIndex(WidgetRef ref) async {
  final repo = ref.read(settingsRepositoryProvider);
  final stats = await repo.rebuildLocalIndex();
  ref.invalidate(galleryProvider);
  ref.invalidate(characterDetailProvider);
  ref.invalidate(worldInfoListProvider);
  ref.invalidate(worldInfoDetailProvider);
  ref.invalidate(personaListProvider);
  ref.invalidate(presetListProvider);
  ref.invalidate(chatListProvider);
  ref.invalidate(chatSessionProvider);
  return stats;
}
