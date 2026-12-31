import 'dart:async';

import 'package:dusk_tavern/core/providers/chat_session_provider.dart'
    show chatStreamThrottleDurationProvider, formatChatError;
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/sync_provider.dart';
import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/src/rust/api/chat.dart' as rust_chat;
import 'package:dusk_tavern/src/rust/api/entities.dart' as rust_entities;
import 'package:dusk_tavern/src/rust/api/lifecycle.dart' as rust_lifecycle;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Overridable Rust FFI gateway for group chats, member management, and
/// UI-only display regex projection.
///
/// Group chats deliberately expose no persisted per-message swipe / edit
/// endpoints, so candidate switching stays a view-only operation in Dart.
abstract class GroupChatRepository {
  Future<List<GroupChatSummaryDto>> listGroupChats();

  Future<GroupChatMetaDto> createGroupChat(CreateGroupChatRequestDto req);

  Future<GroupChatTreeDto> getGroupChat(String groupId);

  Future<GroupChatMetaDto> updateGroupChatMeta(
    UpdateGroupChatMetaRequestDto req,
  );

  Future<void> deleteGroupChat(String groupId);

  Future<ChatMessageDto> appendGroupUserMessage({
    required String groupId,
    required String content,
    String? parentMsgId,
  });

  Stream<ChatStreamEventDto> streamGroupChatTurn(GroupGenerateRequestDto req);

  Future<ChatMessageDto> setMessageHidden({
    required String groupId,
    required String msgId,
    required bool hidden,
  });

  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  );

  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req);

  Future<ChatStorySummaryDto> updateChatSummary({
    required String groupId,
    required ChatStorySummaryDto summary,
  });

  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req);

  Future<DisplayRegexBatchResultDto> applyDisplayRegexBatch(
    DisplayRegexBatchRequestDto req,
  );

  Future<bool> cancelJob(String jobId);
}

/// Production [GroupChatRepository] delegating 100% to Rust `dusk_core` via FRB.
class RustGroupChatRepository implements GroupChatRepository {
  const RustGroupChatRepository();

  @override
  Future<List<GroupChatSummaryDto>> listGroupChats() =>
      rust_chat.listGroupChats();

  @override
  Future<GroupChatMetaDto> createGroupChat(CreateGroupChatRequestDto req) =>
      rust_chat.createGroupChat(req: req);

  @override
  Future<GroupChatTreeDto> getGroupChat(String groupId) =>
      rust_chat.getGroupChat(groupId: groupId);

  @override
  Future<GroupChatMetaDto> updateGroupChatMeta(
    UpdateGroupChatMetaRequestDto req,
  ) => rust_chat.updateGroupChatMeta(req: req);

  @override
  Future<void> deleteGroupChat(String groupId) =>
      rust_chat.deleteGroupChat(groupId: groupId);

  @override
  Future<ChatMessageDto> appendGroupUserMessage({
    required String groupId,
    required String content,
    String? parentMsgId,
  }) => rust_chat.appendGroupUserMessage(
    groupId: groupId,
    content: content,
    parentMsgId: parentMsgId,
  );

  @override
  Stream<ChatStreamEventDto> streamGroupChatTurn(GroupGenerateRequestDto req) =>
      rust_chat.streamGroupChatTurn(req: req);

  @override
  Future<ChatMessageDto> setMessageHidden({
    required String groupId,
    required String msgId,
    required bool hidden,
  }) => rust_chat.setMessageHidden(
    chatId: groupId,
    msgId: msgId,
    hidden: hidden,
    isGroup: true,
  );

  @override
  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  ) => rust_chat.streamContinueMessage(req: req);

  @override
  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req) =>
      rust_chat.streamImpersonate(req: req);

  @override
  Future<ChatStorySummaryDto> updateChatSummary({
    required String groupId,
    required ChatStorySummaryDto summary,
  }) => rust_chat.updateChatSummary(
    chatId: groupId,
    isGroup: true,
    summary: summary,
  );

  @override
  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req) =>
      rust_chat.streamSummarizeChat(req: req);

  @override
  Future<DisplayRegexBatchResultDto> applyDisplayRegexBatch(
    DisplayRegexBatchRequestDto req,
  ) => rust_entities.applyDisplayRegexBatch(req: req);

  @override
  Future<bool> cancelJob(String jobId) =>
      rust_lifecycle.cancelJob(jobId: jobId);
}

/// Overridable repository provider for group chat operations.
final groupChatRepositoryProvider = Provider<GroupChatRepository>((ref) {
  return const RustGroupChatRepository();
});

/// Hand-written Riverpod 3.x async notifier backing the group chat list.
class GroupChatListNotifier extends AsyncNotifier<List<GroupChatSummaryDto>> {
  @override
  Future<List<GroupChatSummaryDto>> build() async {
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(groupChatRepositoryProvider);
    return repo.listGroupChats();
  }

  /// Reloads active group chat summaries from Rust `local/index.db`.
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
    final repo = ref.read(groupChatRepositoryProvider);
    final next = await AsyncValue.guard(() => repo.listGroupChats());
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Creates a group chat with at least two distinct characters.
  Future<GroupChatMetaDto> createGroupChat({
    required String title,
    required List<String> memberCharacterIds,
    required GroupActivationStrategyDto activationStrategy,
    String? personaId,
    String? presetId,
    List<String> extraWorldInfoIds = const <String>[],
    bool allowSelfResponse = false,
    GroupGenerationModeDto generationMode = GroupGenerationModeDto.swap,
  }) async {
    final repo = ref.read(groupChatRepositoryProvider);
    final meta = await repo.createGroupChat(
      CreateGroupChatRequestDto(
        title: title,
        memberCharacterIds: memberCharacterIds,
        personaId: personaId,
        presetId: presetId,
        extraWorldInfoIds: extraWorldInfoIds,
        activationStrategy: activationStrategy,
        allowSelfResponse: allowSelfResponse,
        generationMode: generationMode,
      ),
    );
    await refresh();
    return meta;
  }

  /// Soft-deletes a group chat and refreshes the list.
  Future<void> deleteGroupChat(String groupId) async {
    final repo = ref.read(groupChatRepositoryProvider);
    await repo.deleteGroupChat(groupId);
    await refresh();
    ref.invalidate(groupChatSessionProvider(groupId));
  }
}

/// Global provider for active group chats.
final groupChatListProvider =
    AsyncNotifierProvider<GroupChatListNotifier, List<GroupChatSummaryDto>>(
      GroupChatListNotifier.new,
    );

/// Cached display-only projection entry keyed by message + candidate index.
///
/// [contextKey] captures the preset / character rule scope and [rulesVersion]
/// captures the revision of the scripts inside that scope, so editing a regex
/// script invalidates the cached projection.
class _DisplayProjectionEntry {
  const _DisplayProjectionEntry({
    required this.source,
    required this.output,
    required this.contextKey,
    required this.rulesVersion,
    required this.depth,
  });

  final String source;
  final String output;
  final String contextKey;
  final String rulesVersion;
  final int depth;
}

/// Content signature of a regex script list, so an in-place script edit is
/// visible even when a timestamp alone would not change.
String _regexScriptsSignature(List<RegexScriptDto> scripts) {
  final buffer = StringBuffer();
  for (final script in scripts) {
    buffer
      ..write(script.id)
      ..write('\u0000')
      ..write(script.findRegex)
      ..write('\u0000')
      ..write(script.replaceString)
      ..write('\u0000')
      ..write(script.disabled)
      ..write(script.displayOnly)
      ..write(script.promptOnly)
      ..write('\u0000')
      ..write(script.minDepth ?? '-')
      ..write('\u0000')
      ..write(script.maxDepth ?? '-')
      ..write('\u0000')
      ..write(script.placement.map((p) => p.name).join(','))
      ..write('\u0001');
  }
  return buffer.toString();
}

/// Immutable state for a single group chat stage (`/chat/group/:groupId`).
@immutable
class GroupChatSessionState {
  const GroupChatSessionState._({
    required this.meta,
    required this.allMessages,
    required this.activePathMessages,
    this.activeLeafMsgId,
    this.isStreaming = false,
    this.isImpersonating = false,
    this.activeJobId,
    this.streamingTargetMsgId,
    this.streamingSpeakerId,
    this.streamingSpeakerName,
    this.streamingReasoning = '',
    this.streamingContent = '',
    this.displayTexts = const <String, String>{},
    this.viewSwipeOverrides = const <String, int>{},
    this.lastEstimatedPromptTokens,
    this.lastPromptTokens,
    this.lastCompletionTokens,
    this.activatedWorldInfoUids = const <String>[],
    this.trimmedHistoryCount,
    this.lastBudgetAlertLevel,
    this.lastError,
  });

  final GroupChatMetaDto meta;
  final List<ChatMessageDto> allMessages;
  final List<ChatMessageDto> activePathMessages;
  final String? activeLeafMsgId;
  final bool isStreaming;
  final bool isImpersonating;
  final String? activeJobId;
  final String? streamingTargetMsgId;

  /// Speaker resolved by the Rust scheduler for the in-flight turn.
  final String? streamingSpeakerId;
  final String? streamingSpeakerName;
  final String streamingReasoning;
  final String streamingContent;

  /// UI-only `display_only` regex projection keyed by [displayKey].
  ///
  /// Never written back to `vault/`; copying or editing always uses the
  /// stored swipe content.
  final Map<String, String> displayTexts;

  /// View-only candidate index overrides for messages whose swipes contain
  /// synchronized merge candidates.
  final Map<String, int> viewSwipeOverrides;

  final int? lastEstimatedPromptTokens;
  final int? lastPromptTokens;
  final int? lastCompletionTokens;
  final List<String> activatedWorldInfoUids;
  final int? trimmedHistoryCount;
  final String? lastBudgetAlertLevel;
  final DuskError? lastError;

  static const Object _sentinel = Object();

  /// Stable cache key for one message candidate.
  static String displayKey(String msgId, int swipeIndex) =>
      '$msgId#$swipeIndex';

  factory GroupChatSessionState.fromTree(
    GroupChatTreeDto tree, {
    Map<String, String> displayTexts = const <String, String>{},
    Map<String, int> viewSwipeOverrides = const <String, int>{},
    int? lastEstimatedPromptTokens,
    int? lastPromptTokens,
    int? lastCompletionTokens,
    List<String> activatedWorldInfoUids = const <String>[],
    int? trimmedHistoryCount,
    String? lastBudgetAlertLevel,
    DuskError? lastError,
  }) {
    final byId = <String, ChatMessageDto>{
      for (final msg in tree.messages) msg.id: msg,
    };
    final activePath = <ChatMessageDto>[];
    final seen = <String>{};
    for (final id in tree.activePathIds) {
      if (!seen.add(id)) {
        break;
      }
      final msg = byId[id];
      if (msg != null) {
        activePath.add(msg);
      }
    }
    return GroupChatSessionState._(
      meta: tree.meta,
      allMessages: List<ChatMessageDto>.unmodifiable(tree.messages),
      activePathMessages: List<ChatMessageDto>.unmodifiable(activePath),
      activeLeafMsgId: tree.activeLeafMsgId,
      displayTexts: Map<String, String>.unmodifiable(displayTexts),
      viewSwipeOverrides: Map<String, int>.unmodifiable(viewSwipeOverrides),
      lastEstimatedPromptTokens: lastEstimatedPromptTokens,
      lastPromptTokens: lastPromptTokens,
      lastCompletionTokens: lastCompletionTokens,
      activatedWorldInfoUids: List<String>.unmodifiable(activatedWorldInfoUids),
      trimmedHistoryCount: trimmedHistoryCount,
      lastBudgetAlertLevel: lastBudgetAlertLevel,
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

  /// Members sorted by persisted speaking order (then character ID).
  List<GroupMemberDto> get orderedMembers {
    final sorted = List<GroupMemberDto>.from(meta.members)..sort((a, b) {
      final byOrder = a.order.compareTo(b.order);
      return byOrder != 0 ? byOrder : a.characterId.compareTo(b.characterId);
    });
    return List<GroupMemberDto>.unmodifiable(sorted);
  }

  /// Members that are present on stage (not disabled).
  List<GroupMemberDto> get presentMembers =>
      List<GroupMemberDto>.unmodifiable(orderedMembers.where((m) => m.enabled));

  /// True when the scheduler may pick the next speaker automatically.
  bool get canAutoSchedule =>
      meta.activationStrategy != GroupActivationStrategyDto.manual;

  ChatMessageDto? findMessageById(String id) {
    for (final msg in allMessages) {
      if (msg.id == id) {
        return msg;
      }
    }
    return null;
  }

  GroupMemberDto? memberById(String characterId) {
    for (final member in meta.members) {
      if (member.characterId == characterId) {
        return member;
      }
    }
    return null;
  }

  /// Candidate index currently shown for [msg] (view override wins).
  int effectiveSwipeIndex(ChatMessageDto msg) {
    if (msg.swipes.isEmpty) {
      return 0;
    }
    final raw = viewSwipeOverrides[msg.id] ?? msg.activeSwipe;
    return raw.clamp(0, msg.swipes.length - 1);
  }

  /// Original stored text for [msg] at [swipeIndex] (never projected).
  String storedText(ChatMessageDto msg, int swipeIndex) {
    if (msg.swipes.isEmpty) {
      return '';
    }
    final idx = swipeIndex.clamp(0, msg.swipes.length - 1);
    return msg.swipes[idx].content;
  }

  /// Display-only projected text for [msg] at [swipeIndex].
  String displayText(ChatMessageDto msg, int swipeIndex) {
    final stored = storedText(msg, swipeIndex);
    return displayTexts[displayKey(msg.id, swipeIndex)] ?? stored;
  }

  /// Indices of swipes carrying a synchronization merge origin.
  List<int> mergedSwipeIndexes(ChatMessageDto msg) {
    final out = <int>[];
    for (var i = 0; i < msg.swipes.length; i++) {
      final origin = msg.swipes[i].conflictOrigin?.trim();
      if (origin != null && origin.isNotEmpty) {
        out.add(i);
      }
    }
    return List<int>.unmodifiable(out);
  }

  GroupChatSessionState copyWith({
    GroupChatMetaDto? meta,
    List<ChatMessageDto>? allMessages,
    List<ChatMessageDto>? activePathMessages,
    Object? activeLeafMsgId = _sentinel,
    bool? isStreaming,
    bool? isImpersonating,
    Object? activeJobId = _sentinel,
    Object? streamingTargetMsgId = _sentinel,
    Object? streamingSpeakerId = _sentinel,
    Object? streamingSpeakerName = _sentinel,
    String? streamingReasoning,
    String? streamingContent,
    Map<String, String>? displayTexts,
    Map<String, int>? viewSwipeOverrides,
    Object? lastEstimatedPromptTokens = _sentinel,
    Object? lastPromptTokens = _sentinel,
    Object? lastCompletionTokens = _sentinel,
    List<String>? activatedWorldInfoUids,
    Object? trimmedHistoryCount = _sentinel,
    Object? lastBudgetAlertLevel = _sentinel,
    Object? lastError = _sentinel,
  }) {
    return GroupChatSessionState._(
      meta: meta ?? this.meta,
      allMessages: allMessages ?? this.allMessages,
      activePathMessages: activePathMessages ?? this.activePathMessages,
      activeLeafMsgId:
          identical(activeLeafMsgId, _sentinel)
              ? this.activeLeafMsgId
              : activeLeafMsgId as String?,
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
      streamingSpeakerId:
          identical(streamingSpeakerId, _sentinel)
              ? this.streamingSpeakerId
              : streamingSpeakerId as String?,
      streamingSpeakerName:
          identical(streamingSpeakerName, _sentinel)
              ? this.streamingSpeakerName
              : streamingSpeakerName as String?,
      streamingReasoning: streamingReasoning ?? this.streamingReasoning,
      streamingContent: streamingContent ?? this.streamingContent,
      displayTexts: displayTexts ?? this.displayTexts,
      viewSwipeOverrides: viewSwipeOverrides ?? this.viewSwipeOverrides,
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
      lastBudgetAlertLevel:
          identical(lastBudgetAlertLevel, _sentinel)
              ? this.lastBudgetAlertLevel
              : lastBudgetAlertLevel as String?,
      lastError:
          identical(lastError, _sentinel)
              ? this.lastError
              : lastError as DuskError?,
    );
  }
}

/// Hand-written Riverpod 3.x `.family` notifier orchestrating one group chat
/// stage: member management, throttled turn streaming with cooperative
/// cancellation, and UI-only display regex projection.
class GroupChatSessionNotifier extends AsyncNotifier<GroupChatSessionState> {
  GroupChatSessionNotifier(this.groupId);

  final String groupId;

  StreamSubscription<ChatStreamEventDto>? _streamSub;
  Timer? _flushTimer;
  Completer<void>? _activeCompleter;
  GroupChatRepository? _activeRepoForDispose;
  String? _activeJobIdForDispose;
  final StringBuffer _pendingReasoning = StringBuffer();
  final StringBuffer _pendingContent = StringBuffer();
  final Map<String, _DisplayProjectionEntry> _displayCache =
      <String, _DisplayProjectionEntry>{};
  bool _isStartingTurn = false;
  bool _cancelRequestedBeforeJobId = false;

  @override
  Future<GroupChatSessionState> build() async {
    ref.onDispose(() => _disposeStreamResources(cancelActiveJob: true));
    await ref.watch(coreStatusProvider.future);
    final repo = ref.watch(groupChatRepositoryProvider);
    final tree = await repo.getGroupChat(groupId);
    final displayTexts = await _projectDisplayTexts(tree);
    return GroupChatSessionState.fromTree(tree, displayTexts: displayTexts);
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

  GroupChatSessionState? get _currentData => switch (state) {
    AsyncData(:final value) => value,
    _ => null,
  };

  /// Reloads the authoritative group tree (and display projection) from Rust.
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
    final repo = ref.read(groupChatRepositoryProvider);
    final next = await AsyncValue.guard(() async {
      final tree = await repo.getGroupChat(groupId);
      final displayTexts = await _projectDisplayTexts(tree);
      final prev = _currentData;
      return GroupChatSessionState.fromTree(
        tree,
        displayTexts: displayTexts,
        viewSwipeOverrides: prev?.viewSwipeOverrides ?? const <String, int>{},
        lastEstimatedPromptTokens: prev?.lastEstimatedPromptTokens,
        lastPromptTokens: prev?.lastPromptTokens,
        lastCompletionTokens: prev?.lastCompletionTokens,
        activatedWorldInfoUids:
            prev?.activatedWorldInfoUids ?? const <String>[],
        trimmedHistoryCount: prev?.trimmedHistoryCount,
        lastBudgetAlertLevel: prev?.lastBudgetAlertLevel,
      );
    });
    if (!ref.mounted) {
      return;
    }
    state = next;
  }

  /// Dismisses the current non-fatal error banner.
  void clearError() {
    final current = _currentData;
    if (current == null) {
      return;
    }
    state = AsyncData(current.copyWith(lastError: null));
  }

  /// Switches the candidate reply shown for [msgId] (view-only; never persisted).
  void switchCandidate(String msgId, int swipeIndex) {
    final current = _currentData;
    if (current == null) {
      return;
    }
    final msg = current.findMessageById(msgId);
    if (msg == null || msg.swipes.isEmpty) {
      return;
    }
    final clamped = swipeIndex.clamp(0, msg.swipes.length - 1);
    final next = <String, int>{...current.viewSwipeOverrides, msgId: clamped};
    state = AsyncData(current.copyWith(viewSwipeOverrides: next));
  }

  /// Appends a user message and (unless manual mode waits for a call) streams
  /// the next character turn.
  ///
  /// API keys are read transiently from [CredentialStore] right before invoking
  /// FFI and are NEVER stored in state, logs, or `vault/`.
  Future<bool> sendMessage(
    String text, {
    String? manualCharacterId,
    VoidCallback? onAccepted,
  }) async {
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

    try {
      final repo = ref.read(groupChatRepositoryProvider);
      await repo.appendGroupUserMessage(
        groupId: groupId,
        content: trimmed,
        parentMsgId: initial.activeLeafMsgId,
      );
    } catch (error) {
      _isStartingTurn = false;
      _setActionError(error, 'error.group.send_failed');
      return false;
    }

    if (!ref.mounted) {
      _isStartingTurn = false;
      return false;
    }

    try {
      await _reloadTreeKeepingDiagnostics();
    } catch (error) {
      _isStartingTurn = false;
      _setActionError(error, 'error.chat.reload_failed');
      return false;
    }
    onAccepted?.call();
    _isStartingTurn = false;

    final latest = _currentData;
    if (latest == null) {
      return false;
    }
    final normalizedManual = manualCharacterId?.trim();
    if (latest.meta.activationStrategy == GroupActivationStrategyDto.manual &&
        (normalizedManual == null || normalizedManual.isEmpty)) {
      // Manual mode waits for the user to call a specific character.
      return true;
    }
    return generateTurn(manualCharacterId: normalizedManual);
  }

  /// Streams one assistant turn, either for [manualCharacterId] (explicit call)
  /// or for the scheduler-selected next speaker.
  Future<bool> generateTurn({String? manualCharacterId}) async {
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
    final normalizedManual = manualCharacterId?.trim();
    final request = GroupGenerateRequestDto(
      groupId: groupId,
      manualCharacterId:
          (normalizedManual == null || normalizedManual.isEmpty)
              ? null
              : normalizedManual,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
    );

    await _runStreamingTurn(
      initialState: latest.copyWith(
        isStreaming: true,
        isImpersonating: false,
        activeJobId: null,
        streamingTargetMsgId: null,
        streamingSpeakerId: null,
        streamingSpeakerName: null,
        streamingReasoning: '',
        streamingContent: '',
        lastError: null,
      ),
      openStream: (repo) => repo.streamGroupChatTurn(request),
    );
    return true;
  }

  /// Toggles whether [msgId] is hidden from group LLM context & scheduling.
  Future<void> toggleMessageHidden(String msgId, bool hidden) async {
    final current = _currentData;
    if (current == null || current.isStreaming || _isStartingTurn) {
      return;
    }
    try {
      final repo = ref.read(groupChatRepositoryProvider);
      await repo.setMessageHidden(
        groupId: groupId,
        msgId: msgId,
        hidden: hidden,
      );
      if (!ref.mounted) {
        return;
      }
      await _reloadTreeKeepingDiagnostics();
    } catch (error) {
      _setActionError(error, 'error.chat.toggle_hidden_failed');
    }
  }

  /// Continues generating from an assistant message in the group chat.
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

    final swipeIdx = latest.effectiveSwipeIndex(latestTarget);
    final baseSwipe = latestTarget.swipes[swipeIdx];
    final (profile, transientApiKey) = resolved;
    final request = ContinueMessageRequestDto(
      chatId: groupId,
      isGroup: true,
      targetMsgId: latestTarget.id,
      baseSwipeIndex: swipeIdx,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
      reasoningOverride: null,
    );

    await _runStreamingTurn(
      initialState: latest.copyWith(
        isStreaming: true,
        isImpersonating: false,
        activeJobId: null,
        streamingTargetMsgId: latestTarget.id,
        streamingSpeakerId: latestTarget.speakerId,
        streamingSpeakerName: latestTarget.speakerName,
        streamingReasoning: baseSwipe.reasoning ?? '',
        streamingContent: baseSwipe.content,
        lastError: null,
      ),
      openStream: (repo) => repo.streamContinueMessage(request),
    );
    return true;
  }

  /// Streams a drafted user reply directly into the composer without persisting.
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
      chatId: groupId,
      isGroup: true,
      draftHint:
          (trimmedHint == null || trimmedHint.isEmpty) ? null : trimmedHint,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: profile.defaultModelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
      reasoningOverride: null,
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
        streamingSpeakerId: null,
        streamingSpeakerName: null,
        streamingReasoning: '',
        streamingContent: '',
        lastError: null,
      ),
    );

    final repo = ref.read(groupChatRepositoryProvider);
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

  bool _isAutoSummarizing = false;
  int _summaryGenerationToken = 0;
  String? _activeSummaryJobId;
  GroupChatRepository? _summaryRepoForDispose;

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

  /// Persists the group chat's rolling story summary configuration and text.
  Future<ChatStorySummaryDto> saveStorySummary(
    ChatStorySummaryDto summary,
  ) async {
    _cancelActiveSummaryInternal();
    final repo = ref.read(groupChatRepositoryProvider);
    final saved = await repo.updateChatSummary(
      groupId: groupId,
      summary: summary,
    );
    if (ref.mounted) {
      await _reloadTreeKeepingDiagnostics();
      ref.read(syncControllerProvider.notifier).schedulePostReplySync();
    }
    return saved;
  }

  Future<(ProviderProfile, String, String)?> _resolveSummaryCredentials({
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

  /// Streams an incremental or full story summary for the group chat,
  /// returning the authoritative persisted [ChatStorySummaryDto] on success.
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
      resolved = await _resolveSummaryCredentials(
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
      chatId: groupId,
      isGroup: true,
      incremental: incremental,
      provider: profile.providerKind,
      baseUrl: profile.baseUrl,
      apiKey: transientApiKey,
      modelId: modelId,
      utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
      providerProfileId: profile.id,
    );
    final repo = ref.read(groupChatRepositoryProvider);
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
      onErrorMessage?.call(formatGroupChatError(streamErr));
      return null;
    }
    await _reloadTreeKeepingDiagnostics();
    if (!ref.mounted) {
      return null;
    }
    ref.invalidate(usageSummaryProvider);
    ref.read(syncControllerProvider.notifier).schedulePostReplySync();
    return _currentData?.meta.summary;
  }

  Future<void> cancelSummaryJob(String jobId) async {
    if (jobId.isEmpty) {
      return;
    }
    if (_activeSummaryJobId == jobId) {
      _activeSummaryJobId = null;
    }
    try {
      await ref.read(groupChatRepositoryProvider).cancelJob(jobId);
    } catch (_) {}
  }

  void _maybeTriggerAutoSummary(GroupChatSessionState session) {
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
              category: 'group_chat',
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
    final repo = ref.read(groupChatRepositoryProvider);
    try {
      await repo.cancelJob(jobId);
    } catch (_) {
      // Best-effort cancellation; stream teardown still converges state.
    }
  }

  /// Persists a new member speaking order (drag-and-drop in the member sheet).
  Future<void> reorderMembers(List<String> orderedCharacterIds) async {
    final current = _currentData;
    if (current == null) {
      return;
    }
    final byId = <String, GroupMemberDto>{
      for (final m in current.meta.members) m.characterId: m,
    };
    final next = <GroupMemberDto>[];
    for (final id in orderedCharacterIds) {
      final member = byId.remove(id);
      if (member != null) {
        next.add(member);
      }
    }
    // Preserve any member not covered by the incoming order.
    for (final leftover in byId.values) {
      next.add(leftover);
    }
    final reindexed = <GroupMemberDto>[
      for (var i = 0; i < next.length; i++)
        GroupMemberDto(
          characterId: next[i].characterId,
          enabled: next[i].enabled,
          muted: next[i].muted,
          talkativeness: next[i].talkativeness,
          order: i,
        ),
    ];
    await _persistMeta(members: reindexed);
  }

  /// Updates one member's speaking tendency (`0.0`–`1.0`, shown as a percentage).
  Future<void> setMemberTalkativeness(String characterId, double value) async {
    final current = _currentData;
    if (current == null) {
      return;
    }
    final clamped = value.clamp(0.0, 1.0);
    await _persistMeta(
      members: _mapMembers(
        current.meta.members,
        (m) =>
            m.characterId == characterId
                ? GroupMemberDto(
                  characterId: m.characterId,
                  enabled: m.enabled,
                  muted: m.muted,
                  talkativeness: clamped,
                  order: m.order,
                )
                : m,
      ),
    );
  }

  /// Mutes or un-mutes one member (manual calls can still wake muted members).
  Future<void> setMemberMuted(String characterId, bool muted) async {
    final current = _currentData;
    if (current == null) {
      return;
    }
    await _persistMeta(
      members: _mapMembers(
        current.meta.members,
        (m) =>
            m.characterId == characterId
                ? GroupMemberDto(
                  characterId: m.characterId,
                  enabled: m.enabled,
                  muted: muted,
                  talkativeness: m.talkativeness,
                  order: m.order,
                )
                : m,
      ),
    );
  }

  /// Enables or disables one member on stage.
  Future<void> setMemberEnabled(String characterId, bool enabled) async {
    final current = _currentData;
    if (current == null) {
      return;
    }
    await _persistMeta(
      members: _mapMembers(
        current.meta.members,
        (m) =>
            m.characterId == characterId
                ? GroupMemberDto(
                  characterId: m.characterId,
                  enabled: enabled,
                  muted: m.muted,
                  talkativeness: m.talkativeness,
                  order: m.order,
                )
                : m,
      ),
    );
  }

  /// Toggles whether the same character may speak twice in a row.
  Future<void> setAllowSelfResponse(bool allow) async {
    await _persistMeta(allowSelfResponse: allow);
  }

  /// Switches the scheduling mode (natural / list round-robin / manual call).
  Future<void> setActivationStrategy(
    GroupActivationStrategyDto strategy,
  ) async {
    await _persistMeta(activationStrategy: strategy);
  }

  /// Switches the context assembly mode (Swap / Join).
  Future<void> setGenerationMode(GroupGenerationModeDto mode) async {
    await _persistMeta(generationMode: mode);
  }

  List<GroupMemberDto> _mapMembers(
    List<GroupMemberDto> members,
    GroupMemberDto Function(GroupMemberDto) transform,
  ) {
    return List<GroupMemberDto>.unmodifiable(members.map(transform));
  }

  Future<void> _persistMeta({
    List<GroupMemberDto>? members,
    GroupActivationStrategyDto? activationStrategy,
    bool? allowSelfResponse,
    GroupGenerationModeDto? generationMode,
    String? title,
  }) async {
    final current = _currentData;
    if (current == null) {
      return;
    }
    final repo = ref.read(groupChatRepositoryProvider);
    try {
      final updated = await repo.updateGroupChatMeta(
        UpdateGroupChatMetaRequestDto(
          groupId: groupId,
          title: title ?? current.meta.title,
          personaId: current.meta.personaId,
          presetId: current.meta.presetId,
          extraWorldInfoIds: current.meta.extraWorldInfoIds,
          members: members ?? current.meta.members,
          activationStrategy:
              activationStrategy ?? current.meta.activationStrategy,
          allowSelfResponse:
              allowSelfResponse ?? current.meta.allowSelfResponse,
          generationMode: generationMode ?? current.meta.generationMode,
          authorNote: current.meta.authorNote,
        ),
      );
      if (!ref.mounted) {
        return;
      }
      final latest = _currentData;
      if (latest != null) {
        state = AsyncData(latest.copyWith(meta: updated));
      }
      ref.invalidate(groupChatListProvider);
    } catch (error) {
      _setActionError(error, 'error.group.update_meta_failed');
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

  Future<(ProviderProfile, String)?> _resolveActiveProviderCredentials() async {
    final store = ref.read(credentialStoreProvider);
    final profile = await store.getDefaultProfile();
    if (profile == null) {
      return null;
    }
    final secret = await store.readApiKey(profile.id) ?? '';
    return (profile, secret);
  }

  /// Revision markers for preset regex scripts, keyed by preset id.
  ///
  /// Returns `null` while the preset list is unavailable, so the caller treats
  /// the applied rule set as unknown instead of reusing a stale entry.
  Map<String, String>? _presetRuleRevisions() {
    final presets = switch (ref.read(presetListProvider)) {
      AsyncData(:final value) => value.presets,
      _ => null,
    };
    if (presets == null) {
      return null;
    }
    final revisions = <String, String>{};
    for (final preset in presets) {
      final scripts = _regexScriptsSignature(preset.regexScripts);
      revisions[preset.id] = '${preset.updatedAt}#$scripts';
    }
    return revisions;
  }

  /// Revision markers for character cards, keyed by character id.
  ///
  /// Returns `null` while the gallery list is unavailable.
  Map<String, String>? _characterRuleRevisions() {
    final characters = switch (ref.read(galleryProvider)) {
      AsyncData(:final value) => value,
      _ => null,
    };
    if (characters == null) {
      return null;
    }
    return <String, String>{
      for (final character in characters) character.id: character.updatedHlc,
    };
  }

  /// Computes UI-only `display_only` projections for every message candidate.
  ///
  /// Results are cached per (message, candidate, source text, rule revision)
  /// and are never written back to storage.
  Future<Map<String, String>> _projectDisplayTexts(
    GroupChatTreeDto tree,
  ) async {
    final repo = ref.read(groupChatRepositoryProvider);
    final presetRevisions = _presetRuleRevisions();
    final characterRevisions = _characterRuleRevisions();

    // Rule revision of one projection scope, or null when it cannot be read.
    String? rulesVersionFor(String? presetId, String? characterId) {
      final pid = presetId?.trim() ?? '';
      final cid = characterId?.trim() ?? '';
      var presetVersion = '';
      if (pid.isNotEmpty) {
        if (presetRevisions == null) {
          return null;
        }
        presetVersion = presetRevisions[pid] ?? 'absent';
      }
      var characterVersion = '';
      if (cid.isNotEmpty) {
        if (characterRevisions == null) {
          return null;
        }
        characterVersion = characterRevisions[cid] ?? 'absent';
      }
      return '$presetVersion|$characterVersion';
    }

    final depthByMsgId = <String, int>{};
    for (var i = 0; i < tree.activePathIds.length; i++) {
      depthByMsgId[tree.activePathIds[i]] = tree.activePathIds.length - 1 - i;
    }

    final pendingByCharacter = <String?, Map<String, DisplayRegexItemDto>>{};
    final results = <String, String>{};

    for (final msg in tree.messages) {
      final depth = depthByMsgId[msg.id] ?? 0;
      final isAssistant = msg.role == MessageRoleDto.assistant;
      final characterId = isAssistant ? msg.speakerId : null;
      final placement =
          isAssistant
              ? RegexPlacementDto.aiOutput
              : RegexPlacementDto.userInput;
      for (var i = 0; i < msg.swipes.length; i++) {
        final key = GroupChatSessionState.displayKey(msg.id, i);
        final source = msg.swipes[i].content;
        final contextKey = '${tree.meta.presetId ?? ''}|${characterId ?? ''}';
        final rulesVersion = rulesVersionFor(tree.meta.presetId, characterId);
        final cached = _displayCache[key];
        if (rulesVersion != null &&
            cached != null &&
            cached.source == source &&
            cached.contextKey == contextKey &&
            cached.rulesVersion == rulesVersion &&
            cached.depth == depth) {
          results[key] = cached.output;
          continue;
        }
        pendingByCharacter.putIfAbsent(
          characterId,
          () => <String, DisplayRegexItemDto>{},
        )[key] = DisplayRegexItemDto(
          id: key,
          text: source,
          placement: placement,
          depth: depth,
        );
      }
    }

    for (final entry in pendingByCharacter.entries) {
      final items = entry.value.values.toList(growable: false);
      if (items.isEmpty) {
        continue;
      }
      try {
        final res = await repo.applyDisplayRegexBatch(
          DisplayRegexBatchRequestDto(
            presetId: tree.meta.presetId,
            characterId: entry.key,
            items: items,
          ),
        );
        final byId = <String, String>{
          for (final out in res.items) out.id: out.text,
        };
        final rulesVersion = rulesVersionFor(tree.meta.presetId, entry.key);
        for (final item in items) {
          final projected = byId[item.id] ?? item.text;
          results[item.id] = projected;
          if (rulesVersion == null) {
            continue;
          }
          if (_displayCache.length >= 512) {
            _displayCache.clear();
          }
          _displayCache[item.id] = _DisplayProjectionEntry(
            source: item.text,
            output: projected,
            contextKey: '${tree.meta.presetId ?? ''}|${entry.key ?? ''}',
            rulesVersion: rulesVersion,
            depth: item.depth,
          );
        }
      } catch (error) {
        // Display projection is UI-only; fall back to stored text silently.
        logSilentDiagnostic(
          ref,
          category: 'group_chat',
          action: 'display_regex_projection_failed',
          detail: '群聊展示用文本替换未能完成，已回退为原始正文',
          errorCode: error is DuskError ? error.code.name : null,
        );
        for (final item in items) {
          results[item.id] = item.text;
        }
      }
    }

    return results;
  }

  Future<void> _runStreamingTurn({
    required GroupChatSessionState initialState,
    required Stream<ChatStreamEventDto> Function(GroupChatRepository repo)
    openStream,
  }) async {
    _disposeStreamResources();
    _isStartingTurn = false;
    final completer = Completer<void>();
    _activeCompleter = completer;
    state = AsyncData(initialState);

    final repo = ref.read(groupChatRepositoryProvider);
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
        final tree = await repo.getGroupChat(groupId);
        final displayTexts = await _projectDisplayTexts(tree);
        if (ref.mounted) {
          final prev = _currentData;
          final nextOverrides = <String, int>{
            ...(prev?.viewSwipeOverrides ?? const <String, int>{}),
          };
          if (initialState.streamingTargetMsgId != null) {
            nextOverrides.remove(initialState.streamingTargetMsgId);
          }
          state = AsyncData(
            GroupChatSessionState.fromTree(
              tree,
              displayTexts: displayTexts,
              viewSwipeOverrides: nextOverrides,
              lastEstimatedPromptTokens: estimatedPromptTokens,
              lastPromptTokens: promptTokens,
              lastCompletionTokens: completionTokens,
              activatedWorldInfoUids: activatedWi,
              trimmedHistoryCount: trimmedHistoryCount,
              lastBudgetAlertLevel: budgetAlertLevel,
              lastError: streamError,
            ),
          );
          ref.invalidate(groupChatListProvider);
          ref.invalidate(usageSummaryProvider);
          if (streamError == null) {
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
                isImpersonating: false,
                activeJobId: null,
                streamingTargetMsgId: null,
                streamingSpeakerId: null,
                streamingSpeakerName: null,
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
                    streamingSpeakerId: event.speakerId,
                    streamingSpeakerName: event.speakerName,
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
    final repo = ref.read(groupChatRepositoryProvider);
    final tree = await repo.getGroupChat(groupId);
    final displayTexts = await _projectDisplayTexts(tree);
    if (!ref.mounted) {
      return;
    }
    state = AsyncData(
      GroupChatSessionState.fromTree(
        tree,
        displayTexts: displayTexts,
        viewSwipeOverrides: prev?.viewSwipeOverrides ?? const <String, int>{},
        lastEstimatedPromptTokens: prev?.lastEstimatedPromptTokens,
        lastPromptTokens: prev?.lastPromptTokens,
        lastCompletionTokens: prev?.lastCompletionTokens,
        activatedWorldInfoUids:
            prev?.activatedWorldInfoUids ?? const <String>[],
        trimmedHistoryCount: prev?.trimmedHistoryCount,
        lastBudgetAlertLevel: prev?.lastBudgetAlertLevel,
      ),
    );
  }
}

/// Family provider loading and orchestrating one group chat stage by ID.
final groupChatSessionProvider = AsyncNotifierProvider.family<
  GroupChatSessionNotifier,
  GroupChatSessionState,
  String
>(GroupChatSessionNotifier.new);

/// Formats a group chat [DuskError] into credential-safe plain-language copy.
String formatGroupChatError(DuskError error) => formatChatError(error);
