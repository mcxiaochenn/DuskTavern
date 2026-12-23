import 'dart:async';

import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/src/rust/api/chat.dart' as rust_chat;
import 'package:dusk_tavern/src/rust/api/lifecycle.dart' as rust_lifecycle;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/foundation.dart';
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
    final repo = ref.read(chatRepositoryProvider);
    state = await AsyncValue.guard(() => repo.listChats());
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

/// Immutable state for a single active chat stage (`/chat/:chatId`).
@immutable
class ChatSessionState {
  const ChatSessionState({
    required this.meta,
    required this.allMessages,
    required this.activePathMessages,
    required this.activeLeafMsgId,
    this.isStreaming = false,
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
    this.lastError,
  });

  final ChatMetaDto meta;
  final List<ChatMessageDto> allMessages;
  final List<ChatMessageDto> activePathMessages;
  final String? activeLeafMsgId;
  final bool isStreaming;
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
  final DuskError? lastError;

  static const Object _sentinel = Object();

  factory ChatSessionState.fromTree(
    ChatTreeDto tree, {
    int? lastEstimatedPromptTokens,
    int? lastPromptTokens,
    int? lastCompletionTokens,
    List<String> activatedWorldInfoUids = const <String>[],
    int? trimmedHistoryCount,
    DuskError? lastError,
  }) {
    final byId = <String, ChatMessageDto>{
      for (final msg in tree.messages) msg.id: msg,
    };
    final activePath = <ChatMessageDto>[];
    for (final id in tree.activePathIds) {
      final msg = byId[id];
      if (msg != null) {
        activePath.add(msg);
      }
    }
    return ChatSessionState(
      meta: tree.meta,
      allMessages: List<ChatMessageDto>.unmodifiable(tree.messages),
      activePathMessages: List<ChatMessageDto>.unmodifiable(activePath),
      activeLeafMsgId: tree.activeLeafMsgId,
      lastEstimatedPromptTokens: lastEstimatedPromptTokens,
      lastPromptTokens: lastPromptTokens,
      lastCompletionTokens: lastCompletionTokens,
      activatedWorldInfoUids: List<String>.unmodifiable(activatedWorldInfoUids),
      trimmedHistoryCount: trimmedHistoryCount,
      lastError: lastError,
    );
  }

  /// Active leaf message node on the current linear path, if any.
  ChatMessageDto? get activeLeafMessage {
    if (activePathMessages.isEmpty) {
      return null;
    }
    return activePathMessages.last;
  }

  /// Finds a message by ID across the entire non-deleted tree.
  ChatMessageDto? findMessageById(String id) {
    for (final msg in allMessages) {
      if (msg.id == id) {
        return msg;
      }
    }
    return null;
  }

  /// Returns sibling branches sharing the same parent as [msgId], or an empty
  /// list when [msgId] is not at a fork point.
  List<ChatBranchOption> siblingBranchesFor(String msgId) {
    final target = findMessageById(msgId);
    if (target == null) {
      return const <ChatBranchOption>[];
    }
    final siblings = allMessages
        .where((m) => m.parentId == target.parentId)
        .toList(growable: false);
    if (siblings.length <= 1) {
      return const <ChatBranchOption>[];
    }

    final childrenByParent = _buildChildrenMap();
    final activeIds = activePathMessages.map((m) => m.id).toSet();

    return siblings
        .map((sib) {
          final isActive = activeIds.contains(sib.id);
          final resolvedLeaf =
              isActive && activeLeafMsgId != null
                  ? activeLeafMsgId!
                  : _resolveDescendantLeaf(sib.id, childrenByParent);
          return ChatBranchOption(
            branchRootMsgId: sib.id,
            leafMsgId: resolvedLeaf,
            speakerName: sib.speakerName,
            role: sib.role,
            preview: _activeSwipeSnippet(sib),
            isActive: isActive,
          );
        })
        .toList(growable: false);
  }

  /// Returns all leaf branches in the conversation tree (nodes without children).
  List<ChatBranchOption> allLeafBranches() {
    if (allMessages.isEmpty) {
      return const <ChatBranchOption>[];
    }
    final parentIds = <String>{};
    for (final msg in allMessages) {
      final pid = msg.parentId;
      if (pid != null && pid.isNotEmpty) {
        parentIds.add(pid);
      }
    }
    final leaves = allMessages
        .where((m) => !parentIds.contains(m.id))
        .toList(growable: false);
    return leaves
        .map(
          (leaf) => ChatBranchOption(
            branchRootMsgId: leaf.id,
            leafMsgId: leaf.id,
            speakerName: leaf.speakerName,
            role: leaf.role,
            preview: _activeSwipeSnippet(leaf),
            isActive: leaf.id == activeLeafMsgId,
          ),
        )
        .toList(growable: false);
  }

  Map<String, List<ChatMessageDto>> _buildChildrenMap() {
    final map = <String, List<ChatMessageDto>>{};
    for (final msg in allMessages) {
      final pid = msg.parentId;
      if (pid != null && pid.isNotEmpty) {
        map.putIfAbsent(pid, () => <ChatMessageDto>[]).add(msg);
      }
    }
    return map;
  }

  String _resolveDescendantLeaf(
    String startId,
    Map<String, List<ChatMessageDto>> childrenByParent,
  ) {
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

  static String _activeSwipeSnippet(ChatMessageDto msg) {
    if (msg.swipes.isEmpty) {
      return '';
    }
    final idx = msg.activeSwipe.clamp(0, msg.swipes.length - 1);
    final raw = msg.swipes[idx].content.trim().replaceAll(RegExp(r'\s+'), ' ');
    if (raw.length <= 60) {
      return raw;
    }
    return '${raw.substring(0, 60)}…';
  }

  ChatSessionState copyWith({
    ChatMetaDto? meta,
    List<ChatMessageDto>? allMessages,
    List<ChatMessageDto>? activePathMessages,
    Object? activeLeafMsgId = _sentinel,
    bool? isStreaming,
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
    Object? lastError = _sentinel,
  }) {
    return ChatSessionState(
      meta: meta ?? this.meta,
      allMessages: allMessages ?? this.allMessages,
      activePathMessages: activePathMessages ?? this.activePathMessages,
      activeLeafMsgId:
          identical(activeLeafMsgId, _sentinel)
              ? this.activeLeafMsgId
              : activeLeafMsgId as String?,
      isStreaming: isStreaming ?? this.isStreaming,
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
      lastError:
          identical(lastError, _sentinel)
              ? this.lastError
              : lastError as DuskError?,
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
  final StringBuffer _pendingReasoning = StringBuffer();
  final StringBuffer _pendingContent = StringBuffer();
  bool _cancelRequestedBeforeJobId = false;

  @override
  Future<ChatSessionState> build() async {
    ref.onDispose(_disposeStreamResources);
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(chatRepositoryProvider);
    final tree = await repo.getChatTree(chatId);
    return ChatSessionState.fromTree(tree);
  }

  void _disposeStreamResources() {
    _flushTimer?.cancel();
    _flushTimer = null;
    _streamSub?.cancel();
    _streamSub = null;
    _pendingReasoning.clear();
    _pendingContent.clear();
    _cancelRequestedBeforeJobId = false;
  }

  ChatSessionState? get _currentData => switch (state) {
    AsyncData(:final value) => value,
    _ => null,
  };

  /// Reloads the authoritative chat tree from Rust storage.
  Future<void> refresh() async {
    final prev = _currentData;
    final repo = ref.read(chatRepositoryProvider);
    state = await AsyncValue.guard(() async {
      final tree = await repo.getChatTree(chatId);
      return ChatSessionState.fromTree(
        tree,
        lastEstimatedPromptTokens: prev?.lastEstimatedPromptTokens,
        lastPromptTokens: prev?.lastPromptTokens,
        lastCompletionTokens: prev?.lastCompletionTokens,
        activatedWorldInfoUids:
            prev?.activatedWorldInfoUids ?? const <String>[],
        trimmedHistoryCount: prev?.trimmedHistoryCount,
      );
    });
  }

  /// Selects (or clears) a fork parent message for the next user message.
  void setPendingBranchParent(String? msgId) {
    final current = _currentData;
    if (current == null || current.isStreaming) {
      return;
    }
    state = AsyncData(current.copyWith(pendingBranchParentId: msgId));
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
  /// API keys are read transiently from [CredentialStore] right before invoking
  /// FFI and are NEVER stored in [ChatSessionState], logs, or `vault/`.
  Future<void> sendMessage(String text) async {
    final trimmed = text.trim();
    final current = _currentData;
    if (trimmed.isEmpty || current == null || current.isStreaming) {
      return;
    }

    final resolved = await _resolveActiveProviderCredentials();
    if (!ref.mounted) {
      return;
    }
    if (resolved == null) {
      state = AsyncData(
        current.copyWith(
          lastError: const DuskError(
            code: DuskErrorCode.invalidInput,
            messageKey: 'error.provider.not_configured',
            detail: '尚未配置默认模型 API 端点，请前往「设置 → API 端点与密钥」添加配置。',
            retryable: false,
          ),
        ),
      );
      return;
    }

    final (profile, transientApiKey) = resolved;
    final request = SendMessageRequestDto(
      chatId: chatId,
      userContent: trimmed,
      parentMsgId: current.pendingBranchParentId,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
    );

    await _runStreamingTurn(
      initialState: current.copyWith(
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
  }

  /// Cooperatively cancels the active Rust LLM streaming job.
  Future<void> stopGeneration() async {
    final current = _currentData;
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
  Future<void> regenerateLast({String? targetMsgId}) async {
    final current = _currentData;
    if (current == null || current.isStreaming) {
      return;
    }

    String? resolvedTarget = targetMsgId;
    if (resolvedTarget == null) {
      final leaf = current.activeLeafMessage;
      if (leaf == null) {
        return;
      }
      if (leaf.role == MessageRoleDto.assistant) {
        resolvedTarget = leaf.id;
      } else if (leaf.role == MessageRoleDto.user) {
        resolvedTarget = null;
      } else {
        return;
      }
    }

    final resolved = await _resolveActiveProviderCredentials();
    if (!ref.mounted) {
      return;
    }
    if (resolved == null) {
      state = AsyncData(
        current.copyWith(
          lastError: const DuskError(
            code: DuskErrorCode.invalidInput,
            messageKey: 'error.provider.not_configured',
            detail: '尚未配置默认模型 API 端点，请前往「设置 → API 端点与密钥」添加配置。',
            retryable: false,
          ),
        ),
      );
      return;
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
    );

    await _runStreamingTurn(
      initialState: current.copyWith(
        isStreaming: true,
        activeJobId: null,
        streamingTargetMsgId: resolvedTarget,
        pendingUserContent: null,
        streamingReasoning: '',
        streamingContent: '',
        lastError: null,
      ),
      openStream: (repo) => repo.streamRegenerateSwipe(request),
    );
  }

  /// Edits a specific swipe's text content via Rust and reloads the chat tree.
  Future<void> editMessage({
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) async {
    final current = _currentData;
    if (current == null || current.isStreaming) {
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
    if (current == null || current.isStreaming) {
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
    if (current == null || current.isStreaming) {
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
    if (current == null || current.isStreaming) {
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
    state = AsyncData(initialState);

    final repo = ref.read(chatRepositoryProvider);
    final throttle = ref.read(chatStreamThrottleDurationProvider);
    final completer = Completer<void>();

    DuskError? streamError;
    int? estimatedPromptTokens = initialState.lastEstimatedPromptTokens;
    int? promptTokens = initialState.lastPromptTokens;
    int? completionTokens = initialState.lastCompletionTokens;
    List<String> activatedWi = initialState.activatedWorldInfoUids;
    int? trimmedHistoryCount = initialState.trimmedHistoryCount;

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
      _disposeStreamResources();
      if (!ref.mounted) {
        if (!completer.isCompleted) {
          completer.complete();
        }
        return;
      }
      try {
        final tree = await repo.getChatTree(chatId);
        if (ref.mounted) {
          state = AsyncData(
            ChatSessionState.fromTree(
              tree,
              lastEstimatedPromptTokens: estimatedPromptTokens,
              lastPromptTokens: promptTokens,
              lastCompletionTokens: completionTokens,
              activatedWorldInfoUids: activatedWi,
              trimmedHistoryCount: trimmedHistoryCount,
              lastError: streamError,
            ),
          );
          ref.invalidate(chatListProvider);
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
                unawaited(repo.cancelJob(event.jobId));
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
              final latest = _currentData;
              if (latest != null) {
                state = AsyncData(
                  latest.copyWith(
                    lastPromptTokens: promptTokens,
                    lastCompletionTokens: completionTokens,
                  ),
                );
              }
            case ChatStreamEventKindDto.done:
              flushPendingBuffers();
            case ChatStreamEventKindDto.error:
              flushPendingBuffers();
              streamError =
                  event.error ??
                  const DuskError(
                    code: DuskErrorCode.internalError,
                    messageKey: 'error.chat.stream_error',
                    detail: '模型流式响应异常中止',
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

/// Formats a [DuskError] into a concise, credential-safe Chinese message.
String formatChatError(DuskError error) {
  return switch (error.code) {
    DuskErrorCode.cancelled => '已中止当前回复生成。',
    DuskErrorCode.authFailed => 'API 鉴权失败，请检查模型端点的密钥配置。',
    DuskErrorCode.rateLimited => '请求触发上游限流（HTTP 429），请稍后重试。',
    DuskErrorCode.networkTimeout => '请求超时，请检查网络连接或端点响应状态。',
    DuskErrorCode.networkUnreachable => '无法连接到模型端点，请检查网络或 Base URL。',
    DuskErrorCode.invalidInput =>
      error.detail.trim().isNotEmpty ? error.detail.trim() : '请求参数无效，请检查配置。',
    DuskErrorCode.providerError =>
      error.detail.trim().isNotEmpty
          ? '上游服务错误：${error.detail.trim()}'
          : '模型服务返回异常响应。',
    _ =>
      error.detail.trim().isNotEmpty ? error.detail.trim() : error.messageKey,
  };
}
