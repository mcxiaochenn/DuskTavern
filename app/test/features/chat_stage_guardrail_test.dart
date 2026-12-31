import 'dart:async';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_liquid_glass_box.dart';
import 'package:dusk_tavern/features/chat/widgets/message_bubble.dart';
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
      coreVersion: '0.1.0',
      deviceId: 'v1-9-guardrail-device',
      activeJobs: 0,
    );
  }
}

class _StubGalleryRepo implements GalleryRepository {
  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => const <CharacterSummaryDto>[
    CharacterSummaryDto(
      id: 'char-lyra',
      name: 'Lyra',
      tags: <String>['tavern'],
      updatedHlc: '1000-0000-dev',
    ),
  ];

  @override
  Future<CharacterDetailDto> getCharacter(String id) async {
    return CharacterDetailDto(
      id: id,
      rev: BigInt.one,
      updatedAt: '2026-12-23T12:00:00.000Z',
      name: 'Lyra',
      description: 'Archivist at Dusk Tavern.',
      personality: 'Calm',
      scenario: 'Lantern Room',
      firstMes: 'Welcome back.',
      mesExample: '',
      systemPrompt: '',
      postHistoryInstructions: '',
      alternateGreetings: const <String>[],
      groupOnlyGreetings: const <String>[],
      creator: 'Tester',
      characterVersion: '1.0',
      creatorNotes: '',
      tags: const <String>['tavern'],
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
    characters: 1,
    personas: 0,
    worldInfos: 0,
    presets: 0,
    chats: 1,
    groupChats: 0,
    messagesIndexed: 100,
    conflicts: 0,
    rebuiltAt: '2026-12-23T12:00:00.000Z',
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

class _FlakySecretBackend implements SecretStorageBackend {
  _FlakySecretBackend(this.inner);

  final SecretStorageBackend inner;
  bool shouldThrow = false;
  Completer<void>? readGate;

  @override
  Future<String?> read(String key) async {
    if (readGate != null) {
      await readGate!.future;
    }
    if (shouldThrow) {
      throw StateError('Keyring locked');
    }
    return inner.read(key);
  }

  @override
  Future<void> write(String key, String value) => inner.write(key, value);

  @override
  Future<void> delete(String key) => inner.delete(key);
}

class _FakeChatRepository implements ChatRepository {
  final Map<String, _StoredChat> _chats = <String, _StoredChat>{};
  final List<SendMessageRequestDto> sendRequests = <SendMessageRequestDto>[];
  final List<RegenerateRequestDto> regenRequests = <RegenerateRequestDto>[];
  final List<String> cancelledJobIds = <String>[];
  final List<String> deletedChatIds = <String>[];
  AuthorNoteDto? lastUpdatedAuthorNote;
  DuskError? nextAuthorNoteError;

  Stream<ChatStreamEventDto> Function(SendMessageRequestDto req)?
  onStreamSendMessage;
  Stream<ChatStreamEventDto> Function(RegenerateRequestDto req)?
  onStreamRegenerateSwipe;

  void seedChat(_StoredChat chat) {
    _chats[chat.meta.id] = chat;
  }

  @override
  Future<List<ChatSummaryDto>> listChats({String? characterId}) async {
    return _chats.values
        .where(
          (c) =>
              characterId == null ||
              characterId.isEmpty ||
              c.meta.characterId == characterId,
        )
        .map(
          (c) => ChatSummaryDto(
            id: c.meta.id,
            title: c.meta.title,
            characterId: c.meta.characterId,
            messageCount: BigInt.from(c.messages.length),
            lastMessagePreview: c.meta.lastMessagePreview,
            updatedHlc: c.meta.updatedAt,
          ),
        )
        .toList(growable: false);
  }

  @override
  Future<ChatMetaDto> createChat({
    required String characterId,
    String? personaId,
    String? presetId,
  }) => throw UnimplementedError();

  @override
  Future<void> deleteChat(String chatId) async {
    deletedChatIds.add(chatId);
    _chats.remove(chatId);
  }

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
  Future<ChatTreeDto> getChatTree(String chatId) async {
    final stored = _chats[chatId];
    if (stored == null) {
      throw DuskError(
        code: DuskErrorCode.notFound,
        messageKey: 'error.chat.not_found',
        detail: 'Chat $chatId not found',
        retryable: false,
      );
    }
    return stored.toTreeDto();
  }

  @override
  Stream<ChatStreamEventDto> streamSendMessage(SendMessageRequestDto req) {
    sendRequests.add(req);
    if (onStreamSendMessage != null) {
      return onStreamSendMessage!(req);
    }
    return const Stream<ChatStreamEventDto>.empty();
  }

  @override
  Stream<ChatStreamEventDto> streamRegenerateSwipe(RegenerateRequestDto req) {
    regenRequests.add(req);
    if (onStreamRegenerateSwipe != null) {
      return onStreamRegenerateSwipe!(req);
    }
    return const Stream<ChatStreamEventDto>.empty();
  }

  @override
  Future<ChatMessageDto> editMessageContent({
    required String chatId,
    required String msgId,
    required int swipeIndex,
    required String newContent,
  }) async {
    final stored = _chats[chatId]!;
    final idx = stored.messages.indexWhere((m) => m.id == msgId);
    final orig = stored.messages[idx];
    final swipes = List<MessageSwipeDto>.from(orig.swipes);
    final oldSwipe = swipes[swipeIndex];
    swipes[swipeIndex] = MessageSwipeDto(
      swipeId: oldSwipe.swipeId,
      content: newContent,
      reasoning: oldSwipe.reasoning,
      model: oldSwipe.model,
      tokenCount: oldSwipe.tokenCount,
      createdAt: oldSwipe.createdAt,
    );
    final updated = ChatMessageDto(
      id: orig.id,
      parentId: orig.parentId,
      rev: orig.rev + BigInt.one,
      createdAt: orig.createdAt,
      updatedAt: '2026-12-23T12:30:00.000Z',
      role: orig.role,
      speakerId: orig.speakerId,
      speakerName: orig.speakerName,
      activeSwipe: orig.activeSwipe,
      swipes: swipes,
      isHidden: false,
    );
    stored.messages[idx] = updated;
    return updated;
  }

  @override
  Future<void> deleteMessageSoft({
    required String chatId,
    required String msgId,
  }) async {
    final stored = _chats[chatId]!;
    final target = stored.messages.firstWhere((m) => m.id == msgId);
    stored.messages.removeWhere((m) => m.id == msgId);
    if (stored.activeLeafMsgId == msgId) {
      stored.activeLeafMsgId = target.parentId;
    }
  }

  @override
  Future<void> setActiveBranch({
    required String chatId,
    required String leafMsgId,
  }) async {
    _chats[chatId]!.activeLeafMsgId = leafMsgId;
  }

  @override
  Future<void> setActiveSwipe({
    required String chatId,
    required String msgId,
    required int swipeIndex,
  }) async {
    final stored = _chats[chatId]!;
    final idx = stored.messages.indexWhere((m) => m.id == msgId);
    final orig = stored.messages[idx];
    stored.messages[idx] = ChatMessageDto(
      id: orig.id,
      parentId: orig.parentId,
      rev: orig.rev,
      createdAt: orig.createdAt,
      updatedAt: orig.updatedAt,
      role: orig.role,
      speakerId: orig.speakerId,
      speakerName: orig.speakerName,
      activeSwipe: swipeIndex,
      swipes: orig.swipes,
      isHidden: false,
    );
  }

  @override
  Future<ChatMetaDto> updateAuthorNote({
    required String chatId,
    required AuthorNoteDto note,
  }) async {
    if (nextAuthorNoteError != null) {
      final err = nextAuthorNoteError!;
      nextAuthorNoteError = null;
      throw err;
    }
    lastUpdatedAuthorNote = note;
    final stored = _chats[chatId]!;
    stored.meta = ChatMetaDto(
      id: stored.meta.id,
      title: stored.meta.title,
      characterId: stored.meta.characterId,
      personaId: stored.meta.personaId,
      presetId: stored.meta.presetId,
      extraWorldInfoIds: stored.meta.extraWorldInfoIds,
      activeLeafMsgId: stored.activeLeafMsgId,
      authorNote: note,
      messageCount: BigInt.from(stored.messages.length),
      lastMessagePreview: stored.meta.lastMessagePreview,
      updatedAt: '2026-12-23T12:40:00.000Z',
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
  Future<bool> cancelJob(String jobId) async {
    cancelledJobIds.add(jobId);
    return true;
  }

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

_StoredChat _buildHundredMessageChat(String chatId) {
  final messages = <ChatMessageDto>[];
  String? parentId;
  for (var i = 1; i <= 100; i++) {
    final id = 'msg-$i';
    final isAssistant = i.isOdd;
    messages.add(
      ChatMessageDto(
        id: id,
        parentId: parentId,
        rev: BigInt.one,
        createdAt: '2026-12-23T12:00:00.000Z',
        updatedAt: '2026-12-23T12:00:00.000Z',
        role: isAssistant ? MessageRoleDto.assistant : MessageRoleDto.user,
        speakerId: isAssistant ? 'char-lyra' : 'user-1',
        speakerName: isAssistant ? 'Lyra' : 'ChenDusk',
        activeSwipe: 0,
        swipes: <MessageSwipeDto>[
          MessageSwipeDto(
            swipeId: 'sw-$i',
            content:
                isAssistant
                    ? '**Turn $i** — Lantern glow flickers.\n\n`code_$i`'
                    : 'User line $i from the tavern table.',
            reasoning: isAssistant ? 'Thinking through turn $i' : null,
            model: isAssistant ? 'gpt-4o-mini' : null,
            createdAt: '2026-12-23T12:00:00.000Z',
          ),
        ],
        isHidden: false,
      ),
    );
    parentId = id;
  }

  return _StoredChat(
    meta: ChatMetaDto(
      id: chatId,
      title: 'Lyra — 100 Turns',
      characterId: 'char-lyra',
      extraWorldInfoIds: const <String>[],
      activeLeafMsgId: 'msg-100',
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.from(100),
      lastMessagePreview: 'User line 100',
      updatedAt: '2026-12-23T12:00:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    ),
    messages: messages,
    activeLeafMsgId: 'msg-100',
  );
}

void main() {
  Future<ProviderContainer> pumpChatApp(
    WidgetTester tester, {
    required _FakeChatRepository chatRepo,
    required SecretStorageBackend secretBackend,
    required SharedPreferences prefs,
    required String initialLocation,
    Size size = const Size(390, 844),
    Duration throttle = const Duration(milliseconds: 40),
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
        chatRepositoryProvider.overrideWithValue(chatRepo),
        secretStorageBackendProvider.overrideWithValue(secretBackend),
        chatStreamThrottleDurationProvider.overrideWithValue(throttle),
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

  group('Dusklight Glass BackdropFilter Performance Guardrail (100 Messages)', () {
    testWidgets(
      'mobile 100-message chat keeps BackdropFilter <= 2 in full/balanced and 0 in lowOverhead',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();
        final chatRepo =
            _FakeChatRepository()
              ..seedChat(_buildHundredMessageChat('chat-100'));

        final container = await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-100'),
          size: const Size(390, 844),
        );

        expect(find.byKey(const Key('chat_top_glass_bar')), findsOneWidget);
        expect(find.byKey(const Key('chat_composer_dock')), findsOneWidget);
        // Immersive mobile chat hides the floating bottom nav bar so chrome stays lean.
        expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);

        // GlassQuality.full: strictly <= 2 BackdropFilter nodes across 100 messages.
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(2),
        );
        expect(find.byType(BackdropFilter).evaluate().length, 2);

        // Scroll deeply through the 100-message list and re-verify zero per-bubble blur.
        await tester.drag(
          find.byKey(const Key('chat_message_list')),
          const Offset(0, -1800),
        );
        await tester.pumpAndSettle();
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(2),
        );

        // GlassQuality.balanced: still <= 2 BackdropFilter nodes.
        await container
            .read(appearanceProvider.notifier)
            .setGlassQuality(GlassQuality.balanced);
        await tester.pumpAndSettle();
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(2),
        );

        // GlassQuality.lowOverhead: zero BackdropFilter nodes on screen.
        await container
            .read(appearanceProvider.notifier)
            .setGlassQuality(GlassQuality.lowOverhead);
        await tester.pumpAndSettle();
        expect(find.byType(BackdropFilter), findsNothing);

        // GlassStyle.liquid + GlassQuality.lowOverhead: zero BackdropFilter & zero DuskLiquidGlassBox.
        await container
            .read(glassSettingsProvider.notifier)
            .setStyle(GlassStyle.liquid);
        await tester.pumpAndSettle();
        expect(find.byType(BackdropFilter), findsNothing);
        expect(find.byType(DuskLiquidGlassBox), findsNothing);
      },
    );

    testWidgets(
      'desktop 100-message chat keeps BackdropFilter <= 2 in full and 0 in lowOverhead',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();
        final chatRepo =
            _FakeChatRepository()
              ..seedChat(_buildHundredMessageChat('chat-100'));

        final container = await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-100'),
          size: const Size(1280, 800),
        );

        expect(find.byKey(const Key('desktop_nav_rail')), findsOneWidget);
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(2),
        );

        await container
            .read(appearanceProvider.notifier)
            .setGlassQuality(GlassQuality.lowOverhead);
        await tester.pumpAndSettle();
        expect(find.byType(BackdropFilter), findsNothing);
      },
    );
  });

  group('Streaming Throttling, Reasoning, Cancel, and Credential Isolation', () {
    testWidgets(
      'coalesces rapid SSE deltas, expands reasoning, cancels via cancelJob, and never leaks API key',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();
        const liveSecret = 'sk-chat-transient-secret-999';

        final store = CredentialStore(
          secretBackend: secretBackend,
          preferences: prefs,
        );
        await store.saveProfile(
          const ProviderProfile(
            id: 'prof-main',
            name: 'OpenAI Primary',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: liveSecret,
        );

        final streamController = StreamController<ChatStreamEventDto>();
        addTearDown(() async {
          if (!streamController.isClosed) {
            await streamController.close();
          }
        });

        final chatRepo =
            _FakeChatRepository()
              ..seedChat(
                _StoredChat(
                  meta: ChatMetaDto(
                    id: 'chat-stream',
                    title: 'Lyra',
                    characterId: 'char-lyra',
                    extraWorldInfoIds: const <String>[],
                    activeLeafMsgId: 'm0',
                    authorNote: const AuthorNoteDto(
                      content: '',
                      depth: 4,
                      role: MessageRoleDto.system,
                      enabled: false,
                    ),
                    messageCount: BigInt.one,
                    lastMessagePreview: 'Welcome back.',
                    updatedAt: '2026-12-23T12:00:00.000Z',
                    summary: const ChatStorySummaryDto(
                      enabled: false,
                      content: '',
                      injectDepth: 4,
                      autoEveryNTurns: 0,
                    ),
                  ),
                  messages: <ChatMessageDto>[
                    ChatMessageDto(
                      id: 'm0',
                      rev: BigInt.one,
                      createdAt: '2026-12-23T12:00:00.000Z',
                      updatedAt: '2026-12-23T12:00:00.000Z',
                      role: MessageRoleDto.assistant,
                      speakerId: 'char-lyra',
                      speakerName: 'Lyra',
                      activeSwipe: 0,
                      swipes: const <MessageSwipeDto>[
                        MessageSwipeDto(
                          swipeId: 'sw-0',
                          content: 'Welcome back.',
                          createdAt: '2026-12-23T12:00:00.000Z',
                        ),
                      ],
                      isHidden: false,
                    ),
                  ],
                  activeLeafMsgId: 'm0',
                ),
              )
              ..onStreamSendMessage = (_) => streamController.stream;

        await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-stream'),
          throttle: const Duration(milliseconds: 40),
        );

        await tester.enterText(
          find.byKey(const Key('chat_composer_input')),
          'Tell me a secret story.',
        );
        await tester.pump();
        await tester.tap(find.byKey(const Key('chat_send_button')));
        await tester.pump();

        expect(chatRepo.sendRequests.length, 1);
        expect(chatRepo.sendRequests.single.apiKey, liveSecret);
        expect(chatRepo.sendRequests.single.utcOffsetSeconds, isNotNull);
        expect(find.textContaining(liveSecret), findsNothing);
        expect(find.byKey(const Key('chat_stop_button')), findsOneWidget);

        streamController.add(
          const ChatStreamEventDto(
            kind: ChatStreamEventKindDto.started,
            jobId: 'job-stream-1',
            chatId: 'chat-stream',
            userMsgId: 'm1',
            assistantMsgId: 'm2',
            swipeIndex: 0,
            estimatedPromptTokens: 256,
            activatedWorldInfoUids: <String>['wi-e1'],
          ),
        );
        // Burst 10 reasoning + 10 content deltas rapidly inside one throttle window.
        for (var i = 0; i < 10; i++) {
          streamController.add(
            ChatStreamEventDto(
              kind: ChatStreamEventKindDto.reasoningDelta,
              jobId: 'job-stream-1',
              chatId: 'chat-stream',
              delta: 'R$i ',
              activatedWorldInfoUids: const <String>[],
            ),
          );
          streamController.add(
            ChatStreamEventDto(
              kind: ChatStreamEventKindDto.contentDelta,
              jobId: 'job-stream-1',
              chatId: 'chat-stream',
              delta: 'Word$i ',
              activatedWorldInfoUids: const <String>[],
            ),
          );
        }

        // Before the 40ms throttle elapses, buffered deltas haven't flushed yet.
        await tester.pump(const Duration(milliseconds: 10));
        expect(find.textContaining('Word9'), findsNothing);

        // After throttle fires, all coalesced chunks render in one update.
        await tester.pump(const Duration(milliseconds: 45));
        expect(find.textContaining('Word0 Word1'), findsOneWidget);
        expect(find.textContaining('Word9'), findsOneWidget);

        // Expand reasoning block and verify coalesced reasoning content.
        await tester.tap(
          find.byKey(const Key('reasoning_toggle_streaming_assistant')),
        );
        await tester.pump();
        expect(
          find.byKey(const Key('reasoning_body_streaming_assistant')),
          findsOneWidget,
        );
        expect(find.textContaining('R0 R1'), findsOneWidget);

        // Cancel generation via Stop button -> invokes Rust cancelJob.
        await tester.tap(find.byKey(const Key('chat_stop_button')));
        await tester.pump();
        expect(chatRepo.cancelledJobIds, <String>['job-stream-1']);

        streamController.add(
          const ChatStreamEventDto(
            kind: ChatStreamEventKindDto.error,
            jobId: 'job-stream-1',
            chatId: 'chat-stream',
            activatedWorldInfoUids: <String>[],
            error: DuskError(
              code: DuskErrorCode.cancelled,
              messageKey: 'error.job.cancelled',
              detail: 'cancelled',
              retryable: true,
            ),
          ),
        );
        await streamController.close();
        await tester.pumpAndSettle();

        expect(find.byKey(const Key('chat_error_banner')), findsOneWidget);
        expect(find.text('已中止当前回复生成。'), findsOneWidget);
        expect(find.byKey(const Key('chat_send_button')), findsOneWidget);
        expect(find.textContaining(liveSecret), findsNothing);
      },
    );
  });

  group('Swipes, Branches, Edit, Soft-Delete, Author Note & Chat List', () {
    testWidgets(
      'switches swipes, switches and forks branches, regenerates, edits, deletes, and saves Author Note',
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
            id: 'prof-1',
            name: 'Claude Native',
            providerKind: LlmProviderKindDto.claude,
            baseUrl: 'https://api.anthropic.com',
            defaultModelId: 'claude-sonnet-4-20250514',
            isDefault: true,
          ),
          apiKey: 'sk-ant-test',
        );

        final stored = _StoredChat(
          meta: ChatMetaDto(
            id: 'chat-tree',
            title: 'Lyra Branching',
            characterId: 'char-lyra',
            extraWorldInfoIds: const <String>[],
            activeLeafMsgId: 'm3a',
            authorNote: const AuthorNoteDto(
              content: '',
              depth: 4,
              role: MessageRoleDto.system,
              enabled: false,
            ),
            messageCount: BigInt.from(5),
            lastMessagePreview: 'Reply Alpha',
            updatedAt: '2026-12-23T12:00:00.000Z',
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
              createdAt: '2026-12-23T12:00:00.000Z',
              updatedAt: '2026-12-23T12:00:00.000Z',
              role: MessageRoleDto.assistant,
              speakerId: 'char-lyra',
              speakerName: 'Lyra',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-1a',
                  content: 'Greeting A',
                  createdAt: '2026-12-23T12:00:00.000Z',
                ),
                MessageSwipeDto(
                  swipeId: 'sw-1b',
                  content: 'Greeting B',
                  createdAt: '2026-12-23T12:00:01.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'm2a',
              parentId: 'm1',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:01:00.000Z',
              updatedAt: '2026-12-23T12:01:00.000Z',
              role: MessageRoleDto.user,
              speakerName: 'ChenDusk',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-2a',
                  content: 'Path Alpha',
                  createdAt: '2026-12-23T12:01:00.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'm3a',
              parentId: 'm2a',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:01:05.000Z',
              updatedAt: '2026-12-23T12:01:05.000Z',
              role: MessageRoleDto.assistant,
              speakerId: 'char-lyra',
              speakerName: 'Lyra',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-3a',
                  content: 'Reply Alpha',
                  createdAt: '2026-12-23T12:01:05.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'm2b',
              parentId: 'm1',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:02:00.000Z',
              updatedAt: '2026-12-23T12:02:00.000Z',
              role: MessageRoleDto.user,
              speakerName: 'ChenDusk',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-2b',
                  content: 'Path Beta',
                  createdAt: '2026-12-23T12:02:00.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'm3b',
              parentId: 'm2b',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:02:05.000Z',
              updatedAt: '2026-12-23T12:02:05.000Z',
              role: MessageRoleDto.assistant,
              speakerId: 'char-lyra',
              speakerName: 'Lyra',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-3b',
                  content: 'Reply Beta',
                  createdAt: '2026-12-23T12:02:05.000Z',
                ),
              ],
              isHidden: false,
            ),
          ],
          activeLeafMsgId: 'm3a',
        );

        final chatRepo =
            _FakeChatRepository()
              ..seedChat(stored)
              ..onStreamRegenerateSwipe = (req) {
                final idx = stored.messages.indexWhere(
                  (m) => m.id == req.targetMsgId,
                );
                final orig = stored.messages[idx];
                final swipes = List<MessageSwipeDto>.from(orig.swipes)..add(
                  const MessageSwipeDto(
                    swipeId: 'sw-regen',
                    content: 'Regenerated Beta Reply',
                    createdAt: '2026-12-23T12:10:00.000Z',
                  ),
                );
                stored.messages[idx] = ChatMessageDto(
                  id: orig.id,
                  parentId: orig.parentId,
                  rev: orig.rev + BigInt.one,
                  createdAt: orig.createdAt,
                  updatedAt: '2026-12-23T12:10:00.000Z',
                  role: orig.role,
                  speakerId: orig.speakerId,
                  speakerName: orig.speakerName,
                  activeSwipe: swipes.length - 1,
                  swipes: swipes,
                  isHidden: false,
                );
                return Stream<ChatStreamEventDto>.fromIterable(
                  const <ChatStreamEventDto>[
                    ChatStreamEventDto(
                      kind: ChatStreamEventKindDto.done,
                      jobId: 'job-regen-1',
                      chatId: 'chat-tree',
                      activatedWorldInfoUids: <String>[],
                    ),
                  ],
                );
              }
              ..onStreamSendMessage = (req) {
                return Stream<ChatStreamEventDto>.fromIterable(
                  const <ChatStreamEventDto>[
                    ChatStreamEventDto(
                      kind: ChatStreamEventKindDto.done,
                      jobId: 'job-fork-1',
                      chatId: 'chat-tree',
                      activatedWorldInfoUids: <String>[],
                    ),
                  ],
                );
              };

        await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-tree'),
          size: const Size(1280, 900),
        );

        // 1. Swipe switching on greeting message m1: < 1 / 2 > -> 2 / 2.
        await tester.ensureVisible(find.byKey(const Key('swipe_next_m1')));
        await tester.pumpAndSettle();
        expect(find.text('Greeting A'), findsOneWidget);
        expect(find.text('1 / 2'), findsOneWidget);
        await tester.tap(find.byKey(const Key('swipe_next_m1')));
        await tester.pumpAndSettle();
        expect(find.text('Greeting B'), findsOneWidget);
        expect(find.text('2 / 2'), findsOneWidget);

        // 2. Sibling branch switch on m2a: 分支 1 / 2 -> switches to Beta branch.
        await tester.ensureVisible(find.byKey(const Key('branch_next_m2a')));
        await tester.pumpAndSettle();
        expect(find.text('Path Alpha'), findsOneWidget);
        expect(find.text('Reply Alpha'), findsOneWidget);
        await tester.tap(find.byKey(const Key('branch_next_m2a')));
        await tester.pumpAndSettle();
        expect(find.text('Path Beta'), findsOneWidget);
        expect(find.text('Reply Beta'), findsOneWidget);

        // 3. Regenerate assistant message m3b.
        await tester.ensureVisible(find.byKey(const Key('msg_regen_m3b')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_regen_m3b')));
        await tester.pumpAndSettle();
        expect(chatRepo.regenRequests.single.targetMsgId, 'm3b');
        expect(find.text('Regenerated Beta Reply'), findsOneWidget);

        // 4. Edit message m3b via overflow menu (compact mode keeps edit tucked in `⋯`).
        await tester.ensureVisible(find.byKey(const Key('msg_more_m3b')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_more_m3b')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_edit_m3b')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('edit_message_field')),
          'Edited Beta Reply',
        );
        await tester.tap(find.byKey(const Key('edit_message_save_button')));
        await tester.pumpAndSettle();
        expect(find.text('Edited Beta Reply'), findsOneWidget);

        // 5. Fork a new branch from m1 via overflow menu and verify parentMsgId is forwarded.
        final treeListView = tester.widget<ListView>(
          find.byKey(const Key('chat_message_list')),
        );
        treeListView.controller!.jumpTo(0);
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.byKey(const Key('msg_more_m1')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_more_m1')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_fork_m1')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('pending_branch_banner')), findsOneWidget);
        await tester.enterText(
          find.byKey(const Key('chat_composer_input')),
          'Path Gamma',
        );
        await tester.pump();
        await tester.tap(find.byKey(const Key('chat_send_button')));
        await tester.pumpAndSettle();
        expect(chatRepo.sendRequests.last.parentMsgId, 'm1');
        expect(find.byKey(const Key('pending_branch_banner')), findsNothing);

        // 6. Soft-delete m3b via overflow menu and verify it disappears.
        treeListView.controller!.jumpTo(
          treeListView.controller!.position.maxScrollExtent,
        );
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.byKey(const Key('msg_more_m3b')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_more_m3b')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('msg_delete_m3b')));
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const Key('delete_message_confirm_button')),
        );
        await tester.pumpAndSettle();
        expect(find.text('Edited Beta Reply'), findsNothing);

        // 7. Author's Note Glass Sheet: validates depth, keeps BackdropFilter <= 3, persists note.
        await tester.tap(find.byKey(const Key('chat_author_note_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('author_note_glass_sheet')),
          findsOneWidget,
        );
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(3),
        );

        await tester.enterText(
          find.byKey(const Key('author_note_depth_field')),
          '-3',
        );
        await tester.tap(find.byKey(const Key('author_note_save_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('author_note_validation_error')),
          findsOneWidget,
        );
        expect(chatRepo.lastUpdatedAuthorNote, isNull);

        await tester.tap(find.byKey(const Key('author_note_enabled_switch')));
        await tester.enterText(
          find.byKey(const Key('author_note_content_field')),
          'Keep nocturnal mood for {{char}}.',
        );
        await tester.enterText(
          find.byKey(const Key('author_note_depth_field')),
          '2',
        );
        await tester.tap(find.byKey(const Key('author_note_save_button')));
        await tester.pumpAndSettle();

        expect(chatRepo.lastUpdatedAuthorNote, isNotNull);
        expect(chatRepo.lastUpdatedAuthorNote!.enabled, isTrue);
        expect(chatRepo.lastUpdatedAuthorNote!.depth, 2);
        expect(
          chatRepo.lastUpdatedAuthorNote!.content,
          'Keep nocturnal mood for {{char}}.',
        );
      },
    );

    testWidgets(
      'chat list opens and deletes chats, and missing provider redirects to /settings/providers',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();
        final chatRepo =
            _FakeChatRepository()..seedChat(
              _StoredChat(
                meta: ChatMetaDto(
                  id: 'chat-list-1',
                  title: 'Lantern Session',
                  characterId: 'char-lyra',
                  extraWorldInfoIds: const <String>[],
                  activeLeafMsgId: null,
                  authorNote: const AuthorNoteDto(
                    content: '',
                    depth: 4,
                    role: MessageRoleDto.system,
                    enabled: false,
                  ),
                  messageCount: BigInt.zero,
                  lastMessagePreview: 'Opening scene',
                  updatedAt: '2026-12-23T12:00:00.000Z',
                  summary: const ChatStorySummaryDto(
                    enabled: false,
                    content: '',
                    injectDepth: 4,
                    autoEveryNTurns: 0,
                  ),
                ),
                messages: <ChatMessageDto>[],
                activeLeafMsgId: null,
              ),
            );

        await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chat,
          size: const Size(390, 844),
        );

        expect(
          find.byKey(const Key('chat_list_item_chat-list-1')),
          findsOneWidget,
        );
        expect(find.text('Lantern Session'), findsOneWidget);

        // Tap chat item -> enters immersive chat stage without configured provider.
        await tester.tap(find.byKey(const Key('chat_list_item_chat-list-1')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('composer_goto_providers')),
          findsOneWidget,
        );

        // Quick-jump button routes via go_router to /settings/providers (sub-page hides mobile bottom nav).
        await tester.tap(find.byKey(const Key('composer_goto_providers')));
        await tester.pumpAndSettle();
        expect(find.text('模型与 API 配置'), findsOneWidget);
        expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);

        // Back to top-level /settings restores mobile bottom nav, then return to chat branch.
        await tester.tap(find.byKey(const Key('providers_back_button')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('mobile_bottom_nav')), findsOneWidget);
        await tester.tap(find.byKey(const Key('nav_dest_chat')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('chat_back_button')));
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const Key('chat_delete_button_chat-list-1')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('delete_chat_confirm_button')));
        await tester.pumpAndSettle();

        expect(chatRepo.deletedChatIds, <String>['chat-list-1']);
        expect(find.byKey(const Key('chat_list_empty_card')), findsOneWidget);
      },
    );

    testWidgets(
      'guards pre-flight credential errors, deduplicates rapid send, cancels before started, retries trailing user, and blocks Markdown image network IO',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final baseSecrets = InMemorySecretBackend();
        final setupStore = CredentialStore(
          secretBackend: baseSecrets,
          preferences: prefs,
        );
        await setupStore.saveProfile(
          const ProviderProfile(
            id: 'prof-1',
            name: 'OpenAI',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: 'sk-guard-test',
        );

        // 1. Credential storage failure preserves user draft and shows readable error.
        final throwingRepo =
            _FakeChatRepository()..seedChat(
              _StoredChat(
                meta: ChatMetaDto(
                  id: 'chat-sec',
                  title: 'Lyra Security',
                  characterId: 'char-lyra',
                  extraWorldInfoIds: const <String>[],
                  activeLeafMsgId: 'm1',
                  authorNote: const AuthorNoteDto(
                    content: '',
                    depth: 4,
                    role: MessageRoleDto.system,
                    enabled: false,
                  ),
                  messageCount: BigInt.one,
                  lastMessagePreview: 'Hi',
                  updatedAt: '2026-12-23T12:00:00.000Z',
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
                    createdAt: '2026-12-23T12:00:00.000Z',
                    updatedAt: '2026-12-23T12:00:00.000Z',
                    role: MessageRoleDto.assistant,
                    speakerId: 'char-lyra',
                    speakerName: 'Lyra',
                    activeSwipe: 0,
                    swipes: const <MessageSwipeDto>[
                      MessageSwipeDto(
                        swipeId: 'sw-1',
                        content:
                            'Look at ![Remote Spy Pixel](https://evil.example/track.png) '
                            'and ![Local Probe](file:///etc/passwd)',
                        createdAt: '2026-12-23T12:00:00.000Z',
                      ),
                    ],
                    isHidden: false,
                  ),
                ],
                activeLeafMsgId: 'm1',
              ),
            );

        final flakySecrets = _FlakySecretBackend(baseSecrets);
        await pumpChatApp(
          tester,
          chatRepo: throwingRepo,
          secretBackend: flakySecrets,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-sec'),
          size: const Size(1280, 900),
        );

        // Multiple Markdown images in the same paragraph render safe placeholders
        // without triggering network/file IO or duplicate Key exceptions.
        expect(find.byType(MarkdownSafeImagePlaceholder), findsNWidgets(2));
        expect(find.text('图片：Remote Spy Pixel'), findsOneWidget);
        expect(find.text('图片：Local Probe'), findsOneWidget);

        // Sending while keychain throws must NOT clear draft.
        flakySecrets.shouldThrow = true;
        await tester.enterText(
          find.byKey(const Key('chat_composer_input')),
          'Preserve my draft text!',
        );
        await tester.pump();
        await tester.tap(find.byKey(const Key('chat_send_button')));
        await tester.pumpAndSettle();
        expect(throwingRepo.sendRequests, isEmpty);
        expect(find.byKey(const Key('chat_error_banner')), findsOneWidget);
        expect(find.text('Preserve my draft text!'), findsOneWidget);
      },
    );

    testWidgets(
      'deduplicates rapid send, cancels before started, and retries trailing user message',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final baseSecrets = InMemorySecretBackend();
        final setupStore = CredentialStore(
          secretBackend: baseSecrets,
          preferences: prefs,
        );
        await setupStore.saveProfile(
          const ProviderProfile(
            id: 'prof-1',
            name: 'OpenAI',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: 'sk-guard-test',
        );

        final gate = Completer<void>();
        final streamCtrl = StreamController<ChatStreamEventDto>();
        addTearDown(() async {
          if (!streamCtrl.isClosed) {
            await streamCtrl.close();
          }
        });
        final delayedSecrets = _FlakySecretBackend(baseSecrets);
        final storedChat = _StoredChat(
          meta: ChatMetaDto(
            id: 'chat-race',
            title: 'Lyra Race',
            characterId: 'char-lyra',
            extraWorldInfoIds: const <String>[],
            activeLeafMsgId: 'u1',
            authorNote: const AuthorNoteDto(
              content: '',
              depth: 4,
              role: MessageRoleDto.system,
              enabled: false,
            ),
            messageCount: BigInt.one,
            lastMessagePreview: 'Trailing user msg',
            updatedAt: '2026-12-23T12:00:00.000Z',
            summary: const ChatStorySummaryDto(
              enabled: false,
              content: '',
              injectDepth: 4,
              autoEveryNTurns: 0,
            ),
          ),
          messages: <ChatMessageDto>[
            ChatMessageDto(
              id: 'u1',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:00:00.000Z',
              updatedAt: '2026-12-23T12:00:00.000Z',
              role: MessageRoleDto.user,
              speakerName: 'ChenDusk',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-u1',
                  content: 'Trailing user msg',
                  createdAt: '2026-12-23T12:00:00.000Z',
                ),
              ],
              isHidden: false,
            ),
          ],
          activeLeafMsgId: 'u1',
        );
        final raceRepo = _FakeChatRepository()..seedChat(storedChat);
        raceRepo.onStreamSendMessage = (_) => streamCtrl.stream;
        raceRepo.onStreamRegenerateSwipe = (_) => const Stream.empty();

        final container = await pumpChatApp(
          tester,
          chatRepo: raceRepo,
          secretBackend: delayedSecrets,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-race'),
          size: const Size(1280, 900),
        );

        final notifier = container.read(
          chatSessionProvider('chat-race').notifier,
        );
        // Gate credential reads right before triggering two overlapping sends.
        delayedSecrets.readGate = gate;
        final firstSend = notifier.sendMessage('Double tap once');
        final secondSend = notifier.sendMessage('Double tap twice');
        expect(await secondSend, isFalse);

        // Release credential read -> enters streaming; request stop BEFORE started arrives.
        delayedSecrets.readGate = null;
        gate.complete();
        await tester.pump();
        await notifier.stopGeneration();
        streamCtrl.add(
          const ChatStreamEventDto(
            kind: ChatStreamEventKindDto.started,
            jobId: 'job-early-cancel',
            chatId: 'chat-race',
            activatedWorldInfoUids: <String>[],
          ),
        );
        await tester.pump();
        expect(raceRepo.cancelledJobIds, <String>['job-early-cancel']);
        expect(raceRepo.sendRequests.length, 1);

        await streamCtrl.close();
        expect(await firstSend, isTrue);
        await tester.pumpAndSettle();

        // Trailing user retry passes targetMsgId: null.
        await notifier.regenerateLast();
        expect(raceRepo.regenRequests.single.targetMsgId, isNull);
      },
    );

    testWidgets(
      'AuthorNoteSheet formats DuskError cleanly and recovers downstream leaf after intermediate regeneration',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();

        // Active leaf is intermediate node m1 while m2 -> m3 exists downstream.
        final stored = _StoredChat(
          meta: ChatMetaDto(
            id: 'chat-mid',
            title: 'Lyra Recovery',
            characterId: 'char-lyra',
            extraWorldInfoIds: const <String>[],
            activeLeafMsgId: 'm1',
            authorNote: const AuthorNoteDto(
              content: '',
              depth: 4,
              role: MessageRoleDto.system,
              enabled: false,
            ),
            messageCount: BigInt.from(3),
            lastMessagePreview: 'Root greeting',
            updatedAt: '2026-12-23T12:00:00.000Z',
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
              createdAt: '2026-12-23T12:00:00.000Z',
              updatedAt: '2026-12-23T12:00:00.000Z',
              role: MessageRoleDto.assistant,
              speakerId: 'char-lyra',
              speakerName: 'Lyra',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-1',
                  content: 'Root greeting',
                  createdAt: '2026-12-23T12:00:00.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'm2',
              parentId: 'm1',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:01:00.000Z',
              updatedAt: '2026-12-23T12:01:00.000Z',
              role: MessageRoleDto.user,
              speakerName: 'ChenDusk',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-2',
                  content: 'Downstream question',
                  createdAt: '2026-12-23T12:01:00.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'm3',
              parentId: 'm2',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:02:00.000Z',
              updatedAt: '2026-12-23T12:02:00.000Z',
              role: MessageRoleDto.assistant,
              speakerId: 'char-lyra',
              speakerName: 'Lyra',
              activeSwipe: 0,
              swipes: const <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-3',
                  content: 'Recovered downstream reply',
                  createdAt: '2026-12-23T12:02:00.000Z',
                ),
              ],
              isHidden: false,
            ),
          ],
          activeLeafMsgId: 'm1',
        );

        final chatRepo =
            _FakeChatRepository()
              ..seedChat(stored)
              ..nextAuthorNoteError = const DuskError(
                code: DuskErrorCode.ioFailure,
                messageKey: 'error.storage.io',
                detail: 'Vault disk full',
                retryable: false,
              );

        await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-mid'),
          size: const Size(1280, 900),
        );

        expect(find.textContaining('可恢复下游分支'), findsOneWidget);
        await tester.tap(find.byKey(const Key('chat_author_note_button')));
        await tester.pumpAndSettle();

        // DuskError formats into user-friendly copy without leaking raw English detail or Instance of 'DuskError'.
        DuskDiagnosticLog.clearForTest();
        await tester.ensureVisible(
          find.byKey(const Key('author_note_save_button')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('author_note_save_button')));
        await tester.pumpAndSettle();
        expect(find.textContaining('文件读写失败'), findsOneWidget);
        expect(find.textContaining('Vault disk full'), findsNothing);
        expect(find.textContaining("Instance of 'DuskError'"), findsNothing);
        expect(
          DuskDiagnosticLog.entries.any(
            (e) =>
                e.category == 'chat' &&
                e.action == 'save_author_note' &&
                e.errorCode == 'ioFailure',
          ),
          isTrue,
        );

        // Downstream leaf m3 is visible and selectable to recover the branch.
        await tester.ensureVisible(
          find.byKey(const Key('sheet_branch_leaf_m3')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('sheet_branch_leaf_m3')));
        await tester.pumpAndSettle();
        expect(find.text('Recovered downstream reply'), findsOneWidget);
      },
    );

    test(
      'ChatSessionState guards cyclic parentId graphs and preserves emoji surrogate pairs in previews',
      () {
        final emojiPayload = '${'🌙' * 70} tail';
        final tree = ChatTreeDto(
          meta: ChatMetaDto(
            id: 'chat-cycle',
            title: 'Cycle Guard',
            characterId: 'char-lyra',
            extraWorldInfoIds: const <String>[],
            activeLeafMsgId: 'a',
            authorNote: const AuthorNoteDto(
              content: '',
              depth: 4,
              role: MessageRoleDto.system,
              enabled: false,
            ),
            messageCount: BigInt.from(2),
            lastMessagePreview: '',
            updatedAt: '2026-12-23T12:00:00.000Z',
            summary: const ChatStorySummaryDto(
              enabled: false,
              content: '',
              injectDepth: 4,
              autoEveryNTurns: 0,
            ),
          ),
          messages: <ChatMessageDto>[
            ChatMessageDto(
              id: 'a',
              parentId: 'b',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:00:00.000Z',
              updatedAt: '2026-12-23T12:00:00.000Z',
              role: MessageRoleDto.assistant,
              speakerName: 'Lyra',
              activeSwipe: 0,
              swipes: <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-a',
                  content: emojiPayload,
                  createdAt: '2026-12-23T12:00:00.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'b',
              parentId: 'a',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:01:00.000Z',
              updatedAt: '2026-12-23T12:01:00.000Z',
              role: MessageRoleDto.user,
              speakerName: 'ChenDusk',
              activeSwipe: 0,
              swipes: <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-b',
                  content: emojiPayload,
                  createdAt: '2026-12-23T12:01:00.000Z',
                ),
              ],
              isHidden: false,
            ),
            ChatMessageDto(
              id: 'c',
              parentId: 'a',
              rev: BigInt.one,
              createdAt: '2026-12-23T12:02:00.000Z',
              updatedAt: '2026-12-23T12:02:00.000Z',
              role: MessageRoleDto.user,
              speakerName: 'ChenDusk',
              activeSwipe: 0,
              swipes: <MessageSwipeDto>[
                MessageSwipeDto(
                  swipeId: 'sw-c',
                  content: emojiPayload,
                  createdAt: '2026-12-23T12:02:00.000Z',
                ),
              ],
              isHidden: false,
            ),
          ],
          activeLeafMsgId: 'a',
          activePathIds: const <String>['a', 'b', 'a'],
        );

        final state = ChatSessionState.fromTree(tree);
        expect(state.activePathMessages.length, 2);
        final siblings = state.siblingBranchesFor('b');
        expect(siblings.length, 2);
        expect(siblings.first.preview.characters.length, 61);
        expect(siblings.first.preview.endsWith('…'), isTrue);
      },
    );

    testWidgets(
      'opening a long existing chat auto-scrolls to bottom, copies messages, hides root greeting regen, and keeps composer editable while streaming',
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
            id: 'prof-ux',
            name: 'OpenAI UX',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: 'sk-ux-test-key',
        );

        // 100-message long chat (msg-1 root assistant greeting .. msg-100 leaf).
        final longChatRepo =
            _FakeChatRepository()
              ..seedChat(_buildHundredMessageChat('chat-ux-100'));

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

        await pumpChatApp(
          tester,
          chatRepo: longChatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: '/chat/chat-ux-100',
        );

        // Initial load of a 100-message chat must auto-scroll to the latest message.
        final listView = tester.widget<ListView>(
          find.byKey(const Key('chat_message_list')),
        );
        expect(listView.controller!.offset, greaterThan(0));
        expect(find.byKey(const Key('chat_bubble_msg-100')), findsOneWidget);

        // User leaf bubble hides action chrome by default; tapping reveals Copy with >= 44dp target.
        final copyFinder = find.byKey(const Key('msg_copy_msg-100'));
        if (copyFinder.evaluate().isEmpty) {
          await tester.tap(find.byKey(const Key('chat_bubble_msg-100')));
          await tester.pumpAndSettle();
        }
        await tester.ensureVisible(copyFinder);
        await tester.pumpAndSettle();
        final copySize = tester.getSize(copyFinder);
        expect(copySize.width, greaterThanOrEqualTo(44));
        expect(copySize.height, greaterThanOrEqualTo(44));
        await tester.tap(copyFinder);
        await tester.pumpAndSettle();
        expect(copiedClipboardText, isNotNull);
        expect(copiedClipboardText, contains('100'));

        // Let the copy confirmation SnackBar dismiss so it does not obscure the composer dock.
        await tester.pump(const Duration(seconds: 5));
        await tester.pumpAndSettle();

        // Scroll back to top and verify root greeting (msg-1) hides Regenerate button.
        listView.controller!.jumpTo(0);
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('chat_bubble_msg-1')), findsOneWidget);
        expect(find.byKey(const Key('msg_regen_msg-1')), findsNothing);

        // Start a streaming turn and verify composer remains enabled for drafting
        // while streaming, Ctrl+Enter cannot double-send, and pending user bubble
        // uses resolved speaker name.
        final streamCtrl = StreamController<ChatStreamEventDto>();
        addTearDown(() async {
          if (!streamCtrl.isClosed) {
            await streamCtrl.close();
          }
        });
        var sendInvocations = 0;
        longChatRepo.onStreamSendMessage = (_) {
          sendInvocations += 1;
          return streamCtrl.stream;
        };

        await tester.enterText(
          find.byKey(const Key('chat_composer_input')),
          'First turn message',
        );
        await tester.pump();
        await tester.tap(find.byKey(const Key('chat_send_button')));
        await tester.pump();

        streamCtrl.add(
          ChatStreamEventDto(
            kind: ChatStreamEventKindDto.started,
            jobId: 'job-ux-stream',
            chatId: 'chat-ux-100',
            userMsgId: 'u-ux',
            assistantMsgId: 'a-ux',
            activatedWorldInfoUids: const <String>[],
          ),
        );
        await tester.pump();

        // Composer input stays enabled during streaming so mobile IME stays open.
        final composerField = tester.widget<TextField>(
          find.byKey(const Key('chat_composer_input')),
        );
        expect(composerField.enabled, isTrue);
        await tester.enterText(
          find.byKey(const Key('chat_composer_input')),
          'Drafting next message while AI streams',
        );
        await tester.pump();
        expect(
          composerField.controller?.text,
          'Drafting next message while AI streams',
        );
        // Ctrl+Enter while streaming must be blocked (no duplicate send).
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pump();
        expect(sendInvocations, 1);
        // Stop button is shown instead of Send button while streaming.
        expect(find.byKey(const Key('chat_stop_button')), findsOneWidget);
        expect(find.byKey(const Key('chat_send_button')), findsNothing);
        // Pending user bubble renders fallback 'User' (no hardcoded '你').
        expect(
          find.descendant(
            of: find.byKey(const ValueKey<String>('pending_user_msg')),
            matching: find.text('User'),
          ),
          findsOneWidget,
        );

        await streamCtrl.close();
        await tester.pumpAndSettle();
      },
    );

    testWidgets(
      'mobile chat action icons stay compact in a single horizontal row and send button sits beside input',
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
            id: 'prof-geo',
            name: 'OpenAI Geo',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: 'sk-geo-test',
        );

        final chatRepo =
            _FakeChatRepository()..seedChat(
              _StoredChat(
                meta: ChatMetaDto(
                  id: 'chat-geo',
                  title: 'Lyra Layout',
                  characterId: 'char-lyra',
                  extraWorldInfoIds: const <String>[],
                  activeLeafMsgId: 'm2',
                  authorNote: const AuthorNoteDto(
                    content: '',
                    depth: 4,
                    role: MessageRoleDto.system,
                    enabled: false,
                  ),
                  messageCount: BigInt.from(3),
                  lastMessagePreview: 'Reply',
                  updatedAt: '2026-12-23T12:00:00.000Z',
                  summary: const ChatStorySummaryDto(
                    enabled: false,
                    content: '',
                    injectDepth: 4,
                    autoEveryNTurns: 0,
                  ),
                ),
                messages: <ChatMessageDto>[
                  ChatMessageDto(
                    id: 'm0',
                    rev: BigInt.one,
                    createdAt: '2026-12-23T12:00:00.000Z',
                    updatedAt: '2026-12-23T12:00:00.000Z',
                    role: MessageRoleDto.assistant,
                    speakerId: 'char-lyra',
                    speakerName: 'Lyra',
                    activeSwipe: 0,
                    swipes: const <MessageSwipeDto>[
                      MessageSwipeDto(
                        swipeId: 'sw-0',
                        content: 'Opening greeting.',
                        createdAt: '2026-12-23T12:00:00.000Z',
                      ),
                    ],
                    isHidden: false,
                  ),
                  ChatMessageDto(
                    id: 'm1',
                    parentId: 'm0',
                    rev: BigInt.one,
                    createdAt: '2026-12-23T12:01:00.000Z',
                    updatedAt: '2026-12-23T12:01:00.000Z',
                    role: MessageRoleDto.user,
                    speakerName: 'ChenDusk',
                    activeSwipe: 0,
                    swipes: const <MessageSwipeDto>[
                      MessageSwipeDto(
                        swipeId: 'sw-1',
                        content: 'Hi!',
                        createdAt: '2026-12-23T12:01:00.000Z',
                      ),
                    ],
                    isHidden: false,
                  ),
                  ChatMessageDto(
                    id: 'm2',
                    parentId: 'm1',
                    rev: BigInt.one,
                    createdAt: '2026-12-23T12:02:00.000Z',
                    updatedAt: '2026-12-23T12:02:00.000Z',
                    role: MessageRoleDto.assistant,
                    speakerId: 'char-lyra',
                    speakerName: 'Lyra',
                    activeSwipe: 0,
                    swipes: const <MessageSwipeDto>[
                      MessageSwipeDto(
                        swipeId: 'sw-2a',
                        content: 'Good evening at the lantern table.',
                        reasoning: 'Checking lantern warmth before replying.',
                        tokenCount: 215,
                        createdAt: '2026-12-23T12:02:00.000Z',
                      ),
                      MessageSwipeDto(
                        swipeId: 'sw-2b',
                        content: 'Alternate reply two.',
                        createdAt: '2026-12-23T12:02:01.000Z',
                      ),
                      MessageSwipeDto(
                        swipeId: 'sw-2c',
                        content: 'Alternate reply three.',
                        createdAt: '2026-12-23T12:02:02.000Z',
                      ),
                      MessageSwipeDto(
                        swipeId: 'sw-2d',
                        content: 'Alternate reply four.',
                        createdAt: '2026-12-23T12:02:03.000Z',
                      ),
                    ],
                    isHidden: false,
                  ),
                ],
                activeLeafMsgId: 'm2',
              ),
            );

        await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-geo'),
          size: const Size(390, 844),
        );

        // Four-part layout: header and standalone reasoning card sit ABOVE the
        // pure text bubble; external action bar sits BELOW the text bubble.
        final m1HeaderRect = tester.getRect(
          find.byKey(const Key('chat_header_m1')),
        );
        final m1BubbleRect = tester.getRect(
          find.byKey(const Key('chat_bubble_m1')),
        );
        final m1ActionsRect = tester.getRect(
          find.byKey(const Key('chat_actions_m1')),
        );
        expect(m1HeaderRect.bottom, lessThanOrEqualTo(m1BubbleRect.top + 1));
        expect(
          m1ActionsRect.top,
          greaterThanOrEqualTo(m1BubbleRect.bottom - 1),
        );
        expect(find.byKey(const Key('msg_copy_m1')), findsOneWidget);
        expect(find.byKey(const Key('msg_edit_m1')), findsOneWidget);
        expect(find.byKey(const Key('msg_more_m1')), findsOneWidget);
        expect(find.byKey(const Key('msg_delete_m1')), findsNothing);

        final m2HeaderRect = tester.getRect(
          find.byKey(const Key('chat_header_m2')),
        );
        final m2ReasoningRect = tester.getRect(
          find.byKey(const Key('reasoning_card_m2')),
        );
        final m2BubbleRect = tester.getRect(
          find.byKey(const Key('chat_bubble_m2')),
        );
        final m2ActionsRect = tester.getRect(
          find.byKey(const Key('chat_actions_m2')),
        );
        expect(m2HeaderRect.bottom, lessThanOrEqualTo(m2ReasoningRect.top + 1));
        expect(m2ReasoningRect.bottom, lessThanOrEqualTo(m2BubbleRect.top + 1));
        expect(
          m2ActionsRect.top,
          greaterThanOrEqualTo(m2BubbleRect.bottom - 1),
        );
        expect(find.text('215 tokens'), findsOneWidget);

        // Latest assistant message m2 keeps pager + action icons on a single
        // horizontal row outside the bubble and tucks delete into `⋯`.
        expect(find.byKey(const Key('msg_delete_m2')), findsNothing);
        final pagerRect = tester.getRect(
          find.byKey(const Key('swipe_counter_m2')),
        );
        final keys = const <Key>[
          Key('msg_copy_m2'),
          Key('msg_regen_m2'),
          Key('msg_more_m2'),
        ];
        final rects = <Rect>[];
        for (final key in keys) {
          final finder = find.byKey(key);
          expect(finder, findsOneWidget);
          final rect = tester.getRect(finder);
          expect(rect.width, inInclusiveRange(44.0, 52.0));
          expect(rect.height, inInclusiveRange(44.0, 52.0));
          rects.add(rect);
        }
        expect(
          pagerRect.center.dy,
          closeTo(rects.first.center.dy, 2.0),
          reason: 'Pager pill and action icons must stay on the same row',
        );
        for (var i = 1; i < rects.length; i++) {
          expect(
            rects[i].top,
            closeTo(rects.first.top, 1.0),
            reason:
                'Action buttons must lie horizontally, not stack vertically',
          );
          expect(rects[i].left, greaterThan(rects[i - 1].left));
        }

        // Two-row ComposerDock: full-width input sits above the toolbar row
        // with a 44x44 circular send button on the bottom-right.
        final inputRect = tester.getRect(
          find.byKey(const Key('chat_composer_input')),
        );
        final sendRect = tester.getRect(
          find.byKey(const Key('chat_send_button')),
        );
        final reasoningPillRect = tester.getRect(
          find.byKey(const Key('composer_reasoning_pill')),
        );
        expect(sendRect.width, closeTo(44.0, 1.0));
        expect(sendRect.height, closeTo(44.0, 1.0));
        expect(sendRect.top, greaterThanOrEqualTo(inputRect.bottom));
        expect(sendRect.left, greaterThan(reasoningPillRect.right));
      },
    );

    testWidgets(
      'top-right glass menu replaces native popup and never rebounds keyboard focus on blank tap',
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
            id: 'prof-menu',
            name: 'OpenAI Menu',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: 'sk-menu-test',
        );

        final chatRepo =
            _FakeChatRepository()..seedChat(
              _StoredChat(
                meta: ChatMetaDto(
                  id: 'chat-menu',
                  title: 'Menu Focus Chat',
                  characterId: 'char-lyra',
                  extraWorldInfoIds: const <String>[],
                  activeLeafMsgId: 'm0',
                  authorNote: const AuthorNoteDto(
                    content: '',
                    depth: 4,
                    role: MessageRoleDto.system,
                    enabled: false,
                  ),
                  messageCount: BigInt.one,
                  lastMessagePreview: 'Hello',
                  updatedAt: '2026-12-23T12:00:00.000Z',
                  summary: const ChatStorySummaryDto(
                    enabled: false,
                    content: '',
                    injectDepth: 4,
                    autoEveryNTurns: 0,
                  ),
                ),
                messages: <ChatMessageDto>[
                  ChatMessageDto(
                    id: 'm0',
                    rev: BigInt.one,
                    createdAt: '2026-12-23T12:00:00.000Z',
                    updatedAt: '2026-12-23T12:00:00.000Z',
                    role: MessageRoleDto.assistant,
                    speakerId: 'char-lyra',
                    speakerName: 'Lyra',
                    activeSwipe: 0,
                    swipes: const <MessageSwipeDto>[
                      MessageSwipeDto(
                        swipeId: 'sw-0',
                        content: 'Welcome back to the tavern.',
                        createdAt: '2026-12-23T12:00:00.000Z',
                      ),
                    ],
                    isHidden: false,
                  ),
                ],
                activeLeafMsgId: 'm0',
              ),
            );

        await pumpChatApp(
          tester,
          chatRepo: chatRepo,
          secretBackend: secretBackend,
          prefs: prefs,
          initialLocation: AppRoutes.chatDetail('chat-menu'),
          size: const Size(390, 844),
        );

        // 1. Focus the composer input (simulating an earlier keyboard session).
        final inputFinder = find.byKey(const Key('chat_composer_input'));
        await tester.tap(inputFinder);
        await tester.pumpAndSettle();
        final composerField = tester.widget<TextField>(inputFinder);
        expect(composerField.focusNode!.hasFocus, isTrue);

        // 2. Tap top-right `⋮`: Dusklight Glass menu opens cleanly BELOW the
        //    top glass bar and unfocuses the composer immediately.
        final topBarRect = tester.getRect(
          find.byKey(const Key('chat_top_glass_bar')),
        );
        await tester.tap(find.byKey(const Key('chat_more_menu_button')));
        await tester.pumpAndSettle();

        final menuFinder = find.byKey(const Key('chat_more_menu_panel'));
        expect(menuFinder, findsOneWidget);
        expect(find.byKey(const Key('chat_menu_usage')), findsOneWidget);
        expect(find.byKey(const Key('chat_menu_export_md')), findsOneWidget);
        expect(find.byKey(const Key('chat_menu_export_jsonl')), findsOneWidget);
        final menuRect = tester.getRect(menuFinder);
        expect(
          menuRect.top,
          greaterThanOrEqualTo(topBarRect.bottom - 2),
          reason:
              'Glass popup menu must anchor below top bar without covering title',
        );
        expect(composerField.focusNode!.hasFocus, isFalse);

        // 3. Dismiss menu by tapping blank area -> focus must NOT rebound!
        await tester.tapAt(const Offset(120, 420));
        await tester.pumpAndSettle();
        expect(menuFinder, findsNothing);
        expect(
          composerField.focusNode!.hasFocus,
          isFalse,
          reason: 'Dismissing top-right menu must never rebound IME focus',
        );

        // 4. Tap blank chat area again -> focus remains dismissed.
        await tester.tapAt(const Offset(120, 420));
        await tester.pumpAndSettle();
        expect(composerField.focusNode!.hasFocus, isFalse);
      },
    );
  });
}
