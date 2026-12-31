import 'dart:async';

import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart';
import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/chat.dart' as rust_chat;
import 'package:dusk_tavern/src/rust/api/lifecycle.dart' as rust_lifecycle;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Overridable Rust FFI gateway for chat sessions, message trees, and streaming
/// LLM generation with cooperative cancellation.
abstract class ChatRepository {
  Future<List<ChatSummaryDto>> listChats({String? characterId});

  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  });

  Future<void> deleteChat(String chatId);

  Future<ChatTreeDto> getChatTree(String chatId);

  Stream<ChatStreamEventDto> streamSendMessage(SendMessageRequestDto req);

  Stream<ChatStreamEventDto> streamRegenerateSwipe(RegenerateRequestDto req);

  Future<ChatMessageDto> editMessageContent({
    required String chatId,
    required String msgId,
    required int swipeIndex,
    required String newContent,
  });

  Future<void> deleteMessageSoft({
    required String chatId,
    required String msgId,
  });

  Future<ChatMessageDto> setMessageHidden({
    required String chatId,
    required String msgId,
    required bool hidden,
    bool isGroup = false,
  });

  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  );

  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req);

  Future<void> setActiveBranch({
    required String chatId,
    required String leafMsgId,
  });

  Future<void> setActiveSwipe({
    required String chatId,
    required String msgId,
    required int swipeIndex,
  });

  Future<ChatMetaDto> updateAuthorNote({
    required String chatId,
    required AuthorNoteDto note,
  });

  Future<ChatStorySummaryDto> updateChatSummary({
    required String chatId,
    required bool isGroup,
    required ChatStorySummaryDto summary,
  });

  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req);

  Future<ReasoningOverrideDto?> getChatGenerationOverride(String chatId);

  Future<void> setChatGenerationOverride(
    String chatId,
    ReasoningOverrideDto? overrideDto,
  );

  Future<bool> cancelJob(String jobId);
}

/// Production [ChatRepository] delegating 100% to Rust `dusk_core` via FRB.
class RustChatRepository implements ChatRepository {
  const RustChatRepository();

  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) =>
      rust_chat.listChats(characterId: characterId);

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

  @override
  Future<void> deleteChat(String chatId) =>
      rust_chat.deleteChat(chatId: chatId);

  @override
  Future<ChatTreeDto> getChatTree(String chatId) =>
      rust_chat.getChatTree(chatId: chatId);

  @override
  Stream<ChatStreamEventDto> streamSendMessage(SendMessageRequestDto req) =>
      rust_chat.streamSendMessage(req: req);

  @override
  Stream<ChatStreamEventDto> streamRegenerateSwipe(RegenerateRequestDto req) =>
      rust_chat.streamRegenerateSwipe(req: req);

  @override
  Future<ChatMessageDto> editMessageContent({
    required String chatId,
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) => rust_chat.editMessageContent(
    chatId: chatId,
    msgId: msgId,
    swipeIndex: swipeIndex,
    newContent: newContent,
  );

  @override
  Future<void> deleteMessageSoft({
    required String chatId,
    required String msgId,
  }) => rust_chat.deleteMessageSoft(chatId: chatId, msgId: msgId);

  @override
  Future<ChatMessageDto> setMessageHidden({
    required String chatId,
    required String msgId,
    required bool hidden,
    bool isGroup = false,
  }) => rust_chat.setMessageHidden(
    chatId: chatId,
    msgId: msgId,
    hidden: hidden,
    isGroup: isGroup,
  );

  @override
  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  ) => rust_chat.streamContinueMessage(req: req);

  @override
  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req) =>
      rust_chat.streamImpersonate(req: req);

  @override
  Future<void> setActiveBranch({
    required String chatId,
    required String leafMsgId,
  }) => rust_chat.setActiveBranch(chatId: chatId, leafMsgId: leafMsgId);

  @override
  Future<void> setActiveSwipe({
    required String chatId,
    required String msgId,
    required int swipeIndex,
  }) => rust_chat.setActiveSwipe(
    chatId: chatId,
    msgId: msgId,
    swipeIndex: swipeIndex,
  );

  @override
  Future<ChatMetaDto> updateAuthorNote({
    required String chatId,
    required AuthorNoteDto note,
  }) => rust_chat.updateAuthorNote(chatId: chatId, note: note);

  @override
  Future<ChatStorySummaryDto> updateChatSummary({
    required String chatId,
    required bool isGroup,
    required ChatStorySummaryDto summary,
  }) => rust_chat.updateChatSummary(
    chatId: chatId,
    isGroup: isGroup,
    summary: summary,
  );

  @override
  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req) =>
      rust_chat.streamSummarizeChat(req: req);

  @override
  Future<ReasoningOverrideDto?> getChatGenerationOverride(String chatId) =>
      rust_chat.getChatGenerationOverride(chatId: chatId);

  @override
  Future<void> setChatGenerationOverride(
    String chatId,
    ReasoningOverrideDto? overrideDto,
  ) => rust_chat.setChatGenerationOverride(
    chatId: chatId,
    overrideDto: overrideDto,
  );

  @override
  Future<bool> cancelJob(String jobId) =>
      rust_lifecycle.cancelJob(jobId: jobId);
}

/// Overridable repository provider for chat operations.
final chatRepositoryProvider = Provider<ChatRepository>((ref) {
  return const RustChatRepository();
});

/// UI delta-coalescing throttle interval for SSE streaming updates.
///
/// Defaults to 40ms (within the 32ms-50ms target window) to prevent excessive
/// Markdown re-layout on mid-range Android devices when tokens arrive rapidly.
final chatStreamThrottleDurationProvider = Provider<Duration>((ref) {
  return const Duration(milliseconds: 40);
});

/// Hand-written Riverpod 3.x async notifier backing the chat list screen.
class ChatListNotifier extends AsyncNotifier<List<ChatSummaryDto>> {
  @override
  Future<List<ChatSummaryDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(chatRepositoryProvider);
    return repo.listChats();
  }

  /// Reloads active single-character chat summaries from Rust `local/index.db`.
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
    final repo = ref.read(chatRepositoryProvider);
    final next = await AsyncValue.guard(() => repo.listChats());
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Creates a new chat via Rust and refreshes the chat list.
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) async {
    final repo = ref.read(chatRepositoryProvider);
    final meta = await repo.createChat(
      characterId: characterId,
      personaId: personaId,
      presetId: presetId,
    );
    await refresh();
    return meta;
  }

  /// Soft-deletes a chat session and refreshes the list.
  Future<void> deleteChat(String chatId) async {
    final repo = ref.read(chatRepositoryProvider);
    await repo.deleteChat(chatId);
    await refresh();
    ref.invalidate(chatSessionProvider(chatId));
  }
}

/// Global provider for active single-character chats.
final chatListProvider =
    AsyncNotifierProvider<ChatListNotifier, List<ChatSummaryDto>>(
      ChatListNotifier.new,
    );

/// Switchable branch entry resolved from the chat message tree.
@immutable
class ChatBranchOption {
  const ChatBranchOption({
    required this.branchRootMsgId,
    required this.leafMsgId,
    required this.speakerName,
    required this.role,
    required this.preview,
    required this.isActive,
  });

  final String branchRootMsgId;
  final String leafMsgId;
  final String speakerName;
  final MessageRoleDto role;
  final String preview;
  final bool isActive;
}

/// Precomputed immutable branch lookup indices for O(1) queries during
/// high-frequency 40ms streaming refreshes.
@immutable
class _BranchIndex {
  const _BranchIndex({
    required this.byId,
    required this.siblingBranchesByMsgId,
    required this.leafBranches,
  });

  final Map<String, ChatMessageDto> byId;
  final Map<String, List<ChatBranchOption>> siblingBranchesByMsgId;
  final List<ChatBranchOption> leafBranches;

  factory _BranchIndex.build({
    required List<ChatMessageDto> allMessages,
    required List<ChatMessageDto> activePathMessages,
    required String? activeLeafMsgId,
  }) {
    final byId = <String, ChatMessageDto>{
      for (final msg in allMessages) msg.id: msg,
    };
    final childrenByParent = <String?, List<ChatMessageDto>>{};
    final parentIds = <String>{};
    for (final msg in allMessages) {
      final normalizedParent =
          (msg.parentId == null || msg.parentId!.isEmpty) ? null : msg.parentId;
      childrenByParent
          .putIfAbsent(normalizedParent, () => <ChatMessageDto>[])
          .add(msg);
      if (normalizedParent != null) {
        parentIds.add(normalizedParent);
      }
    }

    final activeIds = <String>{for (final m in activePathMessages) m.id};

    String resolveDescendantLeaf(String startId) {
      final visited = <String>{startId};
      var currentId = startId;
      while (true) {
        final children = childrenByParent[currentId];
        if (children == null || children.isEmpty) {
          return currentId;
        }
        final next = children.last;
        if (!visited.add(next.id)) {
          return currentId;
        }
        currentId = next.id;
      }
    }

    final siblingMap = <String, List<ChatBranchOption>>{};
    for (final group in childrenByParent.values) {
      if (group.length <= 1) {
        continue;
      }
      final options = List<ChatBranchOption>.unmodifiable(
        group.map((sib) {
          final isActive = activeIds.contains(sib.id);
          final resolvedLeaf =
              isActive && activeLeafMsgId != null
                  ? activeLeafMsgId
                  : resolveDescendantLeaf(sib.id);
          return ChatBranchOption(
            branchRootMsgId: sib.id,
            leafMsgId: resolvedLeaf,
            speakerName: sib.speakerName,
            role: sib.role,
            preview: _activeSwipeSnippet(sib),
            isActive: isActive,
          );
        }),
      );
      for (final sib in group) {
        siblingMap[sib.id] = options;
      }
    }

    final leaves = List<ChatBranchOption>.unmodifiable(
      allMessages
          .where((m) => !parentIds.contains(m.id))
          .map(
            (leaf) => ChatBranchOption(
              branchRootMsgId: leaf.id,
              leafMsgId: leaf.id,
              speakerName: leaf.speakerName,
              role: leaf.role,
              preview: _activeSwipeSnippet(leaf),
              isActive: leaf.id == activeLeafMsgId,
            ),
          ),
    );

    return _BranchIndex(
      byId: Map<String, ChatMessageDto>.unmodifiable(byId),
      siblingBranchesByMsgId: Map<String, List<ChatBranchOption>>.unmodifiable(
        siblingMap,
      ),
      leafBranches: leaves,
    );
  }

  /// Grapheme-cluster-safe snippet truncation preserving surrogate pairs/emoji.
  static String _activeSwipeSnippet(ChatMessageDto msg) {
    if (msg.swipes.isEmpty) {
      return '';
    }
    final idx = msg.activeSwipe.clamp(0, msg.swipes.length - 1);
    final raw = msg.swipes[idx].content.trim().replaceAll(RegExp(r'\s+'), ' ');
    final chars = raw.characters;
    if (chars.length <= 60) {
      return raw;
    }
    return '${chars.take(60)}…';
  }
}

/// Immutable state for a single active chat stage (`/chat/:chatId`).
@immutable
class ChatSessionState {
  ChatSessionState({
    required ChatMetaDto meta,
    required List<ChatMessageDto> allMessages,
    required List<ChatMessageDto> activePathMessages,
    required String? activeLeafMsgId,
    bool isStreaming = false,
    bool isImpersonating = false,
    String? activeJobId,
    String? streamingTargetMsgId,
    String? pendingUserContent,
    String? pendingBranchParentId,
    String streamingReasoning = '',
    String streamingContent = '',
    int? lastEstimatedPromptTokens,
    int? lastPromptTokens,
    int? lastCompletionTokens,
    List<String> activatedWorldInfoUids = const <String>[],
    int? trimmedHistoryCount,
    ReasoningOverrideDto? reasoningOverride,
    String? lastBudgetAlertLevel,
    DuskError? lastError,
  }) : this._(
         meta: meta,
         allMessages: allMessages,
         activePathMessages: activePathMessages,
         activeLeafMsgId: activeLeafMsgId,
         isStreaming: isStreaming,
         isImpersonating: isImpersonating,
         activeJobId: activeJobId,
         streamingTargetMsgId: streamingTargetMsgId,
         pendingUserContent: pendingUserContent,
         pendingBranchParentId: pendingBranchParentId,
         streamingReasoning: streamingReasoning,
         streamingContent: streamingContent,
         lastEstimatedPromptTokens: lastEstimatedPromptTokens,
         lastPromptTokens: lastPromptTokens,
         lastCompletionTokens: lastCompletionTokens,
         activatedWorldInfoUids: activatedWorldInfoUids,
         trimmedHistoryCount: trimmedHistoryCount,
         reasoningOverride: reasoningOverride,
         lastBudgetAlertLevel: lastBudgetAlertLevel,
         lastError: lastError,
         branchIndex: _BranchIndex.build(
           allMessages: allMessages,
           activePathMessages: activePathMessages,
           activeLeafMsgId: activeLeafMsgId,
         ),
       );

  const ChatSessionState._({
    required this.meta,
    required this.allMessages,
    required this.activePathMessages,
    required this.activeLeafMsgId,
    this.isStreaming = false,
    this.isImpersonating = false,
    this.activeJobId,
    this.streamingTargetMsgId,
    this.pendingUserContent,
    this.pendingBranchParentId,
    this.streamingReasoning = '',
    this.streamingContent = '',
    this.lastEstimatedPromptTokens,
    this.lastPromptTokens,
    this.lastCompletionTokens,
    this.activatedWorldInfoUids = const <String>[],
    this.trimmedHistoryCount,
    this.reasoningOverride,
    this.lastBudgetAlertLevel,
    this.lastError,
    required _BranchIndex branchIndex,
  }) : _branchIndex = branchIndex;

  final ChatMetaDto meta;
  final List<ChatMessageDto> allMessages;
  final List<ChatMessageDto> activePathMessages;
  final String? activeLeafMsgId;
  final bool isStreaming;
  final bool isImpersonating;
  final String? activeJobId;

  /// Non-null when regenerating an existing assistant message in place; null
  /// when streaming a newly appended assistant reply.
  final String? streamingTargetMsgId;

  /// Optimistic user message shown while streaming a new turn before Rust
  /// persists and reloads the full chat tree.
  final String? pendingUserContent;

  /// Optional fork parent selected via "从此分支" before sending the next turn.
  final String? pendingBranchParentId;

  final String streamingReasoning;
  final String streamingContent;
  final int? lastEstimatedPromptTokens;
  final int? lastPromptTokens;
  final int? lastCompletionTokens;
  final List<String> activatedWorldInfoUids;
  final int? trimmedHistoryCount;
  final ReasoningOverrideDto? reasoningOverride;
  final String? lastBudgetAlertLevel;
  final DuskError? lastError;

  final _BranchIndex _branchIndex;

  static const Object _sentinel = Object();

  factory ChatSessionState.fromTree(
    ChatTreeDto tree, {
    int? lastEstimatedPromptTokens,
    int? lastPromptTokens,
    int? lastCompletionTokens,
    List<String> activatedWorldInfoUids = const <String>[],
    int? trimmedHistoryCount,
    ReasoningOverrideDto? reasoningOverride,
    String? lastBudgetAlertLevel,
    DuskError? lastError,
  }) {
    final byId = <String, ChatMessageDto>{
      for (final msg in tree.messages) msg.id: msg,
    };
    final activePath = <ChatMessageDto>[];
    final seenInPath = <String>{};
    for (final id in tree.activePathIds) {
      if (!seenInPath.add(id)) {
        break;
      }
      final msg = byId[id];
      if (msg != null) {
        activePath.add(msg);
      }
    }
    final immutableAll = List<ChatMessageDto>.unmodifiable(tree.messages);
    final immutablePath = List<ChatMessageDto>.unmodifiable(activePath);
    final index = _BranchIndex.build(
      allMessages: immutableAll,
      activePathMessages: immutablePath,
      activeLeafMsgId: tree.activeLeafMsgId,
    );
    return ChatSessionState._(
      meta: tree.meta,
      allMessages: immutableAll,
      activePathMessages: immutablePath,
      activeLeafMsgId: tree.activeLeafMsgId,
      lastEstimatedPromptTokens: lastEstimatedPromptTokens,
      lastPromptTokens: lastPromptTokens,
      lastCompletionTokens: lastCompletionTokens,
      activatedWorldInfoUids: List<String>.unmodifiable(activatedWorldInfoUids),
      trimmedHistoryCount: trimmedHistoryCount,
      reasoningOverride: reasoningOverride,
      lastBudgetAlertLevel: lastBudgetAlertLevel,
      lastError: lastError,
      branchIndex: index,
    );
  }

  /// Active leaf message node on the current linear path, if any.
  ChatMessageDto? get activeLeafMessage {
    if (activePathMessages.isEmpty) {
      return null;
    }
    return activePathMessages.last;
  }

  /// Finds a message by ID across the entire non-deleted tree in O(1).
  ChatMessageDto? findMessageById(String id) => _branchIndex.byId[id];

  /// Returns sibling branches sharing the same parent as [msgId] in O(1),
  /// or an empty list when [msgId] is not at a fork point.
  List<ChatBranchOption> siblingBranchesFor(String msgId) =>
      _branchIndex.siblingBranchesByMsgId[msgId] ?? const <ChatBranchOption>[];

  /// Returns all leaf branches in the conversation tree in O(1).
  List<ChatBranchOption> allLeafBranches() => _branchIndex.leafBranches;

  /// True when at least one leaf branch exists that is not currently active
  /// (e.g. after regenerating an intermediate historical message).
  bool get hasRecoverableBranches {
    final leaves = _branchIndex.leafBranches;
    return leaves.length > 1 || leaves.any((b) => !b.isActive);
  }

  /// Slices [activePathMessages] up to [parentId] for smooth optimistic
  /// rendering when forking a new branch from a historical node.
  List<ChatMessageDto> pathTruncatedTo(String parentId) {
    final idx = activePathMessages.indexWhere((m) => m.id == parentId);
    if (idx < 0) {
      return activePathMessages;
    }
    return List<ChatMessageDto>.unmodifiable(
      activePathMessages.sublist(0, idx + 1),
    );
  }

  ChatSessionState copyWith({
    ChatMetaDto? meta,
    List<ChatMessageDto>? allMessages,
    List<ChatMessageDto>? activePathMessages,
    Object? activeLeafMsgId = _sentinel,
    bool? isStreaming,
    bool? isImpersonating,
    Object? activeJobId = _sentinel,
    Object? streamingTargetMsgId = _sentinel,
    Object? pendingUserContent = _sentinel,
    Object? pendingBranchParentId = _sentinel,
    String? streamingReasoning,
    String? streamingContent,
    Object? lastEstimatedPromptTokens = _sentinel,
    Object? lastPromptTokens = _sentinel,
    Object? lastCompletionTokens = _sentinel,
    List<String>? activatedWorldInfoUids,
    Object? trimmedHistoryCount = _sentinel,
    Object? reasoningOverride = _sentinel,
    Object? lastBudgetAlertLevel = _sentinel,
    Object? lastError = _sentinel,
  }) {
    final nextAll = allMessages ?? this.allMessages;
    final nextPath = activePathMessages ?? this.activePathMessages;
    final nextLeaf =
        identical(activeLeafMsgId, _sentinel)
            ? this.activeLeafMsgId
            : activeLeafMsgId as String?;
    final treeChanged =
        !identical(nextAll, this.allMessages) ||
        !identical(nextPath, this.activePathMessages) ||
        nextLeaf != this.activeLeafMsgId;

    return ChatSessionState._(
      meta: meta ?? this.meta,
      allMessages: nextAll,
      activePathMessages: nextPath,
      activeLeafMsgId: nextLeaf,
      isStreaming: isStreaming ?? this.isStreaming,
      isImpersonating: isImpersonating ?? this.isImpersonating,
      activeJobId:
          identical(activeJobId, _sentinel)
              ? this.activeJobId
              : activeJobId as String?,
      streamingTargetMsgId:
          identical(streamingTargetMsgId, _sentinel)
              ? this.streamingTargetMsgId
              : streamingTargetMsgId as String?,
      pendingUserContent:
          identical(pendingUserContent, _sentinel)
              ? this.pendingUserContent
              : pendingUserContent as String?,
      pendingBranchParentId:
          identical(pendingBranchParentId, _sentinel)
              ? this.pendingBranchParentId
              : pendingBranchParentId as String?,
      streamingReasoning: streamingReasoning ?? this.streamingReasoning,
      streamingContent: streamingContent ?? this.streamingContent,
      lastEstimatedPromptTokens:
          identical(lastEstimatedPromptTokens, _sentinel)
              ? this.lastEstimatedPromptTokens
              : lastEstimatedPromptTokens as int?,
      lastPromptTokens:
          identical(lastPromptTokens, _sentinel)
              ? this.lastPromptTokens
              : lastPromptTokens as int?,
      lastCompletionTokens:
          identical(lastCompletionTokens, _sentinel)
              ? this.lastCompletionTokens
              : lastCompletionTokens as int?,
      activatedWorldInfoUids:
          activatedWorldInfoUids ?? this.activatedWorldInfoUids,
      trimmedHistoryCount:
          identical(trimmedHistoryCount, _sentinel)
              ? this.trimmedHistoryCount
              : trimmedHistoryCount as int?,
      reasoningOverride:
          identical(reasoningOverride, _sentinel)
              ? this.reasoningOverride
              : reasoningOverride as ReasoningOverrideDto?,
      lastBudgetAlertLevel:
          identical(lastBudgetAlertLevel, _sentinel)
              ? this.lastBudgetAlertLevel
              : lastBudgetAlertLevel as String?,
      lastError:
          identical(lastError, _sentinel)
              ? this.lastError
              : lastError as DuskError?,
      branchIndex:
          treeChanged
              ? _BranchIndex.build(
                allMessages: nextAll,
                activePathMessages: nextPath,
                activeLeafMsgId: nextLeaf,
              )
              : _branchIndex,
    );
  }
}

/// Hand-written Riverpod 3.x `.family` notifier orchestrating a single chat
/// session with throttled SSE streaming, cooperative cancellation, swipes,
/// branching, message editing/soft-deletion, and Author's Note updates.
class ChatSessionNotifier extends AsyncNotifier<ChatSessionState> {
  ChatSessionNotifier(this.chatId);

  final String chatId;

  StreamSubscription<ChatStreamEventDto>? _streamSub;
  Timer? _flushTimer;
  Completer<void>? _activeCompleter;
  ChatRepository? _activeRepoForDispose;
  String? _activeJobIdForDispose;
  final StringBuffer _pendingReasoning = StringBuffer();
  final StringBuffer _pendingContent = StringBuffer();
  bool _isStartingTurn = false;
  bool _cancelRequestedBeforeJobId = false;

  @override
  Future<ChatSessionState> build() async {
    ref.onDispose(() => _disposeStreamResources(cancelActiveJob: true));
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(chatRepositoryProvider);
    final tree = await repo.getChatTree(chatId);
    ReasoningOverrideDto? overrideDto;
    try {
      overrideDto = await repo.getChatGenerationOverride(chatId);
    } catch (_) {
      overrideDto = null;
    }
    return ChatSessionState.fromTree(tree, reasoningOverride: overrideDto);
  }

  void _disposeStreamResources({bool cancelActiveJob = false}) {
    _flushTimer?.cancel();
    _flushTimer = null;
    _streamSub?.cancel();
    _streamSub = null;
    _pendingReasoning.clear();
    _pendingContent.clear();

    final repoToCancel = _activeRepoForDispose;
    final jobIdToCancel = _activeJobIdForDispose;
    _activeRepoForDispose = null;
    _activeJobIdForDispose = null;
    if (cancelActiveJob &&
        repoToCancel != null &&
        jobIdToCancel != null &&
        jobIdToCancel.isNotEmpty) {
      unawaited(repoToCancel.cancelJob(jobIdToCancel).catchError((_) => false));
    }

    if (cancelActiveJob) {
      _cancelActiveSummaryInternal();
    }

    final pendingCompleter = _activeCompleter;
    _activeCompleter = null;
    if (pendingCompleter != null && !pendingCompleter.isCompleted) {
      pendingCompleter.complete();
    }
    _isStartingTurn = false;
    _cancelRequestedBeforeJobId = false;
  }

  ChatSessionState? get _currentData => switch (state) {
    AsyncData(:final value) => value,
    _ => null,
  };

  /// Reloads the authoritative chat tree from Rust storage.
  Future<void> refresh() async {
    final prev = _currentData;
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
    final repo = ref.read(chatRepositoryProvider);
    final next = await AsyncValue.guard(() async {
      final results = await Future.wait<Object?>(<Future<Object?>>[
        repo.getChatTree(chatId),
        repo.getChatGenerationOverride(chatId),
      ]);
      final tree = results[0]! as ChatTreeDto;
      final overrideVal = results[1] as ReasoningOverrideDto?;
      return ChatSessionState.fromTree(
        tree,
        lastEstimatedPromptTokens: prev?.lastEstimatedPromptTokens,
        lastPromptTokens: prev?.lastPromptTokens,
        lastCompletionTokens: prev?.lastCompletionTokens,
        activatedWorldInfoUids:
            prev?.activatedWorldInfoUids ?? const <String>[],
        trimmedHistoryCount: prev?.trimmedHistoryCount,
        reasoningOverride: overrideVal ?? prev?.reasoningOverride,
        lastBudgetAlertLevel: prev?.lastBudgetAlertLevel,
      );
    });
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Selects (or clears) a fork parent message for the next user message.
  void setPendingBranchParent(String? msgId) {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    state = AsyncData(current.copyWith(pendingBranchParentId: msgId));
  }

  /// Updates and persists the per-chat reasoning override in `local/view_state.json`.
  Future<void> setReasoningOverride(ReasoningOverrideDto? next) async {
    final current = _currentData;
    if (current == null) {
      return;
    }
    state = AsyncData(current.copyWith(reasoningOverride: next));
    try {
      await ref
          .read(chatRepositoryProvider)
          .setChatGenerationOverride(chatId, next);
    } catch (_) {
      // Non-fatal persistence failure; in-memory choice remains active.
    }
  }

  /// Dismisses the current non-fatal chat error banner.
  void clearError() {
    final current = _currentData;
    if (current == null) {
      return;
    }
    state = AsyncData(current.copyWith(lastError: null));
  }

  /// Appends a user message and streams an assistant reply from Rust.
  ///
  /// Returns `true` when the message was accepted and streaming began (invoking
  /// [onAccepted] right before streaming starts so the caller can clear the
  /// composer safely without losing drafts on pre-flight failure).
  ///
  /// API keys are read transiently from [CredentialStore] right before invoking
  /// FFI and are NEVER stored in [ChatSessionState], logs, or `vault/`.
  Future<bool> sendMessage(String text, {VoidCallback? onAccepted}) async {
    final trimmed = text.trim();
    final initial = _currentData;
    if (trimmed.isEmpty ||
        initial == null ||
        initial.isStreaming ||
        _isStartingTurn) {
      return false;
    }

    _isStartingTurn = true;
    _cancelRequestedBeforeJobId = false;

    final (ProviderProfile, String)? resolved;
    try {
      resolved = await _resolveActiveProviderCredentials();
    } catch (_) {
      _isStartingTurn = false;
      if (ref.mounted) {
        final latest = _currentData;
        if (latest != null) {
          state = AsyncData(
            latest.copyWith(
              lastError: const DuskError(
                code: DuskErrorCode.ioFailure,
                messageKey: 'error.security.credential_read_failed',
                detail: '无法读取已保存的 API 密钥，请重新保存配置后再试。',
                retryable: true,
              ),
            ),
          );
        }
      }
      return false;
    }

    if (!ref.mounted) {
      _isStartingTurn = false;
      return false;
    }

    final latest = _currentData;
    if (latest == null || latest.isStreaming) {
      _isStartingTurn = false;
      return false;
    }

    if (_cancelRequestedBeforeJobId) {
      _isStartingTurn = false;
      _cancelRequestedBeforeJobId = false;
      return false;
    }

    if (resolved == null) {
      _isStartingTurn = false;
      state = AsyncData(
        latest.copyWith(
          lastError: const DuskError(
            code: DuskErrorCode.invalidInput,
            messageKey: 'error.provider.not_configured',
            detail: '请先前往「设置 → 模型与 API 配置」添加默认模型服务。',
            retryable: false,
          ),
        ),
      );
      return false;
    }

    final (profile, transientApiKey) = resolved;
    final forkParentId = latest.pendingBranchParentId;
    final optimisticPath =
        forkParentId == null
            ? latest.activePathMessages
            : latest.pathTruncatedTo(forkParentId);

    final request = SendMessageRequestDto(
      chatId: chatId,
      userContent: trimmed,
      parentMsgId: forkParentId,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
      reasoningOverride: latest.reasoningOverride,
    );

    onAccepted?.call();

    await _runStreamingTurn(
      initialState: latest.copyWith(
        activePathMessages: optimisticPath,
        isStreaming: true,
        activeJobId: null,
        streamingTargetMsgId: null,
        pendingUserContent: trimmed,
        pendingBranchParentId: null,
        streamingReasoning: '',
        streamingContent: '',
        lastError: null,
      ),
      openStream: (repo) => repo.streamSendMessage(request),
    );
    return true;
  }

  /// Cooperatively cancels the active Rust LLM streaming job.
  Future<void> stopGeneration() async {
    final current = _currentData;
    if (_isStartingTurn && (current == null || !current.isStreaming)) {
      _cancelRequestedBeforeJobId = true;
      return;
    }
    if (current == null || !current.isStreaming) {
      return;
    }
    final jobId = current.activeJobId;
    if (jobId == null || jobId.isEmpty) {
      _cancelRequestedBeforeJobId = true;
      return;
    }
    final repo = ref.read(chatRepositoryProvider);
    try {
      await repo.cancelJob(jobId);
    } catch (_) {
      // Best-effort cancellation; stream teardown will still converge state.
    }
  }

  /// Regenerates a new swipe for an assistant message, or retries generation
  /// when the active leaf is a trailing user message (`targetMsgId == null`).
  Future<bool> regenerateLast({String? targetMsgId}) async {
    final initial = _currentData;
    if (initial == null || initial.isStreaming || _isStartingTurn) {
      return false;
    }

    String? resolvedTarget = targetMsgId;
    if (resolvedTarget == null) {
      final leaf = initial.activeLeafMessage;
      if (leaf == null) {
        return false;
      }
      if (leaf.role == MessageRoleDto.assistant) {
        resolvedTarget = leaf.id;
      } else if (leaf.role == MessageRoleDto.user) {
        resolvedTarget = null;
      } else {
        return false;
      }
    }

    _isStartingTurn = true;
    _cancelRequestedBeforeJobId = false;

    final (ProviderProfile, String)? resolved;
    try {
      resolved = await _resolveActiveProviderCredentials();
    } catch (_) {
      _isStartingTurn = false;
      if (ref.mounted) {
        final latest = _currentData;
        if (latest != null) {
          state = AsyncData(
            latest.copyWith(
              lastError: const DuskError(
                code: DuskErrorCode.ioFailure,
                messageKey: 'error.security.credential_read_failed',
                detail: '无法读取已保存的 API 密钥，请重新保存配置后再试。',
                retryable: true,
              ),
            ),
          );
        }
      }
      return false;
    }

    if (!ref.mounted) {
      _isStartingTurn = false;
      return false;
    }

    final latest = _currentData;
    if (latest == null || latest.isStreaming) {
      _isStartingTurn = false;
      return false;
    }

    if (_cancelRequestedBeforeJobId) {
      _isStartingTurn = false;
      _cancelRequestedBeforeJobId = false;
      return false;
    }

    if (resolved == null) {
      _isStartingTurn = false;
      state = AsyncData(
        latest.copyWith(
          lastError: const DuskError(
            code: DuskErrorCode.invalidInput,
            messageKey: 'error.provider.not_configured',
            detail: '请先前往「设置 → 模型与 API 配置」添加默认模型服务。',
            retryable: false,
          ),
        ),
      );
      return false;
    }

    final (profile, transientApiKey) = resolved;
    final request = RegenerateRequestDto(
      chatId: chatId,
      targetMsgId: resolvedTarget,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
      reasoningOverride: latest.reasoningOverride,
    );

    await _runStreamingTurn(
      initialState: latest.copyWith(
        isStreaming: true,
        isImpersonating: false,
        activeJobId: null,
        streamingTargetMsgId: resolvedTarget,
        pendingUserContent: null,
        streamingReasoning: '',
        streamingContent: '',
        lastError: null,
      ),
      openStream: (repo) => repo.streamRegenerateSwipe(request),
    );
    return true;
  }

  /// Toggles whether [msgId] is hidden from LLM prompts and World Info scanning.
  Future<void> toggleMessageHidden(String msgId, bool hidden) async {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    try {
      final repo = ref.read(chatRepositoryProvider);
      await repo.setMessageHidden(
        chatId: chatId,
        msgId: msgId,
        hidden: hidden,
        isGroup: false,
      );
      if (!ref.mounted) {
        return;
      }
      await _reloadTreeKeepingDiagnostics();
      ref.read(syncControllerProvider.notifier).schedulePostReplySync();
    } catch (error) {
      _setActionError(error, 'error.chat.toggle_hidden_failed');
    }
  }

  /// Continues generating from the end of an assistant message and saves the
  /// merged output as a new swipe candidate (keeping the original swipe intact).
  Future<bool> continueMessage({String? targetMsgId}) async {
    final initial = _currentData;
    if (initial == null || initial.isStreaming || _isStartingTurn) {
      return false;
    }

    final target =
        targetMsgId != null
            ? initial.findMessageById(targetMsgId)
            : initial.activeLeafMessage;
    if (target == null ||
        target.role != MessageRoleDto.assistant ||
        target.isHidden ||
        target.swipes.isEmpty) {
      return false;
    }

    _isStartingTurn = true;
    _cancelRequestedBeforeJobId = false;

    final (ProviderProfile, String)? resolved;
    try {
      resolved = await _resolveActiveProviderCredentials();
    } catch (_) {
      _isStartingTurn = false;
      if (ref.mounted) {
        final latest = _currentData;
        if (latest != null) {
          state = AsyncData(
            latest.copyWith(
              lastError: const DuskError(
                code: DuskErrorCode.ioFailure,
                messageKey: 'error.security.credential_read_failed',
                detail: '无法读取已保存的 API 密钥，请重新保存配置后再试。',
                retryable: true,
              ),
            ),
          );
        }
      }
      return false;
    }

    if (!ref.mounted) {
      _isStartingTurn = false;
      return false;
    }

    final latest = _currentData;
    if (latest == null || latest.isStreaming) {
      _isStartingTurn = false;
      return false;
    }

    if (_cancelRequestedBeforeJobId) {
      _isStartingTurn = false;
      _cancelRequestedBeforeJobId = false;
      return false;
    }

    if (resolved == null) {
      _isStartingTurn = false;
      state = AsyncData(
        latest.copyWith(
          lastError: const DuskError(
            code: DuskErrorCode.invalidInput,
            messageKey: 'error.provider.not_configured',
            detail: '请先前往「设置 → 模型与 API 配置」添加默认模型服务。',
            retryable: false,
          ),
        ),
      );
      return false;
    }

    final latestTarget =
        targetMsgId != null
            ? latest.findMessageById(targetMsgId)
            : latest.activeLeafMessage;
    if (latestTarget == null ||
        latestTarget.role != MessageRoleDto.assistant ||
        latestTarget.isHidden ||
        latestTarget.swipes.isEmpty) {
      _isStartingTurn = false;
      return false;
    }

    final safeIdx = latestTarget.activeSwipe.clamp(
      0,
      latestTarget.swipes.length - 1,
    );
    final baseSwipe = latestTarget.swipes[safeIdx];
    final (profile, transientApiKey) = resolved;
    final request = ContinueMessageRequestDto(
      chatId: chatId,
      isGroup: false,
      targetMsgId: latestTarget.id,
      baseSwipeIndex: safeIdx,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
      reasoningOverride: latest.reasoningOverride,
    );

    await _runStreamingTurn(
      initialState: latest.copyWith(
        isStreaming: true,
        isImpersonating: false,
        activeJobId: null,
        streamingTargetMsgId: latestTarget.id,
        pendingUserContent: null,
        streamingReasoning: baseSwipe.reasoning ?? '',
        streamingContent: baseSwipe.content,
        lastError: null,
      ),
      openStream: (repo) => repo.streamContinueMessage(request),
    );
    return true;
  }

  /// Streams a drafted user reply directly into the composer via [onDraftUpdated]
  /// without persisting any message node.
  Future<bool> impersonate({
    String? draftHint,
    required ValueChanged<String> onDraftUpdated,
  }) async {
    final initial = _currentData;
    if (initial == null || initial.isStreaming || _isStartingTurn) {
      return false;
    }

    _isStartingTurn = true;
    _cancelRequestedBeforeJobId = false;

    final (ProviderProfile, String)? resolved;
    try {
      resolved = await _resolveActiveProviderCredentials();
    } catch (_) {
      _isStartingTurn = false;
      if (ref.mounted) {
        final latest = _currentData;
        if (latest != null) {
          state = AsyncData(
            latest.copyWith(
              lastError: const DuskError(
                code: DuskErrorCode.ioFailure,
                messageKey: 'error.security.credential_read_failed',
                detail: '无法读取已保存的 API 密钥，请重新保存配置后再试。',
                retryable: true,
              ),
            ),
          );
        }
      }
      return false;
    }

    if (!ref.mounted) {
      _isStartingTurn = false;
      return false;
    }

    final latest = _currentData;
    if (latest == null || latest.isStreaming) {
      _isStartingTurn = false;
      return false;
    }

    if (_cancelRequestedBeforeJobId) {
      _isStartingTurn = false;
      _cancelRequestedBeforeJobId = false;
      return false;
    }

    if (resolved == null) {
      _isStartingTurn = false;
      state = AsyncData(
        latest.copyWith(
          lastError: const DuskError(
            code: DuskErrorCode.invalidInput,
            messageKey: 'error.provider.not_configured',
            detail: '请先前往「设置 → 模型与 API 配置」添加默认模型服务。',
            retryable: false,
          ),
        ),
      );
      return false;
    }

    final (profile, transientApiKey) = resolved;
    final trimmedHint = draftHint?.trim();
    final request = ImpersonateRequestDto(
      chatId: chatId,
      isGroup: false,
      draftHint:
          (trimmedHint == null || trimmedHint.isEmpty) ? null : trimmedHint,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
      reasoningOverride: latest.reasoningOverride,
    );

    _disposeStreamResources();
    _isStartingTurn = false;
    final completer = Completer<void>();
    _activeCompleter = completer;
    state = AsyncData(
      latest.copyWith(
        isStreaming: true,
        isImpersonating: true,
        activeJobId: null,
        streamingTargetMsgId: null,
        pendingUserContent: null,
        streamingReasoning: '',
        streamingContent: '',
        lastError: null,
      ),
    );

    final repo = ref.read(chatRepositoryProvider);
    _activeRepoForDispose = repo;
    final draftBuffer = StringBuffer();
    DuskError? streamError;
    String? budgetAlertLevel;

    void finishImpersonate() {
      _flushTimer?.cancel();
      _flushTimer = null;
      _streamSub = null;
      _activeRepoForDispose = null;
      _activeJobIdForDispose = null;
      _cancelRequestedBeforeJobId = false;

      if (ref.mounted) {
        final cur = _currentData;
        if (cur != null) {
          state = AsyncData(
            cur.copyWith(
              isStreaming: false,
              isImpersonating: false,
              activeJobId: null,
              lastBudgetAlertLevel:
                  budgetAlertLevel ?? cur.lastBudgetAlertLevel,
              lastError: streamError,
            ),
          );
        }
        ref.invalidate(usageSummaryProvider);
        ref.invalidate(chatUsageProvider(chatId));
      }
      if (identical(_activeCompleter, completer)) {
        _activeCompleter = null;
      }
      if (!completer.isCompleted) {
        completer.complete();
      }
    }

    try {
      _streamSub = repo
          .streamImpersonate(request)
          .listen(
            (event) {
              if (!ref.mounted) {
                return;
              }
              switch (event.kind) {
                case ChatStreamEventKindDto.started:
                  _activeJobIdForDispose = event.jobId;
                  final cur = _currentData;
                  if (cur != null) {
                    state = AsyncData(cur.copyWith(activeJobId: event.jobId));
                  }
                  if (_cancelRequestedBeforeJobId && event.jobId.isNotEmpty) {
                    _cancelRequestedBeforeJobId = false;
                    unawaited(
                      repo.cancelJob(event.jobId).catchError((_) => false),
                    );
                  }
                case ChatStreamEventKindDto.contentDelta:
                  final delta = event.delta;
                  if (delta != null && delta.isNotEmpty) {
                    draftBuffer.write(delta);
                    onDraftUpdated(draftBuffer.toString());
                  }
                case ChatStreamEventKindDto.reasoningDelta:
                  break;
                case ChatStreamEventKindDto.usage:
                case ChatStreamEventKindDto.done:
                  budgetAlertLevel = event.budgetAlertLevel ?? budgetAlertLevel;
                case ChatStreamEventKindDto.error:
                  streamError =
                      event.error ??
                      const DuskError(
                        code: DuskErrorCode.internalError,
                        messageKey: 'error.chat.stream_error',
                        detail: '代写草稿中断，请稍后重试。',
                        retryable: true,
                      );
              }
            },
            onError: (Object error, StackTrace _) {
              streamError =
                  error is DuskError
                      ? error
                      : DuskError(
                        code: DuskErrorCode.internalError,
                        messageKey: 'error.chat.stream_error',
                        detail: error.toString(),
                        retryable: true,
                      );
              finishImpersonate();
            },
            onDone: finishImpersonate,
            cancelOnError: true,
          );
    } catch (error) {
      streamError =
          error is DuskError
              ? error
              : DuskError(
                code: DuskErrorCode.internalError,
                messageKey: 'error.chat.stream_open_failed',
                detail: error.toString(),
                retryable: true,
              );
      finishImpersonate();
    }

    await completer.future;
    return true;
  }

  /// Edits a specific swipe's text content via Rust and reloads the chat tree.
  Future<void> editMessage({
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) async {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    final repo = ref.read(chatRepositoryProvider);
    await repo.editMessageContent(
      chatId: chatId,
      msgId: msgId,
      swipeIndex: swipeIndex,
      newContent: newContent,
    );
    if (!ref.mounted) {
      return;
    }
    await _reloadTreeKeepingDiagnostics();
    ref.invalidate(chatListProvider);
  }

  /// Soft-deletes a message node via Rust and reloads the re-anchored tree.
  Future<void> deleteMessage(String msgId) async {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    final repo = ref.read(chatRepositoryProvider);
    await repo.deleteMessageSoft(chatId: chatId, msgId: msgId);
    if (!ref.mounted) {
      return;
    }
    await _reloadTreeKeepingDiagnostics();
    ref.invalidate(chatListProvider);
  }

  /// Switches the active swipe index of [msgId] in `local/view_state.json`.
  Future<void> switchSwipe(String msgId, int index) async {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    try {
      final repo = ref.read(chatRepositoryProvider);
      await repo.setActiveSwipe(
        chatId: chatId,
        msgId: msgId,
        swipeIndex: index,
      );
      if (!ref.mounted) {
        return;
      }
      await _reloadTreeKeepingDiagnostics();
    } catch (error) {
      _setActionError(error, 'error.chat.switch_swipe_failed');
    }
  }

  /// Switches the active conversation branch leaf in `local/view_state.json`.
  Future<void> switchBranch(String leafMsgId) async {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    try {
      final repo = ref.read(chatRepositoryProvider);
      await repo.setActiveBranch(chatId: chatId, leafMsgId: leafMsgId);
      if (!ref.mounted) {
        return;
      }
      await _reloadTreeKeepingDiagnostics();
    } catch (error) {
      _setActionError(error, 'error.chat.switch_branch_failed');
    }
  }

  void _setActionError(Object error, String fallbackMessageKey) {
    if (!ref.mounted) {
      return;
    }
    final latest = _currentData;
    if (latest == null) {
      return;
    }
    final duskError =
        error is DuskError
            ? error
            : DuskError(
              code: DuskErrorCode.internalError,
              messageKey: fallbackMessageKey,
              detail: error.toString(),
              retryable: false,
            );
    state = AsyncData(latest.copyWith(lastError: duskError));
  }

  /// Persists the chat's Author's Note to `vault/chats/<chatId>/meta.json`.
  Future<ChatMetaDto> saveAuthorNote(AuthorNoteDto note) async {
    final repo = ref.read(chatRepositoryProvider);
    final updatedMeta = await repo.updateAuthorNote(chatId: chatId, note: note);
    if (ref.mounted) {
      final current = _currentData;
      if (current != null) {
        state = AsyncData(current.copyWith(meta: updatedMeta));
      }
    }
    return updatedMeta;
  }

  bool _isAutoSummarizing = false;
  int _summaryGenerationToken = 0;
  String? _activeSummaryJobId;
  ChatRepository? _summaryRepoForDispose;

  void _cancelActiveSummaryInternal() {
    _summaryGenerationToken++;
    final repo = _summaryRepoForDispose;
    final jobId = _activeSummaryJobId;
    _summaryRepoForDispose = null;
    _activeSummaryJobId = null;
    if (repo != null && jobId != null && jobId.isNotEmpty) {
      unawaited(repo.cancelJob(jobId).catchError((_) => false));
    }
  }

  /// Persists the chat's rolling story summary configuration and text.
  Future<ChatStorySummaryDto> saveStorySummary(
    ChatStorySummaryDto summary,
  ) async {
    // Cancel any in-flight background auto-summary so it cannot overwrite the
    // user's explicit manual save.
    _cancelActiveSummaryInternal();
    final repo = ref.read(chatRepositoryProvider);
    final saved = await repo.updateChatSummary(
      chatId: chatId,
      isGroup: false,
      summary: summary,
    );
    if (ref.mounted) {
      await _reloadTreeKeepingDiagnostics();
      ref.read(syncControllerProvider.notifier).schedulePostReplySync();
    }
    return saved;
  }

  /// Resolves credentials for an optional auxiliary provider profile, falling
  /// back to the active default provider profile. Only applies [auxModelId]
  /// when [auxProviderProfileId] matched an existing auxiliary profile.
  Future<(ProviderProfile, String, String)?> resolveSummaryCredentials({
    String? auxProviderProfileId,
    String? auxModelId,
  }) async {
    final store = ref.read(credentialStoreProvider);
    ProviderProfile? chosen;
    var matchedAuxProfile = false;
    final trimmedProfileId = auxProviderProfileId?.trim();
    if (trimmedProfileId != null && trimmedProfileId.isNotEmpty) {
      final profiles = await store.listProfiles();
      for (final p in profiles) {
        if (p.id == trimmedProfileId) {
          chosen = p;
          matchedAuxProfile = true;
          break;
        }
      }
    }
    chosen ??= await store.getDefaultProfile();
    if (chosen == null) {
      return null;
    }
    final secret = await store.readApiKey(chosen.id) ?? '';
    final trimmedModel = auxModelId?.trim();
    final effectiveModel =
        (matchedAuxProfile && trimmedModel != null && trimmedModel.isNotEmpty)
            ? trimmedModel
            : chosen.defaultModelId;
    return (chosen, secret, effectiveModel);
  }

  /// Streams an incremental or full story summary and reloads the updated tree,
  /// returning the authoritative persisted [ChatStorySummaryDto] on success or
  /// `null` when failed/cancelled.
  Future<ChatStorySummaryDto?> runSummarizeChat({
    required bool incremental,
    String? auxProviderProfileId,
    String? auxModelId,
    required ValueChanged<String> onPartialText,
    ValueChanged<String>? onJobStarted,
    ValueChanged<String>? onErrorMessage,
  }) async {
    _cancelActiveSummaryInternal();
    final myToken = _summaryGenerationToken;

    final (ProviderProfile, String, String)? resolved;
    try {
      resolved = await resolveSummaryCredentials(
        auxProviderProfileId: auxProviderProfileId,
        auxModelId: auxModelId,
      );
    } catch (error) {
      onErrorMessage?.call(
        formatUserFriendlyError(error, fallback: '无法读取已保存的模型密钥，请检查模型配置后重试。'),
      );
      return null;
    }

    if (!ref.mounted || myToken != _summaryGenerationToken) {
      return null;
    }
    if (resolved == null) {
      onErrorMessage?.call('请先前往「设置 → 模型与 API 配置」添加默认模型服务。');
      return null;
    }

    final (profile, transientApiKey, modelId) = resolved;
    final req = SummarizeChatRequestDto(
      chatId: chatId,
      isGroup: false,
      incremental: incremental,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: modelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
    );
    final repo = ref.read(chatRepositoryProvider);
    _summaryRepoForDispose = repo;
    final buf = StringBuffer();
    DuskError? streamErr;
    try {
      await for (final event in repo.streamSummarizeChat(req)) {
        if (!ref.mounted || myToken != _summaryGenerationToken) {
          if (event.jobId.isNotEmpty) {
            unawaited(repo.cancelJob(event.jobId).catchError((_) => false));
          }
          return null;
        }
        switch (event.kind) {
          case ChatStreamEventKindDto.started:
            if (event.jobId.isNotEmpty) {
              _activeSummaryJobId = event.jobId;
              onJobStarted?.call(event.jobId);
            }
          case ChatStreamEventKindDto.contentDelta:
            final delta = event.delta;
            if (delta != null && delta.isNotEmpty) {
              buf.write(delta);
              onPartialText(buf.toString());
            }
          case ChatStreamEventKindDto.reasoningDelta:
          case ChatStreamEventKindDto.usage:
          case ChatStreamEventKindDto.done:
            break;
          case ChatStreamEventKindDto.error:
            streamErr = event.error;
        }
      }
    } catch (error) {
      if (ref.mounted && myToken == _summaryGenerationToken) {
        onErrorMessage?.call(
          formatUserFriendlyError(error, fallback: '生成剧情摘要时遇到问题，请稍后重试。'),
        );
      }
      return null;
    } finally {
      if (myToken == _summaryGenerationToken) {
        _activeSummaryJobId = null;
        _summaryRepoForDispose = null;
      }
    }

    if (!ref.mounted || myToken != _summaryGenerationToken) {
      return null;
    }
    if (streamErr != null) {
      onErrorMessage?.call(formatChatError(streamErr));
      return null;
    }
    await _reloadTreeKeepingDiagnostics();
    if (!ref.mounted) {
      return null;
    }
    ref.invalidate(usageSummaryProvider);
    ref.invalidate(chatUsageProvider(chatId));
    ref.read(syncControllerProvider.notifier).schedulePostReplySync();
    return _currentData?.meta.summary;
  }

  /// Cancels an in-flight summary job by its Rust job ID.
  Future<void> cancelSummaryJob(String jobId) async {
    if (jobId.isEmpty) {
      return;
    }
    if (_activeSummaryJobId == jobId) {
      _activeSummaryJobId = null;
    }
    try {
      await ref.read(chatRepositoryProvider).cancelJob(jobId);
    } catch (_) {}
  }

  void _maybeTriggerAutoSummary(ChatSessionState session) {
    final summary = session.meta.summary;
    if (!summary.enabled ||
        summary.autoEveryNTurns <= 0 ||
        _isAutoSummarizing ||
        _activeSummaryJobId != null) {
      return;
    }
    final activePath = session.activePathMessages;
    final anchorId = summary.coveredUntilMsgId?.trim();
    int uncoveredVisible = 0;
    if (anchorId == null || anchorId.isEmpty) {
      uncoveredVisible = activePath.where((m) => !m.isHidden).length;
    } else {
      final anchorIdx = activePath.indexWhere((m) => m.id == anchorId);
      if (anchorIdx < 0) {
        // Anchor lies on another branch; do not auto-overwrite without user action.
        return;
      }
      uncoveredVisible =
          activePath.sublist(anchorIdx + 1).where((m) => !m.isHidden).length;
    }
    if (uncoveredVisible < summary.autoEveryNTurns) {
      return;
    }
    _isAutoSummarizing = true;
    unawaited(
      runSummarizeChat(
        incremental: true,
        auxProviderProfileId: summary.auxProviderProfileId,
        auxModelId: summary.auxModelId,
        onPartialText: (_) {},
        onErrorMessage: (err) {
          if (ref.mounted) {
            logSilentDiagnostic(
              ref,
              category: 'chat',
              action: 'auto_summary_failed',
              detail: err,
            );
          }
        },
      ).whenComplete(() {
        _isAutoSummarizing = false;
      }),
    );
  }

  Future<(ProviderProfile, String)?> _resolveActiveProviderCredentials() async {
    final store = ref.read(credentialStoreProvider);
    final profile = await store.getDefaultProfile();
    if (profile == null) {
      return null;
    }
    final secret = await store.readApiKey(profile.id) ?? '';
    return (profile, secret);
  }

  Future<void> _runStreamingTurn({
    required ChatSessionState initialState,
    required Stream<ChatStreamEventDto> Function(ChatRepository repo)
    openStream,
  }) async {
    _disposeStreamResources();
    _isStartingTurn = false;
    final completer = Completer<void>();
    _activeCompleter = completer;
    state = AsyncData(initialState);

    final repo = ref.read(chatRepositoryProvider);
    _activeRepoForDispose = repo;
    final throttle = ref.read(chatStreamThrottleDurationProvider);

    DuskError? streamError;
    int? estimatedPromptTokens = initialState.lastEstimatedPromptTokens;
    int? promptTokens = initialState.lastPromptTokens;
    int? completionTokens = initialState.lastCompletionTokens;
    List<String> activatedWi = initialState.activatedWorldInfoUids;
    int? trimmedHistoryCount = initialState.trimmedHistoryCount;
    String? budgetAlertLevel;

    void flushPendingBuffers() {
      _flushTimer?.cancel();
      _flushTimer = null;
      if (!ref.mounted) {
        _pendingReasoning.clear();
        _pendingContent.clear();
        return;
      }
      if (_pendingReasoning.isEmpty && _pendingContent.isEmpty) {
        return;
      }
      final reasoningChunk = _pendingReasoning.toString();
      final contentChunk = _pendingContent.toString();
      _pendingReasoning.clear();
      _pendingContent.clear();

      final latest = _currentData;
      if (latest == null) {
        return;
      }
      state = AsyncData(
        latest.copyWith(
          streamingReasoning: latest.streamingReasoning + reasoningChunk,
          streamingContent: latest.streamingContent + contentChunk,
        ),
      );
    }

    void scheduleFlush() {
      if (_flushTimer?.isActive ?? false) {
        return;
      }
      if (throttle <= Duration.zero) {
        flushPendingBuffers();
        return;
      }
      _flushTimer = Timer(throttle, flushPendingBuffers);
    }

    Future<void> finishStream() async {
      flushPendingBuffers();
      _flushTimer?.cancel();
      _flushTimer = null;
      _streamSub = null;
      _activeRepoForDispose = null;
      _activeJobIdForDispose = null;
      _cancelRequestedBeforeJobId = false;

      if (!ref.mounted) {
        if (!completer.isCompleted) {
          completer.complete();
        }
        return;
      }
      try {
        final tree = await repo.getChatTree(chatId);
        if (ref.mounted) {
          final latestOverride =
              _currentData?.reasoningOverride ?? initialState.reasoningOverride;
          state = AsyncData(
            ChatSessionState.fromTree(
              tree,
              lastEstimatedPromptTokens: estimatedPromptTokens,
              lastPromptTokens: promptTokens,
              lastCompletionTokens: completionTokens,
              activatedWorldInfoUids: activatedWi,
              trimmedHistoryCount: trimmedHistoryCount,
              reasoningOverride: latestOverride,
              lastBudgetAlertLevel: budgetAlertLevel,
              lastError: streamError,
            ),
          );
          ref.invalidate(chatListProvider);
          ref.invalidate(usageSummaryProvider);
          ref.invalidate(chatUsageProvider(chatId));
          if (streamError == null) {
            ref.read(syncControllerProvider.notifier).schedulePostReplySync();
            final updatedState = _currentData;
            if (updatedState != null) {
              _maybeTriggerAutoSummary(updatedState);
            }
          }
        }
      } catch (error) {
        if (ref.mounted) {
          final latest = _currentData;
          if (latest != null) {
            state = AsyncData(
              latest.copyWith(
                isStreaming: false,
                activeJobId: null,
                streamingTargetMsgId: null,
                pendingUserContent: null,
                lastError:
                    streamError ??
                    (error is DuskError
                        ? error
                        : DuskError(
                          code: DuskErrorCode.internalError,
                          messageKey: 'error.chat.reload_failed',
                          detail: error.toString(),
                          retryable: true,
                        )),
              ),
            );
          }
        }
      } finally {
        if (identical(_activeCompleter, completer)) {
          _activeCompleter = null;
        }
        if (!completer.isCompleted) {
          completer.complete();
        }
      }
    }

    try {
      final stream = openStream(repo);
      _streamSub = stream.listen(
        (event) {
          if (!ref.mounted) {
            return;
          }
          switch (event.kind) {
            case ChatStreamEventKindDto.started:
              estimatedPromptTokens =
                  event.estimatedPromptTokens ?? estimatedPromptTokens;
              activatedWi = event.activatedWorldInfoUids;
              trimmedHistoryCount =
                  event.trimmedHistoryCount ?? trimmedHistoryCount;
              _activeJobIdForDispose = event.jobId;
              final latest = _currentData;
              if (latest != null) {
                state = AsyncData(
                  latest.copyWith(
                    activeJobId: event.jobId,
                    lastEstimatedPromptTokens: estimatedPromptTokens,
                    activatedWorldInfoUids: activatedWi,
                    trimmedHistoryCount: trimmedHistoryCount,
                  ),
                );
              }
              if (_cancelRequestedBeforeJobId && event.jobId.isNotEmpty) {
                _cancelRequestedBeforeJobId = false;
                unawaited(repo.cancelJob(event.jobId).catchError((_) => false));
              }
            case ChatStreamEventKindDto.reasoningDelta:
              final delta = event.delta;
              if (delta != null && delta.isNotEmpty) {
                _pendingReasoning.write(delta);
                scheduleFlush();
              }
            case ChatStreamEventKindDto.contentDelta:
              final delta = event.delta;
              if (delta != null && delta.isNotEmpty) {
                _pendingContent.write(delta);
                scheduleFlush();
              }
            case ChatStreamEventKindDto.usage:
              promptTokens = event.promptTokens ?? promptTokens;
              completionTokens = event.completionTokens ?? completionTokens;
              budgetAlertLevel = event.budgetAlertLevel ?? budgetAlertLevel;
              final latest = _currentData;
              if (latest != null) {
                state = AsyncData(
                  latest.copyWith(
                    lastPromptTokens: promptTokens,
                    lastCompletionTokens: completionTokens,
                    lastBudgetAlertLevel: budgetAlertLevel,
                  ),
                );
              }
            case ChatStreamEventKindDto.done:
              budgetAlertLevel = event.budgetAlertLevel ?? budgetAlertLevel;
              flushPendingBuffers();
            case ChatStreamEventKindDto.error:
              flushPendingBuffers();
              streamError =
                  event.error ??
                  const DuskError(
                    code: DuskErrorCode.internalError,
                    messageKey: 'error.chat.stream_error',
                    detail: '回复生成中断，请稍后重试。',
                    retryable: true,
                  );
          }
        },
        onError: (Object error, StackTrace _) {
          streamError =
              error is DuskError
                  ? error
                  : DuskError(
                    code: DuskErrorCode.internalError,
                    messageKey: 'error.chat.stream_error',
                    detail: error.toString(),
                    retryable: true,
                  );
          unawaited(finishStream());
        },
        onDone: () {
          unawaited(finishStream());
        },
        cancelOnError: true,
      );
    } catch (error) {
      streamError =
          error is DuskError
              ? error
              : DuskError(
                code: DuskErrorCode.internalError,
                messageKey: 'error.chat.stream_open_failed',
                detail: error.toString(),
                retryable: true,
              );
      await finishStream();
    }

    await completer.future;
  }

  Future<void> _reloadTreeKeepingDiagnostics() async {
    final prev = _currentData;
    final repo = ref.read(chatRepositoryProvider);
    final tree = await repo.getChatTree(chatId);
    if (!ref.mounted) {
      return;
    }
    state = AsyncData(
      ChatSessionState.fromTree(
        tree,
        lastEstimatedPromptTokens: prev?.lastEstimatedPromptTokens,
        lastPromptTokens: prev?.lastPromptTokens,
        lastCompletionTokens: prev?.lastCompletionTokens,
        activatedWorldInfoUids:
            prev?.activatedWorldInfoUids ?? const <String>[],
        trimmedHistoryCount: prev?.trimmedHistoryCount,
        reasoningOverride: prev?.reasoningOverride,
        lastBudgetAlertLevel: prev?.lastBudgetAlertLevel,
        lastError: prev?.lastError,
      ),
    );
  }
}

/// Family provider loading and orchestrating a single chat session by ID.
final chatSessionProvider =
    AsyncNotifierProvider.family<ChatSessionNotifier, ChatSessionState, String>(
      ChatSessionNotifier.new,
    );

/// Formats a [DuskError] into a concise, credential-safe plain-language Chinese message.
String formatChatError(DuskError error) {
  if (error.code == DuskErrorCode.cancelled) {
    return '已中止当前回复生成。';
  }
  if (error.messageKey == 'error.chat.summary_empty_history') {
    return '当前对话还没有可供总结的可见消息。';
  }
  if (error.messageKey == 'error.chat.summary_empty_output') {
    return '模型未返回有效的剧情摘要内容，请稍后重试。';
  }
  const vettedMessageKeys = <String>{
    'error.provider.not_configured',
    'error.security.credential_read_failed',
    'error.chat.empty_message',
    'error.chat.message_not_found',
  };
  final detail = error.detail.trim();
  if (vettedMessageKeys.contains(error.messageKey) && detail.isNotEmpty) {
    return detail;
  }
  return formatUserFriendlyError(error, fallback: '回复生成未能完成，请稍后重试。');
}
