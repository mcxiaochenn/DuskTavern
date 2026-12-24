import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// SharedPreferences key storing the user's preferred default Preset ID.
///
/// Stored strictly in local UI preferences (never inside `vault/`).
const String kDefaultPresetIdPrefKey = 'settings.default_preset_id.v1';

/// Overridable Rust FFI gateway for Preset CRUD operations.
abstract class PresetRepository {
  Future<List<PresetDto>> listPresets();

  Future<PresetDto> upsertPreset(PresetDto dto);

  Future<void> deletePreset(String id);
}

/// Production [PresetRepository] delegating to Rust `dusk_core` via FRB.
class RustPresetRepository implements PresetRepository {
  const RustPresetRepository();

  @override
  Future<List<PresetDto>> listPresets() => rust_entities.listPresets();

  @override
  Future<PresetDto> upsertPreset(PresetDto dto) =>
      rust_entities.upsertPreset(dto: dto);

  @override
  Future<void> deletePreset(String id) => rust_entities.deletePreset(id: id);
}

/// Overridable repository provider for Preset operations.
final presetRepositoryProvider = Provider<PresetRepository>((ref) {
  return const RustPresetRepository();
});

/// Canonical 10-block default prompt order matching Rust `PresetData::default_prompt_order`.
List<PromptOrderItemDto> buildDefaultPromptOrder({String mainSystem = ''}) {
  return <PromptOrderItemDto>[
    PromptOrderItemDto(
      id: 'main_system',
      kind: PromptBlockKindDto.system,
      enabled: true,
      role: MessageRoleDto.system,
      content: mainSystem,
    ),
    const PromptOrderItemDto(
      id: 'world_info_before',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'persona',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'char_description',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'char_personality',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'scenario',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'world_info_after',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'dialogue_examples',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'chat_history',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
    const PromptOrderItemDto(
      id: 'post_history',
      kind: PromptBlockKindDto.marker,
      enabled: true,
    ),
  ];
}

/// Extracts the `main_system` block text from [preset], or an empty string if absent.
String extractMainSystemPrompt(PresetDto preset) {
  for (final item in preset.promptOrder) {
    if (item.id == 'main_system') {
      return item.content ?? '';
    }
  }
  return '';
}

/// Returns an updated `promptOrder` with the `main_system` block set to [mainSystem]
/// while losslessly preserving all other blocks and markers.
List<PromptOrderItemDto> applyMainSystemPrompt(
  List<PromptOrderItemDto> existingOrder,
  String mainSystem,
) {
  if (existingOrder.isEmpty) {
    return buildDefaultPromptOrder(mainSystem: mainSystem);
  }
  var found = false;
  final updated = <PromptOrderItemDto>[];
  for (final item in existingOrder) {
    if (item.id == 'main_system') {
      found = true;
      updated.add(
        PromptOrderItemDto(
          id: item.id,
          kind: item.kind,
          enabled: item.enabled,
          role: item.role ?? MessageRoleDto.system,
          content: mainSystem,
        ),
      );
    } else {
      updated.add(item);
    }
  }
  if (!found && mainSystem.trim().isNotEmpty) {
    updated.insert(
      0,
      PromptOrderItemDto(
        id: 'main_system',
        kind: PromptBlockKindDto.system,
        enabled: true,
        role: MessageRoleDto.system,
        content: mainSystem,
      ),
    );
  }
  return updated;
}

/// Immutable state holding all active presets and the optional default Preset ID.
@immutable
class PresetListState {
  const PresetListState({required this.presets, this.defaultPresetId});

  final List<PresetDto> presets;
  final String? defaultPresetId;

  /// Resolves the active default [PresetDto], or `null` when none is selected.
  PresetDto? get defaultPreset {
    final targetId = defaultPresetId;
    if (targetId == null || targetId.isEmpty) {
      return null;
    }
    for (final preset in presets) {
      if (preset.id == targetId) {
        return preset;
      }
    }
    return null;
  }

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other is PresetListState &&
            other.defaultPresetId == defaultPresetId &&
            listEquals(other.presets, presets));
  }

  @override
  int get hashCode => Object.hash(defaultPresetId, Object.hashAll(presets));
}

/// Hand-written Riverpod 3.x async notifier backing model & sampling Presets.
class PresetListNotifier extends AsyncNotifier<PresetListState> {
  String? _inMemoryDefaultPresetId;

  @override
  Future<PresetListState> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(presetRepositoryProvider);
    final prefs = ref.watch(sharedPreferencesProvider);
    final presets = await repo.listPresets();
    return _buildState(presets, prefs);
  }

  Future<PresetListState> _buildState(
    List<PresetDto> presets,
    SharedPreferences? prefs,
  ) async {
    final storedDefault =
        prefs != null
            ? prefs.getString(kDefaultPresetIdPrefKey)
            : _inMemoryDefaultPresetId;
    String? resolvedDefault;
    if (storedDefault != null && storedDefault.isNotEmpty) {
      final exists = presets.any((p) => p.id == storedDefault);
      if (exists) {
        resolvedDefault = storedDefault;
      } else {
        _inMemoryDefaultPresetId = null;
        await prefs?.remove(kDefaultPresetIdPrefKey);
      }
    }
    return PresetListState(
      presets: List<PresetDto>.unmodifiable(presets),
      defaultPresetId: resolvedDefault,
    );
  }

  /// Reloads presets from `vault/presets/`, retrying core init if needed.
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
    final repo = ref.read(presetRepositoryProvider);
    final prefs = ref.read(sharedPreferencesProvider);
    final next = await AsyncValue.guard(() async {
      final presets = await repo.listPresets();
      return _buildState(presets, prefs);
    });
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Creates or updates a Preset in `vault/presets/` and optionally marks it
  /// as the default preset for newly created chats.
  Future<PresetDto> savePreset(
    PresetDto dto, {
    bool setAsDefault = false,
  }) async {
    final repo = ref.read(presetRepositoryProvider);
    final prefs = ref.read(sharedPreferencesProvider);
    final saved = await repo.upsertPreset(dto);
    if (setAsDefault) {
      _inMemoryDefaultPresetId = saved.id;
      await prefs?.setString(kDefaultPresetIdPrefKey, saved.id);
    }
    if (ref.mounted) {
      await refresh();
    }
    return saved;
  }

  /// Sets (or clears when `null`) the default Preset ID used for new chats.
  Future<void> setDefaultPreset(String? presetId) async {
    final prefs = ref.read(sharedPreferencesProvider);
    final trimmed = presetId?.trim();
    if (trimmed == null || trimmed.isEmpty) {
      _inMemoryDefaultPresetId = null;
      await prefs?.remove(kDefaultPresetIdPrefKey);
    } else {
      _inMemoryDefaultPresetId = trimmed;
      await prefs?.setString(kDefaultPresetIdPrefKey, trimmed);
    }
    if (!ref.mounted) {
      return;
    }
    final current = state;
    if (current case AsyncData(:final value)) {
      final next = await _buildState(value.presets, prefs);
      if (ref.mounted) {
        state = AsyncData(next);
      }
    } else {
      await refresh();
    }
  }

  /// Soft-deletes a Preset and clears the default pointer if it was deleted.
  Future<void> removePreset(String id) async {
    final repo = ref.read(presetRepositoryProvider);
    final prefs = ref.read(sharedPreferencesProvider);
    await repo.deletePreset(id);
    if (_inMemoryDefaultPresetId == id) {
      _inMemoryDefaultPresetId = null;
    }
    if (prefs?.getString(kDefaultPresetIdPrefKey) == id) {
      await prefs?.remove(kDefaultPresetIdPrefKey);
    }
    if (ref.mounted) {
      await refresh();
    }
  }
}

/// Global provider for active model & sampling Presets.
final presetListProvider =
    AsyncNotifierProvider<PresetListNotifier, PresetListState>(
      PresetListNotifier.new,
    );
