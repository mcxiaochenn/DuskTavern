import 'dart:async';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/prompt_inspector_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _StubPresetRepo implements PresetRepository {
  @override
  Future<List<PresetDto>> listPresets() async => const <PresetDto>[];

  @override
  Future<PresetDto> upsertPreset(PresetDto dto) => throw UnimplementedError();

  @override
  Future<void> deletePreset(String id) async {}

  @override
  Future<ImportPresetResultDto> importExternalPresetJson({
    required String jsonStr,
    String? fallbackName,
  }) => throw UnimplementedError();

  @override
  Future<String> exportExternalPresetJson({required String presetId}) =>
      throw UnimplementedError();
}

class _MockCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async {
    return const CoreStatus(
      initialized: true,
      coreVersion: '0.3.0',
      deviceId: 'v0-3-t17-inspector-device',
      activeJobs: 0,
    );
  }
}

class _StubGalleryRepo implements GalleryRepository {
  static const List<CharacterSummaryDto> _characters = <CharacterSummaryDto>[
    CharacterSummaryDto(
      id: 'char-lyra',
      name: 'Lyra',
      tags: <String>['tavern'],
      updatedHlc: '1000-0000-dev',
    ),
    CharacterSummaryDto(
      id: 'char-mira',
      name: 'Mira',
      tags: <String>['tavern'],
      updatedHlc: '1000-0001-dev',
    ),
  ];

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => _characters;

  @override
  Future<CharacterDetailDto> getCharacter(String id) async {
    final summary = _characters.firstWhere((c) => c.id == id);
    return CharacterDetailDto(
      id: id,
      rev: BigInt.one,
      updatedAt: '2026-12-31T00:00:00.000Z',
      name: summary.name,
      description: '',
      personality: '',
      scenario: '',
      firstMes: '',
      mesExample: '',
      systemPrompt: '',
      postHistoryInstructions: '',
      alternateGreetings: const <String>[],
      groupOnlyGreetings: const <String>[],
      creator: '',
      characterVersion: '1.0',
      creatorNotes: '',
      tags: summary.tags,
      sourceSpec: 'chara_card_v3',
      boundWorldInfoIds: const <String>[],
      assets: const <CharacterAssetDto>[],
      regexScripts: const <RegexScriptDto>[],
      extensionsJson: '{}',
    );
  }

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) =>
      throw UnimplementedError();

  @override
  Future<ImportCharacterResultDto> importCharacterBytes({
    required String filename,
    required Uint8List bytes,
  }) => throw UnimplementedError();

  @override
  Future<ExportPngResultDto> exportCharacterPng({
    required String id,
    required bool writeV2Backfill,
  }) => throw UnimplementedError();

  @override
  Future<ExportCharxResultDto> exportCharacterCharx({required String id}) =>
      throw UnimplementedError();

  @override
  Future<void> deleteCharacter(String id) async {}

  @override
  Future<Uint8List> getBlobBytes(String relPath) async => Uint8List(0);

  @override
  Future<String> putBlobBytes({
    required Uint8List bytes,
    required String ext,
  }) async => 'blobs/ab/stub.$ext';

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();
}

class _StubWorldInfoRepo implements WorldInfoRepository {
  @override
  Future<List<WorldInfoSummaryDto>> listWorldInfos() async =>
      const <WorldInfoSummaryDto>[];

  @override
  Future<WorldInfoDto> getWorldInfo(String id) => throw UnimplementedError();

  @override
  Future<WorldInfoDto> upsertWorldInfo(WorldInfoDto dto) =>
      throw UnimplementedError();

  @override
  Future<void> deleteWorldInfo(String id) async {}
}

class _StubSettingsRepo implements SettingsRepository {
  @override
  Future<List<PersonaDto>> listPersonas() async => const <PersonaDto>[];

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) =>
      throw UnimplementedError();

  @override
  Future<void> deletePersona(String id) async {}

  @override
  Future<RebuildStatsDto> rebuildLocalIndex() async => const RebuildStatsDto(
    characters: 2,
    personas: 0,
    worldInfos: 0,
    presets: 0,
    chats: 1,
    groupChats: 1,
    messagesIndexed: 3,
    conflicts: 0,
    rebuiltAt: '2026-12-31T00:00:00.000Z',
  );
}

class _StubAuditLogRepo implements AuditLogRepository {
  @override
  Future<AuditLogPolicyDto> getPolicy() async => const AuditLogPolicyDto(
    enabled: false,
    retentionDays: 30,
    maxEntries: 1000,
  );

  @override
  Future<AuditLogPolicyDto> updatePolicy(AuditLogPolicyDto policy) async =>
      policy;

  @override
  Future<AuditLogPageDto> listLogs({
    String? category,
    int limit = 100,
    int offset = 0,
  }) async =>
      const AuditLogPageDto(entries: <AuditLogEntryDto>[], totalCount: 0);

  @override
  Future<bool> appendClientLog(ClientAuditLogInputDto entry) async => false;

  @override
  Future<AuditLogPruneResultDto> pruneLogs() async =>
      const AuditLogPruneResultDto(removedCount: 0, remainingCount: 0);

  @override
  Future<int> clearLogs() async => 0;

  @override
  Future<String> exportJsonl() async => '';
}

class _StoredChat {
  _StoredChat({
    required this.meta,
    required this.messages,
    required this.activeLeafMsgId,
  });

  ChatMetaDto meta;
  final List<ChatMessageDto> messages;
  String? activeLeafMsgId;

  ChatTreeDto toTreeDto() {
    final byId = <String, ChatMessageDto>{for (final m in messages) m.id: m};
    final path = <String>[];
    var cursor = activeLeafMsgId;
    final visited = <String>{};
    while (cursor != null && visited.add(cursor)) {
      final node = byId[cursor];
      if (node == null) {
        break;
      }
      path.add(node.id);
      cursor = node.parentId;
    }
    return ChatTreeDto(
      meta: meta,
      messages: List<ChatMessageDto>.unmodifiable(messages),
      activeLeafMsgId: activeLeafMsgId,
      activePathIds: path.reversed.toList(growable: false),
    );
  }
}

class _FakeChatRepository implements ChatRepository {
  final Map<String, _StoredChat> _chats = <String, _StoredChat>{};

  void seedChat(_StoredChat chat) => _chats[chat.meta.id] = chat;

  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) async {
    return <ChatSummaryDto>[
      for (final chat in _chats.values)
        ChatSummaryDto(
          id: chat.meta.id,
          title: chat.meta.title,
          characterId: chat.meta.characterId,
          messageCount: BigInt.from(chat.messages.length),
          lastMessagePreview: chat.meta.lastMessagePreview,
          updatedHlc: chat.meta.updatedAt,
        ),
    ];
  }

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteChat(String chatId) async {
    _chats.remove(chatId);
  }

  @override
  Future<ChatTreeDto> getChatTree(String chatId) async {
    final stored = _chats[chatId];
    if (stored == null) {
      throw DuskError(
        code: DuskErrorCode.notFound,
        messageKey: 'error.chat.not_found',
        detail: 'chat $chatId not found',
        retryable: false,
      );
    }
    return stored.toTreeDto();
  }

  @override
  Stream<ChatStreamEventDto> streamSendMessage(SendMessageRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Stream<ChatStreamEventDto> streamRegenerateSwipe(RegenerateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<ChatMessageDto> editMessageContent({
    required String chatId,
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteMessageSoft({
    required String chatId,
    required String msgId,
  }) async {}

  @override
  Future<void> setActiveBranch({
    required String chatId,
    required String leafMsgId,
  }) async {}

  @override
  Future<void> setActiveSwipe({
    required String chatId,
    required String msgId,
    required int swipeIndex,
  }) async {}

  @override
  Future<ChatMetaDto> updateAuthorNote({
    required String chatId,
    required AuthorNoteDto note,
  }) => throw UnimplementedError();

  @override
  Future<ReasoningOverrideDto?> getChatGenerationOverride(
    String chatId,
  ) async => null;

  @override
  Future<void> setChatGenerationOverride(
    String chatId,
    ReasoningOverrideDto? overrideDto,
  ) async {}

  @override
  Future<bool> cancelJob(String jobId) async => true;

  @override
  Future<ChatMessageDto> setMessageHidden({
    required String chatId,
    required String msgId,
    required bool hidden,
    bool isGroup = false,
  }) => throw UnimplementedError();

  @override
  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  ) => const Stream<ChatStreamEventDto>.empty();

  @override
  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<ChatStorySummaryDto> updateChatSummary({
    required String chatId,
    required bool isGroup,
    required ChatStorySummaryDto summary,
  }) async => summary;

  @override
  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();
}

class _StoredGroup {
  _StoredGroup({
    required this.meta,
    required this.messages,
    required this.activeLeafMsgId,
  });

  GroupChatMetaDto meta;
  final List<ChatMessageDto> messages;
  String? activeLeafMsgId;

  GroupChatTreeDto toTreeDto() {
    final byId = <String, ChatMessageDto>{for (final m in messages) m.id: m};
    final path = <String>[];
    var cursor = activeLeafMsgId;
    final visited = <String>{};
    while (cursor != null && visited.add(cursor)) {
      final node = byId[cursor];
      if (node == null) {
        break;
      }
      path.add(node.id);
      cursor = node.parentId;
    }
    return GroupChatTreeDto(
      meta: meta,
      messages: List<ChatMessageDto>.unmodifiable(messages),
      activeLeafMsgId: activeLeafMsgId,
      activePathIds: path.reversed.toList(growable: false),
    );
  }
}

class _FakeGroupChatRepository implements GroupChatRepository {
  final Map<String, _StoredGroup> _groups = <String, _StoredGroup>{};

  void seedGroup(_StoredGroup group) => _groups[group.meta.id] = group;

  @override
  Future<List<GroupChatSummaryDto>> listGroupChats() async {
    return <GroupChatSummaryDto>[
      for (final group in _groups.values)
        GroupChatSummaryDto(
          id: group.meta.id,
          title: group.meta.title,
          memberCharacterIds: <String>[
            for (final m in group.meta.members) m.characterId,
          ],
          primaryCharId:
              group.meta.members.isEmpty
                  ? null
                  : group.meta.members.first.characterId,
          messageCount: BigInt.from(group.messages.length),
          lastMessagePreview: group.meta.lastMessagePreview,
          updatedHlc: group.meta.updatedAt,
        ),
    ];
  }

  @override
  Future<GroupChatMetaDto> createGroupChat(CreateGroupChatRequestDto req) =>
      throw UnimplementedError();

  @override
  Future<GroupChatTreeDto> getGroupChat(String groupId) async {
    final stored = _groups[groupId];
    if (stored == null) {
      throw DuskError(
        code: DuskErrorCode.notFound,
        messageKey: 'error.chat.not_found',
        detail: 'group $groupId not found',
        retryable: false,
      );
    }
    return stored.toTreeDto();
  }

  @override
  Future<GroupChatMetaDto> updateGroupChatMeta(
    UpdateGroupChatMetaRequestDto req,
  ) => throw UnimplementedError();

  @override
  Future<void> deleteGroupChat(String groupId) async {
    _groups.remove(groupId);
  }

  @override
  Future<ChatMessageDto> appendGroupUserMessage({
    required String groupId,
    required String content,
    String? parentMsgId,
  }) => throw UnimplementedError();

  @override
  Stream<ChatStreamEventDto> streamGroupChatTurn(GroupGenerateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<DisplayRegexBatchResultDto> applyDisplayRegexBatch(
    DisplayRegexBatchRequestDto req,
  ) async {
    return DisplayRegexBatchResultDto(
      items: <DisplayRegexOutputItemDto>[
        for (final item in req.items)
          DisplayRegexOutputItemDto(id: item.id, text: item.text),
      ],
      diagnostics: const <EngineDiagnosticDto>[],
    );
  }

  @override
  Future<bool> cancelJob(String jobId) async => true;

  @override
  Future<ChatMessageDto> setMessageHidden({
    required String groupId,
    required String msgId,
    required bool hidden,
  }) => throw UnimplementedError();

  @override
  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  ) => const Stream<ChatStreamEventDto>.empty();

  @override
  Stream<ChatStreamEventDto> streamImpersonate(ImpersonateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<ChatStorySummaryDto> updateChatSummary({
    required String groupId,
    required ChatStorySummaryDto summary,
  }) async => summary;

  @override
  Stream<ChatStreamEventDto> streamSummarizeChat(SummarizeChatRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();
}

/// Records every preview request and returns a rich canned inspection.
class _FakePromptInspectorRepository implements PromptInspectorRepository {
  final List<PromptPreviewRequestDto> requests = <PromptPreviewRequestDto>[];

  static const Map<String, String> _speakerNames = <String, String>{
    'char-lyra': 'Lyra',
    'char-mira': 'Mira',
  };

  @override
  Future<PromptInspectionDto> previewChatPrompt(
    PromptPreviewRequestDto req,
  ) async {
    requests.add(req);
    final speakerId = req.speakerCharacterId ?? 'char-lyra';
    return PromptInspectionDto(
      assembledMessages: const <AssembledMessageDto>[
        AssembledMessageDto(
          role: MessageRoleDto.system,
          sourceTag: 'world_info:lore-tavern',
          content: '酒馆里点着温暖的灯笼。',
          estimatedTokens: 32,
        ),
        AssembledMessageDto(
          role: MessageRoleDto.user,
          sourceTag: 'chat_history',
          content: '今晚有什么故事？',
          estimatedTokens: 18,
        ),
        AssembledMessageDto(
          role: MessageRoleDto.assistant,
          sourceTag: 'char_description',
          content: 'Lyra 翻开账本，微微一笑。',
          estimatedTokens: 24,
        ),
      ],
      tokenBreakdown: const PromptTokenBreakdownDto(
        system: 120,
        character: 340,
        persona: 60,
        worldInfo: 200,
        authorNote: 40,
        history: 900,
        reservedResponse: 400,
        maxContext: 4000,
        totalPrompt: 1660,
        trimmedHistoryCount: 3,
      ),
      worldInfoActivated: const <ActivatedWorldInfoDto>[
        ActivatedWorldInfoDto(
          uid: 'lore-tavern',
          name: '酒馆设定',
          activationReason: 'constant',
          estimatedTokens: 32,
        ),
        ActivatedWorldInfoDto(
          uid: 'lore-lantern',
          name: '',
          activationReason: 'direct_match',
          estimatedTokens: 28,
        ),
        ActivatedWorldInfoDto(
          uid: 'lore-rune',
          name: '符文铭文',
          activationReason: 'regex_match',
          estimatedTokens: 44,
        ),
        ActivatedWorldInfoDto(
          uid: 'lore-deep',
          name: '深层历史',
          activationReason: 'recursive',
          step: 2,
          estimatedTokens: 51,
        ),
        ActivatedWorldInfoDto(
          uid: 'lore-sticky',
          name: '持续设定',
          activationReason: 'sticky',
          remainingTurns: 3,
          estimatedTokens: 45,
        ),
      ],
      worldInfoSkippedBudget: const <String>['lore-budget'],
      worldInfoSuppressedTemporal: const <SuppressedTemporalDto>[
        SuppressedTemporalDto(
          uid: 'lore-delay',
          name: '延迟条目',
          reason: 'delay',
          remainingTurns: 2,
        ),
        SuppressedTemporalDto(
          uid: 'lore-cooldown',
          name: '冷却条目',
          reason: 'cooldown',
          remainingTurns: 5,
        ),
      ],
      diagnostics: const <EngineDiagnosticDto>[
        EngineDiagnosticDto(
          code: 'RegexUnsupported',
          sourceId: 'script-hide-secret',
          detail: 'unsupported lookbehind',
        ),
        EngineDiagnosticDto(
          code: 'RegexBudgetExceeded',
          sourceId: 'script-long',
          detail: 'backtrack budget exceeded',
        ),
        EngineDiagnosticDto(
          code: 'FormatUnsupported',
          sourceId: 'group_generation_mode',
          detail: 'join mode falls back to swap in v0.3',
        ),
      ],
      resolvedSpeakerId: speakerId,
      resolvedSpeakerName: _speakerNames[speakerId] ?? 'Lyra',
    );
  }
}

_StoredChat _buildSeededChat() {
  return _StoredChat(
    meta: ChatMetaDto(
      id: 'chat-1',
      title: 'Lyra — 灯下夜谈',
      characterId: 'char-lyra',
      extraWorldInfoIds: const <String>[],
      activeLeafMsgId: 'm2',
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.from(2),
      lastMessagePreview: '今晚有什么故事？',
      updatedAt: '2026-12-31T00:00:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    ),
    messages: <ChatMessageDto>[
      ChatMessageDto(
        id: 'm1',
        rev: BigInt.one,
        createdAt: '2026-12-31T00:00:00.000Z',
        updatedAt: '2026-12-31T00:00:00.000Z',
        role: MessageRoleDto.assistant,
        speakerId: 'char-lyra',
        speakerName: 'Lyra',
        activeSwipe: 0,
        swipes: <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-m1',
            content: '欢迎回到暮光酒馆。',
            createdAt: '2026-12-31T00:00:00.000Z',
          ),
        ],
        isHidden: false,
      ),
      ChatMessageDto(
        id: 'm2',
        parentId: 'm1',
        rev: BigInt.one,
        createdAt: '2026-12-31T00:01:00.000Z',
        updatedAt: '2026-12-31T00:01:00.000Z',
        role: MessageRoleDto.user,
        speakerName: 'ChenDusk',
        activeSwipe: 0,
        swipes: <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-m2',
            content: '今晚有什么故事？',
            createdAt: '2026-12-31T00:01:00.000Z',
          ),
        ],
        isHidden: false,
      ),
    ],
    activeLeafMsgId: 'm2',
  );
}

_StoredGroup _buildSeededGroup() {
  return _StoredGroup(
    meta: GroupChatMetaDto(
      id: 'group-1',
      title: '酒馆夜谈',
      extraWorldInfoIds: const <String>[],
      members: const <GroupMemberDto>[
        GroupMemberDto(
          characterId: 'char-lyra',
          enabled: true,
          muted: false,
          talkativeness: 0.5,
          order: 0,
        ),
        GroupMemberDto(
          characterId: 'char-mira',
          enabled: true,
          muted: false,
          talkativeness: 0.4,
          order: 1,
        ),
      ],
      activationStrategy: GroupActivationStrategyDto.natural,
      allowSelfResponse: false,
      generationMode: GroupGenerationModeDto.swap,
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.from(2),
      lastMessagePreview: '今晚有什么故事？',
      updatedAt: '2026-12-31T00:00:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    ),
    messages: <ChatMessageDto>[
      ChatMessageDto(
        id: 'g1',
        rev: BigInt.one,
        createdAt: '2026-12-31T00:00:00.000Z',
        updatedAt: '2026-12-31T00:00:00.000Z',
        role: MessageRoleDto.assistant,
        speakerId: 'char-lyra',
        speakerName: 'Lyra',
        activeSwipe: 0,
        swipes: <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-g1',
            content: '欢迎回到暮光酒馆。',
            createdAt: '2026-12-31T00:00:00.000Z',
          ),
        ],
        isHidden: false,
      ),
      ChatMessageDto(
        id: 'g2',
        parentId: 'g1',
        rev: BigInt.one,
        createdAt: '2026-12-31T00:01:00.000Z',
        updatedAt: '2026-12-31T00:01:00.000Z',
        role: MessageRoleDto.user,
        speakerName: 'ChenDusk',
        activeSwipe: 0,
        swipes: <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-g2',
            content: '今晚有什么故事？',
            createdAt: '2026-12-31T00:01:00.000Z',
          ),
        ],
        isHidden: false,
      ),
    ],
    activeLeafMsgId: 'g2',
  );
}

void main() {
  Future<ProviderContainer> pumpApp(
    WidgetTester tester, {
    required SharedPreferences prefs,
    required SecretStorageBackend secretBackend,
    required _FakePromptInspectorRepository inspectorRepo,
    required String initialLocation,
    _FakeChatRepository? chatRepo,
    _FakeGroupChatRepository? groupRepo,
    Size size = const Size(390, 844),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    final router = createAppRouter(initialLocation: initialLocation);
    addTearDown(router.dispose);

    final container = ProviderContainer(
      overrides: [
        sharedPreferencesProvider.overrideWithValue(prefs),
        coreStatusProvider.overrideWith(_MockCoreStatusNotifier.new),
        galleryRepositoryProvider.overrideWithValue(_StubGalleryRepo()),
        worldInfoRepositoryProvider.overrideWithValue(_StubWorldInfoRepo()),
        settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
        auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
        presetRepositoryProvider.overrideWithValue(_StubPresetRepo()),
        chatRepositoryProvider.overrideWithValue(
          chatRepo ?? _FakeChatRepository(),
        ),
        groupChatRepositoryProvider.overrideWithValue(
          groupRepo ?? _FakeGroupChatRepository(),
        ),
        promptInspectorRepositoryProvider.overrideWithValue(inspectorRepo),
        promptInspectorDebounceProvider.overrideWithValue(Duration.zero),
        secretStorageBackendProvider.overrideWithValue(secretBackend),
        chatStreamThrottleDurationProvider.overrideWithValue(Duration.zero),
        appRouterProvider.overrideWithValue(router),
      ],
    );
    addTearDown(container.dispose);

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: const DuskTavernApp(),
      ),
    );
    await tester.pumpAndSettle();
    return container;
  }

  group('Prompt Inspector tabs', () {
    testWidgets(
      'renders token distribution, world info diagnostics, final prompt, and switches group perspective',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final groupRepo =
            _FakeGroupChatRepository()..seedGroup(_buildSeededGroup());
        final inspectorRepo = _FakePromptInspectorRepository();

        await pumpApp(
          tester,
          prefs: prefs,
          secretBackend: InMemorySecretBackend(),
          inspectorRepo: inspectorRepo,
          groupRepo: groupRepo,
          initialLocation: AppRoutes.groupChatDetail('group-1'),
          size: const Size(1440, 900),
        );

        // Desktop three-pane workbench is auto-expanded.
        expect(find.byKey(const Key('chat_workbench')), findsOneWidget);
        expect(find.byKey(const Key('chat_workbench_sidebar')), findsOneWidget);
        expect(
          find.byKey(const Key('chat_workbench_inspector')),
          findsOneWidget,
        );
        expect(find.byKey(const Key('prompt_inspector_panel')), findsOneWidget);
        expect(inspectorRepo.requests, isNotEmpty);
        expect(inspectorRepo.requests.first.isGroup, isTrue);
        expect(inspectorRepo.requests.first.chatId, 'group-1');

        // Tab 1 — token distribution.
        expect(find.byKey(const Key('inspector_token_bar')), findsOneWidget);
        expect(
          find.byKey(const Key('inspector_token_legend_system')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('inspector_token_legend_reserved')),
          findsOneWidget,
        );
        expect(find.byKey(const Key('inspector_trimmed_note')), findsOneWidget);
        expect(find.textContaining('因上下文上限已裁剪 3 条历史消息'), findsOneWidget);
        expect(find.text('120 Token'), findsOneWidget);

        // Tab 2 — World Info activation reasons and diagnostics.
        await tester.ensureVisible(
          find.byKey(const Key('inspector_tab_world_info')),
        );
        await tester.tap(find.byKey(const Key('inspector_tab_world_info')));
        await tester.pumpAndSettle();

        expect(find.text('常驻'), findsOneWidget);
        expect(find.text('关键词命中'), findsOneWidget);
        expect(find.text('正则命中'), findsOneWidget);
        expect(find.text('第 2 步递归'), findsOneWidget);
        expect(find.text('持续激活（剩余 3 轮）'), findsOneWidget);
        // Entry titles replace raw uids; entries without a title fall back.
        expect(find.text('酒馆设定'), findsOneWidget);
        expect(find.text('lore-lantern'), findsOneWidget);
        expect(
          find.byKey(const Key('inspector_skipped_lore-budget')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('inspector_suppressed_lore-delay')),
          findsOneWidget,
        );
        expect(find.text('延迟中（剩余 2 轮）'), findsOneWidget);
        expect(find.text('冷却中（剩余 5 轮）'), findsOneWidget);
        final worldInfoList = find.descendant(
          of: find.byKey(const Key('inspector_world_info_list')),
          matching: find.byType(Scrollable),
        );
        await tester.scrollUntilVisible(
          find.byKey(const Key('inspector_diagnostic_2')),
          240,
          scrollable: worldInfoList,
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('inspector_diagnostic_2')), findsOneWidget);
        expect(find.text('合并发言暂未开放'), findsOneWidget);

        await tester.scrollUntilVisible(
          find.byKey(const Key('inspector_diagnostic_0')),
          -240,
          scrollable: worldInfoList,
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('inspector_diagnostic_0')), findsOneWidget);
        expect(find.byKey(const Key('inspector_diagnostic_1')), findsOneWidget);
        expect(find.text('正则规则未生效'), findsOneWidget);
        expect(find.text('正则处理超出预算'), findsOneWidget);
        // Raw engine detail must never reach end users.
        expect(find.textContaining('backtrack budget exceeded'), findsNothing);
        expect(find.textContaining('group_generation_mode'), findsNothing);

        // Tab 3 — final assembled prompt blocks.
        await tester.ensureVisible(
          find.byKey(const Key('inspector_tab_prompt')),
        );
        await tester.tap(find.byKey(const Key('inspector_tab_prompt')));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const Key('inspector_prompt_block_0')),
          findsOneWidget,
        );
        expect(find.text('世界书'), findsWidgets);
        expect(find.text('历史消息'), findsWidgets);
        expect(
          find.byKey(const Key('inspector_prompt_content_0')),
          findsNothing,
        );
        await tester.tap(find.byKey(const Key('inspector_prompt_toggle_0')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('inspector_prompt_content_0')),
          findsOneWidget,
        );
        expect(find.text('酒馆里点着温暖的灯笼。'), findsOneWidget);

        // Group perspective switching re-requests the preview.
        final before = inspectorRepo.requests.length;
        await tester.ensureVisible(
          find.byKey(const Key('inspector_speaker_char-mira')),
        );
        await tester.tap(find.byKey(const Key('inspector_speaker_char-mira')));
        await tester.pumpAndSettle();
        expect(inspectorRepo.requests.length, greaterThan(before));
        expect(inspectorRepo.requests.last.speakerCharacterId, 'char-mira');
        expect(find.text('当前视角：Mira'), findsOneWidget);

        // Performance guardrail: zero BackdropFilter inside the inspector.
        expect(
          find.descendant(
            of: find.byKey(const Key('chat_workbench_inspector')),
            matching: find.byType(BackdropFilter),
          ),
          findsNothing,
        );
      },
    );
  });

  group('Desktop three-pane workbench', () {
    testWidgets('collapses and expands sidebar and inspector at 1440x900', (
      tester,
    ) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final chatRepo = _FakeChatRepository()..seedChat(_buildSeededChat());
      final inspectorRepo = _FakePromptInspectorRepository();

      await pumpApp(
        tester,
        prefs: prefs,
        secretBackend: InMemorySecretBackend(),
        inspectorRepo: inspectorRepo,
        chatRepo: chatRepo,
        initialLocation: AppRoutes.chatDetail('chat-1'),
        size: const Size(1440, 900),
      );

      expect(find.byKey(const Key('chat_workbench_sidebar')), findsOneWidget);
      expect(find.byKey(const Key('chat_workbench_inspector')), findsOneWidget);
      expect(find.byKey(const Key('chat_message_list')), findsOneWidget);

      await tester.tap(find.byKey(const Key('chat_sidebar_toggle_button')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_workbench_sidebar')), findsNothing);
      expect(find.byKey(const Key('chat_workbench_inspector')), findsOneWidget);

      await tester.tap(find.byKey(const Key('chat_sidebar_toggle_button')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_workbench_sidebar')), findsOneWidget);

      await tester.tap(find.byKey(const Key('chat_inspector_toggle_button')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_workbench_inspector')), findsNothing);

      await tester.tap(find.byKey(const Key('chat_inspector_toggle_button')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_workbench_inspector')), findsOneWidget);
    });

    testWidgets(
      'hides the inspector at 1024x768 until the sidebar is collapsed',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final chatRepo = _FakeChatRepository()..seedChat(_buildSeededChat());
        final inspectorRepo = _FakePromptInspectorRepository();

        await pumpApp(
          tester,
          prefs: prefs,
          secretBackend: InMemorySecretBackend(),
          inspectorRepo: inspectorRepo,
          chatRepo: chatRepo,
          initialLocation: AppRoutes.chatDetail('chat-1'),
          size: const Size(1024, 768),
        );

        expect(find.byKey(const Key('chat_workbench_sidebar')), findsOneWidget);
        expect(find.byKey(const Key('chat_workbench_inspector')), findsNothing);

        // At 1024x768 with the sidebar open, the inline inspector pane does
        // not fit, so the toggle stays active and falls back to a modal sheet.
        final toggle = tester.widget<IconButton>(
          find.byKey(const Key('chat_inspector_toggle_button')),
        );
        expect(toggle.onPressed, isNotNull);

        // Collapsing the sidebar frees enough width for the inspector pane.
        await tester.tap(find.byKey(const Key('chat_sidebar_toggle_button')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('chat_workbench_sidebar')), findsNothing);
        expect(
          find.byKey(const Key('chat_workbench_inspector')),
          findsOneWidget,
        );

        final enabledToggle = tester.widget<IconButton>(
          find.byKey(const Key('chat_inspector_toggle_button')),
        );
        expect(enabledToggle.onPressed, isNotNull);

        await tester.tap(find.byKey(const Key('chat_inspector_toggle_button')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('chat_workbench_inspector')), findsNothing);
      },
    );
  });

  group('Narrow layout', () {
    testWidgets('opens the same inspector from the top bar as a modal sheet', (
      tester,
    ) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final chatRepo = _FakeChatRepository()..seedChat(_buildSeededChat());
      final inspectorRepo = _FakePromptInspectorRepository();

      await pumpApp(
        tester,
        prefs: prefs,
        secretBackend: InMemorySecretBackend(),
        inspectorRepo: inspectorRepo,
        chatRepo: chatRepo,
        initialLocation: AppRoutes.chatDetail('chat-1'),
        size: const Size(390, 844),
      );

      expect(find.byKey(const Key('chat_workbench')), findsNothing);
      expect(find.byKey(const Key('chat_workbench_sidebar')), findsNothing);
      expect(find.byKey(const Key('prompt_inspector_panel')), findsNothing);
      expect(
        find.byKey(const Key('chat_inspector_sheet_button')),
        findsOneWidget,
      );

      await tester.tap(find.byKey(const Key('chat_inspector_sheet_button')));
      await tester.pumpAndSettle();

      expect(find.byKey(const Key('prompt_inspector_panel')), findsOneWidget);
      expect(find.byKey(const Key('inspector_token_bar')), findsOneWidget);
      expect(
        find.descendant(
          of: find.byKey(const Key('prompt_inspector_panel')),
          matching: find.byType(BackdropFilter),
        ),
        findsNothing,
      );
      expect(
        find.byType(BackdropFilter).evaluate().length,
        lessThanOrEqualTo(2),
      );
    });
  });
}
