import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance/background_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Background & wallpaper settings screen (`/settings/appearance/background`).
class BackgroundSettingsScreen extends ConsumerStatefulWidget {
  const BackgroundSettingsScreen({super.key});

  @override
  ConsumerState<BackgroundSettingsScreen> createState() =>
      _BackgroundSettingsScreenState();
}

class _BackgroundSettingsScreenState
    extends ConsumerState<BackgroundSettingsScreen> {
  late final TextEditingController _customUrlController;
  bool _fetching = false;

  @override
  void initState() {
    super.initState();
    _customUrlController = TextEditingController(
      text: ref.read(backgroundSettingsProvider).customApiUrl,
    );
  }

  @override
  void dispose() {
    _customUrlController.dispose();
    super.dispose();
  }

  Future<void> _pickLocalImage() async {
    final result = await FilePicker.platform.pickFiles(
      type: FileType.image,
      allowMultiple: false,
    );
    final path = result?.files.single.path;
    if (path == null || path.isEmpty) return;
    final ok = await ref
        .read(backgroundSettingsProvider.notifier)
        .setLocalWallpaperFromFile(path);
    if (!mounted) return;
    ScaffoldMessenger.of(
      context,
    ).showSnackBar(SnackBar(content: Text(ok ? '已设置本地壁纸' : '读取所选图片失败')));
  }

  Future<void> _handleFetchApi({bool bypassPrompt = false}) async {
    if (_fetching) return;
    setState(() => _fetching = true);
    try {
      final size = MediaQuery.sizeOf(context);
      final preferPortrait = size.height >= size.width;
      final notifier = ref.read(backgroundSettingsProvider.notifier);
      if (ref.read(backgroundSettingsProvider).apiPreset ==
          WallpaperApiPreset.custom) {
        await notifier.setCustomApiUrl(_customUrlController.text);
      }
      final res = await notifier.fetchApiWallpaper(
        bypassNonWifiPrompt: bypassPrompt,
        preferPortrait: preferPortrait,
      );
      if (!mounted) return;
      if (res.outcome == WallpaperFetchOutcome.requiresNonWifiConsent) {
        setState(() => _fetching = false);
        await _showNonWifiConsentDialog();
        return;
      }
      if (res.message != null) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text(res.message!)));
      }
    } finally {
      if (mounted) {
        setState(() => _fetching = false);
      }
    }
  }

  Future<void> _showNonWifiConsentDialog() async {
    var rememberChoice = false;
    final action = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return StatefulBuilder(
          builder: (context, setDialogState) {
            final colors = DuskThemeColors.of(context);
            return AlertDialog(
              title: const Text('当前处于非 Wi-Fi 网络'),
              content: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    '检测到您正在使用移动数据网络，联网获取高清随机壁纸将消耗流量。是否继续获取？',
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  CheckboxListTile(
                    key: const Key('non_wifi_remember_checkbox'),
                    value: rememberChoice,
                    contentPadding: EdgeInsets.zero,
                    controlAffinity: ListTileControlAffinity.leading,
                    title: Text(
                      '记住我的选择，不再提醒（可在设置页随时更改）',
                      style: DuskTypography.caption(colors.textPrimary),
                    ),
                    onChanged: (v) {
                      setDialogState(() => rememberChoice = v ?? false);
                    },
                  ),
                ],
              ),
              actions: <Widget>[
                TextButton(
                  key: const Key('non_wifi_dialog_use_cache'),
                  onPressed: () => Navigator.of(dialogContext).pop(false),
                  child: const Text('仅用缓存'),
                ),
                FilledButton(
                  key: const Key('non_wifi_dialog_continue'),
                  onPressed: () => Navigator.of(dialogContext).pop(true),
                  child: const Text('继续获取'),
                ),
              ],
            );
          },
        );
      },
    );

    if (!mounted || action == null) return;
    final notifier = ref.read(backgroundSettingsProvider.notifier);
    if (rememberChoice) {
      await notifier.setNonWifiPolicy(
        action ? NonWifiWallpaperPolicy.allow : NonWifiWallpaperPolicy.wifiOnly,
      );
    }
    if (action) {
      await _handleFetchApi(bypassPrompt: true);
    } else if (mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('已取消联网获取，继续使用本地缓存')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final bg = ref.watch(backgroundSettingsProvider);
    final downloadState = ref.watch(wallpaperDownloadStateProvider);
    final notifier = ref.read(backgroundSettingsProvider.notifier);
    final size = MediaQuery.sizeOf(context);
    final preferPortrait = size.height >= size.width;
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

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
        title: const Text('背景与壁纸'),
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
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '背景来源（默认关闭）',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              key: const Key('bg_source_none'),
                              label: '关闭背景',
                              selected: bg.source == BackgroundSource.none,
                              onTap:
                                  () =>
                                      notifier.setSource(BackgroundSource.none),
                            ),
                            DuskOptionPill(
                              key: const Key('bg_source_local'),
                              label: '本地图片',
                              selected: bg.source == BackgroundSource.localFile,
                              onTap:
                                  () => notifier.setSource(
                                    BackgroundSource.localFile,
                                  ),
                            ),
                            DuskOptionPill(
                              key: const Key('bg_source_api'),
                              label: '二次元随机 API',
                              selected:
                                  bg.source == BackgroundSource.apiDynamic,
                              onTap:
                                  () => notifier.setSource(
                                    BackgroundSource.apiDynamic,
                                  ),
                            ),
                          ],
                        ),
                        if (bg.source ==
                            BackgroundSource.localFile) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space4),
                          DuskPillButton(
                            key: const Key('bg_pick_local_button'),
                            label:
                                bg.localImagePath == null
                                    ? '从本地选择壁纸'
                                    : '更换本地壁纸',
                            icon: Icons.photo_library_outlined,
                            onPressed: _pickLocalImage,
                          ),
                        ],
                        if (bg.source ==
                            BackgroundSource.apiDynamic) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space4),
                          Text(
                            '二次元图源预设',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              for (final preset in WallpaperApiPreset.values)
                                DuskOptionPill(
                                  key: Key('bg_api_preset_${preset.name}'),
                                  label: preset.label,
                                  selected: bg.apiPreset == preset,
                                  onTap: () => notifier.setApiPreset(preset),
                                ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          if (bg.apiPreset != WallpaperApiPreset.custom)
                            Text(
                              '当前端点（${preferPortrait ? '竖屏' : '横屏'}）：${bg.resolveApiUrl(preferPortrait: preferPortrait)}',
                              style: DuskTypography.mono(colors.textSecondary),
                            )
                          else
                            TextField(
                              key: const Key('bg_custom_api_field'),
                              controller: _customUrlController,
                              decoration: const InputDecoration(
                                labelText: '自定义壁纸 API 端点',
                                hintText: 'https://example.com/random-anime',
                                border: OutlineInputBorder(),
                                isDense: true,
                              ),
                              onChanged: notifier.setCustomApiUrl,
                            ),
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            bg.hasPrefetchedImage
                                ? '已预存下一张壁纸，下次启动或换图可瞬切。'
                                : '首次获取将自动存 2 张，后续每次冷启动自动轮换并预存下一张。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              DuskPillButton(
                                key: const Key('bg_fetch_now_button'),
                                label:
                                    _fetching
                                        ? '获取中…'
                                        : (bg.hasPrefetchedImage
                                            ? '切换下一张壁纸'
                                            : '立即获取新壁纸'),
                                icon: Icons.refresh_rounded,
                                isLoading: _fetching,
                                onPressed:
                                    _fetching ? null : () => _handleFetchApi(),
                              ),
                              DuskPillButton(
                                key: const Key('bg_clear_cache_button'),
                                label: '清理缓存',
                                variant: DuskPillButtonVariant.secondary,
                                icon: Icons.delete_outline_rounded,
                                onPressed: () async {
                                  await notifier.clearWallpaperCache();
                                  if (!context.mounted) return;
                                  ScaffoldMessenger.of(context).showSnackBar(
                                    const SnackBar(content: Text('已清理壁纸缓存')),
                                  );
                                },
                              ),
                            ],
                          ),
                          if (downloadState.isDownloading) ...<Widget>[
                            const SizedBox(height: DuskSpacing.space3),
                            ClipRRect(
                              borderRadius: BorderRadius.circular(999),
                              child: LinearProgressIndicator(
                                value: downloadState.progress,
                                minHeight: 4,
                              ),
                            ),
                          ],
                          const SizedBox(height: DuskSpacing.space3),
                          SwitchListTile.adaptive(
                            key: const Key('bg_auto_rotate_cold_start_switch'),
                            contentPadding: EdgeInsets.zero,
                            title: Text(
                              '每次冷启动切换新壁纸',
                              style: DuskTypography.subtitle(
                                colors.textPrimary,
                              ),
                            ),
                            subtitle: Text(
                              '开启后将预存下一张壁纸，冷启动自动切换并在后台补充预存。',
                              style: DuskTypography.caption(
                                colors.textSecondary,
                              ),
                            ),
                            value: bg.autoRotateOnColdStart,
                            onChanged: notifier.setAutoRotateOnColdStart,
                          ),
                          const SizedBox(height: DuskSpacing.space5),
                          Text(
                            '非 Wi-Fi 网络提醒策略',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              for (final policy
                                  in NonWifiWallpaperPolicy.values)
                                DuskOptionPill(
                                  key: Key('bg_non_wifi_${policy.name}'),
                                  label: policy.label,
                                  selected: bg.nonWifiPolicy == policy,
                                  onTap:
                                      () => notifier.setNonWifiPolicy(policy),
                                ),
                            ],
                          ),
                        ],
                        if (bg.hasActiveImage &&
                            File(bg.activeImagePath!).existsSync()) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space4),
                          ClipRRect(
                            borderRadius: BorderRadius.circular(DuskRadius.md),
                            child: SizedBox(
                              height: 120,
                              width: double.infinity,
                              child: Image.file(
                                File(bg.activeImagePath!),
                                fit: BoxFit.cover,
                              ),
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  SquircleCard(
                    borderRadius: DuskRadius.lg,
                    padding: const EdgeInsets.all(DuskSpacing.space5),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          '画面融合与取色',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        _BgSliderRow(
                          label: '背景遮罩强度',
                          valueLabel: '${(bg.overlayOpacity * 100).round()}%',
                          value: bg.overlayOpacity,
                          min: 0.0,
                          max: 0.85,
                          onChanged: notifier.setOverlayOpacity,
                        ),
                        _BgSliderRow(
                          label: '背景高斯模糊',
                          valueLabel: '${bg.blurSigma.toStringAsFixed(1)} px',
                          value: bg.blurSigma,
                          min: 0.0,
                          max: 25.0,
                          onChanged: notifier.setBlurSigma,
                        ),
                        _BgSliderRow(
                          label: '卡片不透明度',
                          valueLabel: '${(bg.cardOpacity * 100).round()}%',
                          value: bg.cardOpacity,
                          min: 0.35,
                          max: 1.0,
                          onChanged: notifier.setCardOpacity,
                        ),
                        const Divider(height: DuskSpacing.space5),
                        SwitchListTile.adaptive(
                          key: const Key('bg_extract_color_switch'),
                          contentPadding: EdgeInsets.zero,
                          title: Text(
                            '通过壁纸取色',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          subtitle: Text(
                            '从当前壁纸自动提取主色并应用至莫奈主题色板。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          value: bg.extractColorFromWallpaper,
                          onChanged: notifier.setExtractColorFromWallpaper,
                          secondary:
                              bg.extractedSeedColor == null
                                  ? Icon(
                                    Icons.colorize_rounded,
                                    color: colors.brandPrimary,
                                  )
                                  : Container(
                                    width: 24,
                                    height: 24,
                                    decoration: BoxDecoration(
                                      color: bg.extractedSeedColor,
                                      shape: BoxShape.circle,
                                      border: Border.all(
                                        color: colors.borderStrong,
                                      ),
                                    ),
                                  ),
                        ),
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

class _BgSliderRow extends StatelessWidget {
  const _BgSliderRow({
    required this.label,
    required this.valueLabel,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
  });

  final String label;
  final String valueLabel;
  final double value;
  final double min;
  final double max;
  final ValueChanged<double> onChanged;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: <Widget>[
            Text(label, style: DuskTypography.subtitle(colors.textPrimary)),
            Text(valueLabel, style: DuskTypography.mono(colors.textSecondary)),
          ],
        ),
        Slider(value: value, min: min, max: max, onChanged: onChanged),
      ],
    );
  }
}
