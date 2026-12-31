import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

const int _kMaxU32 = 0xFFFFFFFF;
const int _kMinI32 = -0x80000000;
const int _kMaxI32 = 0x7FFFFFFF;

/// Editor for a single World Info book and its trigger entries.
class WorldInfoEditorScreen extends ConsumerStatefulWidget {
  const WorldInfoEditorScreen({super.key, required this.bookId});

  final String bookId;

  @override
  ConsumerState<WorldInfoEditorScreen> createState() =>
      _WorldInfoEditorScreenState();
}

class _WorldInfoEditorScreenState extends ConsumerState<WorldInfoEditorScreen> {
  final TextEditingController _nameController = TextEditingController();
  final TextEditingController _descController = TextEditingController();
  final TextEditingController _scanDepthController = TextEditingController();
  final TextEditingController _tokenBudgetController = TextEditingController();

  WorldInfoDto? _loadedSource;
  List<WorldInfoEntryDto> _entries = <WorldInfoEntryDto>[];
  bool _recursiveScanning = false;
  int _maxRecursionSteps = 3;
  bool _dirty = false;
  bool _isSaving = false;

  /// Steps shown by the slider and its label.
  ///
  /// A stored `0` disables recursion in the engine, so the value is only
  /// clamped for display; saving an untouched book keeps the original number.
  int get _displayRecursionSteps => _maxRecursionSteps.clamp(1, 10);

  @override
  void initState() {
    super.initState();
    final initial = ref.read(worldInfoDetailProvider(widget.bookId));
    if (initial case AsyncData(:final value)) {
      _applyBookToControllers(value);
    }
  }

  @override
  void didUpdateWidget(covariant WorldInfoEditorScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.bookId != widget.bookId) {
      _loadedSource = null;
      _entries = <WorldInfoEntryDto>[];
      _dirty = false;
      final current = ref.read(worldInfoDetailProvider(widget.bookId));
      if (current case AsyncData(:final value)) {
        _applyBookToControllers(value);
      }
    }
  }

  @override
  void dispose() {
    _nameController.dispose();
    _descController.dispose();
    _scanDepthController.dispose();
    _tokenBudgetController.dispose();
    super.dispose();
  }

  void _applyBookToControllers(WorldInfoDto book) {
    if (_loadedSource != null && _loadedSource!.id == book.id) {
      if (_dirty || _loadedSource!.updatedAt == book.updatedAt) {
        return;
      }
    }
    _loadedSource = book;
    _nameController.text = book.name;
    _descController.text = book.description;
    _scanDepthController.text = book.scanDepth.toString();
    _tokenBudgetController.text = book.tokenBudget.toString();
    _recursiveScanning = book.recursiveScanning;
    _maxRecursionSteps = book.maxRecursionSteps;
    _entries = List<WorldInfoEntryDto>.from(book.entries);
    _dirty = false;
  }

  Future<bool> _confirmDiscardIfDirty() async {
    if (!_dirty) {
      return true;
    }
    final colors = DuskThemeColors.of(context);
    final discard = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('wi_unsaved_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '放弃未保存的修改？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '当前世界书存在尚未保存的更改，离开后这些修改将丢失。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              key: const Key('wi_unsaved_keep_editing_button'),
              label: '继续编辑',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('wi_discard_confirm_button'),
              label: '放弃修改',
              variant: DuskPillButtonVariant.danger,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
    return discard == true;
  }

  Future<void> _handleBackNavigation() async {
    final allow = await _confirmDiscardIfDirty();
    if (!allow || !mounted) {
      return;
    }
    context.go(AppRoutes.worldInfo);
  }

  Future<void> _saveBook() async {
    final source = _loadedSource;
    if (source == null || _isSaving) {
      return;
    }
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('世界书名称不能为空')));
      return;
    }
    final scanDepth = int.tryParse(_scanDepthController.text.trim());
    final tokenBudget = int.tryParse(_tokenBudgetController.text.trim());
    if (scanDepth == null || scanDepth < 0 || scanDepth > _kMaxU32) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('扫描深度请填写 0 或正整数，数值过大时请调小。')));
      return;
    }
    if (tokenBudget == null || tokenBudget < 0 || tokenBudget > _kMaxU32) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Token 预算请填写 0 或正整数，数值过大时请调小。')),
      );
      return;
    }

    setState(() => _isSaving = true);
    try {
      final saved = await ref
          .read(worldInfoListProvider.notifier)
          .saveBook(
            WorldInfoDto(
              id: source.id,
              name: name,
              description: _descController.text.trim(),
              scanDepth: scanDepth,
              tokenBudget: tokenBudget,
              recursiveScanning: _recursiveScanning,
              maxRecursionSteps: _maxRecursionSteps,
              entries: List<WorldInfoEntryDto>.unmodifiable(_entries),
              extensionsJson: source.extensionsJson,
              updatedAt: source.updatedAt,
            ),
          );
      if (!mounted) {
        return;
      }
      setState(() {
        _loadedSource = saved;
        _entries = List<WorldInfoEntryDto>.from(saved.entries);
        _dirty = false;
      });
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('世界书已保存')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isSaving = false);
      }
    }
  }

  Future<void> _openEntryEditor({int? index}) async {
    final existing = index == null ? null : _entries[index];
    final edited = await showDialog<WorldInfoEntryDto>(
      context: context,
      builder: (dialogContext) => _WorldInfoEntryDialog(initial: existing),
    );
    if (edited == null || !mounted) {
      return;
    }
    setState(() {
      if (index == null) {
        _entries.add(edited);
      } else {
        _entries[index] = edited;
      }
      _dirty = true;
    });
  }

  void _toggleEntryEnabled(int index, bool enabled) {
    final e = _entries[index];
    setState(() {
      _entries[index] = WorldInfoEntryDto(
        uid: e.uid,
        comment: e.comment,
        enabled: enabled,
        constant: e.constant,
        keys: e.keys,
        secondaryKeys: e.secondaryKeys,
        selectiveLogic: e.selectiveLogic,
        useRegex: e.useRegex,
        caseSensitive: e.caseSensitive,
        matchWholeWords: e.matchWholeWords,
        content: e.content,
        position: e.position,
        depth: e.depth,
        role: e.role,
        order: e.order,
        priority: e.priority,
        probability: e.probability,
        excludeRecursion: e.excludeRecursion,
        preventRecursion: e.preventRecursion,
        sticky: e.sticky,
        cooldown: e.cooldown,
        delay: e.delay,
        extensionsJson: e.extensionsJson,
      );
      _dirty = true;
    });
  }

  void _deleteEntry(int index) {
    setState(() {
      _entries.removeAt(index);
      _dirty = true;
    });
  }

  String _formatError(Object error) {
    DuskDiagnosticLog.record(
      DuskDiagnosticEntry(
        timestamp: DateTime.now(),
        category: 'ui',
        action: 'world_info_editor_error',
        outcome: 'error',
        detail: error.toString(),
        errorCode: error is DuskError ? error.code.name : null,
      ),
    );
    return formatUserFriendlyError(error, fallback: '保存失败，请稍后重试。');
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    ref.listen<AsyncValue<WorldInfoDto>>(
      worldInfoDetailProvider(widget.bookId),
      (_, next) {
        if (next case AsyncData(:final value)) {
          setState(() => _applyBookToControllers(value));
        }
      },
    );
    final bookAsync = ref.watch(worldInfoDetailProvider(widget.bookId));
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return PopScope(
      canPop: !_dirty,
      onPopInvokedWithResult: (didPop, _) async {
        if (didPop) {
          return;
        }
        await _handleBackNavigation();
      },
      child: switch (bookAsync) {
        AsyncLoading() => const SafeArea(
          bottom: false,
          child: Center(child: CircularProgressIndicator()),
        ),
        AsyncError(:final error) => SafeArea(
          bottom: false,
          child: Center(
            child: Padding(
              padding: const EdgeInsets.all(DuskSpacing.pagePaddingHorizontal),
              child: SquircleCard(
                borderRadius: DuskRadius.lg,
                padding: const EdgeInsets.all(DuskSpacing.space5),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    Text(
                      '无法加载世界书',
                      style: DuskTypography.title(colors.semanticDanger),
                    ),
                    const SizedBox(height: DuskSpacing.space2),
                    Text(
                      _formatError(error),
                      style: DuskTypography.mono(colors.textSecondary),
                    ),
                    const SizedBox(height: DuskSpacing.space4),
                    DuskPillButton(
                      label: '返回世界书列表',
                      icon: Icons.arrow_back,
                      variant: DuskPillButtonVariant.secondary,
                      onPressed: () => context.go(AppRoutes.worldInfo),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
        AsyncData() => _buildEditorBody(
          context: context,
          colors: colors,
          bottomPadding: bottomPadding,
        ),
      },
    );
  }

  Widget _buildEditorBody({
    required BuildContext context,
    required DuskThemeColors colors,
    required double bottomPadding,
  }) {
    return DuskSubPageScaffold(
      title: _dirty ? '编辑世界书（未保存）' : '编辑世界书',
      backButtonKey: const Key('world_info_editor_back'),
      backTooltip: '返回世界书列表',
      onBack: _handleBackNavigation,
      actions: <Widget>[
        Padding(
          padding: const EdgeInsets.only(right: DuskSpacing.space1),
          child: DuskPillButton(
            key: const Key('world_info_save_button'),
            label: '保存',
            icon: Icons.save_outlined,
            isLoading: _isSaving,
            onPressed: _saveBook,
          ),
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
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: <Widget>[
                        Text(
                          '世界书全局参数',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space4),
                        TextField(
                          key: const Key('world_info_name_field'),
                          controller: _nameController,
                          onChanged: (_) => setState(() => _dirty = true),
                          style: DuskTypography.bodyCompact(colors.textPrimary),
                          decoration: _fieldDecoration(colors, '名称'),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        TextField(
                          key: const Key('world_info_desc_field'),
                          controller: _descController,
                          maxLines: 2,
                          onChanged: (_) => setState(() => _dirty = true),
                          style: DuskTypography.bodyCompact(colors.textPrimary),
                          decoration: _fieldDecoration(colors, '简介'),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Row(
                          children: <Widget>[
                            Expanded(
                              child: TextField(
                                key: const Key('world_info_scan_depth_field'),
                                controller: _scanDepthController,
                                keyboardType: TextInputType.number,
                                onChanged: (_) => setState(() => _dirty = true),
                                style: DuskTypography.mono(colors.textPrimary),
                                decoration: _fieldDecoration(colors, '扫描最近消息数'),
                              ),
                            ),
                            const SizedBox(width: DuskSpacing.space3),
                            Expanded(
                              child: TextField(
                                key: const Key('world_info_token_budget_field'),
                                controller: _tokenBudgetController,
                                keyboardType: TextInputType.number,
                                onChanged: (_) => setState(() => _dirty = true),
                                style: DuskTypography.mono(colors.textPrimary),
                                decoration: _fieldDecoration(colors, '最大字数预算'),
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        SwitchListTile(
                          key: const Key('world_info_recursive_switch'),
                          contentPadding: EdgeInsets.zero,
                          value: _recursiveScanning,
                          onChanged:
                              (value) => setState(() {
                                _recursiveScanning = value;
                                if (value && _maxRecursionSteps <= 0) {
                                  _maxRecursionSteps = 3;
                                }
                                _dirty = true;
                              }),
                          title: Text(
                            '启用递归扫描',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          subtitle: Text(
                            '让已命中条目的内容继续参与关键词匹配，自动带出关联设定。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Text(
                          _recursiveScanning
                              ? '最多继续查找 $_displayRecursionSteps 步'
                              : '最多继续查找 $_displayRecursionSteps 步（未启用）',
                          key: const Key('world_info_max_recursion_label'),
                          style: DuskTypography.subtitle(
                            _recursiveScanning
                                ? colors.textPrimary
                                : colors.textMuted,
                          ),
                        ),
                        Slider(
                          key: const Key('world_info_max_recursion_slider'),
                          value: _displayRecursionSteps.toDouble(),
                          min: 1,
                          max: 10,
                          divisions: 9,
                          label: '$_displayRecursionSteps 步',
                          onChanged:
                              _recursiveScanning
                                  ? (value) => setState(() {
                                    _maxRecursionSteps = value.round();
                                    _dirty = true;
                                  })
                                  : null,
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  Row(
                    children: <Widget>[
                      Expanded(
                        child: Text(
                          '条目列表（${_entries.length}）',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                      ),
                      DuskPillButton(
                        key: const Key('world_info_add_entry_button'),
                        label: '新增条目',
                        icon: Icons.add_rounded,
                        variant: DuskPillButtonVariant.secondary,
                        onPressed: () => _openEntryEditor(),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  if (_entries.isEmpty)
                    SquircleCard(
                      borderRadius: DuskRadius.md,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Text(
                        '暂无条目。点击「新增条目」配置常驻设定或关键词触发词条。',
                        style: DuskTypography.bodyCompact(colors.textSecondary),
                      ),
                    )
                  else
                    for (var i = 0; i < _entries.length; i++) ...<Widget>[
                      _WorldInfoEntryCard(
                        index: i,
                        entry: _entries[i],
                        onToggleEnabled: (v) => _toggleEntryEnabled(i, v),
                        onEdit: () => _openEntryEditor(index: i),
                        onDelete: () => _deleteEntry(i),
                      ),
                      const SizedBox(height: DuskSpacing.space3),
                    ],
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _WorldInfoEntryCard extends StatelessWidget {
  const _WorldInfoEntryCard({
    required this.index,
    required this.entry,
    required this.onToggleEnabled,
    required this.onEdit,
    required this.onDelete,
  });

  final int index;
  final WorldInfoEntryDto entry;
  final ValueChanged<bool> onToggleEnabled;
  final VoidCallback onEdit;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final title =
        entry.comment.trim().isNotEmpty
            ? entry.comment.trim()
            : entry.keys.isNotEmpty
            ? entry.keys.join(', ')
            : '条目 #${index + 1}';

    return SquircleCard(
      key: Key('world_info_entry_card_$index'),
      borderRadius: DuskRadius.md,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      onTap: onEdit,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
              ),
              Switch(value: entry.enabled, onChanged: onToggleEnabled),
              IconButton(
                key: Key('world_info_entry_delete_$index'),
                tooltip: '删除条目',
                constraints: const BoxConstraints(
                  minWidth: DuskSpacing.minTouchTarget,
                  minHeight: DuskSpacing.minTouchTarget,
                ),
                onPressed: onDelete,
                icon: Icon(
                  Icons.delete_outline_rounded,
                  color: colors.semanticDanger,
                ),
              ),
            ],
          ),
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space1,
            children: <Widget>[
              if (entry.constant)
                _EntryChip(
                  label: '常驻',
                  fg: colors.semanticInfo,
                  tint: colors.semanticInfoTint,
                ),
              _EntryChip(
                label: _positionLabel(entry.position, entry.depth),
                fg: colors.textSecondary,
                tint: colors.borderSubtle,
              ),
              if (!entry.constant && entry.keys.isNotEmpty)
                _EntryChip(
                  label: '主词: ${entry.keys.join(", ")}',
                  fg: colors.brandSecondary,
                  tint: colors.brandTintSubtle,
                ),
              if (entry.secondaryKeys.isNotEmpty)
                _EntryChip(
                  label:
                      '${_selectiveLogicLabel(entry.selectiveLogic)}: ${entry.secondaryKeys.join(", ")}',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
              if (entry.useRegex)
                _EntryChip(
                  label: '正则匹配',
                  fg: colors.semanticInfo,
                  tint: colors.semanticInfoTint,
                ),
              if (entry.probability < 100)
                _EntryChip(
                  label: '触发概率 ${entry.probability}%',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
              if (entry.excludeRecursion)
                _EntryChip(
                  label: '不参与递归',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
              if (entry.preventRecursion)
                _EntryChip(
                  label: '阻止递归',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
              if (entry.sticky > 0)
                _EntryChip(
                  label: '持续 ${entry.sticky} 轮',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
              if (entry.cooldown > 0)
                _EntryChip(
                  label: '冷却 ${entry.cooldown} 轮',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
              if (entry.delay > 0)
                _EntryChip(
                  label: '延迟 ${entry.delay} 轮',
                  fg: colors.textSecondary,
                  tint: colors.borderSubtle,
                ),
            ],
          ),
          if (entry.content.trim().isNotEmpty) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            Text(
              entry.content,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.bodyCompact(colors.textSecondary),
            ),
          ],
        ],
      ),
    );
  }
}

class _EntryChip extends StatelessWidget {
  const _EntryChip({required this.label, required this.fg, required this.tint});

  final String label;
  final Color fg;
  final Color tint;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return DecoratedBox(
      decoration: ShapeDecoration(
        color: Color.alphaBlend(tint, colors.surfaceElevated2),
        shape: DuskRadius.pillShape(),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space2,
          vertical: 2,
        ),
        child: Text(label, style: DuskTypography.caption(fg)),
      ),
    );
  }
}

class _WorldInfoEntryDialog extends StatefulWidget {
  const _WorldInfoEntryDialog({this.initial});

  final WorldInfoEntryDto? initial;

  @override
  State<_WorldInfoEntryDialog> createState() => _WorldInfoEntryDialogState();
}

class _WorldInfoEntryDialogState extends State<_WorldInfoEntryDialog> {
  late final TextEditingController _commentController;
  late final TextEditingController _keysController;
  late final TextEditingController _secondaryKeysController;
  late final TextEditingController _contentController;
  late final TextEditingController _depthController;
  late final TextEditingController _orderController;
  late final TextEditingController _priorityController;
  late final TextEditingController _stickyController;
  late final TextEditingController _cooldownController;
  late final TextEditingController _delayController;

  late bool _enabled;
  late bool _constant;
  late bool _caseSensitive;
  late bool _matchWholeWords;
  late bool _useRegex;
  late bool _excludeRecursion;
  late bool _preventRecursion;
  late int _probability;
  late SelectiveLogicDto _selectiveLogic;
  late WorldInfoPositionDto _position;
  late MessageRoleDto _role;
  String? _validationError;

  @override
  void initState() {
    super.initState();
    final e = widget.initial;
    final keyJoiner = (e?.useRegex ?? false) ? '\n' : ', ';
    _commentController = TextEditingController(text: e?.comment ?? '');
    _keysController = TextEditingController(
      text: e?.keys.join(keyJoiner) ?? '',
    );
    _secondaryKeysController = TextEditingController(
      text: e?.secondaryKeys.join(keyJoiner) ?? '',
    );
    _contentController = TextEditingController(text: e?.content ?? '');
    _depthController = TextEditingController(text: (e?.depth ?? 4).toString());
    _orderController = TextEditingController(
      text: (e?.order ?? 100).toString(),
    );
    _priorityController = TextEditingController(
      text: (e?.priority ?? 10).toString(),
    );
    _stickyController = TextEditingController(
      text: (e?.sticky ?? 0).toString(),
    );
    _cooldownController = TextEditingController(
      text: (e?.cooldown ?? 0).toString(),
    );
    _delayController = TextEditingController(text: (e?.delay ?? 0).toString());

    _enabled = e?.enabled ?? true;
    _constant = e?.constant ?? false;
    _caseSensitive = e?.caseSensitive ?? false;
    _matchWholeWords = e?.matchWholeWords ?? false;
    _useRegex = e?.useRegex ?? false;
    _excludeRecursion = e?.excludeRecursion ?? false;
    _preventRecursion = e?.preventRecursion ?? false;
    _probability = (e?.probability ?? 100).clamp(0, 100);
    _selectiveLogic = e?.selectiveLogic ?? SelectiveLogicDto.andAny;
    _position = e?.position ?? WorldInfoPositionDto.beforeChar;
    _role = e?.role ?? MessageRoleDto.system;
  }

  @override
  void dispose() {
    _commentController.dispose();
    _keysController.dispose();
    _secondaryKeysController.dispose();
    _contentController.dispose();
    _depthController.dispose();
    _orderController.dispose();
    _priorityController.dispose();
    _stickyController.dispose();
    _cooldownController.dispose();
    _delayController.dispose();
    super.dispose();
  }

  List<String> _splitKeys(String raw, {required bool useRegex}) {
    // When preserving a regex entry, split only by newline so quantifiers
    // like `{1,3}` are not broken on commas.
    final splitter = useRegex ? RegExp(r'\r?\n') : RegExp(r'[,，\n]');
    return raw
        .split(splitter)
        .map((s) => s.trim())
        .where((s) => s.isNotEmpty)
        .toList(growable: false);
  }

  int? _parseTemporal(String raw) {
    final parsed = int.tryParse(raw.trim());
    if (parsed == null || parsed < 0 || parsed > _kMaxU32) {
      return null;
    }
    return parsed;
  }

  Widget _temporalField({
    required DuskThemeColors colors,
    required Key fieldKey,
    required TextEditingController controller,
    required String label,
    required String caption,
  }) {
    return Padding(
      padding: const EdgeInsets.only(bottom: DuskSpacing.space2),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: <Widget>[
          SizedBox(
            width: 120,
            child: TextField(
              key: fieldKey,
              controller: controller,
              keyboardType: TextInputType.number,
              style: DuskTypography.mono(colors.textPrimary),
              decoration: _fieldDecoration(colors, label),
            ),
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Text(
              caption,
              style: DuskTypography.caption(colors.textSecondary),
            ),
          ),
        ],
      ),
    );
  }

  void _submit() {
    final prev = widget.initial;
    final depth = int.tryParse(_depthController.text.trim());
    if (depth == null || depth < 0 || depth > _kMaxU32) {
      setState(() => _validationError = '插入深度请填写 0 或正整数，数值过大时请调小。');
      return;
    }
    final order = int.tryParse(_orderController.text.trim());
    if (order == null || order < _kMinI32 || order > _kMaxI32) {
      setState(() => _validationError = '排序值请填写合法整数，数值过大时请调小。');
      return;
    }
    final priority = int.tryParse(_priorityController.text.trim());
    if (priority == null || priority < _kMinI32 || priority > _kMaxI32) {
      setState(() => _validationError = '优先级请填写合法整数，数值过大时请调小。');
      return;
    }

    final useRegex = _useRegex;
    final sticky = _parseTemporal(_stickyController.text);
    final cooldown = _parseTemporal(_cooldownController.text);
    final delay = _parseTemporal(_delayController.text);
    if (sticky == null || cooldown == null || delay == null) {
      setState(() => _validationError = '时效轮数请填写 0 或正整数，数值过大时请调小。');
      return;
    }
    final result = WorldInfoEntryDto(
      uid: prev?.uid ?? '',
      comment: _commentController.text.trim(),
      enabled: _enabled,
      constant: _constant,
      keys: _splitKeys(_keysController.text, useRegex: useRegex),
      secondaryKeys: _splitKeys(
        _secondaryKeysController.text,
        useRegex: useRegex,
      ),
      selectiveLogic: _selectiveLogic,
      useRegex: useRegex,
      caseSensitive: _caseSensitive,
      matchWholeWords: _matchWholeWords,
      content: _contentController.text,
      position: _position,
      depth: depth,
      role: _role,
      order: order,
      priority: priority,
      probability: _probability,
      excludeRecursion: _excludeRecursion,
      preventRecursion: _preventRecursion,
      sticky: sticky,
      cooldown: cooldown,
      delay: delay,
      extensionsJson: prev?.extensionsJson ?? '{}',
    );
    Navigator.of(context).pop(result);
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isRegexEntry = _useRegex;
    return AlertDialog(
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text(
        widget.initial == null ? '新增世界书条目' : '编辑世界书条目',
        style: DuskTypography.title(colors.textPrimary),
      ),
      content: SizedBox(
        width: 520,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              TextField(
                key: const Key('wi_entry_comment_field'),
                controller: _commentController,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _fieldDecoration(colors, '条目备注 / 标题'),
              ),
              const SizedBox(height: DuskSpacing.space2),
              SwitchListTile(
                key: const Key('wi_entry_constant_switch'),
                contentPadding: EdgeInsets.zero,
                value: _constant,
                onChanged: (v) => setState(() => _constant = v),
                title: Text(
                  '始终生效（无需关键词触发）',
                  style: DuskTypography.bodyCompact(colors.textPrimary),
                ),
              ),
              SwitchListTile(
                key: const Key('wi_entry_use_regex_switch'),
                contentPadding: EdgeInsets.zero,
                value: _useRegex,
                onChanged: (v) => setState(() => _useRegex = v),
                title: Text(
                  '正则关键词匹配',
                  style: DuskTypography.bodyCompact(colors.textPrimary),
                ),
                subtitle: Text(
                  '把关键词当作匹配规则（每行一条），可以实现更灵活的触发条件。',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ),
              TextField(
                key: const Key('wi_entry_keys_field'),
                controller: _keysController,
                maxLines: isRegexEntry ? 2 : 1,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _fieldDecoration(
                  colors,
                  isRegexEntry ? '主关键词（正则模式，每行一条）' : '主关键词（逗号分隔，OR 命中）',
                ),
              ),
              const SizedBox(height: DuskSpacing.space3),
              TextField(
                key: const Key('wi_entry_secondary_keys_field'),
                controller: _secondaryKeysController,
                maxLines: isRegexEntry ? 2 : 1,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _fieldDecoration(
                  colors,
                  isRegexEntry ? '次级关键词（可选，每行一条）' : '次级关键词（可选，逗号分隔）',
                ),
              ),
              const SizedBox(height: DuskSpacing.space3),
              DropdownButtonFormField<SelectiveLogicDto>(
                key: const Key('wi_entry_logic_dropdown'),
                initialValue: _selectiveLogic,
                dropdownColor: colors.surfaceElevated2,
                decoration: _fieldDecoration(colors, '次级关键词逻辑'),
                items: <DropdownMenuItem<SelectiveLogicDto>>[
                  for (final logic in SelectiveLogicDto.values)
                    DropdownMenuItem<SelectiveLogicDto>(
                      value: logic,
                      child: Text(
                        _selectiveLogicLabel(logic),
                        style: DuskTypography.bodyCompact(colors.textPrimary),
                      ),
                    ),
                ],
                onChanged: (v) {
                  if (v != null) {
                    setState(() => _selectiveLogic = v);
                  }
                },
              ),
              const SizedBox(height: DuskSpacing.space3),
              Row(
                children: <Widget>[
                  Expanded(
                    child: DropdownButtonFormField<WorldInfoPositionDto>(
                      key: const Key('wi_entry_position_dropdown'),
                      initialValue: _position,
                      dropdownColor: colors.surfaceElevated2,
                      decoration: _fieldDecoration(colors, '插入位置'),
                      items: <DropdownMenuItem<WorldInfoPositionDto>>[
                        for (final pos in WorldInfoPositionDto.values)
                          DropdownMenuItem<WorldInfoPositionDto>(
                            value: pos,
                            child: Text(
                              _positionShortLabel(pos),
                              style: DuskTypography.bodyCompact(
                                colors.textPrimary,
                              ),
                            ),
                          ),
                      ],
                      onChanged: (v) {
                        if (v != null) {
                          setState(() => _position = v);
                        }
                      },
                    ),
                  ),
                  if (_position == WorldInfoPositionDto.atDepth) ...<Widget>[
                    const SizedBox(width: DuskSpacing.space3),
                    SizedBox(
                      width: 100,
                      child: TextField(
                        key: const Key('wi_entry_depth_field'),
                        controller: _depthController,
                        keyboardType: TextInputType.number,
                        style: DuskTypography.mono(colors.textPrimary),
                        decoration: _fieldDecoration(colors, '深度'),
                      ),
                    ),
                  ],
                ],
              ),
              const SizedBox(height: DuskSpacing.space3),
              DropdownButtonFormField<MessageRoleDto>(
                initialValue: _role,
                dropdownColor: colors.surfaceElevated2,
                decoration: _fieldDecoration(colors, '注入角色'),
                items: const <DropdownMenuItem<MessageRoleDto>>[
                  DropdownMenuItem(
                    value: MessageRoleDto.system,
                    child: Text('系统'),
                  ),
                  DropdownMenuItem(
                    value: MessageRoleDto.user,
                    child: Text('用户'),
                  ),
                  DropdownMenuItem(
                    value: MessageRoleDto.assistant,
                    child: Text('助手'),
                  ),
                ],
                onChanged: (v) {
                  if (v != null) {
                    setState(() => _role = v);
                  }
                },
              ),
              const SizedBox(height: DuskSpacing.space3),
              Row(
                children: <Widget>[
                  Expanded(
                    child: TextField(
                      key: const Key('wi_entry_order_field'),
                      controller: _orderController,
                      keyboardType: TextInputType.number,
                      style: DuskTypography.mono(colors.textPrimary),
                      decoration: _fieldDecoration(colors, '排序'),
                    ),
                  ),
                  const SizedBox(width: DuskSpacing.space3),
                  Expanded(
                    child: TextField(
                      key: const Key('wi_entry_priority_field'),
                      controller: _priorityController,
                      keyboardType: TextInputType.number,
                      style: DuskTypography.mono(colors.textPrimary),
                      decoration: _fieldDecoration(colors, '优先级'),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: DuskSpacing.space2),
              Wrap(
                spacing: DuskSpacing.space3,
                children: <Widget>[
                  FilterChip(
                    label: Text(
                      '区分大小写',
                      style: DuskTypography.caption(colors.textPrimary),
                    ),
                    selected: _caseSensitive,
                    onSelected: (v) => setState(() => _caseSensitive = v),
                  ),
                  FilterChip(
                    label: Text(
                      '全词匹配',
                      style: DuskTypography.caption(colors.textPrimary),
                    ),
                    selected: _matchWholeWords,
                    onSelected: (v) => setState(() => _matchWholeWords = v),
                  ),
                  FilterChip(
                    label: Text(
                      '启用条目',
                      style: DuskTypography.caption(colors.textPrimary),
                    ),
                    selected: _enabled,
                    onSelected: (v) => setState(() => _enabled = v),
                  ),
                ],
              ),
              const SizedBox(height: DuskSpacing.space3),
              Text(
                '触发概率：$_probability%',
                key: const Key('wi_entry_probability_label'),
                style: DuskTypography.subtitle(colors.textPrimary),
              ),
              Slider(
                key: const Key('wi_entry_probability_slider'),
                value: _probability.toDouble(),
                min: 0,
                max: 100,
                divisions: 100,
                label: '$_probability%',
                onChanged: (v) => setState(() => _probability = v.round()),
              ),
              SwitchListTile(
                key: const Key('wi_entry_exclude_recursion_switch'),
                contentPadding: EdgeInsets.zero,
                value: _excludeRecursion,
                onChanged: (v) => setState(() => _excludeRecursion = v),
                title: Text(
                  '排除被递归触发',
                  style: DuskTypography.bodyCompact(colors.textPrimary),
                ),
                subtitle: Text(
                  '其他条目做递归查找时，不会带出这一条。',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ),
              SwitchListTile(
                key: const Key('wi_entry_prevent_recursion_switch'),
                contentPadding: EdgeInsets.zero,
                value: _preventRecursion,
                onChanged: (v) => setState(() => _preventRecursion = v),
                title: Text(
                  '阻止继续触发递归',
                  style: DuskTypography.bodyCompact(colors.textPrimary),
                ),
                subtitle: Text(
                  '这一条命中后，不再用它的内容去触发其他条目。',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text('时效控制', style: DuskTypography.subtitle(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space1),
              Text(
                '按轮次控制这一条在对话中何时生效，填 0 表示不做限制。',
                style: DuskTypography.caption(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space2),
              _temporalField(
                colors: colors,
                fieldKey: const Key('wi_entry_sticky_field'),
                controller: _stickyController,
                label: '持续激活轮数',
                caption: '命中后继续保持生效的轮数。',
              ),
              _temporalField(
                colors: colors,
                fieldKey: const Key('wi_entry_cooldown_field'),
                controller: _cooldownController,
                label: '触发后冷却轮数',
                caption: '结束生效后暂停多少轮才能再次触发。',
              ),
              _temporalField(
                colors: colors,
                fieldKey: const Key('wi_entry_delay_field'),
                controller: _delayController,
                label: '延迟生效轮数',
                caption: '命中后需要等待多少轮才开始生效。',
              ),
              const SizedBox(height: DuskSpacing.space3),
              TextField(
                key: const Key('wi_entry_content_field'),
                controller: _contentController,
                maxLines: 5,
                style: DuskTypography.bodyCompact(colors.textPrimary),
                decoration: _fieldDecoration(colors, '注入正文内容'),
              ),
              if (_validationError != null) ...<Widget>[
                const SizedBox(height: DuskSpacing.space2),
                Text(
                  _validationError!,
                  key: const Key('wi_entry_validation_error'),
                  style: DuskTypography.caption(colors.semanticDanger),
                ),
              ],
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
          key: const Key('wi_entry_save_button'),
          label: '确定',
          variant: DuskPillButtonVariant.primary,
          onPressed: _submit,
        ),
      ],
    );
  }
}

InputDecoration _fieldDecoration(DuskThemeColors colors, String label) {
  return InputDecoration(
    labelText: label,
    labelStyle: DuskTypography.caption(colors.textSecondary),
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

String _selectiveLogicLabel(SelectiveLogicDto logic) {
  return switch (logic) {
    SelectiveLogicDto.andAny => '命中任一次词',
    SelectiveLogicDto.andAll => '命中全部次词',
    SelectiveLogicDto.notAny => '排除任一次词',
    SelectiveLogicDto.notAll => '排除全部次词',
  };
}

String _positionShortLabel(WorldInfoPositionDto pos) {
  return switch (pos) {
    WorldInfoPositionDto.beforeChar => '角色设定之前',
    WorldInfoPositionDto.afterChar => '角色设定之后',
    WorldInfoPositionDto.beforeAn => '作者注释之前',
    WorldInfoPositionDto.afterAn => '作者注释之后',
    WorldInfoPositionDto.atDepth => '指定消息深度',
  };
}

String _positionLabel(WorldInfoPositionDto pos, int depth) {
  if (pos == WorldInfoPositionDto.atDepth) {
    return '深度 @$depth';
  }
  return _positionShortLabel(pos);
}
