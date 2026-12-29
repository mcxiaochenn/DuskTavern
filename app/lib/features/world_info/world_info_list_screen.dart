import 'package:dusk_tavern/core/providers/world_info_provider.dart';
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

/// World Info (Lorebook) management list screen.
class WorldInfoListScreen extends ConsumerStatefulWidget {
  const WorldInfoListScreen({super.key});

  @override
  ConsumerState<WorldInfoListScreen> createState() =>
      _WorldInfoListScreenState();
}

class _WorldInfoListScreenState extends ConsumerState<WorldInfoListScreen> {
  final TextEditingController _searchController = TextEditingController();
  String _query = '';

  @override
  void dispose() {
    _searchController.dispose();
    super.dispose();
  }

  Future<void> _showCreateBookDialog() async {
    final created = await showDialog<WorldInfoDto>(
      context: context,
      builder:
          (dialogContext) => _CreateWorldInfoDialog(
            onCreate:
                (name, description) => ref
                    .read(worldInfoListProvider.notifier)
                    .createBook(name: name, description: description),
          ),
    );
    if (created != null && mounted) {
      context.go(AppRoutes.worldInfoDetail(created.id));
    }
  }

  Future<void> _confirmDeleteBook(WorldInfoSummaryDto book) async {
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
            '删除世界书「${book.name}」？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '删除后该世界书将从列表中移除。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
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
      await ref.read(worldInfoListProvider.notifier).deleteBook(book.id);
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
        action: 'world_info_list_error',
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
    final booksAsync = ref.watch(worldInfoListProvider);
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
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            Text(
                              '世界书',
                              style: DuskTypography.display(colors.textPrimary),
                            ),
                            const SizedBox(height: DuskSpacing.space1),
                            Text(
                              '存放世界观与背景设定，聊天提到关键词时自动生效。',
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space2),
                      DuskPillButton(
                        key: const Key('world_info_create_button'),
                        label: '新建世界书',
                        icon: Icons.add_rounded,
                        onPressed: _showCreateBookDialog,
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  ..._buildBooksSection(colors: colors, booksAsync: booksAsync),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  List<Widget> _buildBooksSection({
    required DuskThemeColors colors,
    required AsyncValue<List<WorldInfoSummaryDto>> booksAsync,
  }) {
    if (booksAsync.isLoading && !booksAsync.hasValue) {
      return const <Widget>[
        Padding(
          padding: EdgeInsets.symmetric(vertical: DuskSpacing.space8),
          child: Center(child: CircularProgressIndicator()),
        ),
      ];
    }

    if (booksAsync.hasError && !booksAsync.hasValue) {
      return <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                '加载世界书失败',
                style: DuskTypography.title(colors.semanticDanger),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                _formatError(booksAsync.error!),
                style: DuskTypography.mono(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space4),
              DuskPillButton(
                label: '重试',
                icon: Icons.refresh,
                variant: DuskPillButtonVariant.secondary,
                onPressed:
                    () => ref.read(worldInfoListProvider.notifier).refresh(),
              ),
            ],
          ),
        ),
      ];
    }

    final books = switch (booksAsync) {
      AsyncData(:final value) => value,
      _ => const <WorldInfoSummaryDto>[],
    };

    if (books.isEmpty) {
      final iconBg = Color.alphaBlend(
        colors.brandTintSubtle,
        colors.surfaceElevated2,
      );
      return <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space6),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Container(
                width: 56,
                height: 56,
                decoration: ShapeDecoration(
                  color: iconBg,
                  shape: DuskRadius.squircle(DuskRadius.md),
                ),
                child: Icon(
                  Icons.menu_book_outlined,
                  size: 28,
                  color: colors.brandPrimary,
                ),
              ),
              const SizedBox(height: DuskSpacing.space4),
              Text('尚无世界书', style: DuskTypography.title(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '新建一本世界书，或在导入带设定的角色卡时自动提取。',
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space5),
              DuskPillButton(
                label: '新建第一本世界书',
                icon: Icons.add_rounded,
                onPressed: _showCreateBookDialog,
              ),
            ],
          ),
        ),
      ];
    }

    final q = _query.trim().toLowerCase();
    final filtered =
        q.isEmpty
            ? books
            : books
                .where((b) => b.name.toLowerCase().contains(q))
                .toList(growable: false);

    return <Widget>[
      TextField(
        key: const Key('world_info_search_field'),
        controller: _searchController,
        onChanged: (value) => setState(() => _query = value),
        style: DuskTypography.bodyCompact(colors.textPrimary),
        decoration: InputDecoration(
          hintText: '搜索世界书名称...',
          hintStyle: DuskTypography.bodyCompact(colors.textMuted),
          prefixIcon: Icon(Icons.search_rounded, color: colors.textMuted),
          filled: true,
          fillColor: colors.surfaceElevated1,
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
        ),
      ),
      const SizedBox(height: DuskSpacing.space4),
      if (filtered.isEmpty)
        SquircleCard(
          borderRadius: DuskRadius.md,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Text(
            '未找到匹配的世界书。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
        )
      else
        for (final book in filtered) ...<Widget>[
          SquircleCard(
            key: Key('world_info_card_${book.id}'),
            borderRadius: DuskRadius.md,
            padding: const EdgeInsets.all(DuskSpacing.space4),
            onTap: () => context.go(AppRoutes.worldInfoDetail(book.id)),
            child: Row(
              children: <Widget>[
                Container(
                  width: 44,
                  height: 44,
                  decoration: ShapeDecoration(
                    color: Color.alphaBlend(
                      colors.brandTintSubtle,
                      colors.surfaceElevated2,
                    ),
                    shape: DuskRadius.squircle(DuskRadius.sm),
                  ),
                  child: Icon(
                    Icons.menu_book_outlined,
                    color: colors.brandPrimary,
                  ),
                ),
                const SizedBox(width: DuskSpacing.space3),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        book.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: DuskTypography.subtitle(colors.textPrimary),
                      ),
                      const SizedBox(height: DuskSpacing.space1),
                      Text(
                        '${book.entryCount} 条目',
                        style: DuskTypography.caption(colors.textSecondary),
                      ),
                    ],
                  ),
                ),
                IconButton(
                  tooltip: '删除世界书',
                  constraints: const BoxConstraints(
                    minWidth: DuskSpacing.minTouchTarget,
                    minHeight: DuskSpacing.minTouchTarget,
                  ),
                  onPressed: () => _confirmDeleteBook(book),
                  icon: Icon(
                    Icons.delete_outline_rounded,
                    color: colors.semanticDanger,
                  ),
                ),
                Icon(Icons.chevron_right_rounded, color: colors.textMuted),
              ],
            ),
          ),
          const SizedBox(height: DuskSpacing.space3),
        ],
    ];
  }
}

class _CreateWorldInfoDialog extends StatefulWidget {
  const _CreateWorldInfoDialog({required this.onCreate});

  final Future<WorldInfoDto> Function(String name, String description) onCreate;

  @override
  State<_CreateWorldInfoDialog> createState() => _CreateWorldInfoDialogState();
}

class _CreateWorldInfoDialogState extends State<_CreateWorldInfoDialog> {
  final TextEditingController _nameController = TextEditingController();
  final TextEditingController _descController = TextEditingController();
  bool _isSubmitting = false;
  String? _errorText;

  @override
  void dispose() {
    _nameController.dispose();
    _descController.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_isSubmitting) {
      return;
    }
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      setState(() => _errorText = '世界书名称不能为空');
      return;
    }
    setState(() {
      _isSubmitting = true;
      _errorText = null;
    });
    try {
      final book = await widget.onCreate(name, _descController.text.trim());
      if (!mounted) {
        return;
      }
      Navigator.of(context).pop(book);
    } catch (error) {
      if (!mounted) {
        return;
      }
      DuskDiagnosticLog.record(
        DuskDiagnosticEntry(
          timestamp: DateTime.now(),
          category: 'ui',
          action: 'world_info_create_error',
          outcome: 'error',
          detail: error.toString(),
          errorCode: error is DuskError ? error.code.name : null,
        ),
      );
      setState(() {
        _isSubmitting = false;
        _errorText = formatUserFriendlyError(error, fallback: '创建世界书失败，请稍后重试。');
      });
    }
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
      title: Text('新建世界书', style: DuskTypography.title(colors.textPrimary)),
      content: SizedBox(
        width: 420,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            TextField(
              key: const Key('world_info_create_name_field'),
              controller: _nameController,
              autofocus: true,
              enabled: !_isSubmitting,
              style: DuskTypography.bodyCompact(colors.textPrimary),
              decoration: InputDecoration(
                labelText: '世界书名称',
                hintText: '例如：暮光城邦设定集',
                errorText: _errorText,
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
                  borderSide: BorderSide(
                    color: colors.brandPrimary,
                    width: 1.5,
                  ),
                ),
              ),
            ),
            const SizedBox(height: DuskSpacing.space3),
            TextField(
              controller: _descController,
              maxLines: 3,
              enabled: !_isSubmitting,
              style: DuskTypography.bodyCompact(colors.textPrimary),
              decoration: InputDecoration(
                labelText: '简介（可选）',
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
                  borderSide: BorderSide(
                    color: colors.brandPrimary,
                    width: 1.5,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
      actions: <Widget>[
        DuskPillButton(
          label: '取消',
          variant: DuskPillButtonVariant.subtle,
          onPressed: _isSubmitting ? null : () => Navigator.of(context).pop(),
        ),
        DuskPillButton(
          key: const Key('world_info_create_confirm'),
          label: '创建',
          variant: DuskPillButtonVariant.primary,
          isLoading: _isSubmitting,
          onPressed: _submit,
        ),
      ],
    );
  }
}
