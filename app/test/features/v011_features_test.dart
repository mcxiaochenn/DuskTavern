import 'dart:typed_data';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/platform/device_info_service.dart';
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
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _CoreReadyNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async => const CoreStatus(
    initialized: true,
    coreVersion: '0.1.1',
    deviceId: 'v011-test-device',
    activeJobs: 0,
  );
}

class _FakeProbeGateway implements ProviderProbeGateway {
  final List<ProviderProbeRequestDto> listCalls = <ProviderProbeRequestDto>[];
  final List<ProviderProbeRequestDto> verifyCalls = <ProviderProbeRequestDto>[];
  int hitokotoCalls = 0;
  bool throwOnHitokoto = false;

  @override
  Future<ListModelsResultDto> listModels(ProviderProbeRequestDto req) async {
    listCalls.add(req);
    return const ListModelsResultDto(
      models: <ProviderModelDto>[
        ProviderModelDto(
          id: 'deepseek-chat',
          displayName: 'DeepSeek V3',
          ownedBy: 'deepseek',
        ),
        ProviderModelDto(
          id: 'deepseek-reasoner',
          displayName: 'DeepSeek R1',
          ownedBy: 'deepseek',
        ),
      ],
      latencyMs: 128,
    );
  }

  @override
  Future<ProviderVerifyResultDto> verifyConnection(
    ProviderProbeRequestDto req,
  ) async {
    verifyCalls.add(req);
    return ProviderVerifyResultDto(
      ok: true,
      latencyMs: 95,
      checkMode: ProviderVerifyModeDto.chatCompletion,
      message: '连接正常（模型 ${req.modelId ?? ''} 可用）',
    );
  }

  @override
  Future<HitokotoQuoteDto> fetchHitokoto() async {
    hitokotoCalls += 1;
    if (throwOnHitokoto) {
      throw StateError('offline');
    }
    if (hitokotoCalls == 1) {
      return const HitokotoQuoteDto(
        text: '凡是过往，皆为序章。',
        from: '暴风雨',
        fromWho: '莎士比亚',
      );
    }
    return const HitokotoQuoteDto(text: '暮色四合时，灯火最温柔。', from: '暮光集');
  }
}

class _FakePlatformBridge implements PlatformBridge {
  final List<String> openedUrls = <String>[];

  @override
  Future<DeviceEnvironmentInfo> getDeviceInfo() async =>
      const DeviceEnvironmentInfo(
        deviceModel: 'Xiaomi 17 Pro',
        osName: 'Android 版本',
        osVersion: '17',
        osBuild: '4.0.10.0.XBLCNXM.D02',
      );

  @override
  Future<bool> openExternalUrl(String url) async {
    openedUrls.add(url);
    return true;
  }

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

class _InMemoryAuditLogRepository implements AuditLogRepository {
  AuditLogPolicyDto policy = const AuditLogPolicyDto(
    enabled: false,
    retentionDays: 30,
    maxEntries: 1000,
  );
  final List<AuditLogEntryDto> entries = <AuditLogEntryDto>[
    const AuditLogEntryDto(
      id: 'log-1',
      timestamp: '2026-12-23T08:26:40.000Z',
      timestampMs: 1766500000000,
      category: 'provider',
      action: 'create',
      targetId: 'prov-1',
      summary: '新增模型端点「DeepSeek」',
      changedFields: <String>['name', 'base_url'],
      outcome: 'success',
    ),
    const AuditLogEntryDto(
      id: 'log-2',
      timestamp: '2026-12-23T08:26:41.000Z',
      timestampMs: 1766500001000,
      category: 'character',
      action: 'create',
      targetId: 'char-1',
      summary: '新建角色卡「艾琳」',
      changedFields: <String>['name', 'first_mes'],
      outcome: 'success',
    ),
  ];
  int pruneCalls = 0;
  String? lastListedCategory;

  @override
  Future<AuditLogPolicyDto> getPolicy() async => policy;

  @override
  Future<AuditLogPolicyDto> updatePolicy(AuditLogPolicyDto next) async {
    policy = next;
    return policy;
  }

  @override
  Future<AuditLogPageDto> listLogs({
    String? category,
    int limit = 100,
    int offset = 0,
  }) async {
    lastListedCategory = category;
    final filtered =
        category == null
            ? entries
            : entries
                .where((e) => e.category == category)
                .toList(growable: false);
    return AuditLogPageDto(entries: filtered, totalCount: filtered.length);
  }

  @override
  Future<bool> appendClientLog(ClientAuditLogInputDto entry) async =>
      policy.enabled;

  @override
  Future<AuditLogPruneResultDto> pruneLogs() async {
    pruneCalls += 1;
    return AuditLogPruneResultDto(
      removedCount: 1,
      remainingCount: entries.length,
    );
  }

  @override
  Future<int> clearLogs() async {
    final removed = entries.length;
    entries.clear();
    return removed;
  }

  @override
  Future<String> exportJsonl() async => entries
      .map((e) => '{"id":"${e.id}","summary":"${e.summary}"}')
      .join('\n');
}

class _FakeAuditExporter implements AuditLogFileExporter {
  String? savedFileName;
  String? savedContent;

  @override
  Future<String?> saveJsonl({
    required String suggestedFileName,
    required String jsonlContent,
  }) async {
    savedFileName = suggestedFileName;
    savedContent = jsonlContent;
    return '/tmp/$suggestedFileName';
  }
}

class _FakeFileTransfer implements CharacterFileTransfer {
  PickedCharacterFile? nextAvatar;

  @override
  Future<PickedCharacterFile?> pickImportFile() async => null;

  @override
  Future<PickedCharacterFile?> pickAvatarImage() async => nextAvatar;

  @override
  Future<String?> saveExportedPng({
    required String suggestedFileName,
    required Uint8List pngBytes,
  }) async => '/tmp/$suggestedFileName';

  @override
  Future<String?> saveExportedCharx({
    required String suggestedFileName,
    required Uint8List charxBytes,
  }) async => '/tmp/$suggestedFileName';
}

class _InMemoryGalleryRepo implements GalleryRepository {
  final Map<String, CharacterDetailDto> items = <String, CharacterDetailDto>{};
  int _seq = 0;
  String? lastUploadedBlobExt;
  Uint8List? lastUploadedBlobBytes;

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async {
    return items.values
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
    final found = items[id];
    if (found == null) {
      throw StateError('Missing character $id');
    }
    return found;
  }

  @override
  Future<CharacterDetailDto> upsertCharacter(CharacterDetailDto dto) async {
    final id = dto.id.isEmpty ? 'char-manual-${++_seq}' : dto.id;
    final saved = CharacterDetailDto(
      id: id,
      rev: dto.rev + BigInt.one,
      updatedAt: '2026-12-28T00:00:00.000Z',
      name: dto.name,
      nickname: dto.nickname,
      avatarBlob: dto.avatarBlob,
      description: dto.description,
      personality: dto.personality,
      scenario: dto.scenario,
      firstMes: dto.firstMes,
      mesExample: dto.mesExample,
      systemPrompt: dto.systemPrompt,
      postHistoryInstructions: dto.postHistoryInstructions,
      alternateGreetings: dto.alternateGreetings,
      groupOnlyGreetings: dto.groupOnlyGreetings,
      creator: dto.creator,
      characterVersion: dto.characterVersion,
      creatorNotes: dto.creatorNotes,
      tags: dto.tags,
      sourceSpec: dto.sourceSpec,
      boundWorldInfoIds: dto.boundWorldInfoIds,
      assets: dto.assets,
      regexScripts: dto.regexScripts,
      extensionsJson: dto.extensionsJson,
    );
    items[id] = saved;
    return saved;
  }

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
  Future<void> deleteCharacter(String id) async {
    items.remove(id);
  }

  @override
  Future<Uint8List> getBlobBytes(String relPath) async => Uint8List(0);

  @override
  Future<String> putBlobBytes({
    required Uint8List bytes,
    required String ext,
  }) async {
    lastUploadedBlobBytes = bytes;
    lastUploadedBlobExt = ext;
    return 'blobs/ab/avatar.$ext';
  }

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
  Future<RebuildStatsDto> rebuildLocalIndex() => throw UnimplementedError();
}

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

class _StubChatRepo implements ChatRepository {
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

void main() {
  Future<ProviderContainer> pumpV011App(
    WidgetTester tester, {
    required String initialLocation,
    required SharedPreferences prefs,
    _InMemoryGalleryRepo? galleryRepo,
    _FakeFileTransfer? fileTransfer,
    _FakeProbeGateway? probeGateway,
    _InMemoryAuditLogRepository? auditRepo,
    _FakeAuditExporter? auditExporter,
    _FakePlatformBridge? platformBridge,
    InMemorySecretBackend? secretBackend,
    Size size = const Size(1280, 900),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    final router = createAppRouter(initialLocation: initialLocation);
    addTearDown(router.dispose);

    final container = ProviderContainer(
      overrides: [
        sharedPreferencesProvider.overrideWithValue(prefs),
        coreStatusProvider.overrideWith(_CoreReadyNotifier.new),
        galleryRepositoryProvider.overrideWithValue(
          galleryRepo ?? _InMemoryGalleryRepo(),
        ),
        characterFileTransferProvider.overrideWithValue(
          fileTransfer ?? _FakeFileTransfer(),
        ),
        providerProbeGatewayProvider.overrideWithValue(
          probeGateway ?? _FakeProbeGateway(),
        ),
        auditLogRepositoryProvider.overrideWithValue(
          auditRepo ?? _InMemoryAuditLogRepository(),
        ),
        auditLogFileExporterProvider.overrideWithValue(
          auditExporter ?? _FakeAuditExporter(),
        ),
        platformBridgeProvider.overrideWithValue(
          platformBridge ?? _FakePlatformBridge(),
        ),
        worldInfoRepositoryProvider.overrideWithValue(_StubWorldInfoRepo()),
        settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
        presetRepositoryProvider.overrideWithValue(_StubPresetRepo()),
        chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
        secretStorageBackendProvider.overrideWithValue(
          secretBackend ?? InMemorySecretBackend(),
        ),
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

  group(
    'v0.1.1 Provider Presets, Secure Keyboard Scope, Model Fetch & Verify',
    () {
      testWidgets(
        'applies builtin preset, keeps Base URL & Model ID off secure keyboard, fetches models, and verifies key without leaking secret',
        (tester) async {
          SharedPreferences.setMockInitialValues(<String, Object>{});
          final prefs = await SharedPreferences.getInstance();
          final probeGateway = _FakeProbeGateway();
          final secretBackend = InMemorySecretBackend();

          await pumpV011App(
            tester,
            initialLocation: AppRoutes.settingsProviders,
            prefs: prefs,
            probeGateway: probeGateway,
            secretBackend: secretBackend,
          );

          await tester.tap(find.byKey(const Key('provider_create_button')));
          await tester.pumpAndSettle();

          // 1. Apply DeepSeek built-in preset.
          await tester.tap(find.byKey(const Key('provider_preset_deepseek')));
          await tester.pumpAndSettle();

          final nameField = tester.widget<TextField>(
            find.byKey(const Key('provider_name_field')),
          );
          final baseUrlField = tester.widget<TextField>(
            find.byKey(const Key('provider_baseurl_field')),
          );
          final modelField = tester.widget<TextField>(
            find.byKey(const Key('provider_model_field')),
          );
          final apiKeyField = tester.widget<TextField>(
            find.byKey(const Key('provider_apikey_field')),
          );

          expect(nameField.controller!.text, 'DeepSeek');
          expect(baseUrlField.controller!.text, 'https://api.deepseek.com/v1');
          expect(modelField.controller!.text, 'deepseek-chat');

          // 2. Secure keyboard scope guardrail:
          // Base URL & Model ID MUST NOT force Android secure password keyboard.
          expect(baseUrlField.enableSuggestions, isTrue);
          expect(baseUrlField.obscureText, isFalse);
          expect(baseUrlField.keyboardType, TextInputType.url);

          expect(modelField.enableSuggestions, isTrue);
          expect(modelField.obscureText, isFalse);
          expect(modelField.keyboardType, TextInputType.text);

          // API Key strictly keeps secure password keyboard.
          expect(apiKeyField.enableSuggestions, isFalse);
          expect(apiKeyField.obscureText, isTrue);
          expect(apiKeyField.keyboardType, TextInputType.visiblePassword);

          // 3. Enter API key and fetch remote models via Rust gateway.
          const secretKey = 'sk-deepseek-v011-secret-777';
          await tester.enterText(
            find.byKey(const Key('provider_apikey_field')),
            secretKey,
          );
          await tester.tap(
            find.byKey(const Key('provider_fetch_models_button')),
          );
          await tester.pumpAndSettle();

          expect(
            find.byKey(const Key('provider_models_picker_dialog')),
            findsOneWidget,
          );
          expect(probeGateway.listCalls.single.apiKey, secretKey);

          await tester.enterText(
            find.byKey(const Key('provider_models_search_field')),
            'reasoner',
          );
          await tester.pumpAndSettle();
          await tester.tap(
            find.byKey(const Key('provider_model_option_deepseek-reasoner')),
          );
          await tester.pumpAndSettle();

          expect(modelField.controller!.text, 'deepseek-reasoner');

          // 4. Verify API key & connectivity inside dialog.
          await tester.ensureVisible(
            find.byKey(const Key('provider_verify_button')),
          );
          await tester.tap(find.byKey(const Key('provider_verify_button')));
          await tester.pumpAndSettle();

          expect(
            find.byKey(const Key('provider_dialog_verify_result')),
            findsOneWidget,
          );
          expect(find.textContaining('响应迅速'), findsOneWidget);
          expect(find.textContaining('ms'), findsNothing);
          expect(
            find.descendant(
              of: find.byKey(const Key('provider_dialog_verify_result')),
              matching: find.textContaining(secretKey),
            ),
            findsNothing,
          );

          // 5. Save and trigger verification directly from saved card.
          await tester.tap(find.byKey(const Key('provider_save_button')));
          await tester.pumpAndSettle();

          expect(find.text('DeepSeek'), findsOneWidget);
          final cardVerifyFinder = find.byWidgetPredicate(
            (w) =>
                w.key is ValueKey<String> &&
                (w.key! as ValueKey<String>).value.startsWith(
                  'provider_card_verify_',
                ),
          );
          expect(cardVerifyFinder, findsOneWidget);
          await tester.tap(cardVerifyFinder);
          await tester.pumpAndSettle();

          expect(probeGateway.verifyCalls.length, 2);
          expect(find.textContaining('响应迅速'), findsOneWidget);
          expect(find.textContaining('ms'), findsNothing);
          expect(find.textContaining(secretKey), findsNothing);
        },
      );
    },
  );

  group('v0.1.1 Manual Character Card Creation & Editing', () {
    testWidgets(
      'creates character manually with avatar upload and edits without losing extensions or bindings',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _InMemoryGalleryRepo();
        final fileTransfer =
            _FakeFileTransfer()
              ..nextAvatar = PickedCharacterFile(
                filename: 'erin_avatar.png',
                bytes: Uint8List.fromList(<int>[
                  137,
                  80,
                  78,
                  71,
                  13,
                  10,
                  26,
                  10,
                ]),
              );

        final container = await pumpV011App(
          tester,
          initialLocation: AppRoutes.gallery,
          prefs: prefs,
          galleryRepo: galleryRepo,
          fileTransfer: fileTransfer,
        );

        // Navigate to /gallery/new via the merged "新增" menu.
        await tester.tap(find.byKey(const Key('gallery_add_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('gallery_add_menu_create')));
        await tester.pumpAndSettle();
        expect(find.text('新建角色卡'), findsOneWidget);

        // Empty name is rejected before saving.
        await tester.tap(find.byKey(const Key('char_editor_save_button')));
        await tester.pumpAndSettle();
        expect(find.text('角色名称不能为空'), findsOneWidget);
        expect(galleryRepo.items, isEmpty);

        // Pick avatar -> writes via putBlobBytes.
        await tester.tap(
          find.byKey(const Key('char_editor_pick_avatar_button')),
        );
        await tester.pumpAndSettle();
        expect(galleryRepo.lastUploadedBlobExt, 'png');
        expect(galleryRepo.lastUploadedBlobBytes, isNotEmpty);

        // Fill core fields.
        await tester.enterText(
          find.byKey(const Key('char_editor_name_field')),
          '艾琳',
        );
        await tester.enterText(
          find.byKey(const Key('char_editor_nickname_field')),
          '琳',
        );
        await tester.enterText(
          find.byKey(const Key('char_editor_tags_field')),
          '奇幻, 原创',
        );
        await tester.enterText(
          find.byKey(const Key('char_editor_description_field')),
          '暮光酒馆的守灯人。',
        );
        await tester.enterText(
          find.byKey(const Key('char_editor_first_mes_field')),
          '欢迎来到暮光酒馆。',
        );

        // Expand advanced section and add an alternate greeting.
        final editorScroll =
            find
                .ancestor(
                  of: find.byKey(const Key('char_editor_name_field')),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('char_editor_advanced_toggle')),
          200,
          scrollable: editorScroll,
        );
        await tester.ensureVisible(
          find.byKey(const Key('char_editor_advanced_toggle')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_advanced_toggle')));
        await tester.pumpAndSettle();
        await tester.scrollUntilVisible(
          find.byKey(const Key('char_editor_add_alt_greeting')),
          200,
          scrollable: editorScroll,
        );
        await tester.ensureVisible(
          find.byKey(const Key('char_editor_add_alt_greeting')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_add_alt_greeting')));
        await tester.pumpAndSettle();
        await tester.scrollUntilVisible(
          find.byKey(const Key('char_editor_alt_greeting_0')),
          200,
          scrollable: editorScroll,
        );
        await tester.ensureVisible(
          find.byKey(const Key('char_editor_alt_greeting_0')),
        );
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('char_editor_alt_greeting_0')),
          '雨夜里的第一盏灯为你而亮。',
        );

        // Settle caret scroll, unfocus field, and scroll back to top where Save lives.
        await tester.pumpAndSettle();
        FocusManager.instance.primaryFocus?.unfocus();
        await tester.pumpAndSettle();
        tester.state<ScrollableState>(editorScroll).position.jumpTo(0);
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_editor_save_button')));
        await tester.pumpAndSettle();

        expect(galleryRepo.items.length, 1);
        final created = galleryRepo.items.values.single;
        expect(created.name, '艾琳');
        expect(created.nickname, '琳');
        expect(created.avatarBlob, 'blobs/ab/avatar.png');
        expect(created.tags, <String>['奇幻', '原创']);
        expect(created.alternateGreetings, <String>['雨夜里的第一盏灯为你而亮。']);

        // Simulate community extensions & world info binding, then edit character.
        galleryRepo.items[created.id] = CharacterDetailDto(
          id: created.id,
          rev: created.rev,
          updatedAt: created.updatedAt,
          name: created.name,
          nickname: created.nickname,
          avatarBlob: created.avatarBlob,
          description: created.description,
          personality: created.personality,
          scenario: created.scenario,
          firstMes: created.firstMes,
          mesExample: created.mesExample,
          systemPrompt: created.systemPrompt,
          postHistoryInstructions: created.postHistoryInstructions,
          alternateGreetings: created.alternateGreetings,
          groupOnlyGreetings: created.groupOnlyGreetings,
          creator: created.creator,
          characterVersion: created.characterVersion,
          creatorNotes: created.creatorNotes,
          tags: created.tags,
          sourceSpec: created.sourceSpec,
          boundWorldInfoIds: const <String>['wi-bound-1'],
          assets: created.assets,
          regexScripts: created.regexScripts,
          extensionsJson: '{"st_custom_field":true}',
        );
        container.invalidate(characterDetailProvider(created.id));
        await tester.pumpAndSettle();

        // Open edit screen from detail screen.
        await tester.tap(find.byKey(const Key('char_edit_button')));
        await tester.pumpAndSettle();
        expect(find.text('编辑角色卡'), findsOneWidget);

        await tester.enterText(
          find.byKey(const Key('char_editor_description_field')),
          '更新后的守灯人档案。',
        );
        await tester.tap(find.byKey(const Key('char_editor_save_button')));
        await tester.pumpAndSettle();

        final updated = galleryRepo.items[created.id]!;
        expect(updated.description, '更新后的守灯人档案。');
        expect(updated.extensionsJson, '{"st_custom_field":true}');
        expect(updated.boundWorldInfoIds, <String>['wi-bound-1']);
      },
    );
  });

  group('v0.1.1 Sanitized Audit Log Settings & Viewer', () {
    testWidgets(
      'defaults off, configures days/count/custom pruning, filters, exports, and clears with zero BackdropFilter',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final auditRepo = _InMemoryAuditLogRepository();
        final exporter = _FakeAuditExporter();

        await pumpV011App(
          tester,
          initialLocation: AppRoutes.settingsLogs,
          prefs: prefs,
          auditRepo: auditRepo,
          auditExporter: exporter,
        );

        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(1),
        );
        expect(
          tester
              .widget<SwitchListTile>(
                find.byKey(const Key('audit_log_enabled_switch')),
              )
              .value,
          isFalse,
        );

        // Enable audit logging, set 7-day retention & 50-entry cap, then custom 250 cap.
        await tester.tap(find.byKey(const Key('audit_log_enabled_switch')));
        await tester.pumpAndSettle();
        expect(auditRepo.policy.enabled, isTrue);

        await tester.tap(find.byKey(const Key('audit_days_7')));
        await tester.pumpAndSettle();
        expect(auditRepo.policy.retentionDays, 7);

        await tester.tap(find.byKey(const Key('audit_count_50')));
        await tester.pumpAndSettle();
        expect(auditRepo.policy.maxEntries, 50);

        await tester.tap(find.byKey(const Key('audit_count_custom')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('audit_custom_count_dialog')),
          findsOneWidget,
        );
        await tester.enterText(
          find.byKey(const Key('audit_custom_count_field')),
          '250',
        );
        await tester.tap(find.byKey(const Key('audit_custom_count_confirm')));
        await tester.pumpAndSettle();
        expect(auditRepo.policy.maxEntries, 250);
        expect(find.text('自定义（近 250 条）'), findsOneWidget);

        // Prune & export logs.
        await tester.tap(find.byKey(const Key('audit_prune_now_button')));
        await tester.pumpAndSettle();
        expect(auditRepo.pruneCalls, 1);

        await tester.tap(find.byKey(const Key('audit_export_button')));
        await tester.pumpAndSettle();
        expect(exporter.savedFileName, 'dusktavern-change-logs.jsonl');
        expect(exporter.savedContent, contains('log-1'));

        // Category filter narrows rendered entries.
        final logScroll =
            find
                .descendant(
                  of: find.byType(ListView).first,
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('audit_filter_provider')),
          200,
          scrollable: logScroll,
        );
        await tester.tap(find.byKey(const Key('audit_filter_provider')));
        await tester.pumpAndSettle();
        expect(auditRepo.lastListedCategory, 'provider');
        expect(find.byKey(const Key('audit_entry_log-1')), findsOneWidget);
        expect(find.byKey(const Key('audit_entry_log-2')), findsNothing);

        // Clear all logs.
        await tester.scrollUntilVisible(
          find.byKey(const Key('audit_clear_button')),
          -200,
          scrollable: logScroll,
        );
        await tester.tap(find.byKey(const Key('audit_clear_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('audit_clear_confirm_button')));
        await tester.pumpAndSettle();
        expect(auditRepo.entries, isEmpty);
        expect(find.byKey(const Key('audit_log_empty_card')), findsOneWidget);
      },
    );
  });

  group('v0.1.1 About Screen, Hitokoto Quote & Developer Mode Toggle', () {
    testWidgets(
      'renders Hitokoto quote with refresh/offline fallback, device info, links, and 7-tap developer unlock/lock cycle',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final probeGateway = _FakeProbeGateway();
        final platformBridge = _FakePlatformBridge();

        await pumpV011App(
          tester,
          initialLocation: AppRoutes.settingsAbout,
          prefs: prefs,
          probeGateway: probeGateway,
          platformBridge: platformBridge,
        );

        // 1. Renders Hitokoto quote & source, refreshes cleanly, and retains quote when offline.
        expect(find.text('凡是过往，皆为序章。'), findsOneWidget);
        expect(find.textContaining('莎士比亚'), findsOneWidget);

        await tester.tap(find.byKey(const Key('about_hitokoto_refresh')));
        await tester.pumpAndSettle();
        expect(find.text('暮色四合时，灯火最温柔。'), findsOneWidget);

        probeGateway.throwOnHitokoto = true;
        await tester.tap(find.byKey(const Key('about_hitokoto_refresh')));
        await tester.pumpAndSettle();
        expect(find.text('暮色四合时，灯火最温柔。'), findsOneWidget);

        // 2. Renders device info, author card, and open-source links without internal module names.
        expect(find.text('Xiaomi 17 Pro'), findsOneWidget);
        expect(find.text('4.0.10.0.XBLCNXM.D02'), findsOneWidget);
        expect(find.textContaining('dusk_core'), findsNothing);
        expect(find.text('辰渊尘 | ChenDusk'), findsOneWidget);
        expect(find.text('@mcxiaochenn'), findsOneWidget);

        final aboutScroll =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;

        await tester.scrollUntilVisible(
          find.byKey(const Key('about_author_card')),
          200,
          scrollable: aboutScroll,
        );
        await tester.tap(find.byKey(const Key('about_author_card')));
        await tester.pumpAndSettle();
        expect(
          platformBridge.openedUrls,
          contains('https://github.com/mcxiaochenn'),
        );

        await tester.scrollUntilVisible(
          find.byKey(const Key('about_blog_row')),
          200,
          scrollable: aboutScroll,
        );
        await tester.tap(find.byKey(const Key('about_blog_row')));
        await tester.pumpAndSettle();
        expect(
          platformBridge.openedUrls,
          contains('https://blog.mcxiaochen.top'),
        );

        await tester.scrollUntilVisible(
          find.byKey(const Key('about_repo_row')),
          200,
          scrollable: aboutScroll,
        );
        await tester.tap(find.byKey(const Key('about_repo_row')));
        await tester.pumpAndSettle();
        expect(
          platformBridge.openedUrls,
          contains('https://github.com/mcxiaochenn/DuskTavern'),
        );

        // Privacy dialog opens and closes cleanly.
        await tester.scrollUntilVisible(
          find.byKey(const Key('about_privacy_row')),
          -200,
          scrollable: aboutScroll,
        );
        await tester.tap(find.byKey(const Key('about_privacy_row')));
        await tester.pumpAndSettle();
        expect(find.textContaining('本地优先的开源客户端'), findsOneWidget);
        await tester.tap(find.text('知道了'));
        await tester.pumpAndSettle();

        // 3. 7-tap version unlocks Developer Options, then toggling off re-hides it.
        await tester.scrollUntilVisible(
          find.byKey(const Key('about_back_button')),
          -400,
          scrollable: aboutScroll,
        );
        await tester.ensureVisible(find.byKey(const Key('about_version_tap')));
        await tester.pumpAndSettle();
        for (var i = 0; i < 7; i++) {
          await tester.tap(find.byKey(const Key('about_version_tap')));
          await tester.pump();
        }
        await tester.pump(const Duration(seconds: 5));
        await tester.pumpAndSettle();

        await tester.ensureVisible(find.byKey(const Key('about_back_button')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('about_back_button')));
        await tester.pumpAndSettle();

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
        expect(find.byKey(const Key('settings_nav_developer')), findsOneWidget);

        await tester.tap(find.byKey(const Key('settings_nav_developer')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('developer_mode_toggle')));
        await tester.pumpAndSettle();

        // Toggling off hides Developer Options and returns to Settings.
        expect(find.byKey(const Key('settings_nav_developer')), findsNothing);
      },
    );
  });
}
