import 'dart:typed_data';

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
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _ReadyCoreNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async => const CoreStatus(
    initialized: true,
    coreVersion: '0.1.0',
    deviceId: 'preset-test-device',
    activeJobs: 0,
  );
}

class _FlakyCoreNotifier extends CoreStatusNotifier {
  _FlakyCoreNotifier(this.onAttempt);

  final Future<CoreStatus> Function() onAttempt;

  @override
  Future<CoreStatus> build() => onAttempt();
}

class _InMemoryPresetRepo implements PresetRepository {
  final List<PresetDto> items = <PresetDto>[];
  int _seq = 0;
  String? lastImportedJson;
  String? lastImportedFallbackName;
  String? lastExportedPresetId;
  List<String> importWarnings = const <String>['stripped credential'];
  List<String> importScrubbedKeys = const <String>['api_key'];

  @override
  Future<List<PresetDto>> listPresets() async => List<PresetDto>.from(items);

  @override
  Future<PresetDto> upsertPreset(PresetDto dto) async {
    final id = dto.id.isEmpty ? 'preset-${++_seq}' : dto.id;
    final saved = PresetDto(
      id: id,
      name: dto.name,
      providerProfileRef: dto.providerProfileRef,
      modelId: dto.modelId,
      maxContextTokens: dto.maxContextTokens,
      maxResponseTokens: dto.maxResponseTokens,
      sampling: dto.sampling,
      promptOrder: dto.promptOrder,
      reasoning: dto.reasoning,
      context: dto.context,
      regexScripts: dto.regexScripts,
      extensionsJson: dto.extensionsJson.isEmpty ? '{}' : dto.extensionsJson,
      updatedAt: '2026-12-24T00:00:00.000Z',
    );
    items.removeWhere((p) => p.id == id);
    items.add(saved);
    return saved;
  }

  @override
  Future<void> deletePreset(String id) async {
    items.removeWhere((p) => p.id == id);
  }

  @override
  Future<ImportPresetResultDto> importExternalPresetJson({
    required String jsonStr,
    String? fallbackName,
  }) async {
    lastImportedJson = jsonStr;
    lastImportedFallbackName = fallbackName;
    final preset = PresetDto(
      id: 'preset-imported-${++_seq}',
      name: fallbackName ?? '导入的预设',
      providerProfileRef: '',
      modelId: '',
      maxContextTokens: 32768,
      maxResponseTokens: 1024,
      sampling: const SamplingParamsDto(stopSequences: <String>[]),
      promptOrder: buildDefaultPromptOrder(),
      regexScripts: const <RegexScriptDto>[],
      extensionsJson: '{}',
      updatedAt: '2026-12-31T00:00:00.000Z',
    );
    items.add(preset);
    return ImportPresetResultDto(
      preset: preset,
      warnings: importWarnings,
      scrubbedSecretKeys: importScrubbedKeys,
    );
  }

  @override
  Future<String> exportExternalPresetJson({required String presetId}) async {
    lastExportedPresetId = presetId;
    return '{"name":"exported-preset"}';
  }
}

class _FakePresetFileTransfer implements PresetFileTransfer {
  PickedPresetJson? nextPick;
  PresetExportOutcome outcome = PresetExportOutcome.saved;
  int pickCalls = 0;
  int exportCalls = 0;
  String? lastSuggestedFileName;
  String? lastExportedJson;

  @override
  Future<PickedPresetJson?> pickPresetJson() async {
    pickCalls += 1;
    return nextPick;
  }

  @override
  Future<PresetExportOutcome> exportPresetJson({
    required String suggestedFileName,
    required String jsonText,
  }) async {
    exportCalls += 1;
    lastSuggestedFileName = suggestedFileName;
    lastExportedJson = jsonText;
    return outcome;
  }
}

class _RecordingGalleryRepo implements GalleryRepository {
  String? lastCreatedPresetId;
  String? lastCreatedPersonaId;

  @override
  Future<List<CharacterSummaryDto>> listCharacters({
    String? query,
    String? tag,
  }) async => <CharacterSummaryDto>[
    const CharacterSummaryDto(
      id: 'char-lyra',
      name: 'Lyra',
      tags: <String>['fantasy'],
      updatedHlc: '1766500000000-0001-aabbccdd',
    ),
  ];

  @override
  Future<CharacterDetailDto> getCharacter(String id) async =>
      CharacterDetailDto(
        id: 'char-lyra',
        rev: BigInt.one,
        name: 'Lyra',
        description: 'Tavern keeper',
        personality: 'Warm',
        scenario: 'DuskTavern',
        firstMes: 'Welcome!',
        mesExample: '',
        systemPrompt: '',
        postHistoryInstructions: '',
        creatorNotes: '',
        tags: const <String>['fantasy'],
        creator: 'Tester',
        characterVersion: '1.0',
        sourceSpec: 'chara_card_v3',
        alternateGreetings: const <String>[],
        groupOnlyGreetings: const <String>[],
        boundWorldInfoIds: const <String>[],
        assets: const <CharacterAssetDto>[],
        regexScripts: const <RegexScriptDto>[],
        extensionsJson: '{}',
        updatedAt: '2026-12-24T00:00:00.000Z',
      );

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
  }) async {
    lastCreatedPersonaId = personaId;
    lastCreatedPresetId = presetId;
    return ChatMetaDto(
      id: 'chat-new-1',
      title: 'Lyra',
      characterId: characterId,
      personaId: personaId,
      presetId: presetId,
      extraWorldInfoIds: const <String>[],
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.zero,
      lastMessagePreview: '',
      updatedAt: '2026-12-24T00:00:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    );
  }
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
  Future<ChatTreeDto> getChatTree(String chatId) async => ChatTreeDto(
    meta: ChatMetaDto(
      id: chatId,
      title: 'Lyra',
      characterId: 'char-lyra',
      extraWorldInfoIds: const <String>[],
      authorNote: const AuthorNoteDto(
        content: '',
        depth: 4,
        role: MessageRoleDto.system,
        enabled: false,
      ),
      messageCount: BigInt.zero,
      lastMessagePreview: '',
      updatedAt: '2026-12-24T00:00:00.000Z',
      summary: const ChatStorySummaryDto(
        enabled: false,
        content: '',
        injectDepth: 4,
        autoEveryNTurns: 0,
      ),
    ),
    messages: const <ChatMessageDto>[],
    activePathIds: const <String>[],
  );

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
  group('PresetsScreen & Default Preset Wiring', () {
    testWidgets(
      'navigates from Settings, validates bounds, creates default preset preserving 10-block order, edits preserving extensions, and passes default presetId to createChat',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final presetRepo = _InMemoryPresetRepo();
        final galleryRepo = _RecordingGalleryRepo();

        tester.view.physicalSize = const Size(1280, 900);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final router = createAppRouter(initialLocation: AppRoutes.settings);
        addTearDown(router.dispose);

        final container = ProviderContainer(
          overrides: [
            sharedPreferencesProvider.overrideWithValue(prefs),
            coreStatusProvider.overrideWith(_ReadyCoreNotifier.new),
            presetRepositoryProvider.overrideWithValue(presetRepo),
            galleryRepositoryProvider.overrideWithValue(galleryRepo),
            worldInfoRepositoryProvider.overrideWithValue(_StubWorldInfoRepo()),
            settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
            auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
            chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
            secretStorageBackendProvider.overrideWithValue(
              InMemorySecretBackend(),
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

        // Navigate from Settings -> /settings/presets.
        await tester.tap(find.byKey(const Key('settings_nav_presets')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('presets_empty_card')), findsOneWidget);
        expect(
          find.byType(BackdropFilter).evaluate().length,
          lessThanOrEqualTo(1),
        );

        // Open creation dialog and test invalid budget validation.
        await tester.tap(find.byKey(const Key('presets_empty_add_button')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('preset_name_input')),
          '暮光叙事预设',
        );
        await tester.enterText(
          find.byKey(const Key('preset_main_system_input')),
          'Stay immersive as {{char}}.',
        );
        await tester.enterText(
          find.byKey(const Key('preset_max_context_input')),
          '4096',
        );
        await tester.enterText(
          find.byKey(const Key('preset_max_response_input')),
          '4096',
        );
        await tester.tap(find.byKey(const Key('preset_save_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('preset_validation_error')),
          findsOneWidget,
        );

        // Fix response tokens and sampling, then save.
        await tester.enterText(
          find.byKey(const Key('preset_max_response_input')),
          '1536',
        );
        await tester.enterText(
          find.byKey(const Key('preset_temperature_input')),
          '0.72',
        );
        await tester.enterText(
          find.byKey(const Key('preset_top_k_input')),
          '40',
        );
        await tester.enterText(
          find.byKey(const Key('preset_stops_input')),
          '###\nEND',
        );
        await tester.tap(find.byKey(const Key('preset_save_button')));
        await tester.pumpAndSettle();

        expect(presetRepo.items.length, 1);
        final created = presetRepo.items.first;
        expect(created.name, '暮光叙事预设');
        expect(created.maxContextTokens, 4096);
        expect(created.maxResponseTokens, 1536);
        expect(created.sampling.temperature, closeTo(0.72, 0.001));
        expect(created.sampling.topK, 40);
        expect(created.sampling.stopSequences, const <String>['###', 'END']);
        // Must preserve full 10-block canonical prompt order!
        expect(created.promptOrder.length, 10);
        expect(created.promptOrder.first.id, 'main_system');
        expect(
          created.promptOrder.first.content,
          'Stay immersive as {{char}}.',
        );
        expect(created.promptOrder.any((b) => b.id == 'chat_history'), isTrue);
        expect(
          find.byKey(Key('preset_default_badge_${created.id}')),
          findsOneWidget,
        );
        expect(prefs.getString(kDefaultPresetIdPrefKey), created.id);

        // Inject custom extension & custom prompt block, then edit via UI and verify lossless preservation.
        presetRepo.items[0] = PresetDto(
          id: created.id,
          name: created.name,
          providerProfileRef: 'prov-1',
          modelId: 'gpt-4o',
          maxContextTokens: created.maxContextTokens,
          maxResponseTokens: created.maxResponseTokens,
          sampling: created.sampling,
          promptOrder: <PromptOrderItemDto>[
            ...created.promptOrder,
            const PromptOrderItemDto(
              id: 'custom_tail',
              kind: PromptBlockKindDto.custom,
              enabled: true,
              role: MessageRoleDto.system,
              content: 'Keep custom tail.',
            ),
          ],
          regexScripts: const <RegexScriptDto>[],
          extensionsJson: '{"custom_preset_ext":true}',
          updatedAt: created.updatedAt,
        );

        // Refresh provider so the injected custom block & extensions are hydrated.
        await container.read(presetListProvider.notifier).refresh();
        await tester.pumpAndSettle();

        // Navigate to character detail and verify startChat passes the default presetId.
        router.go(AppRoutes.galleryDetail('char-lyra'));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('char_start_chat_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastCreatedPresetId, created.id);

        // Re-open Presets screen, edit main_system & toggle off default, verify custom block,
        // extensions, and null sampling preservation.
        presetRepo.items[0] = PresetDto(
          id: created.id,
          name: created.name,
          providerProfileRef: 'prov-1',
          modelId: 'gpt-4o',
          maxContextTokens: created.maxContextTokens,
          maxResponseTokens: created.maxResponseTokens,
          sampling: const SamplingParamsDto(
            temperature: null,
            topP: null,
            topK: null,
            minP: null,
            frequencyPenalty: null,
            presencePenalty: null,
            repetitionPenalty: null,
            stopSequences: <String>[],
          ),
          promptOrder: presetRepo.items[0].promptOrder,
          regexScripts: const <RegexScriptDto>[],
          extensionsJson: '{"custom_preset_ext":true}',
          updatedAt: created.updatedAt,
        );
        await container.read(presetListProvider.notifier).refresh();
        await tester.pumpAndSettle();

        router.go(AppRoutes.settingsPresets);
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(Key('preset_edit_${created.id}')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('preset_main_system_input')),
          'Updated system prompt.',
        );
        final dialogScroll =
            find
                .descendant(
                  of: find.byKey(const Key('preset_editor_dialog')),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.drag(dialogScroll, const Offset(0, -600));
        await tester.pumpAndSettle();
        await tester.ensureVisible(
          find.byKey(const Key('preset_default_switch')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('preset_default_switch')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('preset_save_button')));
        await tester.pumpAndSettle();

        final updated = presetRepo.items.first;
        expect(updated.extensionsJson, '{"custom_preset_ext":true}');
        expect(updated.providerProfileRef, 'prov-1');
        expect(updated.modelId, 'gpt-4o');
        expect(updated.sampling.temperature, isNull);
        expect(updated.sampling.topP, isNull);
        expect(updated.sampling.frequencyPenalty, isNull);
        expect(updated.sampling.presencePenalty, isNull);
        expect(prefs.getString(kDefaultPresetIdPrefKey), isNull);
        expect(updated.promptOrder.any((b) => b.id == 'custom_tail'), isTrue);
        expect(extractMainSystemPrompt(updated), 'Updated system prompt.');

        // Delete preset and verify list empties cleanly.
        await tester.tap(find.byKey(Key('preset_delete_${created.id}')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('preset_delete_confirm_button')));
        await tester.pumpAndSettle();
        expect(presetRepo.items, isEmpty);
        expect(prefs.getString(kDefaultPresetIdPrefKey), isNull);
      },
    );

    testWidgets(
      'cold-starting directly on CharacterDetailScreen loads persisted default presetId for createChat',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{
          kDefaultPresetIdPrefKey: 'preset-persisted',
        });
        final prefs = await SharedPreferences.getInstance();
        final presetRepo =
            _InMemoryPresetRepo()
              ..items.add(
                PresetDto(
                  id: 'preset-persisted',
                  name: '冷启动默认预设',
                  providerProfileRef: '',
                  modelId: '',
                  maxContextTokens: 16384,
                  maxResponseTokens: 1024,
                  sampling: const SamplingParamsDto(
                    temperature: 0.7,
                    stopSequences: <String>[],
                  ),
                  promptOrder: buildDefaultPromptOrder(),
                  regexScripts: const <RegexScriptDto>[],
                  extensionsJson: '{}',
                  updatedAt: '2026-12-24T00:00:00.000Z',
                ),
              );
        final galleryRepo = _RecordingGalleryRepo();

        tester.view.physicalSize = const Size(1280, 900);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final router = createAppRouter(
          initialLocation: AppRoutes.galleryDetail('char-lyra'),
        );
        addTearDown(router.dispose);

        await tester.pumpWidget(
          ProviderScope(
            // Disable Riverpod 3.x automatic exponential backoff retry so this test
            // deterministically exercises manual recovery via the Retry button.
            retry: (retryCount, error) => null,
            overrides: [
              sharedPreferencesProvider.overrideWithValue(prefs),
              coreStatusProvider.overrideWith(_ReadyCoreNotifier.new),
              presetRepositoryProvider.overrideWithValue(presetRepo),
              galleryRepositoryProvider.overrideWithValue(galleryRepo),
              worldInfoRepositoryProvider.overrideWithValue(
                _StubWorldInfoRepo(),
              ),
              settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
              auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
              chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
              secretStorageBackendProvider.overrideWithValue(
                InMemorySecretBackend(),
              ),
              appRouterProvider.overrideWithValue(router),
            ],
            child: const DuskTavernApp(),
          ),
        );
        await tester.pumpAndSettle();

        // Never visited /settings/presets; startChat must still await and pass defaultPresetId.
        await tester.tap(find.byKey(const Key('char_start_chat_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastCreatedPresetId, 'preset-persisted');
      },
    );

    testWidgets(
      'retrying after initial initCore failure calls retryInit and recovers cleanly',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final presetRepo = _InMemoryPresetRepo();
        var attempts = 0;
        Future<CoreStatus> handleAttempt() async {
          attempts += 1;
          if (attempts == 1) {
            throw const DuskError(
              code: DuskErrorCode.ioFailure,
              messageKey: 'error.core.init_transient',
              detail: 'Simulated first-boot failure',
              retryable: true,
            );
          }
          return const CoreStatus(
            initialized: true,
            coreVersion: '0.1.0',
            deviceId: 'recovered-device',
            activeJobs: 0,
          );
        }

        tester.view.physicalSize = const Size(1280, 900);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final router = createAppRouter(
          initialLocation: AppRoutes.settingsPresets,
        );
        addTearDown(router.dispose);

        await tester.pumpWidget(
          ProviderScope(
            // Disable Riverpod 3.x automatic exponential backoff retry so this test
            // deterministically exercises manual recovery via the Retry button.
            retry: (retryCount, error) => null,
            overrides: [
              sharedPreferencesProvider.overrideWithValue(prefs),
              coreStatusProvider.overrideWith(
                () => _FlakyCoreNotifier(handleAttempt),
              ),
              presetRepositoryProvider.overrideWithValue(presetRepo),
              galleryRepositoryProvider.overrideWithValue(
                _RecordingGalleryRepo(),
              ),
              worldInfoRepositoryProvider.overrideWithValue(
                _StubWorldInfoRepo(),
              ),
              settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
              auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
              chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
              secretStorageBackendProvider.overrideWithValue(
                InMemorySecretBackend(),
              ),
              appRouterProvider.overrideWithValue(router),
            ],
            child: const DuskTavernApp(),
          ),
        );
        await tester.pumpAndSettle();

        expect(attempts, 1);
        expect(find.byKey(const Key('presets_retry_button')), findsOneWidget);

        await tester.tap(find.byKey(const Key('presets_retry_button')));
        await tester.pumpAndSettle();

        expect(attempts, 2);
        expect(find.byKey(const Key('presets_empty_card')), findsOneWidget);
      },
    );
  });

  group('Preset Prompt Manager & external preset JSON IO', () {
    testWidgets(
      'reorders prompt blocks, toggles one off, and saves without dropping reasoning/context/extensions/regexScripts',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final presetRepo =
            _InMemoryPresetRepo()..items.add(_promptManagerPreset());

        tester.view.physicalSize = const Size(1280, 900);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final router = createAppRouter(
          initialLocation: AppRoutes.settingsPresets,
        );
        addTearDown(router.dispose);

        final container = _buildContainer(
          prefs: prefs,
          presetRepo: presetRepo,
          router: router,
        );
        addTearDown(container.dispose);

        await tester.pumpWidget(
          UncontrolledProviderScope(
            container: container,
            child: const DuskTavernApp(),
          ),
        );
        await tester.pumpAndSettle();

        await _openPromptManagerFor(tester, 'preset-pm');

        // The prompt list must never wrap rows in a frosted-glass filter.
        expect(
          find.descendant(
            of: find.byKey(const Key('prompt_order_list')),
            matching: find.byType(BackdropFilter),
          ),
          findsNothing,
        );

        await _dragPromptBlock(
          tester,
          find.byKey(const Key('prompt_block_main_system_drag')),
          160,
        );

        final chatHistoryToggle = find.byKey(
          const Key('prompt_block_chat_history_toggle'),
        );
        await _scrollPromptListTo(tester, chatHistoryToggle);
        await tester.tap(chatHistoryToggle);
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('prompt_manager_save_button')));
        await tester.pumpAndSettle();

        final saved = presetRepo.items.firstWhere((p) => p.id == 'preset-pm');
        expect(saved.promptOrder.length, 10);
        expect(saved.promptOrder.map((b) => b.id).toSet().length, 10);
        expect(
          saved.promptOrder.indexWhere((b) => b.id == 'main_system'),
          greaterThan(0),
        );
        expect(
          saved.promptOrder.firstWhere((b) => b.id == 'chat_history').enabled,
          isFalse,
        );
        expect(extractMainSystemPrompt(saved), '保持沉浸。');

        // No field may be dropped by the Prompt Manager save path.
        expect(saved.extensionsJson, '{"keep":true}');
        expect(saved.providerProfileRef, 'prov-1');
        expect(saved.modelId, 'gpt-4o');
        expect(saved.reasoning?.mode, ReasoningModeDto.enabled);
        expect(saved.reasoning?.budgetTokens, 512);
        expect(saved.context?.maxHistoryMessages, 20);
        expect(saved.context?.includeReasoningInHistory, isTrue);
        expect(saved.context?.autoContextFromCatalog, isFalse);
        expect(saved.regexScripts.length, 1);
        expect(saved.regexScripts.first.scriptName, '保留规则');
      },
    );

    testWidgets('adds, validates, edits, and deletes a custom prompt block', (
      tester,
    ) async {
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final prefs = await SharedPreferences.getInstance();
      final presetRepo =
          _InMemoryPresetRepo()..items.add(_promptManagerPreset());

      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final router = createAppRouter(
        initialLocation: AppRoutes.settingsPresets,
      );
      addTearDown(router.dispose);

      final container = _buildContainer(
        prefs: prefs,
        presetRepo: presetRepo,
        router: router,
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: const DuskTavernApp(),
        ),
      );
      await tester.pumpAndSettle();

      await _openPromptManagerFor(tester, 'preset-pm');

      final addButton = find.byKey(const Key('prompt_add_custom_button'));
      await tester.ensureVisible(addButton);
      await tester.pumpAndSettle();
      await tester.tap(addButton);
      await tester.pumpAndSettle();

      // A custom block may never shadow a canonical engine block id.
      await tester.enterText(
        find.byKey(const Key('custom_block_name_input')),
        'main_system',
      );
      await tester.enterText(
        find.byKey(const Key('custom_block_content_input')),
        '保持简短。',
      );
      await tester.tap(find.byKey(const Key('custom_block_save_button')));
      await tester.pumpAndSettle();
      expect(
        find.byKey(const Key('custom_block_validation_error')),
        findsOneWidget,
      );

      await tester.enterText(
        find.byKey(const Key('custom_block_name_input')),
        '风格补丁',
      );
      await tester.tap(find.byKey(const Key('custom_block_save_button')));
      await tester.pumpAndSettle();

      final customRow = find.byKey(const Key('prompt_block_风格补丁'));
      await _scrollPromptListTo(tester, customRow);
      expect(customRow, findsOneWidget);

      final editButton = find.byKey(const Key('prompt_block_风格补丁_edit'));
      await _scrollPromptListTo(tester, editButton);
      await tester.tap(editButton);
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('custom_block_content_input')),
        '更简短。',
      );
      await tester.tap(find.byKey(const Key('custom_block_save_button')));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const Key('prompt_manager_save_button')));
      await tester.pumpAndSettle();

      var saved = presetRepo.items.firstWhere((p) => p.id == 'preset-pm');
      expect(saved.promptOrder.length, 11);
      final custom = saved.promptOrder.firstWhere((b) => b.id == '风格补丁');
      expect(custom.kind, PromptBlockKindDto.custom);
      expect(custom.role, MessageRoleDto.system);
      expect(custom.content, '更简短。');
      expect(custom.enabled, isTrue);

      // Standard blocks stay undeletable.
      expect(
        find.byKey(const Key('prompt_block_main_system_delete')),
        findsNothing,
      );

      await _openPromptManagerFor(tester, 'preset-pm');
      // The previous save toast must not cover the sheet's action bar.
      expect(find.byType(SnackBar), findsNothing);
      final deleteButton = find.byKey(const Key('prompt_block_风格补丁_delete'));
      await _scrollPromptListTo(tester, deleteButton);
      await tester.tap(deleteButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('prompt_manager_save_button')));
      await tester.pumpAndSettle();

      saved = presetRepo.items.firstWhere((p) => p.id == 'preset-pm');
      expect(saved.promptOrder.length, 10);
      expect(saved.promptOrder.any((b) => b.id == '风格补丁'), isFalse);
    });

    testWidgets(
      'adds a preset-level regex script through the shared editor sheet',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final presetRepo =
            _InMemoryPresetRepo()..items.add(_promptManagerPreset());

        // The shared regex editor sheet is taller than a desktop viewport, so
        // give it room to lay out its 保存 button without scrolling.
        tester.view.physicalSize = const Size(1280, 2200);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final router = createAppRouter(
          initialLocation: AppRoutes.settingsPresets,
        );
        addTearDown(router.dispose);

        final container = _buildContainer(
          prefs: prefs,
          presetRepo: presetRepo,
          router: router,
        );
        addTearDown(container.dispose);

        await tester.pumpWidget(
          UncontrolledProviderScope(
            container: container,
            child: const DuskTavernApp(),
          ),
        );
        await tester.pumpAndSettle();

        await _openPromptManagerFor(tester, 'preset-pm');
        await tester.tap(find.byKey(const Key('prompt_manager_tab_regex')));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const Key('preset_regex_order_note')),
          findsOneWidget,
        );

        final addRegex = find.byKey(const Key('preset_add_regex_button'));
        await tester.ensureVisible(addRegex);
        await tester.pumpAndSettle();
        await tester.tap(addRegex);
        await tester.pumpAndSettle();

        await tester.enterText(
          find.byKey(const Key('regex_sheet_name_field')),
          '全局替换',
        );
        await tester.enterText(
          find.byKey(const Key('regex_sheet_find_field')),
          '/你好/',
        );
        await tester.enterText(
          find.byKey(const Key('regex_sheet_replace_field')),
          '您好',
        );
        await tester.tap(
          find.byKey(const Key('regex_sheet_placement_userInput')),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('regex_sheet_save_button')));
        await tester.pumpAndSettle();

        expect(find.byKey(const Key('preset_regex_row_1')), findsOneWidget);

        await tester.tap(find.byKey(const Key('prompt_manager_save_button')));
        await tester.pumpAndSettle();

        final saved = presetRepo.items.firstWhere((p) => p.id == 'preset-pm');
        expect(saved.regexScripts.length, 2);
        expect(saved.regexScripts.first.scriptName, '保留规则');
        expect(saved.regexScripts.last.scriptName, '全局替换');
        expect(saved.regexScripts.last.placement, const <RegexPlacementDto>[
          RegexPlacementDto.userInput,
        ]);
      },
    );

    testWidgets(
      'imports external preset JSON with a scrub notice and exports preset JSON',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final presetRepo = _InMemoryPresetRepo();
        final transfer =
            _FakePresetFileTransfer()
              ..nextPick = const PickedPresetJson(
                filename: 'community-preset.json',
                jsonText: '{"name":"community"}',
              );

        tester.view.physicalSize = const Size(1280, 900);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final router = createAppRouter(
          initialLocation: AppRoutes.settingsPresets,
        );
        addTearDown(router.dispose);

        final container = _buildContainer(
          prefs: prefs,
          presetRepo: presetRepo,
          router: router,
          transfer: transfer,
        );
        addTearDown(container.dispose);

        await tester.pumpWidget(
          UncontrolledProviderScope(
            container: container,
            child: const DuskTavernApp(),
          ),
        );
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('presets_import_json_button')));
        await tester.pumpAndSettle();

        expect(transfer.pickCalls, 1);
        expect(presetRepo.lastImportedJson, '{"name":"community"}');
        expect(presetRepo.lastImportedFallbackName, 'community-preset');
        expect(
          find.byKey(const Key('preset_import_notice_dialog')),
          findsOneWidget,
        );

        await tester.tap(
          find.byKey(const Key('preset_import_notice_confirm_button')),
        );
        await tester.pumpAndSettle();

        final imported = presetRepo.items.single;
        expect(find.byKey(Key('preset_card_${imported.id}')), findsOneWidget);

        await tester.tap(find.byKey(Key('preset_export_json_${imported.id}')));
        await tester.pumpAndSettle();

        expect(transfer.exportCalls, 1);
        expect(presetRepo.lastExportedPresetId, imported.id);
        expect(transfer.lastExportedJson, '{"name":"exported-preset"}');
        expect(transfer.lastSuggestedFileName, endsWith('.json'));
      },
    );

    test(
      'restoreDefaultPromptOrder restores canonical order without dropping blocks',
      () {
        final restored = restoreDefaultPromptOrder(<PromptOrderItemDto>[
          const PromptOrderItemDto(
            id: 'custom_a',
            kind: PromptBlockKindDto.custom,
            enabled: false,
            role: MessageRoleDto.user,
            content: 'A',
          ),
          const PromptOrderItemDto(
            id: 'chat_history',
            kind: PromptBlockKindDto.marker,
            enabled: false,
          ),
          const PromptOrderItemDto(
            id: 'main_system',
            kind: PromptBlockKindDto.system,
            enabled: true,
            role: MessageRoleDto.system,
            content: 'sys',
          ),
          const PromptOrderItemDto(
            id: 'author_note',
            kind: PromptBlockKindDto.marker,
            enabled: true,
          ),
        ]);

        expect(restored.length, 12);
        expect(
          restored.take(10).map((b) => b.id).toList(),
          buildDefaultPromptOrder().map((b) => b.id).toList(),
        );
        expect(restored.first.content, 'sys');
        expect(
          restored.firstWhere((b) => b.id == 'chat_history').enabled,
          isFalse,
        );
        expect(restored[10].id, 'author_note');
        expect(restored.last.id, 'custom_a');
        expect(restored.last.role, MessageRoleDto.user);
        expect(restored.last.content, 'A');
        expect(restored.last.enabled, isFalse);
      },
    );

    test('prompt block helpers classify standard and custom blocks', () {
      const marker = PromptOrderItemDto(
        id: 'persona',
        kind: PromptBlockKindDto.marker,
        enabled: true,
      );
      const custom = PromptOrderItemDto(
        id: '风格补丁',
        kind: PromptBlockKindDto.custom,
        enabled: true,
        role: MessageRoleDto.assistant,
        content: 'x',
      );

      expect(isCustomPromptBlock(marker), isFalse);
      expect(isCustomPromptBlock(custom), isTrue);
      expect(isStandardPromptBlockId('main_system'), isTrue);
      expect(isStandardPromptBlockId('风格补丁'), isFalse);
      expect(promptBlockLabel(marker), '用户人设');
      expect(promptBlockLabel(custom), '风格补丁');
    });
  });
}

ProviderContainer _buildContainer({
  required SharedPreferences prefs,
  required _InMemoryPresetRepo presetRepo,
  required GoRouter router,
  PresetFileTransfer? transfer,
}) {
  return ProviderContainer(
    overrides: [
      sharedPreferencesProvider.overrideWithValue(prefs),
      coreStatusProvider.overrideWith(_ReadyCoreNotifier.new),
      presetRepositoryProvider.overrideWithValue(presetRepo),
      if (transfer != null)
        presetFileTransferProvider.overrideWithValue(transfer),
      galleryRepositoryProvider.overrideWithValue(_RecordingGalleryRepo()),
      worldInfoRepositoryProvider.overrideWithValue(_StubWorldInfoRepo()),
      settingsRepositoryProvider.overrideWithValue(_StubSettingsRepo()),
      auditLogRepositoryProvider.overrideWithValue(_StubAuditLogRepo()),
      chatRepositoryProvider.overrideWithValue(_StubChatRepo()),
      secretStorageBackendProvider.overrideWithValue(InMemorySecretBackend()),
      appRouterProvider.overrideWithValue(router),
    ],
  );
}

PresetDto _promptManagerPreset() {
  return PresetDto(
    id: 'preset-pm',
    name: '编排预设',
    providerProfileRef: 'prov-1',
    modelId: 'gpt-4o',
    maxContextTokens: 8192,
    maxResponseTokens: 1024,
    sampling: const SamplingParamsDto(
      temperature: 0.7,
      stopSequences: <String>[],
    ),
    promptOrder: buildDefaultPromptOrder(mainSystem: '保持沉浸。'),
    reasoning: const ReasoningParamsDto(
      mode: ReasoningModeDto.enabled,
      dialect: ReasoningDialectDto.auto,
      showReasoning: true,
      budgetTokens: 512,
    ),
    context: const ContextParamsDto(
      maxHistoryMessages: 20,
      includeReasoningInHistory: true,
      autoContextFromCatalog: false,
    ),
    regexScripts: const <RegexScriptDto>[
      RegexScriptDto(
        id: 'regex-keep',
        scriptName: '保留规则',
        findRegex: '/foo/',
        replaceString: 'bar',
        placement: <RegexPlacementDto>[RegexPlacementDto.aiOutput],
        disabled: false,
        displayOnly: false,
        promptOnly: false,
        extensionsJson: '{}',
      ),
    ],
    extensionsJson: '{"keep":true}',
    updatedAt: '2026-12-31T00:00:00.000Z',
  );
}

Future<void> _openPromptManagerFor(WidgetTester tester, String presetId) async {
  await tester.tap(find.byKey(Key('preset_prompt_manager_$presetId')));
  await tester.pumpAndSettle();
}

/// Scrolls the lazily built prompt list until [finder] is on screen.
Future<void> _scrollPromptListTo(WidgetTester tester, Finder finder) async {
  await tester.scrollUntilVisible(
    finder,
    120,
    scrollable: find.descendant(
      of: find.byKey(const Key('prompt_order_list')),
      matching: find.byType(Scrollable),
    ),
  );
  await tester.pumpAndSettle();
}

Future<void> _dragPromptBlock(
  WidgetTester tester,
  Finder handle,
  double dy,
) async {
  await _scrollPromptListTo(tester, handle);
  final gesture = await tester.startGesture(tester.getCenter(handle));
  await tester.pump();
  const steps = 8;
  for (var i = 0; i < steps; i++) {
    await gesture.moveBy(Offset(0, dy / steps));
    await tester.pump();
  }
  await gesture.up();
  await tester.pumpAndSettle();
}
