import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/src/rust/api/chat.dart' as rust_chat;
import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Selected raw character card file returned by [CharacterFileTransfer].
@immutable
class PickedCharacterFile {
  const PickedCharacterFile({required this.filename, required this.bytes});

  final String filename;
  final Uint8List bytes;
}

/// Overridable platform file import/export bridge for character cards.
abstract class CharacterFileTransfer {
  Future<PickedCharacterFile?> pickImportFile();

  Future<PickedCharacterFile?> pickAvatarImage();

  Future<String?> saveExportedPng({
    required String suggestedFileName,
    required Uint8List pngBytes,
  });

  Future<String?> saveExportedCharx({
    required String suggestedFileName,
    required Uint8List charxBytes,
  });
}

/// Maximum single import file size read into memory before handing off to Rust
/// (matches Rust `.charx` total archive safety budget of 128 MiB).
const int kMaxImportFileBytes = 128 * 1024 * 1024;

/// Maximum avatar image upload size (matches Rust `put_blob_bytes` 16 MiB cap).
const int kMaxAvatarImageBytes = 16 * 1024 * 1024;

/// Production [CharacterFileTransfer] powered by `file_picker`.
///
/// Uses `withData: false` and reads file bytes asynchronously from the picked
/// path so large `.charx` archives do not stall the UI isolate.
class FilePickerCharacterTransfer implements CharacterFileTransfer {
  const FilePickerCharacterTransfer();

  @override
  Future<PickedCharacterFile?> pickImportFile() async {
    // Android SAF frequently lacks MIME mappings for `.charx`, which greys out
    // custom-filtered files; allow any file on Android and let Rust validate.
    final useCustomFilter = !kIsWeb && !Platform.isAndroid;
    final result = await FilePicker.platform.pickFiles(
      dialogTitle: '选择角色卡文件（PNG / JSON / CharX）',
      type: useCustomFilter ? FileType.custom : FileType.any,
      allowedExtensions:
          useCustomFilter ? const <String>['png', 'json', 'charx'] : null,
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
      if (fileLength > kMaxImportFileBytes) {
        throw const FormatException('所选文件超过 128 MiB 体积上限，无法作为角色卡导入');
      }
      bytes = await file.readAsBytes();
    } else if (picked.bytes != null) {
      if (picked.bytes!.length > kMaxImportFileBytes) {
        throw const FormatException('所选文件超过 128 MiB 体积上限，无法作为角色卡导入');
      }
      bytes = picked.bytes;
    }
    if (bytes == null) {
      throw StateError('无法读取所选文件内容，请确认文件可读后重试');
    }
    final filename = picked.name.trim().isEmpty ? 'character.png' : picked.name;
    return PickedCharacterFile(filename: filename, bytes: bytes);
  }

  @override
  Future<PickedCharacterFile?> pickAvatarImage() async {
    final result = await FilePicker.platform.pickFiles(
      dialogTitle: '选择角色头像图片',
      type: FileType.image,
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
      if (fileLength > kMaxAvatarImageBytes) {
        throw const FormatException('所选头像图片超过 16 MB，请换一张较小的图片');
      }
      bytes = await file.readAsBytes();
    } else if (picked.bytes != null) {
      if (picked.bytes!.length > kMaxAvatarImageBytes) {
        throw const FormatException('所选头像图片超过 16 MB，请换一张较小的图片');
      }
      bytes = picked.bytes;
    }
    if (bytes == null) {
      throw StateError('无法读取所选图片，请重试');
    }
    final filename = picked.name.trim().isEmpty ? 'avatar.png' : picked.name;
    return PickedCharacterFile(filename: filename, bytes: bytes);
  }

  @override
  Future<String?> saveExportedPng({
    required String suggestedFileName,
    required Uint8List pngBytes,
  }) async {
    final safeName =
        suggestedFileName.toLowerCase().endsWith('.png')
            ? suggestedFileName
            : '$suggestedFileName.png';
    final outputPath = await FilePicker.platform.saveFile(
      dialogTitle: '导出角色卡 PNG',
      fileName: safeName,
      type: FileType.custom,
      allowedExtensions: const <String>['png'],
      bytes: pngBytes,
    );
    if (outputPath == null || outputPath.trim().isEmpty) {
      return null;
    }
    // On desktop platforms `file_picker.saveFile` returns the chosen path
    // without writing bytes automatically; mobile writes bytes via SAF.
    // Respect the exact path confirmed by the OS save dialog without mutating
    // its filename (which could bypass OS overwrite prompts).
    if (!kIsWeb && !Platform.isAndroid && !Platform.isIOS) {
      await File(outputPath).writeAsBytes(pngBytes, flush: true);
    }
    return outputPath;
  }

  @override
  Future<String?> saveExportedCharx({
    required String suggestedFileName,
    required Uint8List charxBytes,
  }) async {
    final safeName =
        suggestedFileName.toLowerCase().endsWith('.charx')
            ? suggestedFileName
            : '$suggestedFileName.charx';
    final outputPath = await FilePicker.platform.saveFile(
      dialogTitle: '导出角色资源包',
      fileName: safeName,
      type: FileType.custom,
      allowedExtensions: const <String>['charx'],
      bytes: charxBytes,
    );
    if (outputPath == null || outputPath.trim().isEmpty) {
      return null;
    }
    // Desktop `saveFile` returns the chosen path without writing bytes; mobile
    // writes through SAF. Never mutate the filename confirmed by the OS dialog.
    if (!kIsWeb && !Platform.isAndroid && !Platform.isIOS) {
      await File(outputPath).writeAsBytes(charxBytes, flush: true);
    }
    return outputPath;
  }
}

/// Overridable Rust FFI gateway for character gallery & chat creation operations.
abstract class GalleryRepository {
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  });

  Future<CharacterDetailDto> getCharacter(String id);

  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto);

  Future<ImportCharacterResultDto> importCharacterBytes({
    required String filename,
    required Uint8List bytes,
  });

  Future<ExportPngResultDto> exportCharacterPng({
    required String id,
    required bool writeV2Backfill,
  });

  Future<ExportCharxResultDto> exportCharacterCharx({required String id});

  Future<void> deleteCharacter(String id);

  Future<Uint8List> getBlobBytes(String relPath);

  Future<String> putBlobBytes({required Uint8List bytes, required String ext});

  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  });
}

/// Production [GalleryRepository] delegating 100% to Rust `dusk_core` via FRB.
class RustGalleryRepository implements GalleryRepository {
  const RustGalleryRepository();

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) => rust_entities.listCharacters(query: query, tag: tag);

  @override
  Future<CharacterDetailDto> getCharacter(String id) =>
      rust_entities.getCharacter(id: id);

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) =>
      rust_entities.upsertCharacter(dto: dto);

  @override
  Future<ImportCharacterResultDto> importCharacterBytes({
    required String filename,
    required Uint8List bytes,
  }) => rust_entities.importCharacterBytes(filename: filename, bytes: bytes);

  @override
  Future<ExportPngResultDto> exportCharacterPng({
    required String id,
    required bool writeV2Backfill,
  }) => rust_entities.exportCharacterPng(
    id: id,
    writeV2Backfill: writeV2Backfill,
  );

  @override
  Future<ExportCharxResultDto> exportCharacterCharx({required String id}) =>
      rust_entities.exportCharacterCharx(id: id);

  @override
  Future<void> deleteCharacter(String id) =>
      rust_entities.deleteCharacter(id: id);

  @override
  Future<Uint8List> getBlobBytes(String relPath) =>
      rust_entities.getBlobBytes(relPath: relPath);

  @override
  Future<String> putBlobBytes({
    required Uint8List bytes,
    required String ext,
  }) => rust_entities.putBlobBytes(bytes: bytes, ext: ext);

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => rust_chat.createChat(
    characterId: characterId,
    personaId: personaId,
    presetId: presetId,
  );
}

/// Overridable repository provider for Gallery operations.
final galleryRepositoryProvider = Provider<GalleryRepository>((ref) {
  return const RustGalleryRepository();
});

/// Overridable platform file picker / saver provider for character cards.
final characterFileTransferProvider = Provider<CharacterFileTransfer>((ref) {
  return const FilePickerCharacterTransfer();
});

/// SharedPreferences key storing the user's preferred character gallery layout.
const String kGalleryViewModeKey = 'appearance.gallery_view_mode';

/// Layout toggle for [GalleryScreen].
enum GalleryViewMode { grid, list }

/// UI filter & layout state for the character gallery.
@immutable
class GalleryFilterState {
  const GalleryFilterState({
    this.query = '',
    this.selectedTag,
    this.viewMode = GalleryViewMode.grid,
  });

  final String query;
  final String? selectedTag;
  final GalleryViewMode viewMode;

  GalleryFilterState copyWith({
    String? query,
    Object? selectedTag = _sentinel,
    GalleryViewMode? viewMode,
  }) {
    return GalleryFilterState(
      query: query ?? this.query,
      selectedTag:
          identical(selectedTag, _sentinel)
              ? this.selectedTag
              : selectedTag as String?,
      viewMode: viewMode ?? this.viewMode,
    );
  }

  static const Object _sentinel = Object();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        other is GalleryFilterState &&
            runtimeType == other.runtimeType &&
            query == other.query &&
            selectedTag == other.selectedTag &&
            viewMode == other.viewMode;
  }

  @override
  int get hashCode => Object.hash(query, selectedTag, viewMode);
}

/// Hand-written Riverpod 3.x notifier managing gallery search, tag, and layout.
class GalleryFilterNotifier extends Notifier<GalleryFilterState> {
  @override
  GalleryFilterState build() {
    final prefs = ref.watch(sharedPreferencesProvider);
    final raw = prefs?.getString(kGalleryViewModeKey);
    return GalleryFilterState(viewMode: _parseViewMode(raw));
  }

  void setQuery(String query) {
    state = state.copyWith(query: query);
  }

  void selectTag(String? tag) {
    final normalized = tag?.trim();
    state = state.copyWith(
      selectedTag: normalized == null || normalized.isEmpty ? null : normalized,
    );
  }

  Future<void> setViewMode(GalleryViewMode mode) async {
    if (state.viewMode == mode) return;
    state = state.copyWith(viewMode: mode);
    await ref
        .read(sharedPreferencesProvider)
        ?.setString(kGalleryViewModeKey, mode.name);
  }

  Future<void> toggleViewMode() {
    final next =
        state.viewMode == GalleryViewMode.grid
            ? GalleryViewMode.list
            : GalleryViewMode.grid;
    return setViewMode(next);
  }

  void clearFilters() {
    state = state.copyWith(query: '', selectedTag: null);
  }

  static GalleryViewMode _parseViewMode(String? raw) {
    for (final mode in GalleryViewMode.values) {
      if (mode.name == raw) return mode;
    }
    return GalleryViewMode.grid;
  }
}

/// Provider exposing active gallery search query, tag chip, and grid/list mode.
final galleryFilterProvider =
    NotifierProvider<GalleryFilterNotifier, GalleryFilterState>(
      GalleryFilterNotifier.new,
    );

/// Hand-written Riverpod 3.x async notifier backing the character gallery.
class GalleryNotifier extends AsyncNotifier<List<CharacterSummaryDto>> {
  @override
  Future<List<CharacterSummaryDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(galleryRepositoryProvider);
    return repo.listCharacters();
  }

  /// Reloads character summaries from Rust `local/index.db`.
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
    final repo = ref.read(galleryRepositoryProvider);
    final next = await AsyncValue.guard(() => repo.listCharacters());
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Passes raw `.png` / `.json` / `.charx` bytes directly to Rust for parsing
  /// and vault persistence, then refreshes the gallery (and World Info list if
  /// an embedded lorebook was extracted).
  Future<ImportCharacterResultDto> importFromBytes({
    required String filename,
    required Uint8List bytes,
  }) async {
    final repo = ref.read(galleryRepositoryProvider);
    final result = await repo.importCharacterBytes(
      filename: filename,
      bytes: bytes,
    );
    await refresh();
    if (result.embeddedWorldInfoId != null) {
      ref.invalidate(worldInfoListProvider);
    }
    return result;
  }

  /// Saves a newly authored or edited character and refreshes detail + summary views.
  Future<CharacterDetailDto> saveCharacter(CharacterDetailDto dto) async {
    final repo = ref.read(galleryRepositoryProvider);
    final saved = await repo.upsertCharacter(dto);
    await refresh();
    ref.invalidate(characterDetailProvider(saved.id));
    return saved;
  }

  /// Stores an uploaded avatar image in content-addressed `vault/blobs/` via Rust.
  Future<String> uploadAvatarBlob({
    required Uint8List bytes,
    required String ext,
  }) {
    final repo = ref.read(galleryRepositoryProvider);
    return repo.putBlobBytes(bytes: bytes, ext: ext);
  }

  /// Exports a character card to PNG bytes via Rust (`ccv3` + optional V2
  /// `chara` backfill).
  Future<ExportPngResultDto> exportPng({
    required String id,
    required bool writeV2Backfill,
  }) {
    final repo = ref.read(galleryRepositoryProvider);
    return repo.exportCharacterPng(id: id, writeV2Backfill: writeV2Backfill);
  }

  /// Exports a character card with all stored multi-assets and its bound
  /// lorebook as a `.charx` archive via Rust.
  Future<ExportCharxResultDto> exportCharx({required String id}) {
    final repo = ref.read(galleryRepositoryProvider);
    return repo.exportCharacterCharx(id: id);
  }

  /// Soft-deletes a character and refreshes the gallery.
  Future<void> deleteCharacterById(String id) async {
    final repo = ref.read(galleryRepositoryProvider);
    await repo.deleteCharacter(id);
    await refresh();
    ref.invalidate(characterDetailProvider(id));
  }

  /// Creates a new single-character chat session via Rust and returns its meta.
  Future<ChatMetaDto> startChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) async {
    final repo = ref.read(galleryRepositoryProvider);
    final meta = await repo.createChat(
      characterId: characterId,
      personaId: personaId,
      presetId: presetId,
    );
    ref.invalidate(chatListProvider);
    return meta;
  }
}

/// Global provider for the character card gallery.
final galleryProvider =
    AsyncNotifierProvider<GalleryNotifier, List<CharacterSummaryDto>>(
      GalleryNotifier.new,
    );

/// Sorted unique tags across all loaded characters.
final availableGalleryTagsProvider = Provider<List<String>>((ref) {
  final galleryAsync = ref.watch(galleryProvider);
  final items = switch (galleryAsync) {
    AsyncData(:final value) => value,
    _ => null,
  };
  if (items == null || items.isEmpty) {
    return const <String>[];
  }
  final unique = <String>{};
  for (final item in items) {
    for (final tag in item.tags) {
      final trimmed = tag.trim();
      if (trimmed.isNotEmpty) {
        unique.add(trimmed);
      }
    }
  }
  final sorted =
      unique.toList()
        ..sort((a, b) => a.toLowerCase().compareTo(b.toLowerCase()));
  return List<String>.unmodifiable(sorted);
});

/// Filtered character list derived from [galleryProvider] + [galleryFilterProvider].
final filteredGalleryProvider = Provider<AsyncValue<List<CharacterSummaryDto>>>(
  (ref) {
    final galleryAsync = ref.watch(galleryProvider);
    final filter = ref.watch(galleryFilterProvider);
    return galleryAsync.whenData((items) {
      final q = filter.query.trim().toLowerCase();
      final selectedTag = filter.selectedTag?.trim().toLowerCase();
      return items
          .where((item) {
            if (selectedTag != null && selectedTag.isNotEmpty) {
              final hasTag = item.tags.any(
                (t) => t.trim().toLowerCase() == selectedTag,
              );
              if (!hasTag) {
                return false;
              }
            }
            if (q.isEmpty) {
              return true;
            }
            if (item.name.toLowerCase().contains(q)) {
              return true;
            }
            return item.tags.any((t) => t.toLowerCase().contains(q));
          })
          .toList(growable: false);
    });
  },
);

/// Hand-written Riverpod 3.x `.family` notifier loading a single character's
/// full details directly from `vault/characters/<id>.json`.
class CharacterDetailNotifier extends AsyncNotifier<CharacterDetailDto> {
  CharacterDetailNotifier(this.characterId);

  final String characterId;

  @override
  Future<CharacterDetailDto> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(galleryRepositoryProvider);
    return repo.getCharacter(characterId);
  }
}

/// Family provider loading full character details by ID.
final characterDetailProvider = AsyncNotifierProvider.family<
  CharacterDetailNotifier,
  CharacterDetailDto,
  String
>(CharacterDetailNotifier.new);

/// Hand-written Riverpod 3.x `.family` notifier caching verified blob bytes
/// loaded from Rust `vault/blobs/`.
class BlobBytesNotifier extends AsyncNotifier<Uint8List> {
  BlobBytesNotifier(this.relPath);

  final String relPath;

  @override
  Future<Uint8List> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(galleryRepositoryProvider);
    return repo.getBlobBytes(relPath);
  }
}

/// Family provider loading verified immutable blob bytes by relative vault path.
///
/// Auto-disposes when no avatar widget watches [relPath] to prevent unbounded
/// Dart heap growth in large character libraries.
final blobBytesProvider = AsyncNotifierProvider.autoDispose
    .family<BlobBytesNotifier, Uint8List, String>(BlobBytesNotifier.new);
