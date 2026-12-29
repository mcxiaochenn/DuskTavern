import 'dart:math' as math;

import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';

/// Heavy frosted-glass modal bottom sheet (`GlassTier.heavy`) for editing the
/// per-chat Author's Note and inspecting session Prompt/World Info diagnostics.
class AuthorNoteSheet extends StatefulWidget {
  const AuthorNoteSheet({
    super.key,
    required this.initialNote,
    required this.quality,
    required this.session,
    required this.activeProvider,
    required this.onSave,
    required this.onSwitchBranch,
  });

  final AuthorNoteDto initialNote;
  final GlassQuality quality;
  final ChatSessionState session;
  final ProviderProfile? activeProvider;
  final Future<void> Function(AuthorNoteDto note) onSave;
  final Future<void> Function(String leafMsgId) onSwitchBranch;

  @override
  State<AuthorNoteSheet> createState() => _AuthorNoteSheetState();
}

class _AuthorNoteSheetState extends State<AuthorNoteSheet> {
  late final TextEditingController _contentController;
  late final TextEditingController _depthController;
  late MessageRoleDto _role;
  late bool _enabled;
  String? _validationError;
  bool _isSaving = false;

  @override
  void initState() {
    super.initState();
    _contentController = TextEditingController(
      text: widget.initialNote.content,
    );
    _depthController = TextEditingController(
      text: widget.initialNote.depth.toString(),
    );
    _role = widget.initialNote.role;
    _enabled = widget.initialNote.enabled;
  }

  @override
  void dispose() {
    _contentController.dispose();
    _depthController.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_isSaving) {
      return;
    }
    final parsedDepth = int.tryParse(_depthController.text.trim());
    if (parsedDepth == null || parsedDepth < 0 || parsedDepth > 10000) {
      setState(() {
        _validationError = '插入位置必须为 0 到 10000 之间的整数。';
      });
      return;
    }

    setState(() {
      _validationError = null;
      _isSaving = true;
    });

    try {
      await widget.onSave(
        AuthorNoteDto(
          content: _contentController.text,
          depth: parsedDepth,
          role: _role,
          enabled: _enabled,
        ),
      );
      if (mounted) {
        Navigator.of(context).pop(true);
      }
    } catch (error) {
      DuskDiagnosticLog.record(
        DuskDiagnosticEntry(
          timestamp: DateTime.now(),
          category: 'chat',
          action: 'save_author_note',
          detail: error.toString(),
          outcome: 'error',
          errorCode: error is DuskError ? error.code.name : null,
        ),
      );
      if (mounted) {
        final detail =
            error is DuskError
                ? formatChatError(error)
                : formatUserFriendlyError(error, fallback: '保存作者注释失败，请稍后重试。');
        setState(() {
          _validationError = '保存作者注释失败：$detail';
          _isSaving = false;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bottomInset = MediaQuery.viewInsetsOf(context).bottom;
    final bottomSafe = MediaQuery.paddingOf(context).bottom;
    final bottomClearance = math.max(bottomInset, bottomSafe);
    final leafBranches = widget.session.allLeafBranches();
    final showBranches = widget.session.hasRecoverableBranches;

    return Padding(
      padding: EdgeInsets.fromLTRB(
        DuskSpacing.space3,
        DuskSpacing.space4,
        DuskSpacing.space3,
        DuskSpacing.space3 + bottomClearance,
      ),
      child: Center(
        heightFactor: 1,
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: DuskSpacing.maxReadingWidth,
          ),
          child: DuskGlassSurface(
            key: const Key('author_note_glass_sheet'),
            tier: GlassTier.heavy,
            quality: widget.quality,
            borderRadius: DuskRadius.xl,
            padding: const EdgeInsets.all(DuskSpacing.space5),
            child: Material(
              type: MaterialType.transparency,
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    Row(
                      children: <Widget>[
                        Expanded(
                          child: Text(
                            '作者注释与会话设置',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                        ),
                        IconButton(
                          key: const Key('author_note_close_button'),
                          tooltip: '关闭',
                          constraints: const BoxConstraints(
                            minWidth: DuskSpacing.minTouchTarget,
                            minHeight: DuskSpacing.minTouchTarget,
                          ),
                          onPressed: () => Navigator.of(context).pop(false),
                          icon: Icon(
                            Icons.close_rounded,
                            color: colors.textSecondary,
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    SwitchListTile(
                      key: const Key('author_note_enabled_switch'),
                      contentPadding: EdgeInsets.zero,
                      value: _enabled,
                      onChanged: (value) => setState(() => _enabled = value),
                      title: Text(
                        '启用作者注释',
                        style: DuskTypography.subtitle(colors.textPrimary),
                      ),
                      subtitle: Text(
                        '在对话中悄悄补充剧情提示，引导角色接下来的风格。',
                        style: DuskTypography.caption(colors.textSecondary),
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    TextField(
                      key: const Key('author_note_content_field'),
                      controller: _contentController,
                      minLines: 3,
                      maxLines: 6,
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                      decoration: InputDecoration(
                        labelText: '注释内容',
                        labelStyle: DuskTypography.caption(
                          colors.textSecondary,
                        ),
                        filled: true,
                        fillColor: colors.surfaceElevated1,
                        border: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(DuskRadius.sm),
                          borderSide: BorderSide(color: colors.borderSubtle),
                        ),
                      ),
                    ),
                    const SizedBox(height: DuskSpacing.space3),
                    Row(
                      children: <Widget>[
                        Expanded(
                          child: TextField(
                            key: const Key('author_note_depth_field'),
                            controller: _depthController,
                            keyboardType: TextInputType.number,
                            style: DuskTypography.mono(colors.textPrimary),
                            decoration: InputDecoration(
                              labelText: '插入位置（距最新消息数）',
                              labelStyle: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                              filled: true,
                              fillColor: colors.surfaceElevated1,
                              border: OutlineInputBorder(
                                borderRadius: BorderRadius.circular(
                                  DuskRadius.sm,
                                ),
                                borderSide: BorderSide(
                                  color: colors.borderSubtle,
                                ),
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(width: DuskSpacing.space3),
                        Expanded(
                          child: DropdownButtonFormField<MessageRoleDto>(
                            key: const Key('author_note_role_dropdown'),
                            initialValue: _role,
                            decoration: InputDecoration(
                              labelText: '注入角色',
                              labelStyle: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                              filled: true,
                              fillColor: colors.surfaceElevated1,
                              border: OutlineInputBorder(
                                borderRadius: BorderRadius.circular(
                                  DuskRadius.sm,
                                ),
                                borderSide: BorderSide(
                                  color: colors.borderSubtle,
                                ),
                              ),
                            ),
                            dropdownColor: colors.surfaceElevated3,
                            style: DuskTypography.bodyCompact(
                              colors.textPrimary,
                            ),
                            items: const <DropdownMenuItem<MessageRoleDto>>[
                              DropdownMenuItem(
                                value: MessageRoleDto.system,
                                child: Text('System'),
                              ),
                              DropdownMenuItem(
                                value: MessageRoleDto.user,
                                child: Text('User'),
                              ),
                              DropdownMenuItem(
                                value: MessageRoleDto.assistant,
                                child: Text('Assistant'),
                              ),
                            ],
                            onChanged: (value) {
                              if (value != null) {
                                setState(() => _role = value);
                              }
                            },
                          ),
                        ),
                      ],
                    ),
                    if (_validationError != null) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space2),
                      Text(
                        _validationError!,
                        key: const Key('author_note_validation_error'),
                        style: DuskTypography.caption(colors.semanticDanger),
                      ),
                    ],
                    const SizedBox(height: DuskSpacing.space4),
                    _SessionDiagnosticsCard(
                      session: widget.session,
                      activeProvider: widget.activeProvider,
                    ),
                    if (showBranches) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space4),
                      Text(
                        '会话分支（${leafBranches.length}）',
                        style: DuskTypography.subtitle(colors.textPrimary),
                      ),
                      const SizedBox(height: DuskSpacing.space2),
                      for (var i = 0; i < leafBranches.length; i++)
                        Padding(
                          padding: const EdgeInsets.only(
                            bottom: DuskSpacing.space2,
                          ),
                          child: _BranchLeafTile(
                            index: i,
                            option: leafBranches[i],
                            disabled: widget.session.isStreaming,
                            onSelect: () async {
                              await widget.onSwitchBranch(
                                leafBranches[i].leafMsgId,
                              );
                              if (context.mounted) {
                                Navigator.of(context).pop(false);
                              }
                            },
                          ),
                        ),
                    ],
                    const SizedBox(height: DuskSpacing.space4),
                    Row(
                      mainAxisAlignment: MainAxisAlignment.end,
                      children: <Widget>[
                        DuskPillButton(
                          label: '取消',
                          variant: DuskPillButtonVariant.subtle,
                          onPressed:
                              _isSaving
                                  ? null
                                  : () => Navigator.of(context).pop(false),
                        ),
                        const SizedBox(width: DuskSpacing.space2),
                        DuskPillButton(
                          key: const Key('author_note_save_button'),
                          label: '保存注释',
                          icon: Icons.check_rounded,
                          isLoading: _isSaving,
                          onPressed: _submit,
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _SessionDiagnosticsCard extends StatelessWidget {
  const _SessionDiagnosticsCard({
    required this.session,
    required this.activeProvider,
  });

  final ChatSessionState session;
  final ProviderProfile? activeProvider;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final providerText =
        activeProvider == null
            ? '未配置'
            : '${activeProvider!.name} (${activeProvider!.defaultModelId})';

    return DecoratedBox(
      decoration: ShapeDecoration(
        color: colors.surfaceElevated1,
        shape: DuskRadius.squircle(
          DuskRadius.md,
          side: BorderSide(color: colors.borderSubtle),
        ),
      ),
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space3),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('会话上下文概览', style: DuskTypography.subtitle(colors.textPrimary)),
            const SizedBox(height: DuskSpacing.space2),
            _DiagRow(label: '当前模型', value: providerText),
            _DiagRow(
              label: '当前路径消息数',
              value: '${session.activePathMessages.length}',
            ),
            if (session.lastEstimatedPromptTokens != null)
              _DiagRow(
                label: '预估上下文消耗',
                value: '${session.lastEstimatedPromptTokens}',
              ),
            if (session.lastPromptTokens != null ||
                session.lastCompletionTokens != null)
              _DiagRow(
                label: '上次用量（输入 / 输出）',
                value:
                    '${session.lastPromptTokens ?? '-'} / ${session.lastCompletionTokens ?? '-'}',
              ),
            if (session.activatedWorldInfoUids.isNotEmpty)
              _DiagRow(
                label: '命中世界书条目',
                value: '${session.activatedWorldInfoUids.length} 条',
              ),
          ],
        ),
      ),
    );
  }
}

class _DiagRow extends StatelessWidget {
  const _DiagRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 2),
      child: Row(
        children: <Widget>[
          Text(label, style: DuskTypography.caption(colors.textSecondary)),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Text(
              value,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              textAlign: TextAlign.end,
              style: DuskTypography.mono(colors.textPrimary),
            ),
          ),
        ],
      ),
    );
  }
}

class _BranchLeafTile extends StatelessWidget {
  const _BranchLeafTile({
    required this.index,
    required this.option,
    required this.disabled,
    required this.onSelect,
  });

  final int index;
  final ChatBranchOption option;
  final bool disabled;
  final VoidCallback onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final shape = DuskRadius.squircle(
      DuskRadius.sm,
      side: BorderSide(
        color: option.isActive ? colors.brandPrimary : colors.borderSubtle,
      ),
    );

    return Material(
      color:
          option.isActive
              ? Color.alphaBlend(
                colors.brandTintSubtle,
                colors.surfaceElevated2,
              )
              : colors.surfaceElevated1,
      shape: shape,
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        key: Key('sheet_branch_leaf_${option.leafMsgId}'),
        customBorder: shape,
        onTap: disabled || option.isActive ? null : onSelect,
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: DuskSpacing.minTouchTarget,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space3,
              vertical: DuskSpacing.space2,
            ),
            child: Row(
              children: <Widget>[
                Icon(
                  option.isActive
                      ? Icons.radio_button_checked_rounded
                      : Icons.call_split_rounded,
                  size: 18,
                  color:
                      option.isActive ? colors.brandPrimary : colors.textMuted,
                ),
                const SizedBox(width: DuskSpacing.space2),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        '分支 ${index + 1} · ${option.speakerName}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: DuskTypography.caption(colors.textPrimary),
                      ),
                      if (option.preview.isNotEmpty)
                        Text(
                          option.preview,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: DuskTypography.caption(colors.textSecondary),
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
