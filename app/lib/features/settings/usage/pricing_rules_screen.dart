import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Built-in & custom model pricing rule manager (`/settings/usage/pricing`).
class PricingRulesScreen extends ConsumerStatefulWidget {
  const PricingRulesScreen({super.key});

  @override
  ConsumerState<PricingRulesScreen> createState() => _PricingRulesScreenState();
}

class _PricingRulesScreenState extends ConsumerState<PricingRulesScreen> {
  final _testModelCtrl = TextEditingController();
  ModelCatalogEntryDto? _matched;
  String? _matchTested;

  @override
  void dispose() {
    _testModelCtrl.dispose();
    super.dispose();
  }

  Future<void> _testMatch() async {
    final model = _testModelCtrl.text.trim();
    if (model.isEmpty) return;
    final hit = await ref
        .read(usageRepositoryProvider)
        .matchModelProfile(model, '');
    if (!mounted) return;
    setState(() {
      _matched = hit;
      _matchTested = model;
    });
  }

  Future<void> _toggleRule(ModelCatalogEntryDto entry, bool enabled) async {
    if (entry.isBuiltin) {
      await ref
          .read(usageRepositoryProvider)
          .setBuiltinRuleEnabled(entry.id, enabled);
    } else {
      await ref
          .read(usageRepositoryProvider)
          .upsertPricingRule(
            ModelCatalogEntryDto(
              id: entry.id,
              vendor: entry.vendor,
              displayName: entry.displayName,
              modelRegex: entry.modelRegex,
              hostHint: entry.hostHint,
              priority: entry.priority,
              contextWindow: entry.contextWindow,
              maxOutput: entry.maxOutput,
              reasoning: entry.reasoning,
              pricing: entry.pricing,
              enabled: enabled,
              isBuiltin: false,
            ),
          );
    }
    ref.invalidate(modelCatalogProvider);
    ref.invalidate(usageSummaryProvider);
  }

  Future<void> _showAddRuleDialog() async {
    final idCtrl = TextEditingController();
    final regexCtrl = TextEditingController();
    final inputCtrl = TextEditingController(text: '1.0');
    final cachedCtrl = TextEditingController(text: '0.2');
    final outputCtrl = TextEditingController(text: '4.0');
    String currency = 'CNY';

    final saved = await showDialog<bool>(
      context: context,
      builder:
          (ctx) => StatefulBuilder(
            builder:
                (ctx, setDlg) => AlertDialog(
                  title: const Text('新增自定义计费规则'),
                  content: SingleChildScrollView(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: <Widget>[
                        TextField(
                          controller: idCtrl,
                          decoration: const InputDecoration(labelText: '规则 ID'),
                        ),
                        TextField(
                          controller: regexCtrl,
                          decoration: const InputDecoration(
                            labelText: '模型 ID 正则',
                          ),
                        ),
                        DropdownButton<String>(
                          value: currency,
                          items: const <DropdownMenuItem<String>>[
                            DropdownMenuItem(value: 'CNY', child: Text('CNY')),
                            DropdownMenuItem(value: 'USD', child: Text('USD')),
                          ],
                          onChanged: (v) {
                            if (v != null) setDlg(() => currency = v);
                          },
                        ),
                        TextField(
                          controller: inputCtrl,
                          keyboardType: TextInputType.number,
                          decoration: const InputDecoration(
                            labelText: '输入单价 (/1M)',
                          ),
                        ),
                        TextField(
                          controller: cachedCtrl,
                          keyboardType: TextInputType.number,
                          decoration: const InputDecoration(
                            labelText: '缓存命中 (/1M)',
                          ),
                        ),
                        TextField(
                          controller: outputCtrl,
                          keyboardType: TextInputType.number,
                          decoration: const InputDecoration(
                            labelText: '输出单价 (/1M)',
                          ),
                        ),
                      ],
                    ),
                  ),
                  actions: <Widget>[
                    TextButton(
                      onPressed: () => Navigator.of(ctx).pop(false),
                      child: const Text('取消'),
                    ),
                    DuskPillButton(
                      label: '保存',
                      onPressed: () async {
                        try {
                          await ref
                              .read(usageRepositoryProvider)
                              .validateRegex(regexCtrl.text.trim());
                          await ref
                              .read(usageRepositoryProvider)
                              .upsertPricingRule(
                                ModelCatalogEntryDto(
                                  id: idCtrl.text.trim(),
                                  vendor: 'Custom',
                                  displayName: idCtrl.text.trim(),
                                  modelRegex: regexCtrl.text.trim(),
                                  priority: 200,
                                  contextWindow: 131072,
                                  maxOutput: 16384,
                                  reasoning: const ModelReasoningSpecDto(
                                    supported: false,
                                    dialect: ReasoningDialectDto.auto,
                                    toggleable: false,
                                  ),
                                  pricing: ModelPricingSpecDto(
                                    currency: currency,
                                    inputPerMtok:
                                        double.tryParse(inputCtrl.text) ?? 0,
                                    cachedInputPerMtok:
                                        double.tryParse(cachedCtrl.text) ?? 0,
                                    outputPerMtok:
                                        double.tryParse(outputCtrl.text) ?? 0,
                                    effectiveDate: '2026-12-28',
                                    sourceUrl: '',
                                  ),
                                  enabled: true,
                                  isBuiltin: false,
                                ),
                              );
                          if (ctx.mounted) Navigator.of(ctx).pop(true);
                        } catch (e) {
                          logSilentWidgetError(
                            ref,
                            category: 'system',
                            action: 'save_pricing_rule',
                            error: e,
                            contextSummary: '保存定价规则失败',
                          );
                          if (!ctx.mounted) return;
                          ScaffoldMessenger.of(ctx).showSnackBar(
                            SnackBar(
                              content: Text(
                                formatUserFriendlyError(
                                  e,
                                  fallback: '规则格式有误，请检查填写内容后重试。',
                                ),
                              ),
                            ),
                          );
                        }
                      },
                    ),
                  ],
                ),
          ),
    );
    idCtrl.dispose();
    regexCtrl.dispose();
    inputCtrl.dispose();
    cachedCtrl.dispose();
    outputCtrl.dispose();

    if (saved == true) {
      ref.invalidate(modelCatalogProvider);
      ref.invalidate(usageSummaryProvider);
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final catalogAsync = ref.watch(modelCatalogProvider);
    return Scaffold(
      appBar: AppBar(
        leading: IconButton(
          tooltip: '返回',
          onPressed: () => context.pop(),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('模型计费方案'),
        actions: <Widget>[
          IconButton(
            tooltip: '新增规则',
            onPressed: _showAddRuleDialog,
            icon: const Icon(Icons.add_rounded),
          ),
        ],
      ),
      body: ListView(
        padding: const EdgeInsets.all(DuskSpacing.pagePaddingHorizontal),
        children: <Widget>[
          Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: DuskSpacing.maxReadingWidth,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space4),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '测试模型 ID 匹配',
                          style: DuskTypography.subtitle(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Row(
                          children: <Widget>[
                            Expanded(
                              child: TextField(
                                controller: _testModelCtrl,
                                decoration: const InputDecoration(
                                  isDense: true,
                                  hintText: '例如 deepseek-flash',
                                  border: OutlineInputBorder(),
                                ),
                                onSubmitted: (_) => _testMatch(),
                              ),
                            ),
                            const SizedBox(width: DuskSpacing.space2),
                            DuskPillButton(label: '测试', onPressed: _testMatch),
                          ],
                        ),
                        if (_matchTested != null) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            _matched != null
                                ? '命中规则：${_matched!.displayName}（${_matched!.id}）'
                                : '未命中任何启用规则',
                            style: DuskTypography.caption(colors.brandPrimary),
                          ),
                        ],
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  switch (catalogAsync) {
                    AsyncData(:final value) => Column(
                      children: <Widget>[
                        for (final entry in value) ...<Widget>[
                          SquircleCard(
                            borderRadius: DuskRadius.md,
                            padding: const EdgeInsets.symmetric(
                              horizontal: DuskSpacing.space4,
                              vertical: DuskSpacing.space2,
                            ),
                            child: Row(
                              children: <Widget>[
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: <Widget>[
                                      Text(
                                        entry.displayName,
                                        style: DuskTypography.subtitle(
                                          colors.textPrimary,
                                        ),
                                      ),
                                      Text(
                                        entry.modelRegex,
                                        style: DuskTypography.mono(
                                          colors.textMuted,
                                        ),
                                      ),
                                      if (entry.pricing != null)
                                        Text(
                                          '${entry.pricing!.currency} 入 ${entry.pricing!.inputPerMtok} / 缓 ${entry.pricing!.cachedInputPerMtok} / 出 ${entry.pricing!.outputPerMtok} (每百万)',
                                          style: DuskTypography.caption(
                                            colors.textSecondary,
                                          ),
                                        ),
                                    ],
                                  ),
                                ),
                                Switch(
                                  value: entry.enabled,
                                  onChanged: (v) => _toggleRule(entry, v),
                                ),
                              ],
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                        ],
                      ],
                    ),
                    AsyncError(:final error) => Text(
                      formatUserFriendlyError(
                        error,
                        fallback: '暂时无法读取计费规则，请稍后重试。',
                      ),
                    ),
                    _ => const Center(child: CircularProgressIndicator()),
                  },
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}
