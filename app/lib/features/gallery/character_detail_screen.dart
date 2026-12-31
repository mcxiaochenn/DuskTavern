import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/preset_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/world_info_provider.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_rich_preview.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Normalizes character card version tags so values already prefixed with
/// `v`/`V` (e.g. `v1.0`, `V2.0`) never render as `vv1.0`.
String formatCharacterVersionLabel(String raw) {
  final trimmed = raw.trim();
  if (trimmed.isEmpty) {
    return '';
  }
  if (trimmed.startsWith('v') || trimmed.startsWith('V')) {
    return 'v${trimmed.substring(1)}';
  }
  return 'v$trimmed';
}

/// Character detail screen supporting chat creation, PNG export (with V2
/// backfill toggle and downgrade warnings), World Info binding, and deletion.
class CharacterDetailScreen extends ConsumerStatefulWidget {
  const CharacterDetailScreen({super.key, required this.characterId});

  final String characterId;

  @override
  ConsumerState<CharacterDetailScreen> createState() =>
      _CharacterDetailScreenState();
}

class _CharacterDetailScreenState extends ConsumerState<CharacterDetailScreen> {
  bool _isStartingChat = false;
  bool _isExporting = false;
  bool _isExportingCharx = false;
  bool _isDeleting = false;
  int _greetingIndex = 0;

  @override
  void didUpdateWidget(covariant CharacterDetailScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.characterId != widget.characterId) {
      _greetingIndex = 0;
    }
  }

  Future<void> _startNewChat(CharacterDetailDto detail) async {
    if (_isStartingChat) {
      return;
    }
    setState(() => _isStartingChat = true);
    try {
      final personas = switch (ref.read(personaListProvider)) {
        AsyncData(:final value) => value,
        _ => const <PersonaDto>[],
      };
      String? defaultPersonaId;
      for (final p in personas) {
        if (p.isDefault) {
          defaultPersonaId = p.id;
          break;
        }
      }
      String? defaultPresetId;
      try {
        final presetState = await ref.read(presetListProvider.future);
        defaultPresetId = presetState.defaultPreset?.id;
      } catch (_) {
        defaultPresetId = null;
      }
      if (!mounted) {
        return;
      }
      final meta = await ref
          .read(galleryProvider.notifier)
          .startChat(
            characterId: detail.id,
            personaId: defaultPersonaId,
            presetId: defaultPresetId,
          );
      if (!mounted) {
        return;
      }
      context.go(AppRoutes.chatDetail(meta.id));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('创建对话失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isStartingChat = false);
      }
    }
  }

  Future<void> _openExportFlow(CharacterDetailDto detail) async {
    if (_isExporting) {
      return;
    }
    final colors = DuskThemeColors.of(context);
    var writeV2Backfill = true;

    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return StatefulBuilder(
          builder: (context, setDialogState) {
            return AlertDialog(
              backgroundColor: colors.surfaceElevated1,
              shape: DuskRadius.squircle(
                DuskRadius.lg,
                side: BorderSide(color: colors.borderStrong),
              ),
              title: Text(
                '导出角色卡 PNG',
                style: DuskTypography.title(colors.textPrimary),
              ),
              content: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    '将角色数据打包为可分享的 PNG 图片文件。',
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  SwitchListTile(
                    key: const Key('export_v2_backfill_switch'),
                    contentPadding: EdgeInsets.zero,
                    value: writeV2Backfill,
                    onChanged:
                        (value) =>
                            setDialogState(() => writeV2Backfill = value),
                    title: Text(
                      '兼容旧版角色卡格式',
                      style: DuskTypography.subtitle(colors.textPrimary),
                    ),
                    subtitle: Text(
                      '同时写入旧版兼容信息，方便在其他旧版工具中导入',
                      style: DuskTypography.caption(colors.textSecondary),
                    ),
                  ),
                ],
              ),
              actions: <Widget>[
                DuskPillButton(
                  label: '取消',
                  variant: DuskPillButtonVariant.subtle,
                  onPressed: () => Navigator.of(dialogContext).pop(false),
                ),
                DuskPillButton(
                  key: const Key('export_confirm_button'),
                  label: '生成 PNG',
                  variant: DuskPillButtonVariant.primary,
                  onPressed: () => Navigator.of(dialogContext).pop(true),
                ),
              ],
            );
          },
        );
      },
    );

    if (confirmed != true || !mounted) {
      return;
    }

    setState(() => _isExporting = true);
    try {
      final result = await ref
          .read(galleryProvider.notifier)
          .exportPng(id: detail.id, writeV2Backfill: writeV2Backfill);
      if (!mounted) {
        return;
      }

      if (result.warnings.isNotEmpty) {
        setState(() => _isExporting = false);
        final proceed = await _showExportWarningsDialog(
          result.warnings,
          wroteV2Backfill: result.wroteV2Backfill,
        );
        if (proceed != true || !mounted) {
          return;
        }
        setState(() => _isExporting = true);
      }

      final sanitized = detail.name.trim().replaceAll(
        RegExp(r'[\\/:*?"<>|]+'),
        '_',
      );
      final suggested = sanitized.isEmpty ? detail.id : sanitized;
      final savedPath = await ref
          .read(characterFileTransferProvider)
          .saveExportedPng(
            suggestedFileName: '$suggested.png',
            pngBytes: result.pngBytes,
          );
      if (!mounted) {
        return;
      }
      if (savedPath != null) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('角色卡 PNG 已保存：$savedPath')));
      }
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('导出失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isExporting = false);
      }
    }
  }

  Future<void> _openCharxExportFlow(CharacterDetailDto detail) async {
    if (_isExportingCharx) {
      return;
    }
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
            '导出为资源包',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '把角色连同全部随卡资源与绑定的世界书打包成一个资源包文件，方便在其他设备上完整导入。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('charx_export_confirm_button'),
              label: '生成资源包',
              variant: DuskPillButtonVariant.primary,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );

    if (confirmed != true || !mounted) {
      return;
    }

    setState(() => _isExportingCharx = true);
    try {
      final result = await ref
          .read(galleryProvider.notifier)
          .exportCharx(id: detail.id);
      if (!mounted) {
        return;
      }

      if (result.warnings.isNotEmpty) {
        setState(() => _isExportingCharx = false);
        final proceed = await _showCharxWarningsDialog(result.warnings);
        if (proceed != true || !mounted) {
          return;
        }
        setState(() => _isExportingCharx = true);
      }

      final sanitized = detail.name.trim().replaceAll(
        RegExp(r'[\\/:*?"<>|]+'),
        '_',
      );
      final suggested = sanitized.isEmpty ? detail.id : sanitized;
      final savedPath = await ref
          .read(characterFileTransferProvider)
          .saveExportedCharx(
            suggestedFileName: '$suggested.charx',
            charxBytes: result.charxBytes,
          );
      if (!mounted) {
        return;
      }
      if (savedPath != null) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('角色资源包已保存：$savedPath')));
      }
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('导出失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isExportingCharx = false);
      }
    }
  }

  Future<bool?> _showCharxWarningsDialog(List<String> warnings) {
    final colors = DuskThemeColors.of(context);
    return showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('charx_warnings_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '导出提示',
            style: DuskTypography.title(colors.semanticWarning),
          ),
          content: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  '打包过程中产生以下提示信息，请确认是否继续保存：',
                  style: DuskTypography.bodyCompact(colors.textSecondary),
                ),
                const SizedBox(height: DuskSpacing.space3),
                for (final warning in warnings)
                  Padding(
                    padding: const EdgeInsets.only(bottom: DuskSpacing.space2),
                    child: Text(
                      '• $warning',
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                    ),
                  ),
              ],
            ),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('charx_warnings_proceed_button'),
              label: '继续保存',
              variant: DuskPillButtonVariant.primary,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
  }

  Future<bool?> _showExportWarningsDialog(
    List<String> warnings, {
    required bool wroteV2Backfill,
  }) {
    final colors = DuskThemeColors.of(context);
    final dialogTitle = wroteV2Backfill ? '兼容性提示' : '导出提示';
    final dialogIntro =
        wroteV2Backfill
            ? '部分高级设定在旧版格式中无法完整表达，但完整数据已保留在新版格式中：'
            : '导出过程中产生以下提示信息，请确认是否继续保存 PNG：';
    return showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('export_warnings_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            dialogTitle,
            style: DuskTypography.title(colors.semanticWarning),
          ),
          content: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  dialogIntro,
                  style: DuskTypography.bodyCompact(colors.textSecondary),
                ),
                const SizedBox(height: DuskSpacing.space3),
                for (final warning in warnings)
                  Padding(
                    padding: const EdgeInsets.only(bottom: DuskSpacing.space2),
                    child: Text(
                      '• $warning',
                      style: DuskTypography.bodyCompact(colors.textPrimary),
                    ),
                  ),
              ],
            ),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('export_warnings_proceed_button'),
              label: '继续保存',
              variant: DuskPillButtonVariant.primary,
              onPressed: () => Navigator.of(dialogContext).pop(true),
            ),
          ],
        );
      },
    );
  }

  Future<void> _manageWorldInfoBindings(
    CharacterDetailDto detail,
    List<WorldInfoSummaryDto> allBooks,
  ) async {
    final colors = DuskThemeColors.of(context);
    final selected = Set<String>.from(detail.boundWorldInfoIds);
    final existingIds = <String>{for (final b in allBooks) b.id};
    final danglingIds = detail.boundWorldInfoIds
        .where((id) => !existingIds.contains(id))
        .toList(growable: false);
    final totalOptions = allBooks.length + danglingIds.length;

    final saved = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return StatefulBuilder(
          builder: (context, setDialogState) {
            return AlertDialog(
              backgroundColor: colors.surfaceElevated1,
              shape: DuskRadius.squircle(
                DuskRadius.lg,
                side: BorderSide(color: colors.borderStrong),
              ),
              title: Text(
                '绑定世界书',
                style: DuskTypography.title(colors.textPrimary),
              ),
              content: SizedBox(
                width: 420,
                child:
                    totalOptions == 0
                        ? Text(
                          '当前没有可用世界书，请先在「世界书」页面新建。',
                          style: DuskTypography.bodyCompact(
                            colors.textSecondary,
                          ),
                        )
                        : ListView.builder(
                          shrinkWrap: true,
                          itemCount: totalOptions,
                          itemBuilder: (context, index) {
                            if (index < allBooks.length) {
                              final book = allBooks[index];
                              final checked = selected.contains(book.id);
                              return CheckboxListTile(
                                key: Key('bind_wi_${book.id}'),
                                value: checked,
                                onChanged: (value) {
                                  setDialogState(() {
                                    if (value == true) {
                                      selected.add(book.id);
                                    } else {
                                      selected.remove(book.id);
                                    }
                                  });
                                },
                                title: Text(
                                  book.name,
                                  style: DuskTypography.subtitle(
                                    colors.textPrimary,
                                  ),
                                ),
                                subtitle: Text(
                                  '${book.entryCount} 条目',
                                  style: DuskTypography.caption(
                                    colors.textSecondary,
                                  ),
                                ),
                              );
                            }
                            final missingId =
                                danglingIds[index - allBooks.length];
                            final checked = selected.contains(missingId);
                            return CheckboxListTile(
                              key: Key('bind_wi_missing_$missingId'),
                              value: checked,
                              onChanged: (value) {
                                setDialogState(() {
                                  if (value == true) {
                                    selected.add(missingId);
                                  } else {
                                    selected.remove(missingId);
                                  }
                                });
                              },
                              title: Text(
                                '已删除或不可用 ($missingId)',
                                style: DuskTypography.subtitle(
                                  colors.semanticWarning,
                                ),
                              ),
                              subtitle: Text(
                                '取消勾选可解除此失效绑定',
                                style: DuskTypography.caption(
                                  colors.textSecondary,
                                ),
                              ),
                            );
                          },
                        ),
              ),
              actions: <Widget>[
                DuskPillButton(
                  label: '取消',
                  variant: DuskPillButtonVariant.subtle,
                  onPressed: () => Navigator.of(dialogContext).pop(false),
                ),
                if (totalOptions > 0)
                  DuskPillButton(
                    key: const Key('char_save_wi_bindings_button'),
                    label: '保存绑定',
                    variant: DuskPillButtonVariant.primary,
                    onPressed: () => Navigator.of(dialogContext).pop(true),
                  ),
              ],
            );
          },
        );
      },
    );

    if (saved != true || !mounted) {
      return;
    }

    try {
      await ref
          .read(galleryProvider.notifier)
          .saveCharacter(
            CharacterDetailDto(
              id: detail.id,
              rev: detail.rev,
              updatedAt: detail.updatedAt,
              name: detail.name,
              nickname: detail.nickname,
              avatarBlob: detail.avatarBlob,
              description: detail.description,
              personality: detail.personality,
              scenario: detail.scenario,
              firstMes: detail.firstMes,
              mesExample: detail.mesExample,
              systemPrompt: detail.systemPrompt,
              postHistoryInstructions: detail.postHistoryInstructions,
              alternateGreetings: detail.alternateGreetings,
              groupOnlyGreetings: detail.groupOnlyGreetings,
              creator: detail.creator,
              characterVersion: detail.characterVersion,
              creatorNotes: detail.creatorNotes,
              tags: detail.tags,
              sourceSpec: detail.sourceSpec,
              boundWorldInfoIds: selected.toList(growable: false),
              assets: detail.assets,
              regexScripts: detail.regexScripts,
              extensionsJson: detail.extensionsJson,
            ),
          );
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('已更新角色绑定的世界书')));
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('保存绑定失败：${_formatError(error)}')));
    }
  }

  Future<void> _confirmDelete(CharacterDetailDto detail) async {
    if (_isDeleting) {
      return;
    }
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
            '删除角色「${detail.name}」？',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '删除后将从角色库移除，已有的历史对话记录不会丢失。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('char_delete_confirm_button'),
              label: '确认删除',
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
    setState(() => _isDeleting = true);
    try {
      await ref.read(galleryProvider.notifier).deleteCharacterById(detail.id);
      if (!mounted) {
        return;
      }
      context.go(AppRoutes.gallery);
    } catch (error) {
      if (!mounted) {
        return;
      }
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text('删除失败：${_formatError(error)}')));
    } finally {
      if (mounted) {
        setState(() => _isDeleting = false);
      }
    }
  }

  String _formatError(Object error) {
    DuskDiagnosticLog.record(
      DuskDiagnosticEntry(
        timestamp: DateTime.now(),
        category: 'ui',
        action: 'character_detail_error',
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
    final detailAsync = ref.watch(characterDetailProvider(widget.characterId));
    final booksAsync = ref.watch(worldInfoListProvider);
    final allBooks = switch (booksAsync) {
      AsyncData(:final value) => value,
      _ => const <WorldInfoSummaryDto>[],
    };
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    return switch (detailAsync) {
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
                    '无法加载角色详情',
                    style: DuskTypography.title(colors.semanticDanger),
                  ),
                  const SizedBox(height: DuskSpacing.space2),
                  Text(
                    _formatError(error),
                    style: DuskTypography.mono(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  DuskPillButton(
                    label: '返回角色库',
                    icon: Icons.arrow_back,
                    variant: DuskPillButtonVariant.secondary,
                    onPressed: () => context.go(AppRoutes.gallery),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
      AsyncData(:final value) => _buildDetailBody(
        context: context,
        colors: colors,
        detail: value,
        allBooks: allBooks,
        bottomPadding: bottomPadding,
      ),
    };
  }

  Widget _buildDetailBody({
    required BuildContext context,
    required DuskThemeColors colors,
    required CharacterDetailDto detail,
    required List<WorldInfoSummaryDto> allBooks,
    required double bottomPadding,
  }) {
    final bookById = <String, WorldInfoSummaryDto>{
      for (final b in allBooks) b.id: b,
    };
    final greetings = <String>[
      if (detail.firstMes.trim().isNotEmpty) detail.firstMes,
      for (final alt in detail.alternateGreetings)
        if (alt.trim().isNotEmpty) alt,
    ];
    final safeGreetingIdx =
        greetings.isEmpty ? 0 : _greetingIndex.clamp(0, greetings.length - 1);
    final versionLabel = formatCharacterVersionLabel(detail.characterVersion);

    return DuskSubPageScaffold(
      title: detail.name,
      backButtonKey: const Key('char_detail_back'),
      backTooltip: '返回角色库',
      onBack: () => context.go(AppRoutes.gallery),
      actions: <Widget>[
        IconButton(
          key: const Key('char_edit_button'),
          tooltip: '编辑角色',
          constraints: const BoxConstraints(
            minWidth: DuskSpacing.minTouchTarget,
            minHeight: DuskSpacing.minTouchTarget,
          ),
          onPressed: () => context.go(AppRoutes.galleryEdit(detail.id)),
          icon: Icon(Icons.edit_outlined, color: colors.textPrimary),
        ),
        IconButton(
          key: const Key('char_delete_button'),
          tooltip: '删除角色',
          constraints: const BoxConstraints(
            minWidth: DuskSpacing.minTouchTarget,
            minHeight: DuskSpacing.minTouchTarget,
          ),
          onPressed: _isDeleting ? null : () => _confirmDelete(detail),
          icon: Icon(
            Icons.delete_outline_rounded,
            color: colors.semanticDanger,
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
                    borderRadius: DuskRadius.xl,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Row(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            ClipPath(
                              clipper: DuskRadius.clipper(
                                DuskRadius.squircle(DuskRadius.md),
                              ),
                              child: SizedBox(
                                width: 96,
                                height: 112,
                                child: CharacterAvatarView(
                                  name: detail.name,
                                  avatarBlob: detail.avatarBlob,
                                ),
                              ),
                            ),
                            const SizedBox(width: DuskSpacing.space4),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: <Widget>[
                                  Text(
                                    detail.name,
                                    style: DuskTypography.display(
                                      colors.textPrimary,
                                    ),
                                  ),
                                  if (detail.nickname != null &&
                                      detail.nickname!
                                          .trim()
                                          .isNotEmpty) ...<Widget>[
                                    const SizedBox(height: DuskSpacing.space1),
                                    Text(
                                      '昵称：${detail.nickname}',
                                      style: DuskTypography.bodyCompact(
                                        colors.textSecondary,
                                      ),
                                    ),
                                  ],
                                  const SizedBox(height: DuskSpacing.space2),
                                  Wrap(
                                    spacing: DuskSpacing.space2,
                                    runSpacing: DuskSpacing.space1,
                                    children: <Widget>[
                                      _MetaPill(label: detail.sourceSpec),
                                      if (detail.creator.trim().isNotEmpty)
                                        _MetaPill(
                                          label: '作者 ${detail.creator}',
                                        ),
                                      if (versionLabel.isNotEmpty)
                                        _MetaPill(label: versionLabel),
                                    ],
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        if (detail.tags.isNotEmpty) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space4),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              for (final tag in detail.tags)
                                _MetaPill(label: '#$tag'),
                            ],
                          ),
                        ],
                        const SizedBox(height: DuskSpacing.space5),
                        Wrap(
                          spacing: DuskSpacing.space3,
                          runSpacing: DuskSpacing.space3,
                          children: <Widget>[
                            DuskPillButton(
                              key: const Key('char_start_chat_button'),
                              label: '开始新对话',
                              icon: Icons.chat_bubble_outline_rounded,
                              isLoading: _isStartingChat,
                              onPressed: () => _startNewChat(detail),
                            ),
                            DuskPillButton(
                              key: const Key('char_export_png_button'),
                              label: '导出 PNG',
                              icon: Icons.download_outlined,
                              variant: DuskPillButtonVariant.secondary,
                              isLoading: _isExporting,
                              onPressed: () => _openExportFlow(detail),
                            ),
                            DuskPillButton(
                              key: const Key('char_export_charx_button'),
                              label: '导出资源包',
                              icon: Icons.inventory_2_outlined,
                              variant: DuskPillButtonVariant.secondary,
                              isLoading: _isExportingCharx,
                              onPressed: () => _openCharxExportFlow(detail),
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  _SectionCard(
                    title: '开场白（共 ${greetings.length} 个候选）',
                    content:
                        greetings.isEmpty
                            ? '（未设置开场白）'
                            : greetings[safeGreetingIdx],
                    enableMarkdown: greetings.isNotEmpty,
                    allowRawToggle: greetings.isNotEmpty,
                    pagerCount: greetings.length,
                    pagerIndex: safeGreetingIdx,
                    onPagerChanged:
                        greetings.length > 1
                            ? (next) => setState(() => _greetingIndex = next)
                            : null,
                  ),
                  if (detail.description.trim().isNotEmpty) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space4),
                    _SectionCard(
                      title: '角色描述',
                      content: detail.description,
                      enableMarkdown: false,
                      allowRawToggle: true,
                    ),
                  ],
                  if (detail.personality.trim().isNotEmpty) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space4),
                    _SectionCard(
                      title: '性格特征',
                      content: detail.personality,
                      enableMarkdown: false,
                      allowRawToggle: true,
                    ),
                  ],
                  if (detail.scenario.trim().isNotEmpty) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space4),
                    _SectionCard(
                      title: '背景场景',
                      content: detail.scenario,
                      enableMarkdown: false,
                      allowRawToggle: true,
                    ),
                  ],
                  const SizedBox(height: DuskSpacing.space4),
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Row(
                          children: <Widget>[
                            Expanded(
                              child: Text(
                                '绑定世界书',
                                style: DuskTypography.title(colors.textPrimary),
                              ),
                            ),
                            DuskPillButton(
                              key: const Key('char_manage_wi_button'),
                              label: '管理绑定',
                              icon: Icons.menu_book_outlined,
                              variant: DuskPillButtonVariant.subtle,
                              onPressed:
                                  () => _manageWorldInfoBindings(
                                    detail,
                                    allBooks,
                                  ),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        if (detail.boundWorldInfoIds.isEmpty)
                          Text(
                            '尚未绑定世界书。',
                            style: DuskTypography.bodyCompact(colors.textMuted),
                          )
                        else
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              for (final bookId in detail.boundWorldInfoIds)
                                ActionChip(
                                  backgroundColor: colors.surfaceElevated2,
                                  side: BorderSide(color: colors.borderSubtle),
                                  label: Text(
                                    bookById[bookId]?.name ?? '已移除的世界书',
                                    style: DuskTypography.bodyCompact(
                                      bookById[bookId] != null
                                          ? colors.textPrimary
                                          : colors.textMuted,
                                    ),
                                  ),
                                  onPressed:
                                      bookById[bookId] == null
                                          ? null
                                          : () => context.go(
                                            AppRoutes.worldInfoDetail(bookId),
                                          ),
                                ),
                            ],
                          ),
                      ],
                    ),
                  ),
                  if (detail.creatorNotes.trim().isNotEmpty ||
                      detail.assets.isNotEmpty) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space4),
                    SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: <Widget>[
                          Text(
                            '附加元数据',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                          if (detail.creatorNotes
                              .trim()
                              .isNotEmpty) ...<Widget>[
                            const SizedBox(height: DuskSpacing.space2),
                            SelectableText(
                              detail.creatorNotes,
                              style: DuskTypography.bodyCompact(
                                colors.textSecondary,
                              ),
                            ),
                          ],
                          if (detail.assets.isNotEmpty) ...<Widget>[
                            const SizedBox(height: DuskSpacing.space3),
                            Text(
                              '随卡资源：共 ${detail.assets.length} 项',
                              style: DuskTypography.caption(colors.textMuted),
                            ),
                          ],
                        ],
                      ),
                    ),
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

class _MetaPill extends StatelessWidget {
  const _MetaPill({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final bg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );
    return DecoratedBox(
      decoration: ShapeDecoration(color: bg, shape: DuskRadius.pillShape()),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space1,
        ),
        child: Text(label, style: DuskTypography.caption(colors.textSecondary)),
      ),
    );
  }
}

class _SectionCard extends StatefulWidget {
  const _SectionCard({
    required this.title,
    required this.content,
    this.enableMarkdown = false,
    this.allowRawToggle = false,
    this.pagerCount = 0,
    this.pagerIndex = 0,
    this.onPagerChanged,
  });

  final String title;
  final String content;
  final bool enableMarkdown;
  final bool allowRawToggle;
  final int pagerCount;
  final int pagerIndex;
  final ValueChanged<int>? onPagerChanged;

  @override
  State<_SectionCard> createState() => _SectionCardState();
}

class _SectionCardState extends State<_SectionCard> {
  bool _showRaw = false;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hasPager = widget.pagerCount > 1 && widget.onPagerChanged != null;

    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            children: <Widget>[
              Expanded(
                child: Text(
                  widget.title,
                  style: DuskTypography.title(colors.textPrimary),
                ),
              ),
              if (widget.allowRawToggle)
                TextButton(
                  style: TextButton.styleFrom(
                    visualDensity: VisualDensity.compact,
                    padding: const EdgeInsets.symmetric(
                      horizontal: DuskSpacing.space2,
                      vertical: DuskSpacing.space1,
                    ),
                    minimumSize: const Size(0, 32),
                    tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                  ),
                  onPressed: () => setState(() => _showRaw = !_showRaw),
                  child: Text(
                    _showRaw ? '预览' : '原文',
                    style: DuskTypography.caption(colors.brandPrimary),
                  ),
                ),
            ],
          ),
          if (hasPager) ...<Widget>[
            const SizedBox(height: DuskSpacing.space2),
            DecoratedBox(
              decoration: ShapeDecoration(
                color: colors.surfaceElevated2.withValues(alpha: 0.72),
                shape: DuskRadius.pillShape(
                  side: BorderSide(color: colors.borderSubtle),
                ),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  IconButton(
                    key: const Key('char_greeting_prev'),
                    tooltip: '上一个候选开场白',
                    visualDensity: VisualDensity.compact,
                    constraints: const BoxConstraints(
                      minWidth: 32,
                      minHeight: 30,
                    ),
                    padding: EdgeInsets.zero,
                    onPressed:
                        widget.pagerIndex > 0
                            ? () =>
                                widget.onPagerChanged!(widget.pagerIndex - 1)
                            : null,
                    icon: Icon(
                      Icons.chevron_left_rounded,
                      size: 18,
                      color:
                          widget.pagerIndex > 0
                              ? colors.textSecondary
                              : colors.textMuted.withValues(alpha: 0.45),
                    ),
                  ),
                  Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 4),
                    child: Text(
                      '${widget.pagerIndex + 1} / ${widget.pagerCount}',
                      key: const Key('char_greeting_counter'),
                      style: DuskTypography.mono(
                        colors.textSecondary,
                      ).copyWith(fontSize: 12),
                    ),
                  ),
                  IconButton(
                    key: const Key('char_greeting_next'),
                    tooltip: '下一个候选开场白',
                    visualDensity: VisualDensity.compact,
                    constraints: const BoxConstraints(
                      minWidth: 32,
                      minHeight: 30,
                    ),
                    padding: EdgeInsets.zero,
                    onPressed:
                        widget.pagerIndex < widget.pagerCount - 1
                            ? () =>
                                widget.onPagerChanged!(widget.pagerIndex + 1)
                            : null,
                    icon: Icon(
                      Icons.chevron_right_rounded,
                      size: 18,
                      color:
                          widget.pagerIndex < widget.pagerCount - 1
                              ? colors.textSecondary
                              : colors.textMuted.withValues(alpha: 0.45),
                    ),
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: DuskSpacing.space3),
          if (_showRaw || !widget.allowRawToggle)
            SelectableText(
              widget.content,
              style: DuskTypography.body(colors.textPrimary),
            )
          else
            DuskRichPreview(
              text: widget.content,
              enableMarkdown: widget.enableMarkdown,
            ),
        ],
      ),
    );
  }
}
