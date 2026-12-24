import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Overridable Rust FFI gateway for World Info (Lorebook) operations.
abstract class WorldInfoRepository {
  Future<List<WorldInfoSummaryDto>> listWorldInfos();

  Future<WorldInfoDto> getWorldInfo(String id);

  Future<WorldInfoDto> upsertWorldInfo(WorldInfoDto dto);

  Future<void> deleteWorldInfo(String id);
}

/// Production [WorldInfoRepository] delegating to Rust `dusk_core` via FRB.
class RustWorldInfoRepository implements WorldInfoRepository {
  const RustWorldInfoRepository();

  @override
  Future<List<WorldInfoSummaryDto>> listWorldInfos() =>
      rust_entities.listWorldInfos();

  @override
  Future<WorldInfoDto> getWorldInfo(String id) =>
      rust_entities.getWorldInfo(id: id);

  @override
  Future<WorldInfoDto> upsertWorldInfo(WorldInfoDto dto) =>
      rust_entities.upsertWorldInfo(dto: dto);

  @override
  Future<void> deleteWorldInfo(String id) =>
      rust_entities.deleteWorldInfo(id: id);
}

/// Overridable repository provider for World Info operations.
final worldInfoRepositoryProvider = Provider<WorldInfoRepository>((ref) {
  return const RustWorldInfoRepository();
});

/// Hand-written Riverpod 3.x async notifier backing the World Info book list.
class WorldInfoListNotifier extends AsyncNotifier<List<WorldInfoSummaryDto>> {
  @override
  Future<List<WorldInfoSummaryDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(worldInfoRepositoryProvider);
    return repo.listWorldInfos();
  }

  /// Reloads World Info summaries from Rust `local/index.db`.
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
    final repo = ref.read(worldInfoRepositoryProvider);
    final next = await AsyncValue.guard(() => repo.listWorldInfos());
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Creates a new World Info book in `vault/world_info/` and refreshes the list.
  Future<WorldInfoDto> createBook({
    required String name,
    String description = '',
    int scanDepth = 4,
    int tokenBudget = 1024,
  }) async {
    final trimmedName = name.trim();
    if (trimmedName.isEmpty) {
      throw ArgumentError.value(name, 'name', '世界书名称不能为空');
    }
    final repo = ref.read(worldInfoRepositoryProvider);
    final created = await repo.upsertWorldInfo(
      WorldInfoDto(
        id: '',
        name: trimmedName,
        description: description.trim(),
        scanDepth: scanDepth,
        tokenBudget: tokenBudget,
        recursiveScanning: false,
        maxRecursionSteps: 3,
        entries: const <WorldInfoEntryDto>[],
        extensionsJson: '{}',
        updatedAt: '',
      ),
    );
    await refresh();
    return created;
  }

  /// Saves changes to an existing or new World Info book and refreshes caches.
  Future<WorldInfoDto> saveBook(WorldInfoDto dto) async {
    final repo = ref.read(worldInfoRepositoryProvider);
    final saved = await repo.upsertWorldInfo(dto);
    await refresh();
    ref.invalidate(worldInfoDetailProvider(saved.id));
    return saved;
  }

  /// Soft-deletes a World Info book and refreshes the list.
  Future<void> deleteBook(String id) async {
    final repo = ref.read(worldInfoRepositoryProvider);
    await repo.deleteWorldInfo(id);
    await refresh();
    ref.invalidate(worldInfoDetailProvider(id));
  }
}

/// Global provider for the World Info book list.
final worldInfoListProvider =
    AsyncNotifierProvider<WorldInfoListNotifier, List<WorldInfoSummaryDto>>(
      WorldInfoListNotifier.new,
    );

/// Hand-written Riverpod 3.x `.family` notifier loading a single World Info book
/// directly from `vault/world_info/<id>.json`.
class WorldInfoDetailNotifier extends AsyncNotifier<WorldInfoDto> {
  WorldInfoDetailNotifier(this.bookId);

  final String bookId;

  @override
  Future<WorldInfoDto> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(worldInfoRepositoryProvider);
    return repo.getWorldInfo(bookId);
  }
}

/// Family provider loading full World Info book contents by ID.
final worldInfoDetailProvider =
    AsyncNotifierProvider.family<WorldInfoDetailNotifier, WorldInfoDto, String>(
      WorldInfoDetailNotifier.new,
    );
