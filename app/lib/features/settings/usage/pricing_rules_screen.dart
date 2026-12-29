import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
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
    try {
      final hit = await ref
          .read(usageRepositoryProvider)
          .matchModelProfile(model, '');
      if (!mounted) return;
      setState(() {
        _matched = hit;
        _matchTested = model;
      });
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'match_pricing_rule',
        error: err,
        contextSummary: '测试计费规则匹配失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '规则匹配测试失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _toggleRule(ModelCatalogEntryDto entry, bool enabled) async {
    try {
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
      if (!mounted) return;
      ref.invalidate(modelCatalogProvider);
      ref.invalidate(usageSummaryProvider);
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'toggle_pricing_rule',
        error: err,
        contextSummary: '切换计费规则失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '更新计费规则失败，请稍后重试。'),
          ),
        ),
      );
    }
  }

  Future<void> _showAddRuleDialog() async {
    final saved = await showDialog<bool>(
      context: context,
      builder: (_) => const _AddPricingRuleDialog(),
    );
    if (!mounted) return;
    if (saved == true) {
      ref.invalidate(modelCatalogProvider);
      ref.invalidate(usageSummaryProvider);
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final catalogAsync = ref.watch(modelCatalogProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;
    return DuskSubPageScaffold(
      title: '模型计费方案',
      onBack: () => context.pop(),
      actions: <Widget>[
        IconButton(
          tooltip: '新增规则',
          onPressed: _showAddRuleDialog,
          icon: const Icon(Icons.add_rounded),
        ),
      ],
      body: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskFloatingTopBar.contentTopPadding(context),
          DuskSpacing.pagePaddingHorizontal,
          bottomPadding,
        ),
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

class _AddPricingRuleDialog extends ConsumerStatefulWidget {
  const _AddPricingRuleDialog();

  @override
  ConsumerState<_AddPricingRuleDialog> createState() =>
      _AddPricingRuleDialogState();
}

class _AddPricingRuleDialogState extends ConsumerState<_AddPricingRuleDialog> {
  final TextEditingController _idCtrl = TextEditingController();
  final TextEditingController _regexCtrl = TextEditingController();
  final TextEditingController _inputCtrl = TextEditingController(text: '1.0');
  final TextEditingController _cachedCtrl = TextEditingController(text: '0.2');
  final TextEditingController _outputCtrl = TextEditingController(text: '4.0');
  String _currency = 'CNY';
  String? _validationError;
  bool _saving = false;

  @override
  void dispose() {
    _idCtrl.dispose();
    _regexCtrl.dispose();
    _inputCtrl.dispose();
    _cachedCtrl.dispose();
    _outputCtrl.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final ruleId = _idCtrl.text.trim();
    final pattern = _regexCtrl.text.trim();
    if (ruleId.isEmpty) {
      setState(() => _validationError = '请输入规则标识。');
      return;
    }
    if (pattern.isEmpty) {
      setState(() => _validationError = '请输入模型匹配规则。');
      return;
    }
    setState(() {
      _validationError = null;
      _saving = true;
    });
    try {
      await ref.read(usageRepositoryProvider).validateRegex(pattern);
      await ref
          .read(usageRepositoryProvider)
          .upsertPricingRule(
            ModelCatalogEntryDto(
              id: ruleId,
              vendor: 'Custom',
              displayName: ruleId,
              modelRegex: pattern,
              priority: 200,
              contextWindow: 131072,
              maxOutput: 16384,
              reasoning: const ModelReasoningSpecDto(
                supported: false,
                dialect: ReasoningDialectDto.auto,
                toggleable: false,
              ),
              pricing: ModelPricingSpecDto(
                currency: _currency,
                inputPerMtok: double.tryParse(_inputCtrl.text) ?? 0,
                cachedInputPerMtok: double.tryParse(_cachedCtrl.text) ?? 0,
                outputPerMtok: double.tryParse(_outputCtrl.text) ?? 0,
                effectiveDate: '2026-12-28',
                sourceUrl: '',
              ),
              enabled: true,
              isBuiltin: false,
            ),
          );
      if (mounted) Navigator.of(context).pop(true);
    } catch (e) {
      logSilentWidgetError(
        ref,
        category: 'system',
        action: 'save_pricing_rule',
        error: e,
        contextSummary: '保存定价规则失败',
      );
      if (!mounted) return;
      setState(() {
        _saving = false;
        _validationError = formatUserFriendlyError(
          e,
          fallback: '规则格式有误，请检查填写内容后重试。',
        );
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return AlertDialog(
      title: const Text('新增自定义计费规则'),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            TextField(
              controller: _idCtrl,
              decoration: const InputDecoration(labelText: '规则 ID'),
            ),
            TextField(
              controller: _regexCtrl,
              decoration: const InputDecoration(labelText: '模型 ID 正则'),
            ),
            DropdownButton<String>(
              value: _currency,
              items: const <DropdownMenuItem<String>>[
                DropdownMenuItem(value: 'CNY', child: Text('CNY')),
                DropdownMenuItem(value: 'USD', child: Text('USD')),
              ],
              onChanged: (v) {
                if (v != null) setState(() => _currency = v);
              },
            ),
            TextField(
              controller: _inputCtrl,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(labelText: '输入单价 (/1M)'),
            ),
            TextField(
              controller: _cachedCtrl,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(labelText: '缓存命中 (/1M)'),
            ),
            TextField(
              controller: _outputCtrl,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(labelText: '输出单价 (/1M)'),
            ),
            if (_validationError != null) ...<Widget>[
              const SizedBox(height: DuskSpacing.space2),
              Text(
                _validationError!,
                style: DuskTypography.caption(colors.semanticDanger),
              ),
            ],
          ],
        ),
      ),
      actions: <Widget>[
        TextButton(
          onPressed: _saving ? null : () => Navigator.of(context).pop(false),
          child: const Text('取消'),
        ),
        DuskPillButton(label: '保存', onPressed: _saving ? null : _submit),
      ],
    );
  }
}
