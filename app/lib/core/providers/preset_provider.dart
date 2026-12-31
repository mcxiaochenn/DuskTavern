import 'dart:convert';
import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';
import 'package:share_plus/share_plus.dart';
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

  /// Imports an external community preset JSON document into `vault/presets/`.
  Future<ImportPresetResultDto> importExternalPresetJson({
    required String jsonStr,
    String? fallbackName,
  });

  /// Exports a stored preset as an external community preset JSON string.
  Future<String> exportExternalPresetJson({required String presetId});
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

  @override
  Future<ImportPresetResultDto> importExternalPresetJson({
    required String jsonStr,
    String? fallbackName,
  }) => rust_entities.importExternalPresetJson(
    jsonStr: jsonStr,
    fallbackName: fallbackName,
  );

  @override
  Future<String> exportExternalPresetJson({required String presetId}) =>
      rust_entities.exportExternalPresetJson(presetId: presetId);
}

/// Overridable repository provider for Preset operations.
final presetRepositoryProvider = Provider<PresetRepository>((ref) {
  return const RustPresetRepository();
});

/// Maximum accepted external preset JSON size (mirrors the Rust JSON input budget).
const int kMaxPresetJsonBytes = 32 * 1024 * 1024;

/// Raw external preset JSON document selected by the user.
@immutable
class PickedPresetJson {
  const PickedPresetJson({required this.filename, required this.jsonText});

  final String filename;
  final String jsonText;
}

/// Delivery channel used to hand an exported preset JSON back to the user.
enum PresetExportOutcome {
  /// The file was written to a location chosen in the desktop save dialog.
  saved,

  /// The file was handed to the mobile system share sheet.
  shared,

  /// The user dismissed the save / share UI without exporting.
  cancelled,
}

/// Overridable platform file bridge for external preset JSON import & export.
abstract class PresetFileTransfer {
  Future<PickedPresetJson?> pickPresetJson();

  Future<PresetExportOutcome> exportPresetJson({
    required String suggestedFileName,
    required String jsonText,
  });
}

/// Production [PresetFileTransfer] powered by `file_picker` & `share_plus`.
///
/// Desktop writes through the OS save dialog, mobile hands the file to the
/// system share sheet. No business parsing ever happens here; the JSON text is
/// passed verbatim to Rust.
class FilePickerPresetTransfer implements PresetFileTransfer {
  const FilePickerPresetTransfer();

  @override
  Future<PickedPresetJson?> pickPresetJson() async {
    // Android SAF often lacks a MIME mapping for `.json` custom filters.
    final useCustomFilter = !kIsWeb && !Platform.isAndroid;
    final result = await FilePicker.platform.pickFiles(
      dialogTitle: '选择预设 JSON 文件',
      type: useCustomFilter ? FileType.custom : FileType.any,
      allowedExtensions: useCustomFilter ? const <String>['json'] : null,
      withData: false,
      allowMultiple: false,
    );
    if (result == null || result.files.isEmpty) {
      return null;
    }
    final picked = result.files.first;
    final path = picked.path;
    Uint8List? bytes;
    if (path != null && path.isNotEmpty) {
      final file = File(path);
      final fileLength = await file.length();
      if (fileLength > kMaxPresetJsonBytes) {
        throw const FormatException('所选文件超过 32 MB 上限，无法作为预设导入');
      }
      bytes = await file.readAsBytes();
    } else if (picked.bytes != null) {
      if (picked.bytes!.length > kMaxPresetJsonBytes) {
        throw const FormatException('所选文件超过 32 MB 上限，无法作为预设导入');
      }
      bytes = picked.bytes;
    }
    if (bytes == null) {
      throw const FormatException('无法读取所选文件内容，请确认文件可读后重试');
    }
    final filename = picked.name.trim().isEmpty ? 'preset.json' : picked.name;
    return PickedPresetJson(
      filename: filename,
      jsonText: utf8.decode(bytes, allowMalformed: true),
    );
  }

  @override
  Future<PresetExportOutcome> exportPresetJson({
    required String suggestedFileName,
    required String jsonText,
  }) async {
    final safeName = _sanitizeFileName(suggestedFileName);
    final bytes = Uint8List.fromList(utf8.encode(jsonText));

    if (!kIsWeb && (Platform.isAndroid || Platform.isIOS)) {
      final directory = await getTemporaryDirectory();
      final file = File('${directory.path}${Platform.pathSeparator}$safeName');
      await file.writeAsBytes(bytes, flush: true);
      await Share.shareXFiles(<XFile>[
        XFile(file.path, mimeType: 'application/json'),
      ], text: 'DuskTavern 预设文件');
      return PresetExportOutcome.shared;
    }

    final outputPath = await FilePicker.platform.saveFile(
      dialogTitle: '导出预设 JSON',
      fileName: safeName,
      type: FileType.custom,
      allowedExtensions: const <String>['json'],
      bytes: bytes,
    );
    if (outputPath == null || outputPath.trim().isEmpty) {
      return PresetExportOutcome.cancelled;
    }
    // Desktop `saveFile` returns the chosen path without writing bytes.
    if (!kIsWeb) {
      await File(outputPath).writeAsBytes(bytes, flush: true);
    }
    return PresetExportOutcome.saved;
  }

  static String _sanitizeFileName(String raw) {
    final trimmed = raw.trim();
    final base = trimmed.isEmpty ? 'preset' : trimmed;
    final sanitized = base.replaceAll(RegExp(r'[\\/:*?"<>|]+'), '_');
    return sanitized.toLowerCase().endsWith('.json')
        ? sanitized
        : '$sanitized.json';
  }
}

/// Overridable file bridge provider for external preset JSON import & export.
final presetFileTransferProvider = Provider<PresetFileTransfer>((ref) {
  return const FilePickerPresetTransfer();
});

/// Plain-language labels for the canonical prompt-order blocks understood by the
/// Rust prompt engine.
const Map<String, String> kStandardPromptBlockLabels = <String, String>{
  'main_system': '主系统提示',
  'world_info_before': '角色前世界书',
  'persona': '用户人设',
  'char_description': '角色描述',
  'char_personality': '角色性格',
  'scenario': '场景设定',
  'world_info_after': '角色后世界书',
  'dialogue_examples': '对话示例',
  'chat_history': '历史对话',
  'post_history': '历史后指令',
  'char_system_prompt': '角色系统提示',
  'author_note': '作者备注',
};

/// Whether [item] is a user-managed custom injection block.
bool isCustomPromptBlock(PromptOrderItemDto item) =>
    item.kind == PromptBlockKindDto.custom;

/// Whether [id] collides with a canonical engine block identifier.
bool isStandardPromptBlockId(String id) =>
    kStandardPromptBlockLabels.containsKey(id);

/// Returns the plain-language label shown for [item] in the Prompt Manager.
String promptBlockLabel(PromptOrderItemDto item) {
  final standard = kStandardPromptBlockLabels[item.id];
  if (standard != null) {
    return standard;
  }
  final trimmed = item.id.trim();
  return trimmed.isEmpty ? '未命名提示词块' : trimmed;
}

/// Rebuilds the canonical block order while preserving every existing block.
///
/// No block is ever dropped: standard blocks return to their canonical
/// position with their current enabled flag / role / content, unknown markers
/// and custom blocks keep their relative order and are appended afterwards.
List<PromptOrderItemDto> restoreDefaultPromptOrder(
  List<PromptOrderItemDto> existing,
) {
  final standardById = <String, PromptOrderItemDto>{};
  final extras = <PromptOrderItemDto>[];
  for (final item in existing) {
    if (isCustomPromptBlock(item)) {
      extras.add(item);
      continue;
    }
    standardById.putIfAbsent(item.id, () => item);
  }

  final restored = <PromptOrderItemDto>[];
  for (final canonical in buildDefaultPromptOrder()) {
    restored.add(standardById.remove(canonical.id) ?? canonical);
  }
  restored.addAll(standardById.values);
  restored.addAll(extras);
  return restored;
}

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

  /// Imports an external community preset JSON document and reloads the list.
  Future<ImportPresetResultDto> importExternalPreset({
    required String jsonStr,
    String? fallbackName,
  }) async {
    final repo = ref.read(presetRepositoryProvider);
    final result = await repo.importExternalPresetJson(
      jsonStr: jsonStr,
      fallbackName: fallbackName,
    );
    if (result.scrubbedSecretKeys.isNotEmpty || result.warnings.isNotEmpty) {
      // The import notice tells the user the details are in the local log, so
      // the entry must reach the persistent log, not only the memory ring.
      logSilentDiagnostic(
        ref,
        category: 'preset',
        action: 'import_external_preset',
        detail:
            'scrubbed=${result.scrubbedSecretKeys.join(',')} '
            'warnings=${result.warnings.length}',
        outcome: 'success',
      );
    }
    if (ref.mounted) {
      await refresh();
    }
    return result;
  }

  /// Exports a stored preset as an external community preset JSON string.
  Future<String> exportExternalPreset(String presetId) {
    final repo = ref.read(presetRepositoryProvider);
    return repo.exportExternalPresetJson(presetId: presetId);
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
