import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/features/chat/widgets/chat_summary_sheet.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets(
    'ChatSummarySheet edits settings, streams summary with auxiliary model, and saves',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(430, 900));
      addTearDown(() => tester.binding.setSurfaceSize(null));

      ChatStorySummaryDto? savedSummary;
      String? genAuxProfile;
      String? genAuxModel;
      bool? genIncremental;

      const profiles = <ProviderProfile>[
        ProviderProfile(
          id: 'prof-main',
          name: '主模型',
          providerKind: LlmProviderKindDto.openAiCompatible,
          baseUrl: 'https://api.main.example/v1',
          defaultModelId: 'gpt-4o',
          isDefault: true,
          hasApiKey: true,
        ),
        ProviderProfile(
          id: 'prof-aux',
          name: '轻量副模型',
          providerKind: LlmProviderKindDto.openAiCompatible,
          baseUrl: 'https://api.aux.example/v1',
          defaultModelId: 'deepseek-chat',
          isDefault: false,
          hasApiKey: true,
        ),
      ];

      await tester.pumpWidget(
        MaterialApp(
          theme: DuskTheme.dark(),
          home: Scaffold(
            body: Builder(
              builder:
                  (ctx) => Center(
                    child: ElevatedButton(
                      onPressed: () {
                        showModalBottomSheet<bool>(
                          context: ctx,
                          isScrollControlled: true,
                          backgroundColor: Colors.transparent,
                          builder:
                              (_) => ChatSummarySheet(
                                initialSummary: const ChatStorySummaryDto(
                                  enabled: false,
                                  content: '',
                                  injectDepth: 4,
                                  autoEveryNTurns: 0,
                                ),
                                quality: GlassQuality.lowOverhead,
                                profiles: profiles,
                                onSave: (s) async {
                                  savedSummary = s;
                                },
                                onGenerate: ({
                                  required bool incremental,
                                  String? auxProviderProfileId,
                                  String? auxModelId,
                                  required ValueChanged<String> onPartialText,
                                  ValueChanged<String>? onJobStarted,
                                  ValueChanged<String>? onErrorMessage,
                                }) async {
                                  genIncremental = incremental;
                                  genAuxProfile = auxProviderProfileId;
                                  genAuxModel = auxModelId;
                                  onJobStarted?.call('sum-job-1');
                                  onPartialText('旅人与艾琳在暮光酒馆达成了秘密约定。');
                                  return ChatStorySummaryDto(
                                    enabled: true,
                                    content: '旅人与艾琳在暮光酒馆达成了秘密约定。',
                                    coveredUntilMsgId: 'msg-anchor-10',
                                    injectDepth: 8,
                                    autoEveryNTurns: 20,
                                    auxProviderProfileId: auxProviderProfileId,
                                    auxModelId: auxModelId,
                                  );
                                },
                                onCancelJob: (_) async {},
                              ),
                        );
                      },
                      child: const Text('打开摘要'),
                    ),
                  ),
            ),
          ),
        ),
      );

      await tester.tap(find.text('打开摘要'));
      await tester.pumpAndSettle();

      // Pick depth = 8 (较靠前), auto = 20 (每 20 条)
      await tester.ensureVisible(find.byKey(const Key('chat_summary_depth_8')));
      await tester.tap(find.byKey(const Key('chat_summary_depth_8')));
      await tester.ensureVisible(find.byKey(const Key('chat_summary_auto_20')));
      await tester.tap(find.byKey(const Key('chat_summary_auto_20')));
      await tester.pumpAndSettle();

      // Choose auxiliary provider profile
      await tester.ensureVisible(
        find.byKey(const Key('chat_summary_aux_provider_field')),
      );
      await tester.tap(
        find.byKey(const Key('chat_summary_aux_provider_field')),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('轻量副模型（deepseek-chat）').last);
      await tester.pumpAndSettle();

      // Enter custom aux model override
      await tester.ensureVisible(
        find.byKey(const Key('chat_summary_aux_model_field')),
      );
      await tester.enterText(
        find.byKey(const Key('chat_summary_aux_model_field')),
        'deepseek-v3',
      );
      await tester.pumpAndSettle();

      // Trigger streaming generation
      await tester.ensureVisible(
        find.byKey(const Key('chat_summary_incremental_button')),
      );
      await tester.tap(
        find.byKey(const Key('chat_summary_incremental_button')),
      );
      await tester.pumpAndSettle();
      expect(genIncremental, isTrue);
      expect(genAuxProfile, 'prof-aux');
      expect(genAuxModel, 'deepseek-v3');
      expect(find.text('旅人与艾琳在暮光酒馆达成了秘密约定。'), findsOneWidget);

      // Save closes sheet with updated DTO preserving the newly generated anchor!
      await tester.tap(find.byKey(const Key('chat_summary_save_button')));
      await tester.pumpAndSettle();
      expect(savedSummary, isNotNull);
      expect(savedSummary!.enabled, isTrue);
      expect(savedSummary!.injectDepth, 8);
      expect(savedSummary!.autoEveryNTurns, 20);
      expect(savedSummary!.auxProviderProfileId, 'prof-aux');
      expect(savedSummary!.auxModelId, 'deepseek-v3');
      expect(savedSummary!.coveredUntilMsgId, 'msg-anchor-10');
      expect(savedSummary!.content, '旅人与艾琳在暮光酒馆达成了秘密约定。');
    },
  );
}
