import 'dart:typed_data';

import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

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
  String? savedFileName;
  Uint8List? savedBytes;

  @override
  Future<PickedCharacterFile?> pickImportFile() async => nextImport;

  @override
  Future<String?> saveExportedPng({
    required String suggestedFileName,
    required Uint8List pngBytes,
  }) async {
    savedFileName = suggestedFileName;
    savedBytes = pngBytes;
    return '/tmp/$suggestedFileName';
  }
}

class _FakeGalleryRepository implements GalleryRepository {
  final Map<String, CharacterDetailDto> _details =
      <String, CharacterDetailDto>{};
  String? lastImportedFilename;
  Uint8List? lastImportedBytes;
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
      extensionsJson: '{"custom_ext":true}',
    );
    _details[imported.id] = imported;
    return ImportCharacterResultDto(
      character: imported,
      embeddedWorldInfoId: 'wi-1',
      warnings: const <String>[],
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
  Future<void> deleteCharacter(String id) async {
    _details.remove(id);
  }

  @override
  Future<Uint8List> getBlobBytes(String relPath) async => Uint8List(0);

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
    );
  }
}

class _FakeWorldInfoRepository implements WorldInfoRepository {
  final Map<String, WorldInfoDto> _books = <String, WorldInfoDto>{};
  WorldInfoDto? lastSavedBook;

  void seed(WorldInfoDto book) {
    _books[book.id] = book;
  }

  @override
  Future<List<WorldInfoSummaryDto>> listWorldInfos() async {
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

  @override
  Future<List<PersonaDto>> listPersonas() async =>
      List<PersonaDto>.unmodifiable(_personas);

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

CharacterDetailDto _sampleChar(String id, String name, List<String> tags) {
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
    boundWorldInfoIds: const <String>[],
    assets: const <CharacterAssetDto>[],
    extensionsJson: '{}',
  );
}

void main() {
  group('CredentialStore security boundary', () {
    test(
      'keeps API keys exclusively in SecretStorageBackend and never in SharedPreferences',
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
        final list = await store.listProfiles();
        expect(list.firstWhere((p) => p.id == second.id).isDefault, isTrue);
        expect(list.firstWhere((p) => p.id == saved.id).isDefault, isFalse);

        // Deleting wipes the secret from secure storage.
        await store.deleteProfile(saved.id);
        expect(await store.readApiKey(saved.id), isNull);
        expect(
          secretBackend.debugSnapshot.containsKey(
            CredentialStore.secretKeyFor(saved.id),
          ),
          isFalse,
        );
      },
    );

    test('rejects invalid URLs and embedded userinfo credentials', () {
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
        CredentialStore.validateBaseUrl('https://api.example.com/v1'),
        'https://api.example.com/v1',
      );
    });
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
            worldInfoRepositoryProvider.overrideWithValue(wiRepo),
            settingsRepositoryProvider.overrideWithValue(settingsRepo),
            characterFileTransferProvider.overrideWithValue(fileTransfer),
            secretStorageBackendProvider.overrideWithValue(secretBackend),
          ],
          child: const DuskTavernApp(),
        ),
      );
      await tester.pumpAndSettle();
    }

    testWidgets(
      'empty gallery shows Dusklight welcome card and imports raw bytes via Rust repository',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _FakeGalleryRepository();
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

        expect(
          find.byKey(const Key('gallery_empty_welcome_card')),
          findsOneWidget,
        );
        expect(
          find.byKey(const Key('gallery_empty_import_button')),
          findsOneWidget,
        );

        await tester.tap(find.byKey(const Key('gallery_empty_import_button')));
        await tester.pumpAndSettle();

        expect(galleryRepo.lastImportedFilename, 'lyra.charx');
        expect(galleryRepo.lastImportedBytes, rawCardBytes);
        expect(find.text('Lyra of Dusk'), findsOneWidget);
        expect(
          find.byKey(const Key('gallery_empty_welcome_card')),
          findsNothing,
        );
      },
    );

    testWidgets(
      'gallery search, tag filter, grid/list toggle, and zero BackdropFilter on 20 cards',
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
        );

        // Performance guardrail: zero BackdropFilter inside populated desktop gallery cards.
        expect(find.byType(BackdropFilter), findsNothing);
        expect(find.text('Seraphina'), findsOneWidget);

        // Toggle to list view.
        await tester.tap(find.byKey(const Key('gallery_view_toggle')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('gallery_list_item_char-0')),
          findsOneWidget,
        );
        expect(find.byType(BackdropFilter), findsNothing);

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
        expect(find.text('Guest 5'), findsOneWidget);
        expect(find.text('Seraphina'), findsNothing);
      },
    );

    testWidgets(
      'character detail exports PNG with V2 backfill warnings and creates chat via go_router',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo =
            _FakeGalleryRepository()
              ..seed(_sampleChar('char-1', 'Nyx', const <String>['noir']))
              ..nextExportWarnings = const <String>[
                'group_only_greetings omitted from V2 chara chunk',
              ];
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

        await tester.tap(find.byKey(const Key('gallery_card_char-1')));
        await tester.pumpAndSettle();
        expect(find.text('Hello from Nyx!'), findsOneWidget);

        // Export PNG with default V2 backfill enabled -> triggers downgrade warnings dialog.
        await tester.tap(find.byKey(const Key('char_export_png_button')));
        await tester.pumpAndSettle();
        expect(
          find.byKey(const Key('export_v2_backfill_switch')),
          findsOneWidget,
        );

        await tester.tap(find.byKey(const Key('export_confirm_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastExportBackfillFlag, isTrue);
        expect(find.byKey(const Key('export_warnings_dialog')), findsOneWidget);
        expect(
          find.textContaining('group_only_greetings omitted'),
          findsOneWidget,
        );

        await tester.tap(
          find.byKey(const Key('export_warnings_proceed_button')),
        );
        await tester.pumpAndSettle();
        expect(fileTransfer.savedFileName, 'Nyx.png');
        expect(fileTransfer.savedBytes, isNotEmpty);

        // Start a new chat and verify go_router navigates to /chat/:chatId.
        await tester.tap(find.byKey(const Key('char_start_chat_button')));
        await tester.pumpAndSettle();
        expect(galleryRepo.lastCreatedChatCharId, 'char-1');
        expect(
          find.byKey(const Key('chat_placeholder_session_id')),
          findsOneWidget,
        );
        expect(find.text('已创建会话：chat-new-001'), findsOneWidget);
      },
    );

    testWidgets(
      'world info editor edits book budget and entries while preserving extensions',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final prefs = await SharedPreferences.getInstance();
        final galleryRepo = _FakeGalleryRepository();
        final wiRepo =
            _FakeWorldInfoRepository()..seed(
              const WorldInfoDto(
                id: 'wi-alpha',
                name: 'Twilight Lore',
                description: 'City lore',
                scanDepth: 4,
                tokenBudget: 1024,
                recursiveScanning: false,
                maxRecursionSteps: 3,
                entries: <WorldInfoEntryDto>[],
                extensionsJson: '{"st_meta":"keep_me"}',
                updatedAt: '2026-12-23T10:00:00.000Z',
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
        expect(find.text('Twilight Lore'), findsOneWidget);

        await tester.tap(find.byKey(const Key('world_info_card_wi-alpha')));
        await tester.pumpAndSettle();

        await tester.enterText(
          find.byKey(const Key('world_info_token_budget_field')),
          '2048',
        );
        await tester.tap(find.byKey(const Key('world_info_add_entry_button')));
        await tester.pumpAndSettle();

        await tester.enterText(
          find.byKey(const Key('wi_entry_comment_field')),
          'Lantern Guild',
        );
        await tester.enterText(
          find.byKey(const Key('wi_entry_keys_field')),
          'lantern, guild',
        );
        await tester.enterText(
          find.byKey(const Key('wi_entry_content_field')),
          'The Lantern Guild guards the harbor.',
        );
        await tester.tap(find.byKey(const Key('wi_entry_save_button')));
        await tester.pumpAndSettle();

        await tester.tap(find.byKey(const Key('world_info_save_button')));
        await tester.pumpAndSettle();

        expect(wiRepo.lastSavedBook, isNotNull);
        expect(wiRepo.lastSavedBook!.tokenBudget, 2048);
        expect(wiRepo.lastSavedBook!.extensionsJson, '{"st_meta":"keep_me"}');
        expect(wiRepo.lastSavedBook!.entries.length, 1);
        expect(wiRepo.lastSavedBook!.entries.first.keys, ['lantern', 'guild']);
      },
    );

    testWidgets(
      'settings navigates to personas, provider profiles (secure key), and rebuilds local index',
      (tester) async {
        SharedPreferences.setMockInitialValues(<String, Object>{});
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

        // 1. Trigger manual local index rebuild.
        final listScrollable =
            find
                .descendant(
                  of: find.byType(ListView),
                  matching: find.byType(Scrollable),
                )
                .first;
        await tester.scrollUntilVisible(
          find.byKey(const Key('rebuild_local_index_button')),
          200,
          scrollable: listScrollable,
        );
        await tester.tap(find.byKey(const Key('rebuild_local_index_button')));
        await tester.pumpAndSettle();

        expect(settingsRepo.rebuildCalls, 1);
        expect(
          find.byKey(const Key('rebuild_index_stats_text')),
          findsOneWidget,
        );
        expect(find.textContaining('消息 42'), findsOneWidget);

        // Scroll back to top to open Personas & Providers.
        await tester.scrollUntilVisible(
          find.byKey(const Key('settings_nav_personas')),
          -200,
          scrollable: listScrollable,
        );
        await tester.pumpAndSettle();

        // 2. Personas flow.
        await tester.tap(find.byKey(const Key('settings_nav_personas')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('persona_create_button')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('persona_name_field')),
          'ChenDusk',
        );
        await tester.enterText(
          find.byKey(const Key('persona_desc_field')),
          'A night owl traveler.',
        );
        await tester.tap(find.byKey(const Key('persona_save_button')));
        await tester.pumpAndSettle();
        expect(find.text('ChenDusk'), findsOneWidget);

        await tester.tap(find.byKey(const Key('personas_back_button')));
        await tester.pumpAndSettle();

        // 3. Provider profiles flow with secure storage isolation.
        await tester.tap(find.byKey(const Key('settings_nav_providers')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('provider_create_button')));
        await tester.pumpAndSettle();
        await tester.enterText(
          find.byKey(const Key('provider_name_field')),
          'DeepSeek API',
        );
        await tester.enterText(
          find.byKey(const Key('provider_apikey_field')),
          'sk-live-secret-1234',
        );
        await tester.tap(find.byKey(const Key('provider_save_button')));
        await tester.pumpAndSettle();

        expect(find.text('DeepSeek API'), findsOneWidget);
        expect(find.text('已保存密钥'), findsOneWidget);
        // Secret must NEVER appear in widget tree or SharedPreferences.
        expect(find.textContaining('sk-live-secret-1234'), findsNothing);
        expect(
          prefs.getString(kProviderProfilesMetaKey) ?? '',
          isNot(contains('sk-live-secret-1234')),
        );
        expect(
          secretBackend.debugSnapshot.values,
          contains('sk-live-secret-1234'),
        );
      },
    );
  });
}
