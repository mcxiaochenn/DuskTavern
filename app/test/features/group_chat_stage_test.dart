import 'dart:async';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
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
      deviceId: 'v1-9-group-stage-device',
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
    CharacterSummaryDto(
      id: 'char-otto',
      name: 'Otto',
      tags: <String>['tavern'],
      updatedHlc: '1000-0002-dev',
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
    characters: 3,
    personas: 0,
    worldInfos: 0,
    presets: 0,
    chats: 0,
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

class _StubChatRepository implements ChatRepository {
  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) async =>
      const <ChatSummaryDto>[];

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteChat(String chatId) async {}

  @override
  Future<ChatTreeDto> getChatTree(String chatId) => throw UnimplementedError();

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
  final List<CreateGroupChatRequestDto> createRequests =
      <CreateGroupChatRequestDto>[];
  final List<GroupGenerateRequestDto> turnRequests =
      <GroupGenerateRequestDto>[];
  final List<UpdateGroupChatMetaRequestDto> updateRequests =
      <UpdateGroupChatMetaRequestDto>[];
  final List<String> appendedUserMessages = <String>[];
  final List<String> cancelledJobIds = <String>[];
  int displayBatchCalls = 0;

  void seedGroup(_StoredGroup group) {
    _groups[group.meta.id] = group;
  }

  @override
  Future<List<GroupChatSummaryDto>> listGroupChats() async {
    return <GroupChatSummaryDto>[
      for (final g in _groups.values)
        GroupChatSummaryDto(
          id: g.meta.id,
          title: g.meta.title,
          memberCharacterIds: <String>[
            for (final m in g.meta.members) m.characterId,
          ],
          primaryCharId:
              g.meta.members.isEmpty ? null : g.meta.members.first.characterId,
          messageCount: BigInt.from(g.messages.length),
          lastMessagePreview: g.meta.lastMessagePreview,
          updatedHlc: g.meta.updatedAt,
        ),
    ];
  }

  @override
  Future<GroupChatMetaDto> createGroupChat(
    CreateGroupChatRequestDto req,
  ) async {
    createRequests.add(req);
    if (req.memberCharacterIds.length < 2) {
      throw const DuskError(
        code: DuskErrorCode.invalidInput,
        messageKey: 'error.group.too_few_members',
        detail: 'group chat requires at least 2 distinct characters',
        retryable: false,
      );
    }
    final members = <GroupMemberDto>[
      for (var i = 0; i < req.memberCharacterIds.length; i++)
        GroupMemberDto(
          characterId: req.memberCharacterIds[i],
          enabled: true,
          muted: false,
          talkativeness: 0.5,
          order: i,
        ),
    ];
    final meta = GroupChatMetaDto(
      id: 'group-${_groups.length + 1}',
      title: req.title.trim().isEmpty ? '群聊' : req.title.trim(),
      personaId: req.personaId,
      presetId: req.presetId,
      extraWorldInfoIds: req.extraWorldInfoIds,
      members: members,
      activationStrategy: req.activationStrategy,
      allowSelfResponse: req.allowSelfResponse,
      generationMode: req.generationMode,
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.zero,
      lastMessagePreview: '',
      updatedAt: '2026-12-31T00:00:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    );
    _groups[meta.id] = _StoredGroup(
      meta: meta,
      messages: <ChatMessageDto>[],
      activeLeafMsgId: null,
    );
    return meta;
  }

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
  ) async {
    updateRequests.add(req);
    final stored = _groups[req.groupId]!;
    stored.meta = GroupChatMetaDto(
      id: stored.meta.id,
      title: req.title.trim().isEmpty ? stored.meta.title : req.title.trim(),
      personaId: req.personaId,
      presetId: req.presetId,
      extraWorldInfoIds: req.extraWorldInfoIds,
      members: req.members,
      activationStrategy: req.activationStrategy,
      allowSelfResponse: req.allowSelfResponse,
      generationMode: req.generationMode,
      activeLeafMsgId: stored.activeLeafMsgId,
      authorNote: req.authorNote,
      messageCount: BigInt.from(stored.messages.length),
      lastMessagePreview: stored.meta.lastMessagePreview,
      updatedAt: '2026-12-31T00:10:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    );
    return stored.meta;
  }

  @override
  Future<void> deleteGroupChat(String groupId) async {
    _groups.remove(groupId);
  }

  @override
  Future<ChatMessageDto> appendGroupUserMessage({
    required String groupId,
    required String content,
    String? parentMsgId,
  }) async {
    appendedUserMessages.add(content);
    final stored = _groups[groupId]!;
    final id = 'u-${stored.messages.length + 1}';
    final msg = ChatMessageDto(
      id: id,
      parentId: parentMsgId,
      rev: BigInt.one,
      createdAt: '2026-12-31T00:20:00.000Z',
      updatedAt: '2026-12-31T00:20:00.000Z',
      role: MessageRoleDto.user,
      speakerName: 'ChenDusk',
      activeSwipe: 0,
      swipes: <MessageSwipeDto>[
        MessageSwipeDto(
          swipeId: 'sw-$id',
          content: content,
          createdAt: '2026-12-31T00:20:00.000Z',
        ),
      ],
      isHidden: false,
    );
    stored.messages.add(msg);
    stored.activeLeafMsgId = id;
    return msg;
  }

  @override
  Stream<ChatStreamEventDto> streamGroupChatTurn(GroupGenerateRequestDto req) {
    turnRequests.add(req);
    return const Stream<ChatStreamEventDto>.empty();
  }

  @override
  Future<DisplayRegexBatchResultDto> applyDisplayRegexBatch(
    DisplayRegexBatchRequestDto req,
  ) async {
    displayBatchCalls += 1;
    return DisplayRegexBatchResultDto(
      items: <DisplayRegexOutputItemDto>[
        for (final item in req.items)
          DisplayRegexOutputItemDto(
            id: item.id,
            text: item.text.replaceAll('SECRET', '（已隐藏）'),
          ),
      ],
      diagnostics: const <EngineDiagnosticDto>[],
    );
  }

  @override
  Future<bool> cancelJob(String jobId) async {
    cancelledJobIds.add(jobId);
    return true;
  }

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

_StoredGroup _buildSeededGroup() {
  const authorNote = AuthorNoteDto(
    content: '',
    depth: 4,
    role: MessageRoleDto.system,
    enabled: false,
  );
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
          muted: true,
          talkativeness: 0.3,
          order: 1,
        ),
      ],
      activationStrategy: GroupActivationStrategyDto.natural,
      allowSelfResponse: false,
      generationMode: GroupGenerationModeDto.swap,
      authorNote: authorNote,
      messageCount: BigInt.from(3),
      lastMessagePreview: 'Mira 的原始回复',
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
        swipes: const <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-m1',
            content: 'Lyra 提到 SECRET 计划',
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
        swipes: const <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-m2',
            content: '继续说',
            createdAt: '2026-12-31T00:01:00.000Z',
          ),
        ],
        isHidden: false,
      ),
      ChatMessageDto(
        id: 'm3',
        parentId: 'm2',
        rev: BigInt.one,
        createdAt: '2026-12-31T00:02:00.000Z',
        updatedAt: '2026-12-31T00:02:00.000Z',
        role: MessageRoleDto.assistant,
        speakerId: 'char-mira',
        speakerName: 'Mira',
        activeSwipe: 0,
        swipes: const <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-m3-a',
            content: 'Mira 的原始回复 SECRET',
            createdAt: '2026-12-31T00:02:00.000Z',
          ),
          MessageSwipeDto(
            swipeId: 'sw-m3-b',
            content: 'Mira 的合并回复',
            createdAt: '2026-12-31T00:02:00.000Z',
            conflictOrigin: 'sync-merge',
          ),
        ],
        isHidden: false,
      ),
    ],
    activeLeafMsgId: 'm3',
  );
}

void main() {
  Future<ProviderContainer> pumpApp(
    WidgetTester tester, {
    required _FakeGroupChatRepository groupRepo,
    required SharedPreferences prefs,
    required SecretStorageBackend secretBackend,
    required String initialLocation,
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
        chatRepositoryProvider.overrideWithValue(_StubChatRepository()),
        groupChatRepositoryProvider.overrideWithValue(groupRepo),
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

  group('Group chat creation', () {
    testWidgets(
      'create sheet blocks fewer than two members and creates a group with two',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final repo = _FakeGroupChatRepository();

        await pumpApp(
          tester,
          groupRepo: repo,
          prefs: prefs,
          secretBackend: InMemorySecretBackend(),
          initialLocation: AppRoutes.chat,
        );

        await tester.tap(find.byKey(const Key('chat_list_new_group_button')));
        await tester.pumpAndSettle();

        DuskPillButton submitButton() => tester.widget<DuskPillButton>(
          find.byKey(const Key('group_create_submit_button')),
        );

        expect(
          find.byKey(const Key('group_create_submit_button')),
          findsOneWidget,
        );
        expect(submitButton().onPressed, isNull);
        expect(find.byKey(const Key('group_create_hint')), findsOneWidget);

        await tester.tap(
          find.byKey(const Key('group_create_member_char-lyra')),
        );
        await tester.pumpAndSettle();
        expect(submitButton().onPressed, isNull);

        await tester.tap(
          find.byKey(const Key('group_create_member_char-mira')),
        );
        await tester.pumpAndSettle();
        expect(submitButton().onPressed, isNotNull);

        await tester.enterText(
          find.byKey(const Key('group_create_title_input')),
          '酒馆夜谈',
        );
        await tester.tap(find.byKey(const Key('group_create_submit_button')));
        await tester.pumpAndSettle();

        expect(repo.createRequests.length, 1);
        expect(
          repo.createRequests.single.memberCharacterIds,
          containsAll(<String>['char-lyra', 'char-mira']),
        );
        expect(repo.createRequests.single.title, '酒馆夜谈');
        expect(
          repo.createRequests.single.activationStrategy,
          GroupActivationStrategyDto.natural,
        );
        expect(find.byKey(const Key('group_top_glass_bar')), findsOneWidget);
      },
    );
  });

  group('Group chat stage', () {
    testWidgets(
      'renders per-speaker bubbles, display-only projection, and merged candidate badge',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final repo = _FakeGroupChatRepository()..seedGroup(_buildSeededGroup());

        String? copiedClipboardText;
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .setMockMethodCallHandler(SystemChannels.platform, (call) async {
              if (call.method == 'Clipboard.setData') {
                final args = call.arguments as Map<dynamic, dynamic>?;
                copiedClipboardText = args?['text'] as String?;
              }
              return null;
            });
        addTearDown(() {
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
              .setMockMethodCallHandler(SystemChannels.platform, null);
        });

        await pumpApp(
          tester,
          groupRepo: repo,
          prefs: prefs,
          secretBackend: InMemorySecretBackend(),
          initialLocation: AppRoutes.groupChatDetail('group-1'),
        );

        expect(find.byKey(const Key('group_stage_title')), findsOneWidget);
        expect(repo.displayBatchCalls, greaterThan(0));

        // Each character message header shows its own speaker name.
        expect(
          find.descendant(
            of: find.byKey(const Key('chat_header_m1')),
            matching: find.text('Lyra'),
          ),
          findsOneWidget,
        );
        expect(
          find.descendant(
            of: find.byKey(const Key('chat_header_m3')),
            matching: find.text('Mira'),
          ),
          findsOneWidget,
        );

        // display_only projection affects rendering only.
        expect(find.textContaining('（已隐藏）'), findsWidgets);
        expect(find.textContaining('SECRET'), findsNothing);

        // Copying must use the original stored content.
        final copyFinder = find.byKey(const Key('msg_copy_m1'));
        await tester.ensureVisible(copyFinder);
        await tester.pumpAndSettle();
        await tester.tap(copyFinder);
        await tester.pumpAndSettle();
        expect(copiedClipboardText, 'Lyra 提到 SECRET 计划');

        // Synchronized merge candidate badge switches candidates view-only.
        final badge = find.byKey(const Key('merged_badge_m3'));
        expect(badge, findsOneWidget);
        await tester.ensureVisible(badge);
        await tester.pumpAndSettle();
        await tester.tap(badge);
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('merged_candidate_m3_1')));
        await tester.pumpAndSettle();

        expect(find.text('Mira 的合并回复'), findsOneWidget);
        expect(repo.updateRequests, isEmpty);
      },
    );

    testWidgets(
      'speaker bar calls a named character and the next-speaker shortcut auto-schedules',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();
        final store = CredentialStore(
          secretBackend: secretBackend,
          preferences: prefs,
        );
        await store.saveProfile(
          const ProviderProfile(
            id: 'prof-group',
            name: 'OpenAI Group',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: 'sk-group-test',
        );

        final repo = _FakeGroupChatRepository()..seedGroup(_buildSeededGroup());

        await pumpApp(
          tester,
          groupRepo: repo,
          prefs: prefs,
          secretBackend: secretBackend,
          initialLocation: AppRoutes.groupChatDetail('group-1'),
        );

        expect(find.byKey(const Key('group_speaker_bar')), findsOneWidget);
        expect(
          find.byKey(const Key('group_next_speaker_button')),
          findsOneWidget,
        );

        await tester.tap(find.byKey(const Key('group_speaker_chip_char-mira')));
        await tester.pumpAndSettle();
        expect(repo.turnRequests.length, 1);
        expect(repo.turnRequests.last.manualCharacterId, 'char-mira');
        expect(repo.turnRequests.last.apiKey, 'sk-group-test');

        await tester.tap(find.byKey(const Key('group_next_speaker_button')));
        await tester.pumpAndSettle();
        expect(repo.turnRequests.length, 2);
        expect(repo.turnRequests.last.manualCharacterId, isNull);
      },
    );

    testWidgets(
      'member sheet persists mute, scheduling mode, and talkativeness percentage',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final repo = _FakeGroupChatRepository()..seedGroup(_buildSeededGroup());

        final container = await pumpApp(
          tester,
          groupRepo: repo,
          prefs: prefs,
          secretBackend: InMemorySecretBackend(),
          initialLocation: AppRoutes.groupChatDetail('group-1'),
        );

        await tester.tap(find.byKey(const Key('group_members_button')));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const Key('group_member_reorder_list')),
          findsOneWidget,
        );
        // Talkativeness is shown as a percentage, never as a raw fraction.
        expect(
          tester
              .widget<Text>(
                find.byKey(
                  const Key('group_member_talkativeness_value_char-mira'),
                ),
              )
              .data,
          '30%',
        );

        await tester.tap(find.byKey(const Key('group_member_mute_char-mira')));
        await tester.pumpAndSettle();
        expect(repo.updateRequests, isNotEmpty);
        expect(
          repo.updateRequests.last.members
              .firstWhere((m) => m.characterId == 'char-mira')
              .muted,
          isFalse,
        );

        await tester.tap(find.byKey(const Key('group_strategy_manual')));
        await tester.pumpAndSettle();
        expect(
          repo.updateRequests.last.activationStrategy,
          GroupActivationStrategyDto.manual,
        );

        final session = switch (container.read(
          groupChatSessionProvider('group-1'),
        )) {
          AsyncData(:final value) => value,
          _ => null,
        };
        expect(session, isNotNull);
        expect(session!.canAutoSchedule, isFalse);
        expect(session.meta.allowSelfResponse, isFalse);
      },
    );

    testWidgets(
      'group stage keeps zero per-bubble blur and caps active blur layers in every quality tier',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final repo = _FakeGroupChatRepository()..seedGroup(_buildSeededGroup());

        final container = await pumpApp(
          tester,
          groupRepo: repo,
          prefs: prefs,
          secretBackend: InMemorySecretBackend(),
          initialLocation: AppRoutes.groupChatDetail('group-1'),
        );

        final listFinder = find.byKey(const Key('group_message_list'));
        expect(listFinder, findsOneWidget);

        // GlassQuality.full: at most three fixed chrome blur layers, zero inside the list.
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(3),
        );
        expect(
          find.descendant(
            of: listFinder,
            matching: find.byType(BackdropFilter),
          ),
          findsNothing,
        );

        await container
            .read(appearanceProvider.notifier)
            .setGlassQuality(GlassQuality.balanced);
        await tester.pumpAndSettle();
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(3),
        );
        expect(
          find.descendant(
            of: listFinder,
            matching: find.byType(BackdropFilter),
          ),
          findsNothing,
        );

        await container
            .read(appearanceProvider.notifier)
            .setGlassQuality(GlassQuality.lowOverhead);
        await tester.pumpAndSettle();
        expect(find.byType(BackdropFilter), findsNothing);
        expect(find.byKey(const Key('group_speaker_bar')), findsOneWidget);
      },
    );
  });
}
