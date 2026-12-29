import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_logo.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

/// Android launcher icon switcher (`/settings/appearance/icon`).
class IconSettingsScreen extends ConsumerStatefulWidget {
  const IconSettingsScreen({super.key});

  @override
  ConsumerState<IconSettingsScreen> createState() => _IconSettingsScreenState();
}

class _IconSettingsScreenState extends ConsumerState<IconSettingsScreen> {
  String _current = 'dark';
  bool _switching = false;

  @override
  void initState() {
    super.initState();
    _loadCurrent();
  }

  Future<void> _loadCurrent() async {
    final variant = await ref.read(platformBridgeProvider).getLauncherIcon();
    if (mounted && variant != null && variant.isNotEmpty) {
      setState(() => _current = variant);
    }
  }

  Future<void> _switchTo(String variant) async {
    if (_switching || _current == variant) return;
    setState(() => _switching = true);
    try {
      final ok = await ref
          .read(platformBridgeProvider)
          .setLauncherIcon(variant);
      if (!mounted) return;
      if (ok) {
        setState(() => _current = variant);
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('已切换桌面图标，部分桌面可能需要数秒刷新。')));
      } else {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('当前设备不支持动态切换桌面图标。')));
      }
    } finally {
      if (mounted) setState(() => _switching = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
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
        title: const Text('应用图标'),
      ),
      body: ListView(
        padding: const EdgeInsets.all(DuskSpacing.pagePaddingHorizontal),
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
                        child: _IconPreviewCard(
                          label: '深色暮光',
                          selected: _current == 'dark',
                          brightness: Brightness.dark,
                          onTap: () => _switchTo('dark'),
                        ),
                      ),
                      const SizedBox(width: DuskSpacing.space3),
                      Expanded(
                        child: _IconPreviewCard(
                          label: '浅色薄荷',
                          selected: _current == 'light',
                          brightness: Brightness.light,
                          onTap: () => _switchTo('light'),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: DuskSpacing.space3),
                  Text(
                    '提示：切换后部分桌面需要数秒刷新，已固定的快捷方式可能失效。在支持的安卓系统上开启桌面「主题图标」后，图标会自动适配桌面主题色。',
                    style: DuskTypography.caption(colors.textSecondary),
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

class _IconPreviewCard extends StatelessWidget {
  const _IconPreviewCard({
    required this.label,
    required this.selected,
    required this.brightness,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final Brightness brightness;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return SquircleCard(
      borderRadius: DuskRadius.lg,
      borderColor: selected ? colors.brandPrimary : colors.borderSubtle,
      padding: const EdgeInsets.all(DuskSpacing.space4),
      onTap: onTap,
      child: Column(
        children: <Widget>[
          DuskLogo(size: 72, forceBrightness: brightness),
          const SizedBox(height: DuskSpacing.space3),
          Text(label, style: DuskTypography.subtitle(colors.textPrimary)),
          const SizedBox(height: DuskSpacing.space1),
          Icon(
            selected ? Icons.check_circle_rounded : Icons.circle_outlined,
            size: 18,
            color: selected ? colors.brandPrimary : colors.textMuted,
          ),
        ],
      ),
    );
  }
}
