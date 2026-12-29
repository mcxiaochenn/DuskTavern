import 'dart:async';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_animate/flutter_animate.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Character card gallery with grid/list toggle, search & tag filters, and
/// Rust-backed PNG / JSON / `.charx` card import.
class GalleryScreen extends ConsumerStatefulWidget {
  const GalleryScreen({super.key});

  @override
  ConsumerState<GalleryScreen> createState() => _GalleryScreenState();
}

class _GalleryScreenState extends ConsumerState<GalleryScreen> {
  late final TextEditingController _searchController;
  bool _isImporting = false;

  @override
  void initState() {
    super.initState();
    _searchController = TextEditingController(
      text: ref.read(galleryFilterProvider).query,
    );
  }

  @override
  void dispose() {
    _searchController.dispose();
    super.dispose();
  }

  Future<void> _importCharacter() async {
    if (_isImporting) {
      return;
    }
    setState(() => _isImporting = true);
    try {
      final transfer = ref.read(characterFileTransferProvider);
      final picked = await transfer.pickImportFile();
      if (picked == null) {
        return;
      }
      final result = await ref
          .read(galleryProvider.notifier)
          .importFromBytes(filename: picked.filename, bytes: picked.bytes);
      if (!mounted) {
        return;
      }
      setState(() => _isImporting = false);
      final embeddedNote =
          result.embeddedWorldInfoId != null ? '（已自动提取内嵌世界书）' : '';
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('已导入角色「${result.character.name}」$embeddedNote')),
      );
      if (result.warnings.isNotEmpty) {
        await _showImportWarningsDialog(result.character.name, result.warnings);
      }
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'character',
        action: 'import_character',
        error: error,
        contextSummary: '导入角色卡失败',
      );
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(error, fallback: '导入角色卡失败，请确认文件完整后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) {
        setState(() => _isImporting = false);
      }
    }
  }

  Future<void> _showImportWarningsDialog(
    String characterName,
    List<String> warnings,
  ) {
    final colors = DuskThemeColors.of(context);
    return showDialog<void>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '导入提示 · $characterName',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  '角色卡已成功导入，以下是兼容性提示：',
                  style: DuskTypography.bodyCompact(colors.textSecondary),
                ),
                const SizedBox(height: DuskSpacing.space3),
                for (final warning in warnings)
                  Padding(
                    padding: const EdgeInsets.only(bottom: DuskSpacing.space2),
                    child: Text(
                      '• $warning',
                      style: DuskTypography.bodyCompact(colors.semanticWarning),
                    ),
                  ),
              ],
            ),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '知道了',
              variant: DuskPillButtonVariant.primary,
              onPressed: () => Navigator.of(dialogContext).pop(),
            ),
          ],
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final appearance = ref.watch(appearanceProvider);
    final filter = ref.watch(galleryFilterProvider);
    final allCharactersAsync = ref.watch(galleryProvider);
    final filteredAsync = ref.watch(filteredGalleryProvider);
    final tags = ref.watch(availableGalleryTagsProvider);
    final width = MediaQuery.sizeOf(context).width;
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    final totalCount = switch (allCharactersAsync) {
      AsyncData(:final value) => value.length,
      _ => 0,
    };

    return SafeArea(
      bottom: false,
      child: CustomScrollView(
        slivers: <Widget>[
          SliverPadding(
            padding: const EdgeInsets.fromLTRB(
              DuskSpacing.pagePaddingHorizontal,
              DuskSpacing.space4,
              DuskSpacing.pagePaddingHorizontal,
              DuskSpacing.space3,
            ),
            sliver: SliverToBoxAdapter(
              child: _buildHeader(
                colors: colors,
                totalCount: totalCount,
                viewMode: filter.viewMode,
              ),
            ),
          ),
          if (totalCount > 0)
            SliverPadding(
              padding: const EdgeInsets.fromLTRB(
                DuskSpacing.pagePaddingHorizontal,
                0,
                DuskSpacing.pagePaddingHorizontal,
                DuskSpacing.space3,
              ),
              sliver: SliverToBoxAdapter(
                child: _buildFilterBar(
                  colors: colors,
                  filter: filter,
                  tags: tags,
                ),
              ),
            ),
          ..._buildBodySlivers(
            context: context,
            colors: colors,
            quality: appearance.glassQuality,
            allCharactersAsync: allCharactersAsync,
            filteredAsync: filteredAsync,
            filter: filter,
            width: width,
            bottomPadding: bottomPadding,
          ),
        ],
      ),
    );
  }

  Widget _buildHeader({
    required DuskThemeColors colors,
    required int totalCount,
    required GalleryViewMode viewMode,
  }) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: <Widget>[
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text('角色库', style: DuskTypography.display(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space1),
              Text(
                totalCount == 0 ? '创建属于你的角色，或从文件导入角色卡' : '共 $totalCount 张角色卡',
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
            ],
          ),
        ),
        const SizedBox(width: DuskSpacing.space2),
        if (totalCount > 0) ...<Widget>[
          IconButton(
            key: const Key('gallery_view_toggle'),
            tooltip: viewMode == GalleryViewMode.grid ? '切换列表视图' : '切换网格视图',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed:
                () => unawaited(
                  ref.read(galleryFilterProvider.notifier).toggleViewMode(),
                ),
            icon: Icon(
              viewMode == GalleryViewMode.grid
                  ? Icons.view_list_rounded
                  : Icons.grid_view_rounded,
              color: colors.textSecondary,
            ),
          ),
          const SizedBox(width: DuskSpacing.space1),
        ],
        MenuAnchor(
          style: MenuStyle(
            backgroundColor: WidgetStatePropertyAll<Color>(
              colors.surfaceElevated1,
            ),
            shape: WidgetStatePropertyAll<OutlinedBorder>(
              DuskRadius.squircle(
                DuskRadius.md,
                side: BorderSide(color: colors.borderSubtle),
              ),
            ),
          ),
          menuChildren: <Widget>[
            MenuItemButton(
              key: const Key('gallery_add_menu_create'),
              leadingIcon: Icon(
                Icons.person_add_alt_1_rounded,
                color: colors.brandPrimary,
              ),
              onPressed: () => context.go(AppRoutes.galleryNew),
              child: const Text('新建角色'),
            ),
            MenuItemButton(
              key: const Key('gallery_add_menu_import'),
              leadingIcon: Icon(
                Icons.file_upload_outlined,
                color: colors.brandPrimary,
              ),
              onPressed: _isImporting ? null : _importCharacter,
              child: const Text('导入角色卡'),
            ),
          ],
          builder: (context, controller, _) {
            return DuskPillButton(
              key: const Key('gallery_add_button'),
              label: '新增',
              icon: Icons.add_rounded,
              isLoading: _isImporting,
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space3,
                vertical: DuskSpacing.space2,
              ),
              onPressed: () {
                if (controller.isOpen) {
                  controller.close();
                } else {
                  controller.open();
                }
              },
            );
          },
        ),
      ],
    );
  }

  Widget _buildFilterBar({
    required DuskThemeColors colors,
    required GalleryFilterState filter,
    required List<String> tags,
  }) {
    final notifier = ref.read(galleryFilterProvider.notifier);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        TextField(
          key: const Key('gallery_search_field'),
          controller: _searchController,
          onChanged: notifier.setQuery,
          style: DuskTypography.bodyCompact(colors.textPrimary),
          decoration: InputDecoration(
            hintText: '搜索角色名称或标签...',
            hintStyle: DuskTypography.bodyCompact(colors.textMuted),
            prefixIcon: Icon(Icons.search_rounded, color: colors.textMuted),
            suffixIcon:
                filter.query.isEmpty
                    ? null
                    : IconButton(
                      key: const Key('gallery_search_clear'),
                      tooltip: '清空搜索',
                      constraints: const BoxConstraints(
                        minWidth: DuskSpacing.minTouchTarget,
                        minHeight: DuskSpacing.minTouchTarget,
                      ),
                      onPressed: () {
                        _searchController.clear();
                        notifier.setQuery('');
                      },
                      icon: Icon(Icons.close_rounded, color: colors.textMuted),
                    ),
            filled: true,
            fillColor: colors.surfaceElevated1,
            contentPadding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space4,
              vertical: DuskSpacing.space3,
            ),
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
        if (tags.isNotEmpty) ...<Widget>[
          const SizedBox(height: DuskSpacing.space3),
          SizedBox(
            height: DuskSpacing.minTouchTarget,
            child: ListView(
              scrollDirection: Axis.horizontal,
              children: <Widget>[
                _TagChip(
                  key: const Key('gallery_tag_all'),
                  label: '全部',
                  selected: filter.selectedTag == null,
                  onTap: () => notifier.selectTag(null),
                ),
                for (final tag in tags) ...<Widget>[
                  const SizedBox(width: DuskSpacing.space2),
                  _TagChip(
                    key: Key('gallery_tag_$tag'),
                    label: tag,
                    selected:
                        filter.selectedTag?.toLowerCase() == tag.toLowerCase(),
                    onTap: () => notifier.selectTag(tag),
                  ),
                ],
              ],
            ),
          ),
        ],
      ],
    );
  }

  List<Widget> _buildBodySlivers({
    required BuildContext context,
    required DuskThemeColors colors,
    required GlassQuality quality,
    required AsyncValue<List<CharacterSummaryDto>> allCharactersAsync,
    required AsyncValue<List<CharacterSummaryDto>> filteredAsync,
    required GalleryFilterState filter,
    required double width,
    required double bottomPadding,
  }) {
    if (allCharactersAsync.isLoading && !allCharactersAsync.hasValue) {
      return <Widget>[
        const SliverFillRemaining(
          hasScrollBody: false,
          child: Center(child: CircularProgressIndicator()),
        ),
      ];
    }

    if (allCharactersAsync.hasError && !allCharactersAsync.hasValue) {
      return <Widget>[
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.space4,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          sliver: SliverToBoxAdapter(
            child: SquircleCard(
              borderRadius: DuskRadius.lg,
              padding: const EdgeInsets.all(DuskSpacing.space5),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    '加载角色库失败',
                    style: DuskTypography.title(colors.semanticDanger),
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  Text(
                    formatUserFriendlyError(
                      allCharactersAsync.error!,
                      fallback: '暂时无法读取角色库，请点击重试。',
                    ),
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  DuskPillButton(
                    label: '重试',
                    icon: Icons.refresh,
                    variant: DuskPillButtonVariant.secondary,
                    onPressed:
                        () => ref.read(galleryProvider.notifier).refresh(),
                  ),
                ],
              ),
            ),
          ),
        ),
      ];
    }

    final allItems = switch (allCharactersAsync) {
      AsyncData(:final value) => value,
      _ => const <CharacterSummaryDto>[],
    };

    if (allItems.isEmpty) {
      final isKeyboardOpen = MediaQuery.viewInsetsOf(context).bottom > 0;
      final iconBg = Color.alphaBlend(
        colors.brandTintSubtle,
        colors.surfaceElevated2,
      );
      return <Widget>[
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.space4,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          sliver: SliverToBoxAdapter(
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: DuskSpacing.maxReadingWidth,
                ),
                child: DuskGlassSurface(
                  key: const Key('gallery_empty_welcome_card'),
                  tier: isKeyboardOpen ? GlassTier.none : GlassTier.standard,
                  quality: quality,
                  borderRadius: DuskRadius.xl,
                  padding: const EdgeInsets.all(DuskSpacing.space6),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: <Widget>[
                      Container(
                        width: 64,
                        height: 64,
                        decoration: ShapeDecoration(
                          color: iconBg,
                          shape: DuskRadius.squircle(DuskRadius.md),
                        ),
                        child: Icon(
                          Icons.auto_stories_outlined,
                          size: 32,
                          color: colors.brandPrimary,
                        ),
                      ),
                      const SizedBox(height: DuskSpacing.space4),
                      Text(
                        '欢迎来到暮光酒馆',
                        style: DuskTypography.display(colors.textPrimary),
                        textAlign: TextAlign.center,
                      ),
                      const SizedBox(height: DuskSpacing.space2),
                      Text(
                        '这里还没有角色，可以手动新建一个，或从文件导入已有角色卡。',
                        textAlign: TextAlign.center,
                        style: DuskTypography.bodyCompact(colors.textSecondary),
                      ),
                      const SizedBox(height: DuskSpacing.space5),
                      Wrap(
                        alignment: WrapAlignment.center,
                        spacing: DuskSpacing.space3,
                        runSpacing: DuskSpacing.space3,
                        children: <Widget>[
                          DuskPillButton(
                            key: const Key('gallery_empty_create_button'),
                            label: '新建角色',
                            icon: Icons.edit_outlined,
                            onPressed: () => context.go(AppRoutes.galleryNew),
                          ),
                          DuskPillButton(
                            key: const Key('gallery_empty_import_button'),
                            label: '导入角色卡',
                            icon: Icons.file_upload_outlined,
                            variant: DuskPillButtonVariant.secondary,
                            isLoading: _isImporting,
                            onPressed: _importCharacter,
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
      ];
    }

    final filtered = switch (filteredAsync) {
      AsyncData(:final value) => value,
      _ => allItems,
    };

    if (filtered.isEmpty) {
      return <Widget>[
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.space4,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          sliver: SliverToBoxAdapter(
            child: SquircleCard(
              borderRadius: DuskRadius.lg,
              padding: const EdgeInsets.all(DuskSpacing.space6),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Text(
                    '未找到匹配的角色',
                    style: DuskTypography.title(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  Text(
                    '尝试更换搜索关键词或清除当前标签筛选。',
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  DuskPillButton(
                    key: const Key('gallery_clear_filters_button'),
                    label: '清除筛选',
                    variant: DuskPillButtonVariant.subtle,
                    onPressed: () {
                      _searchController.clear();
                      ref.read(galleryFilterProvider.notifier).clearFilters();
                    },
                  ),
                ],
              ),
            ),
          ),
        ),
      ];
    }

    if (filter.viewMode == GalleryViewMode.list) {
      return <Widget>[
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            0,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          sliver: SliverList.separated(
            itemCount: filtered.length,
            separatorBuilder:
                (_, _) => const SizedBox(height: DuskSpacing.space3),
            itemBuilder: (context, index) {
              final character = filtered[index];
              return _CharacterListTile(
                character: character,
                onTap: () => context.go(AppRoutes.galleryDetail(character.id)),
              );
            },
          ),
        ),
      ];
    }

    final crossAxisCount =
        width >= DuskBreakpoints.desktop
            ? 4
            : width >= DuskBreakpoints.tablet
            ? 3
            : 2;

    return <Widget>[
      SliverPadding(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          0,
          DuskSpacing.pagePaddingHorizontal,
          bottomPadding,
        ),
        sliver: SliverGrid(
          gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
            crossAxisCount: crossAxisCount,
            mainAxisSpacing: DuskSpacing.space3,
            crossAxisSpacing: DuskSpacing.space3,
            childAspectRatio: 0.78,
          ),
          delegate: SliverChildBuilderDelegate((context, index) {
            final character = filtered[index];
            final card = _CharacterGridCard(
              character: character,
              onTap: () => context.go(AppRoutes.galleryDetail(character.id)),
            );
            final level = DuskMotion.effectiveLevel(
              context,
              ref.watch(motionSettingsProvider).level,
            );
            if (level != MotionLevel.full || index >= 12) {
              return card;
            }
            return card
                .animate()
                .fadeIn(
                  duration: DuskMotion.short,
                  delay: Duration(milliseconds: index * 24),
                  curve: DuskMotion.decelerate,
                )
                .slideY(
                  begin: 0.04,
                  end: 0,
                  duration: DuskMotion.medium,
                  delay: Duration(milliseconds: index * 24),
                  curve: DuskMotion.decelerate,
                );
          }, childCount: filtered.length),
        ),
      ),
    ];
  }
}

class _TagChip extends StatelessWidget {
  const _TagChip({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bg = selected ? colors.brandPrimary : colors.surfaceElevated2;
    final fg = selected ? colors.textOnPrimary : colors.textSecondary;
    final border = selected ? Colors.transparent : colors.borderSubtle;

    return Material(
      color: bg,
      shape: DuskRadius.pillShape(side: BorderSide(color: border)),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        customBorder: DuskRadius.pillShape(),
        onTap: onTap,
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: DuskSpacing.minTouchTarget,
            minWidth: DuskSpacing.minTouchTarget,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space4,
              vertical: DuskSpacing.space2,
            ),
            child: Center(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: DuskTypography.caption(fg),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _CharacterGridCard extends StatelessWidget {
  const _CharacterGridCard({required this.character, required this.onTap});

  final CharacterSummaryDto character;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final visibleTags = character.tags.take(2).toList(growable: false);

    return SquircleCard(
      key: Key('gallery_card_${character.id}'),
      borderRadius: DuskRadius.md,
      padding: EdgeInsets.zero,
      onTap: onTap,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Expanded(
            child: CharacterAvatarView(
              name: character.name,
              avatarBlob: character.avatarBlob,
            ),
          ),
          Padding(
            padding: const EdgeInsets.all(DuskSpacing.space3),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  character.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                if (visibleTags.isNotEmpty) ...<Widget>[
                  const SizedBox(height: DuskSpacing.space1),
                  Wrap(
                    spacing: DuskSpacing.space1,
                    runSpacing: DuskSpacing.space1,
                    children: <Widget>[
                      for (final tag in visibleTags) _MiniTagBadge(label: tag),
                    ],
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _CharacterListTile extends StatelessWidget {
  const _CharacterListTile({required this.character, required this.onTap});

  final CharacterSummaryDto character;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final visibleTags = character.tags.take(3).toList(growable: false);

    return SquircleCard(
      key: Key('gallery_list_item_${character.id}'),
      borderRadius: DuskRadius.md,
      padding: const EdgeInsets.all(DuskSpacing.space3),
      onTap: onTap,
      child: Row(
        children: <Widget>[
          ClipPath(
            clipper: DuskRadius.clipper(DuskRadius.squircle(DuskRadius.sm)),
            child: SizedBox(
              width: 56,
              height: 56,
              child: CharacterAvatarView(
                name: character.name,
                avatarBlob: character.avatarBlob,
              ),
            ),
          ),
          const SizedBox(width: DuskSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  character.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                if (visibleTags.isNotEmpty) ...<Widget>[
                  const SizedBox(height: DuskSpacing.space1),
                  Wrap(
                    spacing: DuskSpacing.space1,
                    runSpacing: DuskSpacing.space1,
                    children: <Widget>[
                      for (final tag in visibleTags) _MiniTagBadge(label: tag),
                    ],
                  ),
                ],
              ],
            ),
          ),
          Icon(Icons.chevron_right_rounded, color: colors.textMuted),
        ],
      ),
    );
  }
}

class _MiniTagBadge extends StatelessWidget {
  const _MiniTagBadge({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );
    return DecoratedBox(
      decoration: ShapeDecoration(
        color: bg,
        shape: DuskRadius.squircle(DuskRadius.sm),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space2,
          vertical: 2,
        ),
        child: Text(
          label,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: DuskTypography.caption(colors.brandSecondary),
        ),
      ),
    );
  }
}

/// Reusable character avatar renderer loading immutable bytes from `vault/blobs/`.
class CharacterAvatarView extends ConsumerWidget {
  const CharacterAvatarView({
    super.key,
    required this.name,
    required this.avatarBlob,
  });

  final String name;
  final String? avatarBlob;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final blob = avatarBlob?.trim();
    if (blob == null || blob.isEmpty) {
      return _AvatarMonogram(name: name, colors: colors);
    }

    final bytesAsync = ref.watch(blobBytesProvider(blob));
    return switch (bytesAsync) {
      AsyncData(:final value) when value.isNotEmpty => LayoutBuilder(
        builder: (context, constraints) {
          final dpr = MediaQuery.devicePixelRatioOf(context);
          final targetWidth =
              constraints.hasBoundedWidth && constraints.maxWidth > 0
                  ? (constraints.maxWidth * dpr).round().clamp(64, 1024)
                  : 512;
          return Image.memory(
            value,
            fit: BoxFit.cover,
            cacheWidth: targetWidth,
            gaplessPlayback: true,
            errorBuilder:
                (_, _, _) => _AvatarMonogram(name: name, colors: colors),
          );
        },
      ),
      _ => _AvatarMonogram(name: name, colors: colors),
    };
  }
}

class _AvatarMonogram extends StatelessWidget {
  const _AvatarMonogram({required this.name, required this.colors});

  final String name;
  final DuskThemeColors colors;

  @override
  Widget build(BuildContext context) {
    final trimmed = name.trim();
    final initial =
        trimmed.isEmpty
            ? '?'
            : String.fromCharCode(trimmed.runes.first).toUpperCase();
    final bg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );
    return ColoredBox(
      color: bg,
      child: Center(
        child: Text(
          initial,
          style: DuskTypography.display(colors.brandPrimary),
        ),
      ),
    );
  }
}
