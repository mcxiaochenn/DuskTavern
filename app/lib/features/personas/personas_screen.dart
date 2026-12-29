import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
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

/// User Persona management screen under `/settings/personas`.
class PersonasScreen extends ConsumerStatefulWidget {
  const PersonasScreen({super.key});

  @override
  ConsumerState<PersonasScreen> createState() => _PersonasScreenState();
}

class _PersonasScreenState extends ConsumerState<PersonasScreen> {
  Future<void> _openPersonaEditor({PersonaDto? existing}) async {
    final currentList = switch (ref.read(personaListProvider)) {
      AsyncData(:final value) => value,
      _ => const <PersonaDto>[],
    };
    final saved = await showDialog<PersonaDto>(
      context: context,
      builder:
          (dialogContext) => _PersonaEditorDialog(
            initial: existing,
            defaultWhenNew: currentList.isEmpty,
          ),
    );
    if (saved == null || !mounted) {
      return;
    }
    try {
      await ref.read(personaListProvider.notifier).savePersona(saved);
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('已保存人设「${saved.name}」')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存失败：${_formatError(error)}')));
    }
  }

  Future<void> _setDefault(PersonaDto persona) async {
    try {
      await ref.read(personaListProvider.notifier).setDefaultPersona(persona);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('切换默认人设失败：${_formatError(error)}')),
      );
    }
  }

  Future<void> _confirmDelete(PersonaDto persona) async {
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
            '删除人设「${persona.name}」？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '删除后该人设将从列表中移除。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('persona_delete_confirm_button'),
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
      await ref.read(personaListProvider.notifier).removePersona(persona.id);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('删除失败：${_formatError(error)}')));
    }
  }

  String _formatError(Object error) {
    DuskDiagnosticLog.record(
      DuskDiagnosticEntry(
        timestamp: DateTime.now(),
        category: 'ui',
        action: 'personas_error',
        outcome: 'error',
        detail: error.toString(),
        errorCode: error is DuskError ? error.code.name : null,
      ),
    );
    return formatUserFriendlyError(error, fallback: '操作失败，请稍后重试。');
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final personasAsync = ref.watch(personaListProvider);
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
                        key: const Key('personas_back_button'),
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
                        child: Text(
                          '用户人设管理',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                      ),
                      DuskPillButton(
                        key: const Key('persona_create_button'),
                        label: '新建人设',
                        icon: Icons.add_rounded,
                        onPressed: () => _openPersonaEditor(),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  Padding(
                    padding: const EdgeInsets.only(left: DuskSpacing.space2),
                    child: Text(
                      '设置你在对话里的称呼和自我介绍。',
                      style: DuskTypography.bodyCompact(colors.textSecondary),
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  ..._buildBody(colors: colors, personasAsync: personasAsync),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  List<Widget> _buildBody({
    required DuskThemeColors colors,
    required AsyncValue<List<PersonaDto>> personasAsync,
  }) {
    if (personasAsync.isLoading && !personasAsync.hasValue) {
      return const <Widget>[
        Padding(
          padding: EdgeInsets.symmetric(vertical: DuskSpacing.space8),
          child: Center(child: CircularProgressIndicator()),
        ),
      ];
    }
    if (personasAsync.hasError && !personasAsync.hasValue) {
      return <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                '加载人设失败',
                style: DuskTypography.title(colors.semanticDanger),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                _formatError(personasAsync.error!),
                style: DuskTypography.mono(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space4),
              DuskPillButton(
                label: '重试',
                icon: Icons.refresh,
                variant: DuskPillButtonVariant.secondary,
                onPressed:
                    () => ref.read(personaListProvider.notifier).refresh(),
              ),
            ],
          ),
        ),
      ];
    }

    final personas = switch (personasAsync) {
      AsyncData(:final value) => value,
      _ => const <PersonaDto>[],
    };

    if (personas.isEmpty) {
      return <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space6),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Text('暂无用户人设', style: DuskTypography.title(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '创建一个默认人设后，新对话将自动代入你的名称与身份背景。',
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space4),
              DuskPillButton(
                label: '创建默认人设',
                icon: Icons.person_add_alt_1_outlined,
                onPressed: () => _openPersonaEditor(),
              ),
            ],
          ),
        ),
      ];
    }

    return <Widget>[
      for (final persona in personas) ...<Widget>[
        SquircleCard(
          key: Key('persona_card_${persona.id}'),
          borderRadius: DuskRadius.md,
          padding: const EdgeInsets.all(DuskSpacing.space4),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Row(
                children: <Widget>[
                  Expanded(
                    child: Wrap(
                      crossAxisAlignment: WrapCrossAlignment.center,
                      spacing: DuskSpacing.space2,
                      children: <Widget>[
                        Text(
                          persona.name,
                          style: DuskTypography.subtitle(colors.textPrimary),
                        ),
                        if (persona.isDefault)
                          DecoratedBox(
                            decoration: ShapeDecoration(
                              color: Color.alphaBlend(
                                colors.semanticSuccessTint,
                                colors.surfaceElevated2,
                              ),
                              shape: DuskRadius.pillShape(),
                            ),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(
                                horizontal: DuskSpacing.space2,
                                vertical: 2,
                              ),
                              child: Text(
                                '默认',
                                style: DuskTypography.caption(
                                  colors.semanticSuccess,
                                ),
                              ),
                            ),
                          ),
                      ],
                    ),
                  ),
                  Text(
                    _injectionLabel(
                      persona.injectionPosition,
                      persona.injectionDepth,
                    ),
                    style: DuskTypography.caption(colors.textMuted),
                  ),
                ],
              ),
              if (persona.description.trim().isNotEmpty) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                Text(
                  persona.description,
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
                  if (!persona.isDefault)
                    DuskPillButton(
                      key: Key('persona_set_default_${persona.id}'),
                      label: '设为默认',
                      variant: DuskPillButtonVariant.subtle,
                      onPressed: () => _setDefault(persona),
                    ),
                  DuskPillButton(
                    key: Key('persona_edit_${persona.id}'),
                    label: '编辑',
                    variant: DuskPillButtonVariant.secondary,
                    onPressed: () => _openPersonaEditor(existing: persona),
                  ),
                  DuskPillButton(
                    key: Key('persona_delete_${persona.id}'),
                    label: '删除',
                    variant: DuskPillButtonVariant.danger,
                    onPressed: () => _confirmDelete(persona),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
      ],
    ];
  }
}

class _PersonaEditorDialog extends StatefulWidget {
  const _PersonaEditorDialog({this.initial, required this.defaultWhenNew});

  final PersonaDto? initial;
  final bool defaultWhenNew;

  @override
  State<_PersonaEditorDialog> createState() => _PersonaEditorDialogState();
}

class _PersonaEditorDialogState extends State<_PersonaEditorDialog> {
  late final TextEditingController _nameController;
  late final TextEditingController _descController;
  late final TextEditingController _depthController;
  late PersonaInjectionPositionDto _position;
  late bool _isDefault;
  String? _nameError;
  String? _depthError;

  @override
  void initState() {
    super.initState();
    final p = widget.initial;
    _nameController = TextEditingController(text: p?.name ?? '');
    _descController = TextEditingController(text: p?.description ?? '');
    _depthController = TextEditingController(
      text: (p?.injectionDepth ?? 2).toString(),
    );
    _position = p?.injectionPosition ?? PersonaInjectionPositionDto.inPrompt;
    _isDefault = p?.isDefault ?? widget.defaultWhenNew;
  }

  @override
  void dispose() {
    _nameController.dispose();
    _descController.dispose();
    _depthController.dispose();
    super.dispose();
  }

  void _submit() {
    final name = _nameController.text.trim();
    String? nameError;
    if (name.isEmpty) {
      nameError = '人设名称不能为空';
    }
    final depth = int.tryParse(_depthController.text.trim());
    String? depthError;
    if (_position == PersonaInjectionPositionDto.atDepth &&
        (depth == null || depth < 0 || depth > _kMaxU32)) {
      depthError = '插入位置必须为有效非负整数';
    }
    if (nameError != null || depthError != null) {
      setState(() {
        _nameError = nameError;
        _depthError = depthError;
      });
      return;
    }

    final resolvedDepth =
        depth != null && depth >= 0 && depth <= _kMaxU32 ? depth : 2;
    final prev = widget.initial;
    Navigator.of(context).pop(
      PersonaDto(
        id: prev?.id ?? '',
        name: name,
        avatarBlob: prev?.avatarBlob,
        description: _descController.text.trim(),
        injectionPosition: _position,
        injectionDepth: resolvedDepth,
        isDefault: _isDefault,
        updatedAt: prev?.updatedAt ?? '',
      ),
    );
  }

  InputDecoration _inputDecoration(
    DuskThemeColors colors,
    String label, {
    String? errorText,
  }) {
    return InputDecoration(
      labelText: label,
      labelStyle: DuskTypography.caption(colors.textSecondary),
      errorText: errorText,
      filled: true,
      fillColor: colors.surfaceElevated2,
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.borderSubtle),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.borderSubtle),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(DuskRadius.sm),
        borderSide: BorderSide(color: colors.brandPrimary, width: 1.5),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return AlertDialog(
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        widget.initial == null ? '新建用户人设' : '编辑用户人设',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: SizedBox(
        width: 460,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              TextField(
                key: const Key('persona_name_field'),
                controller: _nameController,
                autofocus: true,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _inputDecoration(
                  colors,
                  '你的称呼',
                  errorText: _nameError,
                ),
              ),
              const SizedBox(height: DuskSpacing.space3),
              TextField(
                key: const Key('persona_desc_field'),
                controller: _descController,
                maxLines: 4,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _inputDecoration(colors, '自我介绍'),
              ),
              const SizedBox(height: DuskSpacing.space3),
              DropdownButtonFormField<PersonaInjectionPositionDto>(
                key: const Key('persona_position_dropdown'),
                initialValue: _position,
                dropdownColor: colors.surfaceElevated2,
                decoration: _inputDecoration(colors, '注入位置'),
                items: <DropdownMenuItem<PersonaInjectionPositionDto>>[
                  for (final pos in PersonaInjectionPositionDto.values)
                    DropdownMenuItem<PersonaInjectionPositionDto>(
                      value: pos,
                      child: Text(
                        _positionLabel(pos),
                        style: DuskTypography.bodyCompact(colors.textPrimary),
                      ),
                    ),
                ],
                onChanged: (v) {
                  if (v != null) {
                    setState(() {
                      _position = v;
                      _depthError = null;
                    });
                  }
                },
              ),
              if (_position == PersonaInjectionPositionDto.atDepth) ...<Widget>[
                const SizedBox(height: DuskSpacing.space3),
                TextField(
                  key: const Key('persona_depth_field'),
                  controller: _depthController,
                  keyboardType: TextInputType.number,
                  style: DuskTypography.mono(colors.textPrimary),
                  decoration: _inputDecoration(
                    colors,
                    '插入位置（距最新消息数）',
                    errorText: _depthError,
                  ),
                ),
              ],
              const SizedBox(height: DuskSpacing.space2),
              SwitchListTile(
                key: const Key('persona_default_switch'),
                contentPadding: EdgeInsets.zero,
                value: _isDefault,
                onChanged: (v) => setState(() => _isDefault = v),
                title: Text(
                  '设为默认人设',
                  style: DuskTypography.bodyCompact(colors.textPrimary),
                ),
              ),
            ],
          ),
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('persona_save_button'),
          label: '保存',
          variant: DuskPillButtonVariant.primary,
          onPressed: _submit,
        ),
      ],
    );
  }
}

String _positionLabel(PersonaInjectionPositionDto pos) {
  return switch (pos) {
    PersonaInjectionPositionDto.inPrompt => '默认人设位置',
    PersonaInjectionPositionDto.atDepth => '插入到对话历史中',
    PersonaInjectionPositionDto.topOfPrompt => '放在设定最前面',
    PersonaInjectionPositionDto.bottomOfPrompt => '放在设定最后面',
  };
}

String _injectionLabel(PersonaInjectionPositionDto pos, int depth) {
  if (pos == PersonaInjectionPositionDto.atDepth) {
    return '深度 @$depth';
  }
  return _positionLabel(pos);
}
