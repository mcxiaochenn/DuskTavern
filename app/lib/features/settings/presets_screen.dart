import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

const int _kMaxU32 = 0xFFFFFFFF;

/// Model sampling & system prompt Preset management screen (`/settings/presets`).
class PresetsScreen extends ConsumerStatefulWidget {
  const PresetsScreen({super.key});

  @override
  ConsumerState<PresetsScreen> createState() => _PresetsScreenState();
}

class _PresetsScreenState extends ConsumerState<PresetsScreen> {
  Future<void> _openPresetEditor({PresetDto? existing}) async {
    final currentState = switch (ref.read(presetListProvider)) {
      AsyncData(:final value) => value,
      _ => const PresetListState(presets: <PresetDto>[]),
    };
    final isCurrentlyDefault =
        existing != null && existing.id == currentState.defaultPresetId;
    final defaultWhenNew = existing == null && currentState.presets.isEmpty;

    final result = await showDialog<_PresetEditorResult>(
      context: context,
      builder:
          (dialogContext) => _PresetEditorDialog(
            initial: existing,
            initialSetAsDefault: isCurrentlyDefault || defaultWhenNew,
          ),
    );
    if (result == null || !mounted) {
      return;
    }
    try {
      final saved = await ref
          .read(presetListProvider.notifier)
          .savePreset(result.dto, setAsDefault: result.setAsDefault);
      if (!result.setAsDefault && isCurrentlyDefault) {
        await ref.read(presetListProvider.notifier).setDefaultPreset(null);
      }
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('已保存预设「${saved.name}」')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存预设失败：${_formatError(error)}')));
    }
  }

  Future<void> _toggleDefault(PresetDto preset, bool isDefault) async {
    try {
      await ref
          .read(presetListProvider.notifier)
          .setDefaultPreset(isDefault ? null : preset.id);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('切换默认预设失败：${_formatError(error)}')),
      );
    }
  }

  Future<void> _confirmDelete(PresetDto preset) async {
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '删除预设「${preset.name}」？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '预设将被软删除（保留同步墓碑）。已创建的对话如绑定了此预设，将在下次请求时回退至内置默认参数。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('preset_delete_confirm_button'),
              label: '删除',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !mounted) {
      return;
    }
    try {
      await ref.read(presetListProvider.notifier).removePreset(preset.id);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('删除预设失败：${_formatError(error)}')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final presetsAsync = ref.watch(presetListProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return SafeArea(
      bottom: false,
      child: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space4,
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
                  Row(
                    children: <Widget>[
                      IconButton(
                        key: const Key('presets_back_button'),
                        tooltip: '返回设置',
                        constraints: const BoxConstraints(
                          minWidth: DuskSpacing.minTouchTarget,
                          minHeight: DuskSpacing.minTouchTarget,
                        ),
                        onPressed: () => context.go(AppRoutes.settings),
                        icon: Icon(
                          Icons.arrow_back_rounded,
                          color: colors.textPrimary,
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            Text(
                              '采样与提示词预设',
                              style: DuskTypography.display(colors.textPrimary),
                            ),
                            Text(
                              '配置全局系统提示词、上下文/回复长度上限与采样超参数，新建对话将自动应用默认预设。',
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      DuskPillButton(
                        key: const Key('presets_add_button'),
                        label: '新建预设',
                        icon: Icons.add_rounded,
                        onPressed: () => _openPresetEditor(),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  switch (presetsAsync) {
                    AsyncLoading() => const Padding(
                      padding: EdgeInsets.symmetric(
                        vertical: DuskSpacing.space8,
                      ),
                      child: Center(child: CircularProgressIndicator()),
                    ),
                    AsyncError(:final error) => SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        children: <Widget>[
                          Text(
                            '加载预设失败：${_formatError(error)}',
                            style: DuskTypography.bodyCompact(
                              colors.semanticDanger,
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          DuskPillButton(
                            key: const Key('presets_retry_button'),
                            label: '重试',
                            onPressed:
                                () =>
                                    ref
                                        .read(presetListProvider.notifier)
                                        .refresh(),
                          ),
                        ],
                      ),
                    ),
                    AsyncData(:final value) when value.presets.isEmpty =>
                      SquircleCard(
                        key: const Key('presets_empty_card'),
                        borderRadius: DuskRadius.lg,
                        padding: const EdgeInsets.all(DuskSpacing.space6),
                        child: Column(
                          children: <Widget>[
                            Icon(
                              Icons.tune_rounded,
                              size: 40,
                              color: colors.brandPrimary,
                            ),
                            const SizedBox(height: DuskSpacing.space3),
                            Text(
                              '尚未创建自定义预设',
                              style: DuskTypography.title(colors.textPrimary),
                            ),
                            const SizedBox(height: DuskSpacing.space2),
                            Text(
                              '未配置预设时，对话将采用内置默认参数（上下文 32768 / 回复 1024 / Temperature 0.85 / Top-P 0.95）。你可以创建预设以调节回复风格或编写全局主系统提示词。',
                              textAlign: TextAlign.center,
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space4),
                            DuskPillButton(
                              key: const Key('presets_empty_add_button'),
                              label: '创建首个预设',
                              icon: Icons.add_rounded,
                              onPressed: () => _openPresetEditor(),
                            ),
                          ],
                        ),
                      ),
                    AsyncData(:final value) => Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: <Widget>[
                        for (final preset in value.presets) ...<Widget>[
                          _PresetCard(
                            preset: preset,
                            isDefault: preset.id == value.defaultPresetId,
                            onEdit: () => _openPresetEditor(existing: preset),
                            onToggleDefault:
                                () => _toggleDefault(
                                  preset,
                                  preset.id == value.defaultPresetId,
                                ),
                            onDelete: () => _confirmDelete(preset),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                        ],
                      ],
                    ),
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

class _PresetCard extends StatelessWidget {
  const _PresetCard({
    required this.preset,
    required this.isDefault,
    required this.onEdit,
    required this.onToggleDefault,
    required this.onDelete,
  });

  final PresetDto preset;
  final bool isDefault;
  final VoidCallback onEdit;
  final VoidCallback onToggleDefault;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final mainSystem = extractMainSystemPrompt(preset).trim();
    final sampling = preset.sampling;

    final metrics = <String>[
      '上下文 ${preset.maxContextTokens}',
      '回复 ${preset.maxResponseTokens}',
      if (sampling.temperature != null)
        'Temp ${_formatNum(sampling.temperature!)}',
      if (sampling.topP != null) 'Top-P ${_formatNum(sampling.topP!)}',
      if (sampling.topK != null) 'Top-K ${sampling.topK}',
    ];

    return SquircleCard(
      key: Key('preset_card_${preset.id}'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      borderColor: isDefault ? colors.brandPrimary : colors.borderSubtle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Wrap(
                  spacing: DuskSpacing.space2,
                  runSpacing: DuskSpacing.space1,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: <Widget>[
                    Text(
                      preset.name,
                      style: DuskTypography.title(colors.textPrimary),
                    ),
                    if (isDefault)
                      Container(
                        key: Key('preset_default_badge_${preset.id}'),
                        padding: const EdgeInsets.symmetric(
                          horizontal: DuskSpacing.space2,
                          vertical: 2,
                        ),
                        decoration: ShapeDecoration(
                          color: colors.brandTintSubtle,
                          shape: DuskRadius.pillShape(
                            side: BorderSide(color: colors.brandPrimary),
                          ),
                        ),
                        child: Text(
                          '默认',
                          style: DuskTypography.caption(colors.brandPrimary),
                        ),
                      ),
                  ],
                ),
              ),
              IconButton(
                key: Key('preset_edit_${preset.id}'),
                tooltip: '编辑预设',
                constraints: const BoxConstraints(
                  minWidth: DuskSpacing.minTouchTarget,
                  minHeight: DuskSpacing.minTouchTarget,
                ),
                onPressed: onEdit,
                icon: Icon(
                  Icons.edit_outlined,
                  size: 20,
                  color: colors.textSecondary,
                ),
              ),
              IconButton(
                key: Key('preset_delete_${preset.id}'),
                tooltip: '删除预设',
                constraints: const BoxConstraints(
                  minWidth: DuskSpacing.minTouchTarget,
                  minHeight: DuskSpacing.minTouchTarget,
                ),
                onPressed: onDelete,
                icon: Icon(
                  Icons.delete_outline_rounded,
                  size: 20,
                  color: colors.semanticDanger,
                ),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space2),
          Text(
            metrics.join(' · '),
            style: DuskTypography.mono(colors.textSecondary),
          ),
          if (mainSystem.isNotEmpty) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              mainSystem,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
          ],
          const SizedBox(height: DuskSpacing.space3),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              DuskPillButton(
                key: Key('preset_set_default_${preset.id}'),
                label: isDefault ? '取消默认' : '设为新对话默认',
                icon:
                    isDefault ? Icons.star_rounded : Icons.star_outline_rounded,
                variant:
                    isDefault
                        ? DuskPillButtonVariant.subtle
                        : DuskPillButtonVariant.secondary,
                onPressed: onToggleDefault,
              ),
            ],
          ),
        ],
      ),
    );
  }

  static String _formatNum(double value) {
    final fixed = value.toStringAsFixed(2);
    return fixed
        .replaceFirst(RegExp(r'0+$'), '')
        .replaceFirst(RegExp(r'\.$'), '');
  }
}

class _PresetEditorResult {
  const _PresetEditorResult({required this.dto, required this.setAsDefault});

  final PresetDto dto;
  final bool setAsDefault;
}

class _PresetEditorDialog extends StatefulWidget {
  const _PresetEditorDialog({this.initial, required this.initialSetAsDefault});

  final PresetDto? initial;
  final bool initialSetAsDefault;

  @override
  State<_PresetEditorDialog> createState() => _PresetEditorDialogState();
}

class _PresetEditorDialogState extends State<_PresetEditorDialog> {
  late final TextEditingController _nameController;
  late final TextEditingController _mainSystemController;
  late final TextEditingController _maxContextController;
  late final TextEditingController _maxResponseController;
  late final TextEditingController _temperatureController;
  late final TextEditingController _topPController;
  late final TextEditingController _topKController;
  late final TextEditingController _freqPenaltyController;
  late final TextEditingController _presPenaltyController;
  late final TextEditingController _stopsController;
  late bool _setAsDefault;
  String? _validationError;

  @override
  void initState() {
    super.initState();
    final init = widget.initial;
    final sampling = init?.sampling;
    _nameController = TextEditingController(text: init?.name ?? '');
    _mainSystemController = TextEditingController(
      text: init == null ? '' : extractMainSystemPrompt(init),
    );
    _maxContextController = TextEditingController(
      text: (init?.maxContextTokens ?? 32768).toString(),
    );
    _maxResponseController = TextEditingController(
      text: (init?.maxResponseTokens ?? 1024).toString(),
    );
    final isNew = init == null;
    _temperatureController = TextEditingController(
      text: isNew ? '0.85' : (sampling?.temperature?.toString() ?? ''),
    );
    _topPController = TextEditingController(
      text: isNew ? '0.95' : (sampling?.topP?.toString() ?? ''),
    );
    _topKController = TextEditingController(
      text: sampling?.topK?.toString() ?? '',
    );
    _freqPenaltyController = TextEditingController(
      text: isNew ? '0.0' : (sampling?.frequencyPenalty?.toString() ?? ''),
    );
    _presPenaltyController = TextEditingController(
      text: isNew ? '0.0' : (sampling?.presencePenalty?.toString() ?? ''),
    );
    _stopsController = TextEditingController(
      text: (sampling?.stopSequences ?? const <String>[]).join('\n'),
    );
    _setAsDefault = widget.initialSetAsDefault;
  }

  @override
  void dispose() {
    _nameController.dispose();
    _mainSystemController.dispose();
    _maxContextController.dispose();
    _maxResponseController.dispose();
    _temperatureController.dispose();
    _topPController.dispose();
    _topKController.dispose();
    _freqPenaltyController.dispose();
    _presPenaltyController.dispose();
    _stopsController.dispose();
    super.dispose();
  }

  double? _parseOptionalFiniteDouble(
    String raw,
    String label,
    List<String> errors,
  ) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final parsed = double.tryParse(trimmed);
    if (parsed == null || !parsed.isFinite) {
      errors.add('$label 必须是有效数字');
      return null;
    }
    return parsed;
  }

  int? _parseOptionalU32(String raw, String label, List<String> errors) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      return null;
    }
    final parsed = int.tryParse(trimmed);
    if (parsed == null || parsed < 0 || parsed > _kMaxU32) {
      errors.add('$label 必须为 0–$_kMaxU32 之间的整数');
      return null;
    }
    return parsed;
  }

  void _submit() {
    final errors = <String>[];
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      errors.add('预设名称不能为空');
    }

    final maxContext = int.tryParse(_maxContextController.text.trim());
    final maxResponse = int.tryParse(_maxResponseController.text.trim());
    if (maxContext == null || maxContext <= 0 || maxContext > _kMaxU32) {
      errors.add('最大上下文 Token 必须为正整数');
    }
    if (maxResponse == null || maxResponse <= 0 || maxResponse > _kMaxU32) {
      errors.add('最大回复 Token 必须为正整数');
    }
    if (maxContext != null &&
        maxResponse != null &&
        maxResponse >= maxContext) {
      errors.add('最大回复 Token 必须小于最大上下文 Token');
    }

    final temperature = _parseOptionalFiniteDouble(
      _temperatureController.text,
      'Temperature',
      errors,
    );
    final topP = _parseOptionalFiniteDouble(
      _topPController.text,
      'Top-P',
      errors,
    );
    final topK = _parseOptionalU32(_topKController.text, 'Top-K', errors);
    final freqPenalty = _parseOptionalFiniteDouble(
      _freqPenaltyController.text,
      'Frequency Penalty',
      errors,
    );
    final presPenalty = _parseOptionalFiniteDouble(
      _presPenaltyController.text,
      'Presence Penalty',
      errors,
    );

    if (errors.isNotEmpty) {
      setState(() => _validationError = errors.first);
      return;
    }

    final stops =
        _stopsController.text
            .split('\n')
            .map((line) => line.trim())
            .where((line) => line.isNotEmpty)
            .toList();

    final init = widget.initial;
    final nextPromptOrder = applyMainSystemPrompt(
      init?.promptOrder ?? const <PromptOrderItemDto>[],
      _mainSystemController.text,
    );

    final dto = PresetDto(
      id: init?.id ?? '',
      name: name,
      providerProfileRef: init?.providerProfileRef ?? '',
      modelId: init?.modelId ?? '',
      maxContextTokens: maxContext!,
      maxResponseTokens: maxResponse!,
      sampling: SamplingParamsDto(
        temperature: temperature,
        topP: topP,
        topK: topK,
        minP: init?.sampling.minP,
        frequencyPenalty: freqPenalty,
        presencePenalty: presPenalty,
        repetitionPenalty: init?.sampling.repetitionPenalty,
        stopSequences: stops,
      ),
      promptOrder: nextPromptOrder,
      extensionsJson: init?.extensionsJson ?? '{}',
      updatedAt: init?.updatedAt ?? '',
    );

    Navigator.of(
      context,
    ).pop(_PresetEditorResult(dto: dto, setAsDefault: _setAsDefault));
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return AlertDialog(
      key: const Key('preset_editor_dialog'),
      backgroundColor: colors.surfaceElevated1,
      scrollable: true,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        widget.initial == null ? '新建预设' : '编辑预设',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 460),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            TextField(
              key: const Key('preset_name_input'),
              controller: _nameController,
              decoration: const InputDecoration(
                labelText: '预设名称',
                hintText: '例如：暮光叙事 / 稳定低温度',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_main_system_input'),
              controller: _mainSystemController,
              minLines: 3,
              maxLines: 6,
              decoration: const InputDecoration(
                labelText: '主系统提示词（main_system，支持 {{char}}/{{user}} 等宏）',
                hintText: '留空则仅使用角色卡自身系统提示词与设定',
                alignLabelWithHint: true,
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('preset_max_context_input'),
                    controller: _maxContextController,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(
                      labelText: '最大上下文 Tokens',
                    ),
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: TextField(
                    key: const Key('preset_max_response_input'),
                    controller: _maxResponseController,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(labelText: '最大回复 Tokens'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: DuskSpacing.space3),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('preset_temperature_input'),
                    controller: _temperatureController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Temperature',
                      hintText: '留空用默认',
                    ),
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: TextField(
                    key: const Key('preset_top_p_input'),
                    controller: _topPController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Top-P',
                      hintText: '留空用默认',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_top_k_input'),
              controller: _topKController,
              keyboardType: TextInputType.number,
              decoration: const InputDecoration(
                labelText: 'Top-K（可选）',
                hintText: '留空交由模型端默认',
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('preset_freq_penalty_input'),
                    controller: _freqPenaltyController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                      signed: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Frequency Penalty',
                    ),
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: TextField(
                    key: const Key('preset_pres_penalty_input'),
                    controller: _presPenaltyController,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                      signed: true,
                    ),
                    decoration: const InputDecoration(
                      labelText: 'Presence Penalty',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              key: const Key('preset_stops_input'),
              controller: _stopsController,
              minLines: 1,
              maxLines: 3,
              decoration: const InputDecoration(
                labelText: '停止词（每行一条，可选）',
                alignLabelWithHint: true,
              ),
            ),
            const SizedBox(height: DuskSpacing.space2),
            SwitchListTile.adaptive(
              key: const Key('preset_default_switch'),
              contentPadding: EdgeInsets.zero,
              title: Text(
                '设为新对话默认预设',
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              value: _setAsDefault,
              onChanged: (v) => setState(() => _setAsDefault = v),
            ),
            if (_validationError != null) ...<Widget>[
              const SizedBox(height: DuskSpacing.space2),
              Text(
                _validationError!,
                key: const Key('preset_validation_error'),
                style: DuskTypography.caption(colors.semanticDanger),
              ),
            ],
          ],
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('preset_save_button'),
          label: '保存',
          onPressed: _submit,
        ),
      ],
    );
  }
}

String _formatError(Object error) {
  if (error is DuskError) {
    return error.detail.isNotEmpty ? error.detail : error.messageKey;
  }
  return error.toString();
}
