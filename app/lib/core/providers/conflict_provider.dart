import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/sync.dart' as rust_sync;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Upper bound on how many recently updated chats are inspected when looking
/// for merged candidate replies, keeping the summary scan cheap on large vaults.
const int kConflictOriginChatScanLimit = 8;

/// Overridable Rust FFI gateway for archived conflict inspection and
/// resolution (mockable in widget tests).
abstract class ConflictRepository {
  Future<List<ConflictSummaryDto>> listConflicts();

  Future<ConflictDetailDto> getConflictDetail({required String fileName});

  Future<void> resolveConflict({
    required String fileName,
    required ConflictResolutionDto resolution,
  });
}

/// Production [ConflictRepository] delegating 100% to Rust `dusk_core` via FRB.
class RustConflictRepository implements ConflictRepository {
  const RustConflictRepository();

  @override
  Future<List<ConflictSummaryDto>> listConflicts() => rust_sync.listConflicts();

  @override
  Future<ConflictDetailDto> getConflictDetail({required String fileName}) =>
      rust_sync.getConflictDetail(fileName: fileName);

  @override
  Future<void> resolveConflict({
    required String fileName,
    required ConflictResolutionDto resolution,
  }) => rust_sync.resolveConflict(fileName: fileName, resolution: resolution);
}

/// Overridable repository provider for conflict center operations.
final conflictRepositoryProvider = Provider<ConflictRepository>((ref) {
  return const RustConflictRepository();
});

/// Hand-written Riverpod 3.x async notifier backing the Conflict Center list.
class ConflictListNotifier extends AsyncNotifier<List<ConflictSummaryDto>> {
  @override
  Future<List<ConflictSummaryDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(conflictRepositoryProvider);
    try {
      return await repo.listConflicts();
    } catch (err) {
      // The badge folds a failed read into `0`, so the local log is the only
      // place that can tell "no conflicts" apart from "could not read".
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'list_conflicts',
        detail: '读取未决冲突列表失败：${err.runtimeType}',
        outcome: 'error',
      );
      rethrow;
    }
  }

  /// Reloads unresolved conflict archives from Rust `local/index.db`.
  Future<void> refresh() async {
    ref.invalidateSelf();
    // A reload can also change which chats still keep merged candidate replies.
    ref.invalidate(conflictOriginChatsProvider);
    await future;
  }

  /// Applies a user-chosen resolution, then reloads the conflict list and every
  /// entity list that the resolution may have changed.
  Future<void> resolve({
    required String fileName,
    required ConflictResolutionDto resolution,
  }) async {
    final repo = ref.read(conflictRepositoryProvider);
    await repo.resolveConflict(fileName: fileName, resolution: resolution);
    if (!ref.mounted) {
      return;
    }
    ref.invalidate(conflictDetailProvider(fileName));
    _invalidateRelatedEntityLists();
    ref.invalidateSelf();
    try {
      await future;
    } catch (err) {
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'reload_conflicts_after_resolve',
        detail: '处理冲突后刷新列表失败：${err.runtimeType}',
        outcome: 'fallback',
      );
    }
  }

  void _invalidateRelatedEntityLists() {
    // Resolving a conflict can merge or drop candidate replies, so the origin
    // chat scan must not keep serving its pre-resolution result.
    ref.invalidate(conflictOriginChatsProvider);
    ref.invalidate(galleryProvider);
    ref.invalidate(worldInfoListProvider);
    ref.invalidate(presetListProvider);
    ref.invalidate(personaListProvider);
    ref.invalidate(chatListProvider);
    ref.invalidate(groupChatListProvider);
  }
}

/// Global provider exposing unresolved entity conflict archives.
final conflictListProvider =
    AsyncNotifierProvider<ConflictListNotifier, List<ConflictSummaryDto>>(
      ConflictListNotifier.new,
    );

/// Unresolved conflict count reused by the main navigation and settings badges.
///
/// Loading and error states intentionally report `0` so a transient failure
/// never shows a misleading badge.
final unresolvedConflictCountProvider = Provider<int>((ref) {
  return switch (ref.watch(conflictListProvider)) {
    AsyncData(:final value) => value.length,
    _ => 0,
  };
});

/// Hand-written Riverpod 3.x `.family` notifier loading the side-by-side
/// detail of a single archived conflict.
class ConflictDetailNotifier extends AsyncNotifier<ConflictDetailDto> {
  ConflictDetailNotifier(this.fileName);

  final String fileName;

  @override
  Future<ConflictDetailDto> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(conflictRepositoryProvider);
    try {
      return await repo.getConflictDetail(fileName: fileName);
    } catch (err) {
      // Keep the raw failure in the local log; the panel only shows plain text.
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'get_conflict_detail',
        detail: '读取冲突详情失败：${err.runtimeType}',
        outcome: 'error',
      );
      rethrow;
    }
  }
}

/// Family provider loading conflict details by archive file name.
///
/// Auto-disposes when the comparison panel is closed so expanded payloads never
/// accumulate in memory.
final conflictDetailProvider = AsyncNotifierProvider.autoDispose
    .family<ConflictDetailNotifier, ConflictDetailDto, String>(
      ConflictDetailNotifier.new,
    );

/// Lightweight pointer to a chat that kept merged candidate replies.
@immutable
class ConflictOriginChat {
  const ConflictOriginChat({
    required this.chatId,
    required this.title,
    required this.mergedReplyCount,
    required this.latestOrigin,
  });

  final String chatId;
  final String title;
  final int mergedReplyCount;
  final String latestOrigin;
}

/// Hand-written Riverpod 3.x async notifier scanning recently updated chats for
/// merged candidate replies kept as swipes.
class ConflictOriginChatNotifier
    extends AsyncNotifier<List<ConflictOriginChat>> {
  @override
  Future<List<ConflictOriginChat>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(chatRepositoryProvider);
    List<ChatSummaryDto> chats;
    try {
      chats = await repo.listChats();
    } catch (err) {
      logSilentDiagnostic(
        ref,
        category: 'sync',
        action: 'list_chats_for_conflict_origin',
        detail: '扫描合并候选回复列表失败：${err.runtimeType}',
        outcome: 'error',
      );
      return const <ConflictOriginChat>[];
    }
    if (!ref.mounted) {
      return const <ConflictOriginChat>[];
    }

    final recent = chats.toList(growable: false)
      ..sort((a, b) => b.updatedHlc.compareTo(a.updatedHlc));
    final candidates = recent
        .take(kConflictOriginChatScanLimit)
        .where((c) => c.messageCount > BigInt.zero)
        .toList(growable: false);

    final results = await Future.wait<ConflictOriginChat?>(
      candidates.map((chat) async {
        try {
          final tree = await repo.getChatTree(chat.id);
          var mergedCount = 0;
          String? latestOrigin;
          for (final message in tree.messages) {
            for (final swipe in message.swipes) {
              final origin = swipe.conflictOrigin?.trim();
              if (origin != null && origin.isNotEmpty) {
                mergedCount++;
                latestOrigin = origin;
              }
            }
          }
          if (mergedCount > 0 && latestOrigin != null) {
            return ConflictOriginChat(
              chatId: chat.id,
              title: chat.title.trim().isEmpty ? '未命名对话' : chat.title,
              mergedReplyCount: mergedCount,
              latestOrigin: latestOrigin,
            );
          }
        } catch (err) {
          logSilentDiagnostic(
            ref,
            category: 'sync',
            action: 'scan_conflict_origin_chats',
            detail: '读取对话合并候选回复失败：${err.runtimeType}',
            outcome: 'fallback',
          );
        }
        return null;
      }),
    );
    if (!ref.mounted) {
      return const <ConflictOriginChat>[];
    }
    return results.whereType<ConflictOriginChat>().toList(growable: false);
  }

  /// Reloads the merged candidate reply scan.
  Future<void> refresh() async {
    ref.invalidateSelf();
    await future;
  }
}

/// Provider exposing chats that recently kept merged candidate replies.
final conflictOriginChatsProvider =
    AsyncNotifierProvider<ConflictOriginChatNotifier, List<ConflictOriginChat>>(
      ConflictOriginChatNotifier.new,
    );
