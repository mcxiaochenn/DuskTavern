import 'package:dusk_tavern/core/providers/appearance/motion_settings_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Animation intensity & swipe-back / predictive-back gesture settings
/// (`/settings/appearance/motion`).
class MotionSettingsScreen extends ConsumerWidget {
  const MotionSettingsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final motion = ref.watch(motionSettingsProvider);
    final notifier = ref.read(motionSettingsProvider.notifier);
    final predictiveEnabled = motion.backGesture == BackGestureMode.predictive;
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
        title: const Text('动画与手势'),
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
                          '动画强度',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        Wrap(
                          spacing: DuskSpacing.space2,
                          runSpacing: DuskSpacing.space2,
                          children: <Widget>[
                            DuskOptionPill(
                              label: '完整动画',
                              selected: motion.level == MotionLevel.full,
                              onTap: () => notifier.setLevel(MotionLevel.full),
                            ),
                            DuskOptionPill(
                              label: '精简淡入',
                              selected: motion.level == MotionLevel.reduced,
                              onTap:
                                  () => notifier.setLevel(MotionLevel.reduced),
                            ),
                            DuskOptionPill(
                              label: '关闭动画',
                              selected: motion.level == MotionLevel.off,
                              onTap: () => notifier.setLevel(MotionLevel.off),
                            ),
                          ],
                        ),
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
                          '返回手势',
                          style: DuskTypography.title(colors.textPrimary),
                        ),
                        const SizedBox(height: DuskSpacing.space2),
                        SwitchListTile.adaptive(
                          key: const Key('predictive_back_switch'),
                          contentPadding: EdgeInsets.zero,
                          title: Text(
                            '预测性返回手势（默认关闭）',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          subtitle: Text(
                            'Android 14+ 边缘侧滑时实时缩略预览上一页；关闭则使用应用内侧滑或共享轴转场。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                          value: predictiveEnabled,
                          onChanged: (enabled) {
                            notifier.setBackGesture(
                              enabled
                                  ? BackGestureMode.predictive
                                  : BackGestureMode.iosSwipe,
                            );
                          },
                        ),
                        if (!predictiveEnabled) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space3),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              DuskOptionPill(
                                label: '侧滑返回',
                                selected:
                                    motion.backGesture ==
                                    BackGestureMode.iosSwipe,
                                onTap:
                                    () => notifier.setBackGesture(
                                      BackGestureMode.iosSwipe,
                                    ),
                              ),
                              DuskOptionPill(
                                label: '系统默认',
                                selected:
                                    motion.backGesture ==
                                    BackGestureMode.system,
                                onTap:
                                    () => notifier.setBackGesture(
                                      BackGestureMode.system,
                                    ),
                              ),
                            ],
                          ),
                        ],
                        if (motion.backGesture ==
                            BackGestureMode.iosSwipe) ...<Widget>[
                          const SizedBox(height: DuskSpacing.space4),
                          Text(
                            '侧滑触发区域',
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Wrap(
                            spacing: DuskSpacing.space2,
                            runSpacing: DuskSpacing.space2,
                            children: <Widget>[
                              DuskOptionPill(
                                label: '屏幕边缘 (28dp)',
                                selected:
                                    motion.swipeZone == SwipeBackZone.edge,
                                onTap:
                                    () => notifier.setSwipeZone(
                                      SwipeBackZone.edge,
                                    ),
                              ),
                              DuskOptionPill(
                                label: '宽区域 (40%)',
                                selected:
                                    motion.swipeZone == SwipeBackZone.wide,
                                onTap:
                                    () => notifier.setSwipeZone(
                                      SwipeBackZone.wide,
                                    ),
                              ),
                            ],
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            '编辑器有未保存修改时，侧滑返回会被自动拦截以防误丢内容。',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                        ],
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
