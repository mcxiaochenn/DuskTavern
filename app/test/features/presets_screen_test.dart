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
}
