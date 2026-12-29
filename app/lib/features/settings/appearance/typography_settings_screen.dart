import 'package:dusk_tavern/core/providers/appearance/typography_settings_provider.dart';
import 'package:dusk_tavern/core/providers/font_loader_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_color_picker.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/fonts.dart' as rust_fonts;
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Typography, font import, layout, and action/speech color customization screen.
class TypographySettingsScreen extends ConsumerStatefulWidget {
  const TypographySettingsScreen({super.key});

  @override
  ConsumerState<TypographySettingsScreen> createState() =>
      _TypographySettingsScreenState();
}

class _TypographySettingsScreenState
    extends ConsumerState<TypographySettingsScreen> {
  String _fontSearch = '';
  bool _isBusy = false;

  Future<void> _importFont() async {
    setState(() => _isBusy = true);
    try {
      final face =
          await ref.read(userFontsProvider.notifier).pickAndImportFont();
      if (face != null) {
        await ref.read(fontActivationProvider.notifier).loadAndActivate(face);
      }
    } catch (e) {
      logSilentWidgetError(
        ref,
        category: 'appearance',
        action: 'import_font',
        error: e,
        contextSummary: '导入字体失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(e, fallback: '字体导入失败，请确认文件完好后重试。'),
          ),
        ),
      );
    } finally {
      if (mounted) setState(() => _isBusy = false);
    }
  }

  Future<void> _activateFace(rust_fonts.FontFaceDto face) async {
    setState(() => _isBusy = true);
    try {
      await ref.read(fontActivationProvider.notifier).loadAndActivate(face);
    } catch (e) {
      logSilentWidgetError(
        ref,
        category: 'appearance',
        action: 'activate_font',
        error: e,
        contextSummary: '加载字体失败',
      );
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(e, fallback: '无法启用所选字体，请尝试其他字体。'),
          ),
        ),
      );
    } finally {
      if (mounted) setState(() => _isBusy = false);
    }
  }

  void _openColorSheet({
    required String title,
    required Color current,
    required ValueChanged<Color> onPick,
    required VoidCallback onReset,
  }) {
    final colors = DuskThemeColors.of(context);
    var draft = current;
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(DuskRadius.lg),
      builder: (ctx) {
        return StatefulBuilder(
          builder: (ctx, setSheetState) {
            return Padding(
              padding: const EdgeInsets.all(DuskSpacing.space5),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: <Widget>[
                      Text(
                        title,
                        style: DuskTypography.title(colors.textPrimary),
                      ),
                      TextButton(
                        onPressed: () {
                          onReset();
                          Navigator.of(ctx).pop();
                        },
                        child: const Text('恢复默认'),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  DuskColorPicker(
                    selectedColor: draft,
                    onChanged: (c) {
                      setSheetState(() => draft = c);
                      onPick(c);
                    },
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  DuskPillButton(
                    label: '完成',
                    onPressed: () => Navigator.of(ctx).pop(),
                  ),
                ],
              ),
            );
          },
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final typo = ref.watch(typographySettingsProvider);
    final notifier = ref.read(typographySettingsProvider.notifier);
    final sysFontsAsync = ref.watch(systemFontsProvider);
    final userFontsAsync = ref.watch(userFontsProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    final narrationColor = DuskPalette.ensureContrast(
      typo.narrationColor ?? colors.textPrimary,
      colors.surfaceElevated1,
    );
    final actionColor = DuskPalette.ensureContrast(
      typo.actionColor ?? colors.textSecondary,
      colors.surfaceElevated1,
    );
    final speechColor = DuskPalette.ensureContrast(
      typo.speechColor ?? colors.brandPrimary,
      colors.surfaceElevated1,
    );
    final thoughtColor = DuskPalette.ensureContrast(
      typo.thoughtColor ?? colors.textMuted,
      colors.surfaceElevated1,
    );

    final basePreviewStyle = TextStyle(
      fontFamily: typo.fontFamilyOverride,
      fontSize: typo.chatFontSize,
      height: typo.lineHeight,
      letterSpacing: typo.letterSpacing,
      color: narrationColor,
    );

    return Scaffold(
      backgroundColor:
          uiStyle.hasBackgroundImage
              ? Colors.transparent
              : colors.surfaceCanvas,
      appBar: AppBar(
        leading: IconButton(
          tooltip: '返回',
          onPressed: () => context.pop(),
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        title: const Text('文字与排版'),
        actions: <Widget>[
          TextButton(onPressed: notifier.reset, child: const Text('全部重置')),
        ],
      ),
      body: ListView(
        padding: EdgeInsets.fromLTRB(
          DuskSpacing.pagePaddingHorizontal,
          DuskSpacing.space3,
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
                  // Live typography preview bubble
                  SquircleCard(
                    key: const Key('typography_preview_card'),
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '实时预览',
                          style: DuskTypography.caption(colors.textMuted),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        RichText(
                          text: TextSpan(
                            style: basePreviewStyle,
                            children: <InlineSpan>[
                              const TextSpan(text: '暮色穿过彩绘玻璃窗，'),
                              TextSpan(
                                text: '*她轻轻擦亮手中的铜灯*',
                                style: basePreviewStyle.copyWith(
                                  fontStyle: FontStyle.italic,
                                  color: actionColor,
                                ),
                              ),
                              const TextSpan(text: '，笑着说道：'),
                              TextSpan(
                                text: '“欢迎回到暮光酒馆，今晚想听什么故事？”',
                                style: basePreviewStyle.copyWith(
                                  color: speechColor,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  // Sliders
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '字号与间距',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        _TypoSlider(
                          label: '对话字号',
                          valueText: '${typo.chatFontSize.round()} 号',
                          value: typo.chatFontSize,
                          min: 13,
                          max: 22,
                          onChanged:
                              (v) => notifier.update(
                                typo.copyWith(chatFontSize: v),
                              ),
                        ),
                        _TypoSlider(
                          label: '界面整体缩放',
                          valueText: '${(typo.uiTextScale * 100).round()}%',
                          value: typo.uiTextScale,
                          min: 0.9,
                          max: 1.2,
                          onChanged:
                              (v) => notifier.update(
                                typo.copyWith(uiTextScale: v),
                              ),
                        ),
                        _TypoSlider(
                          label: '行距',
                          valueText: '${typo.lineHeight.toStringAsFixed(1)} 倍',
                          value: typo.lineHeight,
                          min: 1.2,
                          max: 2.2,
                          onChanged:
                              (v) =>
                                  notifier.update(typo.copyWith(lineHeight: v)),
                        ),
                        _TypoSlider(
                          label: '段落间距',
                          valueText:
                              '${((typo.paragraphSpacing / 16.0) * 100).round()}%',
                          value: typo.paragraphSpacing,
                          min: 0,
                          max: 16,
                          onChanged:
                              (v) => notifier.update(
                                typo.copyWith(paragraphSpacing: v),
                              ),
                        ),
                        _TypoSlider(
                          label: '字间距',
                          valueText: _formatLetterSpacing(typo.letterSpacing),
                          value: typo.letterSpacing,
                          min: -0.5,
                          max: 1.5,
                          onChanged:
                              (v) => notifier.update(
                                typo.copyWith(letterSpacing: v),
                              ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  // Layout & display toggles
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '对话布局',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              label: '气泡模式',
                              selected: typo.layout == ChatLayoutStyle.bubble,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(
                                      layout: ChatLayoutStyle.bubble,
                                    ),
                                  ),
                            ),
                            DuskOptionPill(
                              label: '扁平文档流',
                              selected: typo.layout == ChatLayoutStyle.flat,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(layout: ChatLayoutStyle.flat),
                                  ),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        Text(
                          '阅读宽度',
                          style: DuskTypography.subtitle(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              label: '较窄',
                              selected: typo.width == ChatWidth.narrow,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(width: ChatWidth.narrow),
                                  ),
                            ),
                            DuskOptionPill(
                              label: '标准',
                              selected: typo.width == ChatWidth.standard,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(width: ChatWidth.standard),
                                  ),
                            ),
                            DuskOptionPill(
                              label: '较宽',
                              selected: typo.width == ChatWidth.wide,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(width: ChatWidth.wide),
                                  ),
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        SwitchListTile(
                          contentPadding: EdgeInsets.zero,
                          title: const Text('显示头像'),
                          value: typo.showAvatars,
                          onChanged:
                              (v) => notifier.update(
                                typo.copyWith(showAvatars: v),
                              ),
                        ),
                        SwitchListTile(
                          contentPadding: EdgeInsets.zero,
                          title: const Text('气泡显示 Token 徽标'),
                          value: typo.showTokenBadges,
                          onChanged:
                              (v) => notifier.update(
                                typo.copyWith(showTokenBadges: v),
                              ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  // Text colors
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '文字配色（动作 / 言语区分）',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        _ColorRow(
                          label: '叙述正文',
                          color: narrationColor,
                          onTap:
                              () => _openColorSheet(
                                title: '叙述正文颜色',
                                current: narrationColor,
                                onPick:
                                    (c) => notifier.update(
                                      typo.copyWith(narrationColor: c),
                                    ),
                                onReset:
                                    () => notifier.update(
                                      typo.copyWith(clearNarrationColor: true),
                                    ),
                              ),
                        ),
                        _ColorRow(
                          label: '动作描写（*斜体*）',
                          color: actionColor,
                          onTap:
                              () => _openColorSheet(
                                title: '动作描写颜色',
                                current: actionColor,
                                onPick:
                                    (c) => notifier.update(
                                      typo.copyWith(actionColor: c),
                                    ),
                                onReset:
                                    () => notifier.update(
                                      typo.copyWith(clearActionColor: true),
                                    ),
                              ),
                        ),
                        _ColorRow(
                          label: '言语对白（“引号”）',
                          color: speechColor,
                          onTap:
                              () => _openColorSheet(
                                title: '言语对白颜色',
                                current: speechColor,
                                onPick:
                                    (c) => notifier.update(
                                      typo.copyWith(speechColor: c),
                                    ),
                                onReset:
                                    () => notifier.update(
                                      typo.copyWith(clearSpeechColor: true),
                                    ),
                              ),
                        ),
                        _ColorRow(
                          label: '思考过程',
                          color: thoughtColor,
                          onTap:
                              () => _openColorSheet(
                                title: '思考过程颜色',
                                current: thoughtColor,
                                onPick:
                                    (c) => notifier.update(
                                      typo.copyWith(thoughtColor: c),
                                    ),
                                onReset:
                                    () => notifier.update(
                                      typo.copyWith(clearThoughtColor: true),
                                    ),
                              ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  // Fonts
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Row(
                          mainAxisAlignment: MainAxisAlignment.spaceBetween,
                          children: <Widget>[
                            Text(
                              '字体选择',
                              style: DuskTypography.title(colors.textPrimary),
                            ),
                            DuskPillButton(
                              label: '导入字体文件',
                              icon: Icons.font_download_outlined,
                              isLoading: _isBusy,
                              onPressed: _importFont,
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              label: '仅对话正文',
                              selected: typo.fontScope == FontScope.chatOnly,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(
                                      fontScope: FontScope.chatOnly,
                                    ),
                                  ),
                            ),
                            DuskOptionPill(
                              label: '全局界面',
                              selected: typo.fontScope == FontScope.global,
                              onTap:
                                  () => notifier.update(
                                    typo.copyWith(fontScope: FontScope.global),
                                  ),
                            ),
                            DuskOptionPill(
                              label: '系统默认',
                              selected: typo.fontId == null,
                              onTap:
                                  () =>
                                      ref
                                          .read(fontActivationProvider.notifier)
                                          .clearToSystemDefault(),
                            ),
                          ],
                        ),
                        if (userFontsAsync case AsyncData(
                          :final value,
                        ) when value.isNotEmpty) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space3),
                          Text(
                            '已导入字体',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          for (final f in value)
                            ListTile(
                              contentPadding: EdgeInsets.zero,
                              title: Text(f.localizedFamily ?? f.family),
                              subtitle: Text(
                                '${f.fileName}${f.isCollection ? ' · 集合字体' : ''}',
                              ),
                              trailing: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: <Widget>[
                                  if (typo.fontId == f.id)
                                    Icon(
                                      Icons.check_rounded,
                                      color: colors.brandPrimary,
                                    ),
                                  IconButton(
                                    tooltip: '删除字体',
                                    icon: const Icon(
                                      Icons.delete_outline_rounded,
                                    ),
                                    onPressed:
                                        () => ref
                                            .read(userFontsProvider.notifier)
                                            .deleteFont(f.id),
                                  ),
                                ],
                              ),
                              onTap: () => _activateFace(f),
                            ),
                        ],
                        const SizedBox(height: DuskSpacing.space3),
                        TextField(
                          decoration: const InputDecoration(
                            isDense: true,
                            prefixIcon: Icon(Icons.search_rounded),
                            hintText: '搜索系统字体…',
                            border: OutlineInputBorder(),
                          ),
                          onChanged:
                              (v) => setState(
                                () => _fontSearch = v.trim().toLowerCase(),
                              ),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        switch (sysFontsAsync) {
                          AsyncData(:final value) => Column(
                            children: <Widget>[
                              for (final f in value
                                  .where((f) {
                                    if (_fontSearch.isEmpty) return true;
                                    final haystack =
                                        '${f.family} ${f.localizedFamily ?? ''}'
                                            .toLowerCase();
                                    return haystack.contains(_fontSearch);
                                  })
                                  .take(25))
                                ListTile(
                                  dense: true,
                                  contentPadding: EdgeInsets.zero,
                                  title: Text(f.localizedFamily ?? f.family),
                                  subtitle:
                                      f.isCollection
                                          ? const Text('字体合集（默认使用首个样式）')
                                          : null,
                                  trailing:
                                      typo.fontId == f.id
                                          ? Icon(
                                            Icons.check_rounded,
                                            color: colors.brandPrimary,
                                          )
                                          : null,
                                  onTap: () => _activateFace(f),
                                ),
                            ],
                          ),
                          AsyncError() => Text(
                            '暂时无法读取系统字体列表，可先使用默认字体或手动导入。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          _ => const Center(child: CircularProgressIndicator()),
                        },
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

String _formatLetterSpacing(double spacing) {
  if (spacing <= -0.2) return '紧凑';
  if (spacing < 0.2) return '标准';
  if (spacing < 0.8) return '偏宽';
  return '宽松';
}

class _TypoSlider extends StatelessWidget {
  const _TypoSlider({
    required this.label,
    required this.valueText,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
  });

  final String label;
  final String valueText;
  final double value;
  final double min;
  final double max;
  final ValueChanged<double> onChanged;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Column(
      children: <Widget>[
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: <Widget>[
            Text(label, style: DuskTypography.subtitle(colors.textPrimary)),
            Text(valueText, style: DuskTypography.mono(colors.textSecondary)),
          ],
        ),
        Slider(
          value: value.clamp(min, max),
          min: min,
          max: max,
          onChanged: onChanged,
        ),
      ],
    );
  }
}

class _ColorRow extends StatelessWidget {
  const _ColorRow({
    required this.label,
    required this.color,
    required this.onTap,
  });

  final String label;
  final Color color;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return ListTile(
      contentPadding: EdgeInsets.zero,
      title: Text(label, style: DuskTypography.subtitle(colors.textPrimary)),
      trailing: Container(
        width: 28,
        height: 28,
        decoration: BoxDecoration(
          color: color,
          shape: BoxShape.circle,
          border: Border.all(color: colors.borderStrong),
        ),
      ),
      onTap: onTap,
    );
  }
}
