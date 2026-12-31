import 'dart:typed_data';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/audit_log_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/developer_mode_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/features/gallery/character_detail_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _FakePresetRepository implements PresetRepository {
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

class _FakeCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async {
    return const CoreStatus(
      initialized: true,
      coreVersion: '0.1.0',
      deviceId: 'v1-8-test-device',
      activeJobs: 0,
    );
  }
}

class _FakeFileTransfer implements CharacterFileTransfer {
  PickedCharacterFile? nextImport;
  PickedCharacterFile? nextAvatar;
  String? savedFileName;
  Uint8List? savedBytes;

  @override
  Future<PickedCharacterFile?> pickImportFile() async => nextImport;

  @override
  Future<PickedCharacterFile?> pickAvatarImage() async => nextAvatar;

  @override
  Future<String?> saveExportedPng({
    required String suggestedFileName,
    required Uint8List pngBytes,
  }) async {
    savedFileName = suggestedFileName;
    savedBytes = pngBytes;
    return '/tmp/$suggestedFileName';
  }

  @override
  Future<String?> saveExportedCharx({
    required String suggestedFileName,
    required Uint8List charxBytes,
  }) => throw UnimplementedError();
}

class _StubAuditLogRepository implements AuditLogRepository {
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

class _StubProbeGateway implements ProviderProbeGateway {
  @override
  Future<ListModelsResultDto> listModels(ProviderProbeRequestDto req) async =>
      const ListModelsResultDto(models: <ProviderModelDto>[], latencyMs: 10);

  @override
  Future<ProviderVerifyResultDto> verifyConnection(
    ProviderProbeRequestDto req,
  ) async => const ProviderVerifyResultDto(
    ok: true,
    latencyMs: 10,
    checkMode: ProviderVerifyModeDto.chatCompletion,
    message: 'OK',
  );

  @override
  Future<HitokotoQuoteDto> fetchHitokoto() async =>
      const HitokotoQuoteDto(text: '暮色渐浓，故事正好');
}

class _StubPlatformBridge implements PlatformBridge {
  @override
  Future<DeviceEnvironmentInfo> getDeviceInfo() async =>
      const DeviceEnvironmentInfo(
        deviceModel: 'Stub Device',
        osName: 'Android 版本',
        osVersion: '16',
        osBuild: 'StubOS',
      );

  @override
  Future<bool> openExternalUrl(String url) async => true;

  @override
  Future<String?> getLauncherIcon() async => 'dark';

  @override
  Future<bool> setLauncherIcon(String variant) async => true;

  @override
  Future<bool> canInstallPackages() async => true;

  @override
  Future<bool> openInstallPermissionSettings() async => true;

  @override
  Future<bool> installApk(String path) async => true;

  @override
  Future<NetworkTransportType> getNetworkTransport() async =>
      NetworkTransportType.wifi;
}

class _FakeGalleryRepository implements GalleryRepository {
  final Map<String, CharacterDetailDto> _details =
      <String, CharacterDetailDto>{};
  String? lastImportedFilename;
  Uint8List? lastImportedBytes;
  List<String> nextImportWarnings = const <String>[];
  CharacterDetailDto? lastSavedCharacter;
  bool? lastExportBackfillFlag;
  List<String> nextExportWarnings = const <String>[];
  String? lastCreatedChatCharId;
  String? lastCreatedChatPersonaId;

  void seed(CharacterDetailDto detail) {
    _details[detail.id] = detail;
  }

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async {
    return _details.values
        .map(
          (d) => CharacterSummaryDto(
            id: d.id,
            name: d.name,
            avatarBlob: d.avatarBlob,
            tags: d.tags,
            updatedHlc: d.updatedAt,
          ),
        )
        .toList(growable: false);
  }

  @override
  Future<CharacterDetailDto> getCharacter(String id) async {
    final detail = _details[id];
    if (detail == null) {
      throw StateError('Character not found: $id');
    }
    return detail;
  }

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) async {
    _details[dto.id] = dto;
    lastSavedCharacter = dto;
    return dto;
  }

  @override
  Future<ImportCharacterResultDto> importCharacterBytes({
    required String filename,
    required Uint8List bytes,
  }) async {
    lastImportedFilename = filename;
    lastImportedBytes = bytes;
    final imported = CharacterDetailDto(
      id: 'char-imported-1',
      rev: BigInt.one,
      updatedAt: '2026-12-23T12:00:00.000Z',
      name: 'Lyra of Dusk',
      nickname: 'Lyra',
      description: 'A calm archivist at Dusk Tavern.',
      personality: 'Warm and observant',
      scenario: 'A rainy evening inside Dusk Tavern.',
      firstMes: 'Welcome back to the lantern room, {{user}}.',
      mesExample: '',
      systemPrompt: '',
      postHistoryInstructions: '',
      alternateGreetings: const <String>['Rain taps on the glass.'],
      groupOnlyGreetings: const <String>[],
      creator: 'Tester',
      characterVersion: '1.0',
      creatorNotes: 'Imported via raw bytes',
      tags: const <String>['tavern', 'fantasy'],
      sourceSpec: 'chara_card_v3',
      boundWorldInfoIds: const <String>['wi-1'],
      assets: const <CharacterAssetDto>[],
      regexScripts: const <RegexScriptDto>[],
      extensionsJson: '{"custom_ext":true}',
    );
    _details[imported.id] = imported;
    return ImportCharacterResultDto(
      character: imported,
      embeddedWorldInfoId: 'wi-1',
      warnings: nextImportWarnings,
    );
  }

  @override
  Future<ExportPngResultDto> exportCharacterPng({
    required String id,
    required bool writeV2Backfill,
  }) async {
    lastExportBackfillFlag = writeV2Backfill;
    return ExportPngResultDto(
      pngBytes: Uint8List.fromList(<int>[137, 80, 78, 71, 13, 10, 26, 10]),
      warnings: nextExportWarnings,
      wroteV2Backfill: writeV2Backfill,
    );
  }

  @override
  Future<ExportCharxResultDto> exportCharacterCharx({required String id}) =>
      throw UnimplementedError();

  @override
  Future<void> deleteCharacter(String id) async {
    _details.remove(id);
  }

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
  }) async {
    lastCreatedChatCharId = characterId;
    lastCreatedChatPersonaId = personaId;
    return ChatMetaDto(
      id: 'chat-new-001',
      title: 'Lyra of Dusk',
      characterId: characterId,
      personaId: personaId,
      presetId: presetId,
      extraWorldInfoIds: const <String>[],
      activeLeafMsgId: 'msg-1',
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.one,
      lastMessagePreview: 'Welcome back',
      updatedAt: '2026-12-23T12:01:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    );
  }
}

class _FakeWorldInfoRepository implements WorldInfoRepository {
  final Map<String, WorldInfoDto> _books = <String, WorldInfoDto>{};
  WorldInfoDto? lastSavedBook;
  int listCalls = 0;

  void seed(WorldInfoDto book) {
    _books[book.id] = book;
  }

  @override
  Future<List<WorldInfoSummaryDto>> listWorldInfos() async {
    listCalls += 1;
    return _books.values
        .map(
          (b) => WorldInfoSummaryDto(
            id: b.id,
            name: b.name,
            entryCount: b.entries.length,
            updatedHlc: b.updatedAt,
          ),
        )
        .toList(growable: false);
  }

  @override
  Future<WorldInfoDto> getWorldInfo(String id) async {
    final book = _books[id];
    if (book == null) {
      throw StateError('WorldInfo not found: $id');
    }
    return book;
  }

  @override
  Future<WorldInfoDto> upsertWorldInfo(WorldInfoDto dto) async {
    final id = dto.id.isEmpty ? 'wi-${_books.length + 1}' : dto.id;
    final saved = WorldInfoDto(
      id: id,
      name: dto.name,
      description: dto.description,
      scanDepth: dto.scanDepth,
      tokenBudget: dto.tokenBudget,
      recursiveScanning: dto.recursiveScanning,
      maxRecursionSteps: dto.maxRecursionSteps,
      entries: dto.entries,
      extensionsJson: dto.extensionsJson,
      updatedAt: '2026-12-23T12:05:00.000Z',
    );
    _books[id] = saved;
    lastSavedBook = saved;
    return saved;
  }

  @override
  Future<void> deleteWorldInfo(String id) async {
    _books.remove(id);
  }
}

class _FakeSettingsRepository implements SettingsRepository {
  final List<PersonaDto> _personas = <PersonaDto>[];
  int rebuildCalls = 0;
  int listPersonasCalls = 0;

  void seedPersona(PersonaDto persona) {
    _personas.add(persona);
  }

  @override
  Future<List<PersonaDto>> listPersonas() async {
    listPersonasCalls += 1;
    return List<PersonaDto>.unmodifiable(_personas);
  }

  @override
  Future<PersonaDto> upsertPersona(PersonaDto dto) async {
    final id = dto.id.isEmpty ? 'persona-${_personas.length + 1}' : dto.id;
    if (dto.isDefault) {
      for (var i = 0; i < _personas.length; i++) {
        final p = _personas[i];
        _personas[i] = PersonaDto(
          id: p.id,
          name: p.name,
          avatarBlob: p.avatarBlob,
          description: p.description,
          injectionPosition: p.injectionPosition,
          injectionDepth: p.injectionDepth,
          isDefault: false,
          updatedAt: p.updatedAt,
        );
      }
    }
    final saved = PersonaDto(
      id: id,
      name: dto.name,
      avatarBlob: dto.avatarBlob,
      description: dto.description,
      injectionPosition: dto.injectionPosition,
      injectionDepth: dto.injectionDepth,
      isDefault: dto.isDefault || _personas.isEmpty,
      updatedAt: '2026-12-23T12:10:00.000Z',
    );
    final idx = _personas.indexWhere((p) => p.id == id);
    if (idx == -1) {
      _personas.add(saved);
    } else {
      _personas[idx] = saved;
    }
    return saved;
  }

  @override
  Future<void> deletePersona(String id) async {
    _personas.removeWhere((p) => p.id == id);
  }

  @override
  Future<RebuildStatsDto> rebuildLocalIndex() async {
    rebuildCalls += 1;
    return const RebuildStatsDto(
      characters: 3,
      personas: 2,
      worldInfos: 4,
      presets: 1,
      chats: 5,
      groupChats: 0,
      messagesIndexed: 42,
      conflicts: 0,
      rebuiltAt: '2026-12-23T12:15:00.000Z',
    );
  }
}

class _FakeChatRepository implements ChatRepository {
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
    return ChatTreeDto(
      meta: ChatMetaDto(
        id: chatId,
        title: 'Nyx',
        characterId: 'char-1',
        personaId: 'persona-default-1',
        extraWorldInfoIds: const <String>[],
        activeLeafMsgId: 'msg-1',
        authorNote: const AuthorNoteDto(
          content: '',
          depth: 4,
          role: MessageRoleDto.system,
          enabled: false,
        ),
        messageCount: BigInt.one,
        lastMessagePreview: 'Welcome back',
        updatedAt: '2026-12-23T12:01:00.000Z',
        summary: const ChatStorySummaryDto(
          enabled: false,
          content: '',
          injectDepth: 4,
          autoEveryNTurns: 0,
        ),
      ),
      messages: <ChatMessageDto>[
        ChatMessageDto(
          id: 'msg-1',
          rev: BigInt.one,
          createdAt: '2026-12-23T12:01:00.000Z',
          updatedAt: '2026-12-23T12:01:00.000Z',
          role: MessageRoleDto.assistant,
          speakerId: 'char-1',
          speakerName: 'Nyx',
          activeSwipe: 0,
          swipes: const <MessageSwipeDto>[
            MessageSwipeDto(
              swipeId: 'sw-1',
              content: 'Welcome back',
              createdAt: '2026-12-23T12:01:00.000Z',
            ),
          ],
          isHidden: false,
        ),
      ],
      activeLeafMsgId: 'msg-1',
      activePathIds: const <String>['msg-1'],
    );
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

CharacterDetailDto _sampleChar(
  String id,
  String name,
  List<String> tags, {
  List<String> boundWorldInfoIds = const <String>[],
  String extensionsJson = '{}',
}) {
  return CharacterDetailDto(
    id: id,
    rev: BigInt.one,
    updatedAt: '2026-12-23T10:00:00.000Z',
    name: name,
    description: 'Description of $name',
    personality: 'Kind',
    scenario: 'Dusk Tavern',
    firstMes: 'Hello from $name!',
    mesExample: '',
    systemPrompt: '',
    postHistoryInstructions: '',
    alternateGreetings: const <String>[],
    groupOnlyGreetings: const <String>[],
    creator: 'Author',
    characterVersion: '1.0',
    creatorNotes: '',
    tags: tags,
    sourceSpec: 'chara_card_v3',
    boundWorldInfoIds: boundWorldInfoIds,
    assets: const <CharacterAssetDto>[],
    regexScripts: const <RegexScriptDto>[],
    extensionsJson: extensionsJson,
  );
}

void main() {
  group('CredentialStore security boundary', () {
    test(
      'keeps API keys exclusively in SecretStorageBackend, supports clearApiKey, and auto-promotes default on delete',
      () async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final secretBackend = InMemorySecretBackend();
        final store = CredentialStore(
          secretBackend: secretBackend,
          preferences: prefs,
        );

        const secretValue = 'sk-super-secret-do-not-leak-987654';
        final saved = await store.saveProfile(
          const ProviderProfile(
            id: '',
            name: 'OpenAI Primary',
            providerKind: LlmProviderKindDto.openAiCompatible,
            baseUrl: 'https://api.openai.com/v1',
            defaultModelId: 'gpt-4o-mini',
            isDefault: true,
          ),
          apiKey: secretValue,
        );

        expect(saved.hasApiKey, isTrue);
        expect(saved.isDefault, isTrue);
        expect(await store.readApiKey(saved.id), secretValue);
        expect(
          secretBackend.debugSnapshot[CredentialStore.secretKeyFor(saved.id)],
          secretValue,
        );

        // SharedPreferences JSON must NEVER contain the secret key.
        final rawPrefs = prefs.getString(kProviderProfilesMetaKey) ?? '';
        expect(rawPrefs, contains('OpenAI Primary'));
        expect(rawPrefs, isNot(contains(secretValue)));

        // Editing metadata with empty apiKey preserves existing secret.
        final updated = await store.saveProfile(
          saved.copyWith(defaultModelId: 'gpt-4.1-mini'),
          apiKey: '',
        );
        expect(updated.hasApiKey, isTrue);
        expect(await store.readApiKey(saved.id), secretValue);

        // Explicit clearApiKey wipes secret while preserving metadata.
        final cleared = await store.saveProfile(updated, clearApiKey: true);
        expect(cleared.hasApiKey, isFalse);
        expect(await store.readApiKey(saved.id), isNull);

        // Adding a second default flips the first profile off default.
        final second = await store.saveProfile(
          const ProviderProfile(
            id: '',
            name: 'Claude Native',
            providerKind: LlmProviderKindDto.claude,
            baseUrl: 'https://api.anthropic.com',
            defaultModelId: 'claude-sonnet-4-20250514',
            isDefault: true,
          ),
          apiKey: 'sk-ant-key',
        );
        var list = await store.listProfiles();
        expect(list.firstWhere((p) => p.id == second.id).isDefault, isTrue);
        expect(list.firstWhere((p) => p.id == saved.id).isDefault, isFalse);

        // Deleting the default profile wipes its secret and auto-promotes the remaining one.
        await store.deleteProfile(second.id);
        expect(await store.readApiKey(second.id), isNull);
        expect(
          secretBackend.debugSnapshot.containsKey(
            CredentialStore.secretKeyFor(second.id),
          ),
          isFalse,
        );
        list = await store.listProfiles();
        expect(list.length, 1);
        expect(list.single.id, saved.id);
        expect(list.single.isDefault, isTrue);
      },
    );

    test(
      'rejects invalid URLs, embedded userinfo, query credentials, and URL fragments',
      () {
        expect(
          () => CredentialStore.validateBaseUrl('ftp://invalid.example.com'),
          throwsArgumentError,
        );
        expect(
          () => CredentialStore.validateBaseUrl(
            'https://user:pass@api.example.com',
          ),
          throwsArgumentError,
        );
        expect(
          () => CredentialStore.validateBaseUrl(
            'https://generativelanguage.googleapis.com/v1beta?key=AIzaSecret',
          ),
          throwsArgumentError,
        );
        expect(
          () => CredentialStore.validateBaseUrl(
            'https://api.openai.com/v1?api_key=sk-123',
          ),
          throwsArgumentError,
        );
        expect(
          () => CredentialStore.validateBaseUrl(
            'https://api.openai.com/v1#section',
          ),
          throwsArgumentError,
        );
        expect(
          CredentialStore.validateBaseUrl('https://api.example.com/v1'),
          'https://api.example.com/v1',
        );
      },
    );
  });

  group('Gallery, Character Detail, World Info, Personas, and Settings UI', () {
    Future<void> pumpFullApp(
      WidgetTester tester, {
      required _FakeGalleryRepository galleryRepo,
      required _FakeWorldInfoRepository wiRepo,
      required _FakeSettingsRepository settingsRepo,
      required _FakeFileTransfer fileTransfer,
      required InMemorySecretBackend secretBackend,
      required SharedPreferences prefs,
      Size size = const Size(1280, 900),
    }) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            sharedPreferencesProvider.overrideWithValue(prefs),
            coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
            galleryRepositoryProvider.overrideWithValue(galleryRepo),
            chatRepositoryProvider.overrideWithValue(_FakeChatRepository()),
            worldInfoRepositoryProvider.overrideWithValue(wiRepo),
            settingsRepositoryProvider.overrideWithValue(settingsRepo),
            auditLogRepositoryProvider.overrideWithValue(
              _StubAuditLogRepository(),
            ),
            providerProbeGatewayProvider.overrideWithValue(_StubProbeGateway()),
            platformBridgeProvider.overrideWithValue(_StubPlatformBridge()),
            presetRepositoryProvider.overrideWithValue(_FakePresetRepository()),
            characterFileTransferProvider.overrideWithValue(fileTransfer),
            secretStorageBackendProvider.overrideWithValue(secretBackend),
          ],
          child: const DuskTavernApp(),
        ),
      );
      await tester.pumpAndSettle();
    }

    testWidgets(
      'empty gallery imports raw bytes, shows import warnings dialog, and invalidates worldInfoListProvider',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo =
            _FakeGalleryRepository()
              ..nextImportWarnings = const <String>[
                'Imported V2 card promoted to V3',
              ];
        final wiRepo = _FakeWorldInfoRepository();
        final settingsRepo = _FakeSettingsRepository();
        final fileTransfer = _FakeFileTransfer();
        final secretBackend = InMemorySecretBackend();

        final rawCardBytes = Uint8List.fromList(<int>[1, 2, 3, 4, 5]);
        fileTransfer.nextImport = PickedCharacterFile(
          filename: 'lyra.charx',
          bytes: rawCardBytes,
        );

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          settingsRepo: settingsRepo,
          fileTransfer: fileTransfer,
          secretBackend: secretBackend,
          prefs: prefs,
        );

        // Pre-visit World Info so worldInfoListProvider is active and can be invalidated.
        await tester.tap(find.byKey(const Key('nav_dest_world_info')));
        await tester.pumpAndSettle();
        final initialWiCalls = wiRepo.listCalls;
        expect(initialWiCalls, 1);

        await tester.tap(find.byKey(const Key('nav_dest_gallery')));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const Key('gallery_empty_welcome_card')),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const Key('gallery_empty_import_button')));
        await tester.pumpAndSettle();

        expect(galleryRepo.lastImportedFilename, 'lyra.charx');
        expect(galleryRepo.lastImportedBytes, rawCardBytes);
        expect(
          find.textContaining('Imported V2 card promoted'),
          findsOneWidget,
        );
        await tester.tap(find.text('知道了'));
        await tester.pumpAndSettle();

        expect(find.text('Lyra of Dusk'), findsOneWidget);

        // Riverpod 3 pauses offstage IndexedStack branches; returning to World
        // Info resumes the invalidated provider and triggers a fresh list fetch.
        await tester.tap(find.byKey(const Key('nav_dest_world_info')));
        await tester.pumpAndSettle();
        expect(wiRepo.listCalls, greaterThan(initialWiCalls));
      },
    );

    testWidgets(
      'mobile gallery with 20 cards keeps BackdropFilter <= 1, enforces 44dp tag chips, and filters cleanly',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _FakeGalleryRepository();
        final wiRepo = _FakeWorldInfoRepository();
        final settingsRepo = _FakeSettingsRepository();
        final fileTransfer = _FakeFileTransfer();
        final secretBackend = InMemorySecretBackend();

        for (var i = 0; i < 20; i++) {
          galleryRepo.seed(
            _sampleChar(
              'char-$i',
              i == 0 ? 'Seraphina' : 'Guest $i',
              i == 0
                  ? const <String>['scifi', 'captain']
                  : const <String>['tavern'],
            ),
          );
        }

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          settingsRepo: settingsRepo,
          fileTransfer: fileTransfer,
          secretBackend: secretBackend,
          prefs: prefs,
          size: const Size(390, 844),
        );

        // Mobile guardrail: only the floating bottom nav uses BackdropFilter (1 total, 0 on cards).
        expect(find.byType(BackdropFilter), findsOneWidget);

        // Touch target guardrail: tag filter chip >= 44dp height & width.
        final tagSize = tester.getSize(
          find.byKey(const Key('gallery_tag_all')),
        );
        expect(
          tagSize.height,
          greaterThanOrEqualTo(DuskSpacing.minTouchTarget),
        );
        expect(tagSize.width, greaterThanOrEqualTo(DuskSpacing.minTouchTarget));

        // Toggle to list view.
        await tester.tap(find.byKey(const Key('gallery_view_toggle')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('gallery_list_item_char-0')),
          findsOneWidget,
        );
        expect(find.byType(BackdropFilter), findsOneWidget);

        // Filter by tag.
        await tester.tap(find.byKey(const Key('gallery_tag_scifi')));
        await tester.pumpAndSettle();
        expect(find.text('Seraphina'), findsOneWidget);
        expect(find.text('Guest 1'), findsNothing);

        // Reset tag and filter by search query.
        await tester.tap(find.byKey(const Key('gallery_tag_all')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('gallery_search_field')),
          'Guest 5',
        );
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('gallery_list_item_char-5')),
          findsOneWidget,
        );
        expect(find.byKey(const Key('gallery_list_item_char-0')), findsNothing);
        expect(find.text('Seraphina'), findsNothing);
      },
    );

    testWidgets(
      'character detail manages World Info bindings (incl. dangling IDs), exports PNG, starts chat with default persona, and deletes',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo =
            _FakeGalleryRepository()
              ..seed(
                _sampleChar(
                  'char-1',
                  'Nyx',
                  const <String>['noir'],
                  boundWorldInfoIds: const <String>['wi-deleted-99'],
                  extensionsJson: '{"preserve_me":42}',
                ),
              )
              ..nextExportWarnings = const <String>[
                'group_only_greetings omitted from V2 chara chunk',
              ];
        final wiRepo =
            _FakeWorldInfoRepository()..seed(
              const WorldInfoDto(
                id: 'wi-live',
                name: 'Live Lorebook',
                description: '',
                scanDepth: 4,
                tokenBudget: 1024,
                recursiveScanning: false,
                maxRecursionSteps: 3,
                entries: <WorldInfoEntryDto>[],
                extensionsJson: '{}',
                updatedAt: '2026-12-23T10:00:00.000Z',
              ),
            );
        final settingsRepo =
            _FakeSettingsRepository()..seedPersona(
              const PersonaDto(
                id: 'persona-default-1',
                name: 'ChenDusk',
                description: 'Traveler',
                injectionPosition: PersonaInjectionPositionDto.inPrompt,
                injectionDepth: 2,
                isDefault: true,
                updatedAt: '2026-12-23T10:00:00.000Z',
              ),
            );
        final fileTransfer = _FakeFileTransfer();
        final secretBackend = InMemorySecretBackend();

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          settingsRepo: settingsRepo,
          fileTransfer: fileTransfer,
          secretBackend: secretBackend,
          prefs: prefs,
        );

        // Preload personas so default persona is available on CharacterDetailScreen.
        await tester.tap(find.byKey(const Key('nav_dest_settings')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('nav_dest_gallery')));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('gallery_card_char-1')));
        await tester.pumpAndSettle();
        expect(find.text('Hello from Nyx!'), findsOneWidget);

        // 1. Manage World Info bindings: unbind deleted book, bind live book, preserve extensionsJson.
        await tester.tap(find.byKey(const Key('char_manage_wi_button')));
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const Key('bind_wi_missing_wi-deleted-99')),
        );
        await tester.tap(find.byKey(const Key('bind_wi_wi-live')));
        await tester.tap(find.byKey(const Key('char_save_wi_bindings_button')));
        await tester.pumpAndSettle();

        expect(galleryRepo.lastSavedCharacter, isNotNull);
        expect(galleryRepo.lastSavedCharacter!.boundWorldInfoIds, ['wi-live']);
        expect(
          galleryRepo.lastSavedCharacter!.extensionsJson,
          '{"preserve_me":42}',
        );

        // 2. Export PNG with V2 backfill enabled -> shows V3->V2 warning title.
        await tester.tap(find.byKey(const Key('char_export_png_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('export_confirm_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastExportBackfillFlag, isTrue);
        expect(find.text('兼容性提示'), findsOneWidget);
        await tester.tap(
          find.byKey(const Key('export_warnings_proceed_button')),
        );
        await tester.pumpAndSettle();
        expect(fileTransfer.savedFileName, 'Nyx.png');

        // 3. Export PNG with V2 backfill disabled -> shows generic '导出提示' title.
        galleryRepo.nextExportWarnings = const <String>[
          'Using placeholder avatar PNG',
        ];
        await tester.tap(find.byKey(const Key('char_export_png_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('export_v2_backfill_switch')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('export_confirm_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastExportBackfillFlag, isFalse);
        expect(find.text('导出提示'), findsOneWidget);
        await tester.tap(
          find.byKey(const Key('export_warnings_proceed_button')),
        );
        await tester.pumpAndSettle();

        // 4. Start chat -> passes default personaId and navigates to /chat/:chatId.
        await tester.tap(find.byKey(const Key('char_start_chat_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastCreatedChatCharId, 'char-1');
        expect(galleryRepo.lastCreatedChatPersonaId, 'persona-default-1');
        expect(find.byKey(const Key('chat_top_glass_bar')), findsOneWidget);
        expect(find.byKey(const Key('chat_composer_dock')), findsOneWidget);
        expect(find.text('Welcome back'), findsOneWidget);

        // 5. Return to detail and delete character.
        await tester.tap(find.byKey(const Key('nav_dest_gallery')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_delete_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_delete_confirm_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('gallery_empty_welcome_card')),
          findsOneWidget,
        );
      },
    );

    testWidgets(
      'world info editor guards unsaved changes, validates integers, preserves regex/extensions, and switches books cleanly',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _FakeGalleryRepository();
        final wiRepo =
            _FakeWorldInfoRepository()
              ..seed(
                const WorldInfoDto(
                  id: 'wi-alpha',
                  name: 'Twilight Lore',
                  description: 'City lore',
                  scanDepth: 4,
                  tokenBudget: 1024,
                  recursiveScanning: false,
                  maxRecursionSteps: 3,
                  entries: <WorldInfoEntryDto>[
                    WorldInfoEntryDto(
                      uid: 'entry-regex-1',
                      comment: 'Harbor Guard',
                      enabled: true,
                      constant: false,
                      keys: <String>[r'lantern\s{1,3}guard'],
                      secondaryKeys: <String>[],
                      selectiveLogic: SelectiveLogicDto.andAny,
                      useRegex: true,
                      caseSensitive: false,
                      matchWholeWords: false,
                      content: 'Guards the harbor.',
                      position: WorldInfoPositionDto.beforeChar,
                      depth: 4,
                      role: MessageRoleDto.system,
                      order: 100,
                      priority: 10,
                      probability: 100,
                      excludeRecursion: false,
                      preventRecursion: false,
                      sticky: 2,
                      cooldown: 1,
                      delay: 0,
                      extensionsJson: '{"entry_ext":true}',
                    ),
                  ],
                  extensionsJson: '{"st_meta":"keep_me"}',
                  updatedAt: '2026-12-23T10:00:00.000Z',
                ),
              )
              ..seed(
                const WorldInfoDto(
                  id: 'wi-beta',
                  name: 'Second Book',
                  description: 'Another lorebook',
                  scanDepth: 8,
                  tokenBudget: 512,
                  recursiveScanning: false,
                  maxRecursionSteps: 3,
                  entries: <WorldInfoEntryDto>[],
                  extensionsJson: '{}',
                  updatedAt: '2026-12-23T11:00:00.000Z',
                ),
              );
        final settingsRepo = _FakeSettingsRepository();
        final fileTransfer = _FakeFileTransfer();
        final secretBackend = InMemorySecretBackend();

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          settingsRepo: settingsRepo,
          fileTransfer: fileTransfer,
          secretBackend: secretBackend,
          prefs: prefs,
        );

        await tester.tap(find.byKey(const Key('nav_dest_world_info')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('world_info_card_wi-alpha')));
        await tester.pumpAndSettle();

        // 1. Edit existing regex entry: verify invalid integer is rejected with error text.
        await tester.tap(find.byKey(const Key('world_info_entry_card_0')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('wi_entry_order_field')),
          'not-a-number',
        );
        await tester.tap(find.byKey(const Key('wi_entry_save_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('wi_entry_validation_error')),
          findsOneWidget,
        );

        // Fix order and save entry -> regex `{1,3}`, sticky, and extensionsJson stay intact.
        await tester.enterText(
          find.byKey(const Key('wi_entry_order_field')),
          '150',
        );
        await tester.tap(find.byKey(const Key('wi_entry_save_button')));
        await tester.pumpAndSettle();

        // 2. Unsaved changes guard blocks accidental back navigation.
        await tester.tap(find.byKey(const Key('world_info_editor_back')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('wi_unsaved_dialog')), findsOneWidget);
        await tester.tap(
          find.byKey(const Key('wi_unsaved_keep_editing_button')),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('world_info_save_button')), findsOneWidget);

        // 3. Save book and verify lossless preservation.
        await tester.enterText(
          find.byKey(const Key('world_info_token_budget_field')),
          '2048',
        );
        await tester.tap(find.byKey(const Key('world_info_save_button')));
        await tester.pumpAndSettle();

        expect(wiRepo.lastSavedBook, isNotNull);
        expect(wiRepo.lastSavedBook!.tokenBudget, 2048);
        expect(wiRepo.lastSavedBook!.extensionsJson, '{"st_meta":"keep_me"}');
        final savedEntry = wiRepo.lastSavedBook!.entries.single;
        expect(savedEntry.keys, [r'lantern\s{1,3}guard']);
        expect(savedEntry.useRegex, isTrue);
        expect(savedEntry.sticky, 2);
        expect(savedEntry.order, 150);
        expect(savedEntry.extensionsJson, '{"entry_ext":true}');

        // 4. Switch to second book cleanly without build-time controller errors.
        await tester.tap(find.byKey(const Key('world_info_editor_back')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('world_info_card_wi-beta')));
        await tester.pumpAndSettle();
        expect(find.text('Second Book'), findsOneWidget);
      },
    );

    testWidgets(
      'settings rebuilds local index via developer options (refreshing personas), manages personas & providers without overwriting default',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{
          kDeveloperModeEnabledKey: true,
        });
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _FakeGalleryRepository();
        final wiRepo = _FakeWorldInfoRepository();
        final settingsRepo = _FakeSettingsRepository();
        final fileTransfer = _FakeFileTransfer();
        final secretBackend = InMemorySecretBackend();

        await pumpFullApp(
          tester,
          galleryRepo: galleryRepo,
          wiRepo: wiRepo,
          settingsRepo: settingsRepo,
          fileTransfer: fileTransfer,
          secretBackend: secretBackend,
          prefs: prefs,
        );

        await tester.tap(find.byKey(const Key('nav_dest_settings')));
        await tester.pumpAndSettle();
        final personasCallsBeforeRebuild = settingsRepo.listPersonasCalls;

        // 1. Enter Developer Options and trigger manual local index rebuild -> refreshes personaListProvider too.
        final settingsScroll =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('settings_nav_developer')),
          200,
          scrollable: settingsScroll,
        );
        await tester.ensureVisible(
          find.byKey(const Key('settings_nav_developer')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('settings_nav_developer')));
        await tester.pumpAndSettle();

        final devScroll =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('rebuild_local_index_button')),
          200,
          scrollable: devScroll,
        );
        await tester.tap(find.byKey(const Key('rebuild_local_index_button')));
        await tester.pumpAndSettle();

        expect(settingsRepo.rebuildCalls, 1);
        expect(
          find.byKey(const Key('rebuild_index_stats_text')),
          findsOneWidget,
        );
        expect(find.textContaining('消息 42'), findsOneWidget);

        await tester.drag(devScroll, const Offset(0, 600));
        await tester.pumpAndSettle();
        await tester.ensureVisible(
          find.byKey(const Key('developer_back_button')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('developer_back_button')));
        await tester.pumpAndSettle();
        expect(
          settingsRepo.listPersonasCalls,
          greaterThan(personasCallsBeforeRebuild),
        );

        final settingsScrollBack =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('settings_nav_personas')),
          -200,
          scrollable: settingsScrollBack,
        );
        await tester.pumpAndSettle();

        // 2. Personas flow: first defaults to isDefault=true, second defaults to isDefault=false.
        await tester.tap(find.byKey(const Key('settings_nav_personas')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('persona_create_button')));
        await tester.pumpAndSettle();
        expect(
          tester
              .widget<SwitchListTile>(
                find.byKey(const Key('persona_default_switch')),
              )
              .value,
          isTrue,
        );
        await tester.enterText(
          find.byKey(const Key('persona_name_field')),
          'ChenDusk',
        );
        await tester.tap(find.byKey(const Key('persona_save_button')));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('persona_create_button')));
        await tester.pumpAndSettle();
        expect(
          tester
              .widget<SwitchListTile>(
                find.byKey(const Key('persona_default_switch')),
              )
              .value,
          isFalse,
        );
        await tester.enterText(
          find.byKey(const Key('persona_name_field')),
          'AltPersona',
        );
        await tester.tap(find.byKey(const Key('persona_save_button')));
        await tester.pumpAndSettle();
        expect(find.text('AltPersona'), findsOneWidget);

        await tester.tap(find.byKey(const Key('personas_back_button')));
        await tester.pumpAndSettle();

        // 3. Provider profiles flow: query URL rejected, key isolated, 2nd defaults false, delete wipes secret.
        await tester.tap(find.byKey(const Key('settings_nav_providers')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('provider_create_button')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('provider_name_field')),
          'DeepSeek API',
        );
        await tester.enterText(
          find.byKey(const Key('provider_baseurl_field')),
          'https://api.deepseek.com/v1?key=leaked',
        );
        await tester.tap(find.byKey(const Key('provider_save_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('provider_validation_error')),
          findsOneWidget,
        );

        await tester.enterText(
          find.byKey(const Key('provider_baseurl_field')),
          'https://api.deepseek.com/v1',
        );
        await tester.enterText(
          find.byKey(const Key('provider_apikey_field')),
          'sk-live-secret-1234',
        );
        await tester.tap(find.byKey(const Key('provider_save_button')));
        await tester.pumpAndSettle();

        expect(find.text('DeepSeek API'), findsOneWidget);
        expect(find.text('已保存密钥'), findsOneWidget);
        expect(find.textContaining('sk-live-secret-1234'), findsNothing);
        expect(
          prefs.getString(kProviderProfilesMetaKey) ?? '',
          isNot(contains('sk-live-secret-1234')),
        );
        expect(
          secretBackend.debugSnapshot.values,
          contains('sk-live-secret-1234'),
        );

        // Creating a 2nd provider defaults isDefault to false.
        await tester.tap(find.byKey(const Key('provider_create_button')));
        await tester.pumpAndSettle();
        expect(
          tester
              .widget<SwitchListTile>(
                find.byKey(const Key('provider_default_switch')),
              )
              .value,
          isFalse,
        );
        await tester.tap(find.text('取消'));
        await tester.pumpAndSettle();
      },
    );

    test(
      'GalleryFilterNotifier persists viewMode across cold starts and handles invalid stored values',
      () async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();

        // 1. Fresh launch defaults to grid; switching to list writes SharedPreferences.
        final c1 = ProviderContainer(
          overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
        );
        expect(c1.read(galleryFilterProvider).viewMode, GalleryViewMode.grid);
        c1.read(galleryFilterProvider.notifier).setQuery('Alice');
        c1.read(galleryFilterProvider.notifier).selectTag('fantasy');
        await c1.read(galleryFilterProvider.notifier).toggleViewMode();
        expect(c1.read(galleryFilterProvider).viewMode, GalleryViewMode.list);
        expect(prefs.getString(kGalleryViewModeKey), 'list');
        c1.dispose();

        // 2. Cold start restores list view while resetting transient query/tag filters.
        final c2 = ProviderContainer(
          overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
        );
        expect(c2.read(galleryFilterProvider).viewMode, GalleryViewMode.list);
        expect(c2.read(galleryFilterProvider).query, isEmpty);
        expect(c2.read(galleryFilterProvider).selectedTag, isNull);
        await c2.read(galleryFilterProvider.notifier).toggleViewMode();
        expect(c2.read(galleryFilterProvider).viewMode, GalleryViewMode.grid);
        expect(prefs.getString(kGalleryViewModeKey), 'grid');
        c2.dispose();

        // 3. Switching back to grid persists cleanly across restart.
        final c3 = ProviderContainer(
          overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
        );
        expect(c3.read(galleryFilterProvider).viewMode, GalleryViewMode.grid);
        c3.dispose();

        // 4. Corrupted / unknown persisted value falls back safely to grid.
        await prefs.setString(kGalleryViewModeKey, 'unknown_layout');
        final c4 = ProviderContainer(
          overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
        );
        expect(c4.read(galleryFilterProvider).viewMode, GalleryViewMode.grid);
        c4.dispose();
      },
    );

    test(
      'formatCharacterVersionLabel prevents duplicate v prefix like vv1.0',
      () {
        expect(formatCharacterVersionLabel(''), '');
        expect(formatCharacterVersionLabel('   '), '');
        expect(formatCharacterVersionLabel('1.0'), 'v1.0');
        expect(formatCharacterVersionLabel('v1.0'), 'v1.0');
        expect(formatCharacterVersionLabel('V2.3'), 'v2.3');
      },
    );

    testWidgets(
      'CharacterDetailScreen normalizes v1.0, hides mobile bottom nav, and previews alternate greetings with macro badges',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _FakeGalleryRepository();
        galleryRepo.seed(
          CharacterDetailDto(
            id: 'char-neko',
            rev: BigInt.one,
            updatedAt: '2026-12-29T10:00:00.000Z',
            name: '猫猫',
            nickname: null,
            avatarBlob: null,
            description: '{{char}} 是一只猫娘。',
            personality: '粘人',
            scenario: '客厅沙发',
            firstMes: '*{{user}}推开门，看见{{char}}在打盹。*',
            mesExample: '',
            systemPrompt: '',
            postHistoryInstructions: '',
            alternateGreetings: const <String>['第二条候选开场白，欢迎{{user}}回家！'],
            groupOnlyGreetings: const <String>[],
            creator: 'ChenDusk',
            characterVersion: 'v1.0',
            creatorNotes: '',
            tags: const <String>['猫娘'],
            sourceSpec: 'chara_card_v3',
            boundWorldInfoIds: const <String>[],
            assets: const <CharacterAssetDto>[],
            regexScripts: const <RegexScriptDto>[],
            extensionsJson: '{}',
          ),
        );

        await tester.binding.setSurfaceSize(const Size(390, 844));
        addTearDown(() => tester.binding.setSurfaceSize(null));

        await tester.pumpWidget(
          ProviderScope(
            overrides: [
              sharedPreferencesProvider.overrideWithValue(prefs),
              coreStatusProvider.overrideWith(_FakeCoreStatusNotifier.new),
              galleryRepositoryProvider.overrideWithValue(galleryRepo),
              characterFileTransferProvider.overrideWithValue(
                _FakeFileTransfer(),
              ),
              worldInfoRepositoryProvider.overrideWithValue(
                _FakeWorldInfoRepository(),
              ),
              settingsRepositoryProvider.overrideWithValue(
                _FakeSettingsRepository(),
              ),
              presetRepositoryProvider.overrideWithValue(
                _FakePresetRepository(),
              ),
              chatRepositoryProvider.overrideWithValue(_FakeChatRepository()),
              auditLogRepositoryProvider.overrideWithValue(
                _StubAuditLogRepository(),
              ),
              providerProbeGatewayProvider.overrideWithValue(
                _StubProbeGateway(),
              ),
              platformBridgeProvider.overrideWithValue(_StubPlatformBridge()),
              secretStorageBackendProvider.overrideWithValue(
                InMemorySecretBackend(),
              ),
            ],
            child: const DuskTavernApp(),
          ),
        );
        await tester.pumpAndSettle();

        // Open detail page from Gallery.
        await tester.tap(find.text('猫猫').first);
        await tester.pumpAndSettle();

        // Sub-page hides floating mobile bottom nav.
        expect(find.byKey(const Key('mobile_bottom_nav')), findsNothing);

        // Version badge shows single `v1.0` instead of `vv1.0`.
        expect(find.text('v1.0'), findsOneWidget);
        expect(find.text('vv1.0'), findsNothing);

        // Greeting pager previews 1 / 2 and switches cleanly to 2 / 2.
        expect(find.byKey(const Key('char_greeting_counter')), findsOneWidget);
        expect(find.text('1 / 2'), findsOneWidget);
        expect(find.text('{{user}}'), findsWidgets);

        await tester.ensureVisible(find.byKey(const Key('char_greeting_next')));
        await tester.tap(find.byKey(const Key('char_greeting_next')));
        await tester.pumpAndSettle();
        expect(find.text('2 / 2'), findsOneWidget);
        expect(find.textContaining('第二条候选开场白'), findsOneWidget);
      },
    );
  });
}
