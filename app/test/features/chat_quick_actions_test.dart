import 'dart:async';
import 'dart:typed_data';

import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/features/chat/chat_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _ReadyCoreStatus extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async => const CoreStatus(
    initialized: true,
    coreVersion: '0.3.2',
    deviceId: 'quick-actions-device',
    activeJobs: 0,
  );
}

class _FakeCredentialStore implements CredentialStore {
  final ProviderProfile _profile = const ProviderProfile(
    id: 'prof-1',
    name: 'Mock OpenAI',
    providerKind: LlmProviderKindDto.openAiCompatible,
    baseUrl: 'https://api.example.com/v1',
    defaultModelId: 'gpt-4o-mini',
    isDefault: true,
    hasApiKey: true,
  );

  @override
  Future<void> deleteProfile(String profileId) async {}

  @override
  Future<ProviderProfile?> getDefaultProfile() async => _profile;

  @override
  Future<List<ProviderProfile>> listProfiles() async => <ProviderProfile>[
    _profile,
  ];

  @override
  Future<String?> readApiKey(String profileId) async => 'sk-test';

  @override
  Future<String?> readSyncSecret(String key) async => null;

  @override
  Future<bool> hasSyncSecret(String key) async => false;

  @override
  Future<void> writeSyncSecret(String key, String value) async {}

  @override
  Future<void> deleteSyncSecret(String key) async {}

  @override
  Future<ProviderProfile> saveProfile(
    ProviderProfile profile, {
    String? apiKey,
    bool clearApiKey = false,
  }) async => profile;

  @override
  Future<void> setDefaultProfile(String profileId) async {}
}

class _FakeGalleryRepo implements GalleryRepository {
  @override
  Future<CharacterDetailDto> getCharacter(String id) async =>
      CharacterDetailDto(
        id: id,
        rev: BigInt.one,
        updatedAt: '2026-12-31T00:00:00.000Z',
        name: '艾琳',
        description: '酒馆老板娘',
        personality: '温柔',
        scenario: '暮光酒馆',
        firstMes: '欢迎光临',
        mesExample: '',
        systemPrompt: '',
        postHistoryInstructions: '',
        alternateGreetings: const <String>[],
        groupOnlyGreetings: const <String>[],
        creator: '',
        characterVersion: '1.0',
        creatorNotes: '',
        tags: const <String>[],
        sourceSpec: 'chara_card_v3',
        boundWorldInfoIds: const <String>[],
        assets: const <CharacterAssetDto>[],
        regexScripts: const <RegexScriptDto>[],
        extensionsJson: '{}',
      );

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => const <CharacterSummaryDto>[];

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
  }) async => 'blobs/00/stub.$ext';

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();
}

class _FakeSettingsRepo implements SettingsRepository {
  @override
  Future<void> deletePersona(String id) async {}

  @override
  Future<List<PersonaDto>> listPersonas() async => const <PersonaDto>[];

  @override
  Future<RebuildStatsDto> rebuildLocalIndex() => throw UnimplementedError();

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) =>
      throw UnimplementedError();
}

class _FakeQuickActionsChatRepo implements ChatRepository {
  bool m2Hidden = false;
  final List<MessageSwipeDto> m2Swipes = <MessageSwipeDto>[
    const MessageSwipeDto(
      swipeId: 'sw-1',
      content: '她轻轻放下酒杯，',
      createdAt: '2026-12-31T00:01:00.000Z',
    ),
  ];
  int m2ActiveSwipe = 0;

  ContinueMessageRequestDto? lastContinueReq;
  ImpersonateRequestDto? lastImpersonateReq;

  ChatTreeDto _buildTree() {
    final m1 = ChatMessageDto(
      id: 'm1',
      parentId: null,
      rev: BigInt.one,
      createdAt: '2026-12-31T00:00:00.000Z',
      updatedAt: '2026-12-31T00:00:00.000Z',
      role: MessageRoleDto.user,
      speakerName: '旅人',
      activeSwipe: 0,
      swipes: const <MessageSwipeDto>[
        MessageSwipeDto(
          swipeId: 'sw-u1',
          content: '今天有什么推荐的饮品？',
          createdAt: '2026-12-31T00:00:00.000Z',
        ),
      ],
      isHidden: false,
    );
    final m2 = ChatMessageDto(
      id: 'm2',
      parentId: 'm1',
      rev: BigInt.one,
      createdAt: '2026-12-31T00:01:00.000Z',
      updatedAt: '2026-12-31T00:01:00.000Z',
      role: MessageRoleDto.assistant,
      speakerId: 'char-1',
      speakerName: '艾琳',
      activeSwipe: m2ActiveSwipe,
      swipes: List<MessageSwipeDto>.from(m2Swipes),
      isHidden: m2Hidden,
    );
    return ChatTreeDto(
      meta: ChatMetaDto(
        id: 'chat-1',
        title: '艾琳',
        characterId: 'char-1',
        extraWorldInfoIds: const <String>[],
        activeLeafMsgId: 'm2',
        authorNote: const AuthorNoteDto(
          content: '',
          depth: 4,
          role: MessageRoleDto.system,
          enabled: false,
        ),
        messageCount: BigInt.from(2),
        lastMessagePreview: m2Swipes[m2ActiveSwipe].content,
        updatedAt: '2026-12-31T00:01:00.000Z',
        summary: const ChatStorySummaryDto(
          enabled: false,
          content: '',
          injectDepth: 4,
          autoEveryNTurns: 0,
        ),
      ),
      messages: <ChatMessageDto>[m1, m2],
      activeLeafMsgId: 'm2',
      activePathIds: const <String>['m1', 'm2'],
    );
  }

  @override
  Future<ChatTreeDto> getChatTree(String chatId) async => _buildTree();

  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) async =>
      const <ChatSummaryDto>[];

  @override
  Future<ChatMessageDto> setMessageHidden({
    required String chatId,
    required String msgId,
    required bool hidden,
    bool isGroup = false,
  }) async {
    if (msgId == 'm2') {
      m2Hidden = hidden;
    }
    return _buildTree().messages.firstWhere((m) => m.id == msgId);
  }

  @override
  Stream<ChatStreamEventDto> streamContinueMessage(
    ContinueMessageRequestDto req,
  ) async* {
    lastContinueReq = req;
    yield const ChatStreamEventDto(
      kind: ChatStreamEventKindDto.started,
      jobId: 'job-cont',
      chatId: 'chat-1',
      assistantMsgId: 'm2',
      swipeIndex: 1,
      activatedWorldInfoUids: <String>[],
    );
    yield const ChatStreamEventDto(
      kind: ChatStreamEventKindDto.contentDelta,
      jobId: 'job-cont',
      chatId: 'chat-1',
      assistantMsgId: 'm2',
      swipeIndex: 1,
      delta: '微笑着递上一杯热苹果酒。',
      activatedWorldInfoUids: <String>[],
    );
    m2Swipes.add(
      const MessageSwipeDto(
        swipeId: 'sw-2',
        content: '她轻轻放下酒杯，微笑着递上一杯热苹果酒。',
        createdAt: '2026-12-31T00:02:00.000Z',
      ),
    );
    m2ActiveSwipe = 1;
    yield const ChatStreamEventDto(
      kind: ChatStreamEventKindDto.done,
      jobId: 'job-cont',
      chatId: 'chat-1',
      assistantMsgId: 'm2',
      swipeIndex: 1,
      activatedWorldInfoUids: <String>[],
    );
  }

  @override
  Stream<ChatStreamEventDto> streamImpersonate(
    ImpersonateRequestDto req,
  ) async* {
    lastImpersonateReq = req;
    yield const ChatStreamEventDto(
      kind: ChatStreamEventKindDto.started,
      jobId: 'job-imp',
      chatId: 'chat-1',
      assistantMsgId: 'draft-1',
      swipeIndex: 0,
      activatedWorldInfoUids: <String>[],
    );
    yield const ChatStreamEventDto(
      kind: ChatStreamEventKindDto.contentDelta,
      jobId: 'job-imp',
      chatId: 'chat-1',
      assistantMsgId: 'draft-1',
      swipeIndex: 0,
      delta: '我接过杯子轻抿一口，赞叹道：“真香！”',
      activatedWorldInfoUids: <String>[],
    );
    yield const ChatStreamEventDto(
      kind: ChatStreamEventKindDto.done,
      jobId: 'job-imp',
      chatId: 'chat-1',
      assistantMsgId: 'draft-1',
      swipeIndex: 0,
      activatedWorldInfoUids: <String>[],
    );
  }

  @override
  Future<bool> cancelJob(String jobId) async => true;

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteChat(String chatId) async {}

  @override
  Future<void> deleteMessageSoft({
    required String chatId,
    required String msgId,
  }) async {}

  @override
  Future<ChatMessageDto> editMessageContent({
    required String chatId,
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) => throw UnimplementedError();

  @override
  Future<ReasoningOverrideDto?> getChatGenerationOverride(
    String chatId,
  ) async => null;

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
  }) async {
    if (msgId == 'm2') {
      m2ActiveSwipe = swipeIndex;
    }
  }

  @override
  Future<void> setChatGenerationOverride(
    String chatId,
    ReasoningOverrideDto? overrideDto,
  ) async {}

  @override
  Stream<ChatStreamEventDto> streamRegenerateSwipe(RegenerateRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Stream<ChatStreamEventDto> streamSendMessage(SendMessageRequestDto req) =>
      const Stream<ChatStreamEventDto>.empty();

  @override
  Future<ChatMetaDto> updateAuthorNote({
    required String chatId,
    required AuthorNoteDto note,
  }) => throw UnimplementedError();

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

void main() {
  setUp(() {
    SharedPreferences.setMockInitialValues(<String, Object>{});
  });

  testWidgets(
    'ChatScreen supports hide/restore message, continue swipe, and impersonate draft',
    (tester) async {
      final chatRepo = _FakeQuickActionsChatRepo();
      await tester.binding.setSurfaceSize(const Size(430, 900));
      addTearDown(() => tester.binding.setSurfaceSize(null));

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            coreStatusProvider.overrideWith(_ReadyCoreStatus.new),
            chatRepositoryProvider.overrideWithValue(chatRepo),
            galleryRepositoryProvider.overrideWithValue(_FakeGalleryRepo()),
            settingsRepositoryProvider.overrideWithValue(_FakeSettingsRepo()),
            credentialStoreProvider.overrideWithValue(_FakeCredentialStore()),
            chatStreamThrottleDurationProvider.overrideWithValue(Duration.zero),
          ],
          child: MaterialApp(
            theme: DuskTheme.dark(),
            home: const Scaffold(body: ChatScreen(chatId: 'chat-1')),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // 1. Impersonate populates composer input without adding new messages
      await tester.tap(find.byKey(const Key('composer_impersonate_button')));
      await tester.pumpAndSettle();
      expect(chatRepo.lastImpersonateReq, isNotNull);
      final input = tester.widget<TextField>(
        find.byKey(const Key('chat_composer_input')),
      );
      expect(input.controller?.text, '我接过杯子轻抿一口，赞叹道：“真香！”');
      expect(find.byKey(const Key('chat_bubble_m2')), findsOneWidget);

      // 2. Continue via overflow menu merges into a new swipe (2 / 2)
      await tester.tap(find.byKey(const Key('msg_more_m2')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('msg_continue_m2')));
      await tester.pumpAndSettle();
      expect(chatRepo.lastContinueReq?.targetMsgId, 'm2');
      expect(find.text('2 / 2'), findsOneWidget);
      expect(find.textContaining('微笑着递上一杯热苹果酒'), findsOneWidget);

      // 3. Hide message collapses into banner, preview expands, restore restores bubble
      await tester.tap(find.byKey(const Key('msg_more_m2')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('msg_hide_m2')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_hidden_banner_m2')), findsOneWidget);
      expect(find.byKey(const Key('chat_bubble_m2')), findsNothing);

      // Preview expands dimmed bubble
      await tester.tap(find.byKey(const Key('chat_hidden_preview_m2')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_bubble_m2')), findsOneWidget);
      expect(find.byKey(const Key('chat_hidden_collapse_m2')), findsOneWidget);
      await tester.tap(find.byKey(const Key('chat_hidden_collapse_m2')));
      await tester.pumpAndSettle();

      // Restore brings bubble back
      await tester.tap(find.byKey(const Key('chat_hidden_restore_m2')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('chat_hidden_banner_m2')), findsNothing);
      expect(find.byKey(const Key('chat_bubble_m2')), findsOneWidget);
    },
  );
}
