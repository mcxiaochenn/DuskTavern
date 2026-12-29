import 'package:dusk_tavern/core/platform/device_info_service.dart';
import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/core/providers/developer_mode_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_floating_top_bar.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_logo.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/api/providers.dart' as rust_providers;
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

const String _kFallbackMotto = '暮色渐浓，故事正好';
const String _kAuthorGithubUrl = 'https://github.com/mcxiaochenn';
const String _kAuthorBlogUrl = 'https://blog.mcxiaochen.top';
const String _kRepoUrl = 'https://github.com/mcxiaochenn/DuskTavern';
const String _kIssuesUrl = 'https://github.com/mcxiaochenn/DuskTavern/issues';
const int _kDevModeUnlockTaps = 7;

/// Hand-written Riverpod 3.x notifier fetching a live Hitokoto (一言) quote
/// through Rust `dusk_core`, with graceful offline fallback.
class HitokotoNotifier extends AsyncNotifier<HitokotoQuoteDto> {
  @override
  Future<HitokotoQuoteDto> build() async {
    try {
      final gateway = ref.watch(providerProbeGatewayProvider);
      return await gateway.fetchHitokoto();
    } catch (_) {
      return const HitokotoQuoteDto(text: _kFallbackMotto);
    }
  }

  /// Refreshes the quote from Hitokoto API (keeps previous quote if offline).
  Future<void> refreshQuote() async {
    final gateway = ref.read(providerProbeGatewayProvider);
    final previous = switch (state) {
      AsyncData(:final value) => value,
      _ => const HitokotoQuoteDto(text: _kFallbackMotto),
    };
    try {
      final next = await gateway.fetchHitokoto();
      if (ref.mounted) {
        state = AsyncData(next);
      }
    } catch (_) {
      if (ref.mounted) {
        state = AsyncData(previous);
      }
    }
  }
}

/// Global provider for the About screen Hitokoto quote.
final hitokotoQuoteProvider =
    AsyncNotifierProvider<HitokotoNotifier, HitokotoQuoteDto>(
      HitokotoNotifier.new,
    );

/// Fetches the author's GitHub avatar via Rust with 7-day local caching.
/// Returns null when offline or uninitialized so the UI falls back cleanly.
final githubAvatarProvider = FutureProvider.family<Uint8List?, String>((
  ref,
  login,
) async {
  try {
    return await rust_providers.fetchGithubAvatar(login: login, size: 160);
  } catch (_) {
    return null;
  }
});

/// Dusklight Glass About screen (`/settings/about`) with an atmospheric gradient
/// hero, live Hitokoto motto, device/OS card, author card, project links,
/// open-source licenses, and 7-tap Developer Options unlock on the version row.
class AboutScreen extends ConsumerStatefulWidget {
  const AboutScreen({super.key});

  @override
  ConsumerState<AboutScreen> createState() => _AboutScreenState();
}

class _AboutScreenState extends ConsumerState<AboutScreen> {
  int _versionTapCount = 0;
  DateTime? _lastVersionTapAt;
  bool _isRefreshingQuote = false;

  Future<void> _handleVersionTap() async {
    final alreadyEnabled = ref.read(developerModeProvider);
    final messenger = ScaffoldMessenger.of(context);
    if (alreadyEnabled) {
      messenger.hideCurrentSnackBar();
      messenger.showSnackBar(
        const SnackBar(content: Text('开发者选项已开启，可在设置页底部进入')),
      );
      return;
    }

    final now = DateTime.now();
    if (_lastVersionTapAt != null &&
        now.difference(_lastVersionTapAt!) > const Duration(seconds: 2)) {
      _versionTapCount = 0;
    }
    _lastVersionTapAt = now;
    _versionTapCount += 1;

    final remaining = _kDevModeUnlockTaps - _versionTapCount;
    if (remaining <= 0) {
      _versionTapCount = 0;
      await ref.read(developerModeProvider.notifier).setEnabled(true);
      if (!mounted) {
        return;
      }
      messenger.hideCurrentSnackBar();
      messenger.showSnackBar(
        const SnackBar(content: Text('已开启开发者选项，返回设置页即可查看')),
      );
      return;
    }

    if (remaining <= 4) {
      messenger.hideCurrentSnackBar();
      messenger.showSnackBar(
        SnackBar(
          duration: const Duration(milliseconds: 900),
          content: Text('再点击 $remaining 次即可开启开发者选项'),
        ),
      );
    }
  }

  Future<void> _refreshQuote() async {
    if (_isRefreshingQuote) {
      return;
    }
    setState(() => _isRefreshingQuote = true);
    try {
      await ref.read(hitokotoQuoteProvider.notifier).refreshQuote();
    } finally {
      if (mounted) {
        setState(() => _isRefreshingQuote = false);
      }
    }
  }

  Future<void> _openLink(String url) async {
    final bridge = ref.read(platformBridgeProvider);
    final opened = await bridge.openExternalUrl(url);
    if (!mounted || opened) {
      return;
    }
    await Clipboard.setData(ClipboardData(text: url));
    if (!mounted) {
      return;
    }
    ScaffoldMessenger.of(
      context,
    ).showSnackBar(SnackBar(content: Text('已复制链接：$url')));
  }

  void _showPrivacyDialog() {
    final colors = DuskThemeColors.of(context);
    showDialog<void>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text('隐私说明', style: DuskTypography.title(colors.textPrimary)),
          content: Text(
            'DuskTavern 是本地优先的开源客户端：你的角色卡、世界书与聊天记录均保存在本地设备，API Key 仅加密保存在系统安全存储中；除你主动发起的模型对话、关于页一言、GitHub 作者头像及更新检查（可关闭）外，不会向任何服务器上传个人数据。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '知道了',
              onPressed: () => Navigator.of(dialogContext).pop(),
            ),
          ],
        );
      },
    );
  }

  void _showCreditsDialog() {
    final colors = DuskThemeColors.of(context);
    showDialog<void>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text(
            '致谢与开源技术',
            style: DuskTypography.title(colors.textPrimary),
          ),
          content: Text(
            '感谢 Flutter、Rust、flutter_rust_bridge、Riverpod、go_router、skrifa、fl_chart、flutter_svg、dynamic_color、flutter_animate、animations、一言（Hitokoto）以及开放角色卡规范社区。液态弹性交互理念参考 mochi-compose 与 AndroidLiquidGlass（Apache-2.0）。',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '知道了',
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
    final isLight = Theme.of(context).brightness == Brightness.light;
    final quoteAsync = ref.watch(hitokotoQuoteProvider);
    final deviceAsync = ref.watch(deviceInfoProvider);
    final bottomPadding =
        MediaQuery.paddingOf(context).bottom + DuskSpacing.space6;

    final heroTopGlow = colors.brandPrimary.withValues(
      alpha: isLight ? 0.16 : 0.24,
    );
    final heroMidGlow = colors.semanticInfo.withValues(
      alpha: isLight ? 0.12 : 0.14,
    );

    final uiStyle = DuskUiStyleTheme.of(context);
    final hasBg = uiStyle.hasBackgroundImage;
    final canvasBg = hasBg ? Colors.transparent : colors.surfaceCanvas;
    final versionPillBg =
        hasBg
            ? uiStyle.resolveCardColor(colors.surfaceElevated1)
            : Colors.transparent;

    return ColoredBox(
      color: canvasBg,
      child: Stack(
        children: <Widget>[
          ListView(
            padding: EdgeInsets.only(bottom: bottomPadding),
            children: <Widget>[
              // Atmospheric Dusklight gradient hero inspired by clean modern About layouts.
              Container(
                decoration: BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    colors: <Color>[heroTopGlow, heroMidGlow, canvasBg],
                    stops: const <double>[0.0, 0.55, 1.0],
                  ),
                ),
                child: SafeArea(
                  bottom: false,
                  child: Center(
                    child: ConstrainedBox(
                      constraints: const BoxConstraints(
                        maxWidth: DuskSpacing.maxReadingWidth,
                      ),
                      child: Padding(
                        padding: const EdgeInsets.fromLTRB(
                          DuskSpacing.pagePaddingHorizontal,
                          DuskSpacing.space8 + DuskSpacing.space4,
                          DuskSpacing.pagePaddingHorizontal,
                          DuskSpacing.space6,
                        ),
                        child: Column(
                          children: <Widget>[
                            const DuskLogo(size: 84),
                            const SizedBox(height: DuskSpacing.space4),
                            Text(
                              'DuskTavern',
                              style: DuskTypography.display(
                                isLight
                                    ? colors.brandPrimaryDeep
                                    : colors.brandPrimary,
                              ).copyWith(fontSize: 28, height: 1.2),
                            ),
                            const SizedBox(height: DuskSpacing.space1),
                            Text(
                              '暮光酒馆',
                              style: DuskTypography.bodyCompact(
                                hasBg
                                    ? colors.textPrimary.withValues(alpha: 0.85)
                                    : colors.textSecondary,
                              ),
                            ),
                            const SizedBox(height: DuskSpacing.space2),
                            DecoratedBox(
                              decoration:
                                  hasBg
                                      ? ShapeDecoration(
                                        color: versionPillBg,
                                        shape: DuskRadius.pillShape(
                                          side: BorderSide(
                                            color:
                                                isLight
                                                    ? Colors.white.withValues(
                                                      alpha: 0.72,
                                                    )
                                                    : colors.glassTopHighlight,
                                          ),
                                        ),
                                      )
                                      : const BoxDecoration(),
                              child: Material(
                                type: MaterialType.transparency,
                                child: InkWell(
                                  key: const Key('about_version_tap'),
                                  borderRadius: BorderRadius.circular(
                                    DuskRadius.pill,
                                  ),
                                  onTap: _handleVersionTap,
                                  child: Padding(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: DuskSpacing.space3,
                                      vertical: DuskSpacing.space1,
                                    ),
                                    child: Text(
                                      formatDisplayAppVersion(),
                                      key: const Key('about_version_text'),
                                      style: DuskTypography.mono(
                                        hasBg
                                            ? colors.textPrimary.withValues(
                                              alpha: 0.88,
                                            )
                                            : colors.textSecondary,
                                      ),
                                    ),
                                  ),
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.pagePaddingHorizontal,
                ),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      maxWidth: DuskSpacing.maxReadingWidth,
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: <Widget>[
                        // Card 1: Live Hitokoto motto + Device & OS info (bold value / muted caption).
                        _buildMottoAndDeviceCard(
                          colors: colors,
                          quoteAsync: quoteAsync,
                          deviceAsync: deviceAsync,
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        // Card 2: Developer profile card.
                        SquircleCard(
                          key: const Key('about_author_card'),
                          borderRadius: DuskRadius.lg,
                          padding: const EdgeInsets.symmetric(
                            horizontal: DuskSpacing.space4,
                            vertical: DuskSpacing.space3,
                          ),
                          onTap: () => _openLink(_kAuthorGithubUrl),
                          child: Row(
                            children: <Widget>[
                              _AuthorAvatar(colors: colors),
                              const SizedBox(width: DuskSpacing.space3),
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: <Widget>[
                                    Text(
                                      '辰渊尘 | ChenDusk',
                                      style: DuskTypography.subtitle(
                                        colors.textPrimary,
                                      ),
                                    ),
                                    const SizedBox(height: 2),
                                    Text(
                                      '@mcxiaochenn',
                                      key: const Key('about_author_handle'),
                                      style: DuskTypography.caption(
                                        colors.textSecondary,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              Icon(
                                Icons.chevron_right_rounded,
                                color: colors.textMuted,
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(height: DuskSpacing.space3),
                        // Card 3: Project & links.
                        _AboutGroupCard(
                          items: <_AboutRowItem>[
                            _AboutRowItem(
                              key: const Key('about_update_row'),
                              title: '检查更新',
                              subtitle:
                                  kAppBuildChannel == 'release'
                                      ? '当前通道：稳定版'
                                      : '当前通道：开发版',
                              onTap:
                                  () => context.push(AppRoutes.settingsUpdate),
                            ),
                            _AboutRowItem(
                              key: const Key('about_blog_row'),
                              title: '官方网站 / 博客',
                              subtitle: 'blog.mcxiaochen.top',
                              onTap: () => _openLink(_kAuthorBlogUrl),
                            ),
                            _AboutRowItem(
                              key: const Key('about_feedback_row'),
                              title: '反馈与建议',
                              subtitle: '前往 GitHub Issues 提交问题或建议',
                              onTap: () => _openLink(_kIssuesUrl),
                            ),
                            _AboutRowItem(
                              key: const Key('about_privacy_row'),
                              title: '隐私说明',
                              subtitle: '本地优先，不收集聊天记录与密钥',
                              onTap: _showPrivacyDialog,
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space4),
                        Padding(
                          padding: const EdgeInsets.only(
                            left: DuskSpacing.space2,
                            bottom: DuskSpacing.space2,
                          ),
                          child: Text(
                            '其他',
                            style: DuskTypography.caption(colors.textSecondary),
                          ),
                        ),
                        // Card 4: Open-source repository, licenses & credits.
                        _AboutGroupCard(
                          items: <_AboutRowItem>[
                            _AboutRowItem(
                              key: const Key('about_repo_row'),
                              title: '项目地址',
                              subtitle: '本项目基于 MIT 协议开源',
                              onTap: () => _openLink(_kRepoUrl),
                            ),
                            _AboutRowItem(
                              key: const Key('about_licenses_row'),
                              title: '引用与开源许可',
                              onTap:
                                  () => showLicensePage(
                                    context: context,
                                    applicationName: 'DuskTavern（暮光酒馆）',
                                    applicationVersion:
                                        formatDisplayAppVersion(),
                                    applicationLegalese:
                                        '© 2026 ChenDusk & DuskTavern (MIT License)',
                                  ),
                            ),
                            _AboutRowItem(
                              key: const Key('about_credits_row'),
                              title: '贡献者与致谢',
                              onTap: _showCreditsDialog,
                            ),
                          ],
                        ),
                        const SizedBox(height: DuskSpacing.space6),
                        Text(
                          '© 2026 ChenDusk & DuskTavern',
                          textAlign: TextAlign.center,
                          style: DuskTypography.caption(colors.textMuted),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ],
          ),
          Positioned(
            top: 0,
            left: 0,
            right: 0,
            child: SafeArea(
              bottom: false,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.pagePaddingHorizontal,
                  vertical: DuskSpacing.space2,
                ),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      maxWidth: DuskSpacing.maxReadingWidth,
                    ),
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: DuskFloatingIconButton(
                        buttonKey: const Key('about_back_button'),
                        icon: Icons.arrow_back_rounded,
                        tooltip: '返回设置',
                        onPressed: () {
                          if (context.canPop()) {
                            context.pop();
                          } else {
                            context.go(AppRoutes.settings);
                          }
                        },
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildMottoAndDeviceCard({
    required DuskThemeColors colors,
    required AsyncValue<HitokotoQuoteDto> quoteAsync,
    required AsyncValue<DeviceEnvironmentInfo> deviceAsync,
  }) {
    final quote = switch (quoteAsync) {
      AsyncData(:final value) => value,
      _ => const HitokotoQuoteDto(text: _kFallbackMotto),
    };
    final sourceParts = <String>[
      if (quote.fromWho != null && quote.fromWho!.trim().isNotEmpty)
        quote.fromWho!.trim(),
      if (quote.from != null && quote.from!.trim().isNotEmpty)
        '「${quote.from!.trim()}」',
    ];

    final device = switch (deviceAsync) {
      AsyncData(:final value) => value,
      _ => const DeviceEnvironmentInfo(
        deviceModel: '读取中…',
        osName: '系统版本',
        osVersion: '…',
        osBuild: '…',
      ),
    };

    return SquircleCard(
      key: const Key('about_device_card'),
      borderRadius: DuskRadius.lg,
      padding: const EdgeInsets.all(DuskSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      quote.text,
                      key: const Key('about_hitokoto_text'),
                      style: DuskTypography.display(
                        colors.textPrimary,
                      ).copyWith(fontSize: 20, height: 1.35),
                    ),
                    if (sourceParts.isNotEmpty) ...<Widget>[
                      const SizedBox(height: DuskSpacing.space1),
                      Text(
                        '—— ${sourceParts.join(' · ')}',
                        key: const Key('about_hitokoto_source'),
                        style: DuskTypography.caption(colors.textMuted),
                      ),
                    ],
                  ],
                ),
              ),
              IconButton(
                key: const Key('about_hitokoto_refresh'),
                tooltip: '换一句一言',
                constraints: const BoxConstraints(
                  minWidth: DuskSpacing.minTouchTarget,
                  minHeight: DuskSpacing.minTouchTarget,
                ),
                onPressed: _isRefreshingQuote ? null : _refreshQuote,
                icon:
                    _isRefreshingQuote
                        ? SizedBox(
                          width: 16,
                          height: 16,
                          child: CircularProgressIndicator(
                            strokeWidth: 2,
                            color: colors.brandPrimary,
                          ),
                        )
                        : Icon(
                          Icons.refresh_rounded,
                          size: 18,
                          color: colors.textMuted,
                        ),
              ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space4),
          _DeviceInfoBlock(value: device.deviceModel, label: '设备型号'),
          const SizedBox(height: DuskSpacing.space3),
          _DeviceInfoBlock(value: device.osVersion, label: device.osName),
          const SizedBox(height: DuskSpacing.space3),
          _DeviceInfoBlock(value: device.osBuild, label: '系统版本'),
        ],
      ),
    );
  }
}

class _AuthorAvatar extends ConsumerWidget {
  const _AuthorAvatar({required this.colors});

  final DuskThemeColors colors;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final avatarAsync = ref.watch(githubAvatarProvider('mcxiaochenn'));
    final bytes = switch (avatarAsync) {
      AsyncData(:final value) => value,
      _ => null,
    };

    if (bytes != null && bytes.isNotEmpty) {
      return ClipOval(
        child: Image.memory(
          bytes,
          key: const Key('about_author_avatar_image'),
          width: 48,
          height: 48,
          fit: BoxFit.cover,
          errorBuilder: (_, _, _) => _fallback(),
        ),
      );
    }
    return _fallback();
  }

  Widget _fallback() {
    return Container(
      width: 48,
      height: 48,
      decoration: ShapeDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[colors.brandSecondary, colors.brandPrimaryDeep],
        ),
        shape: const CircleBorder(),
      ),
      child: Center(
        child: Text('尘', style: DuskTypography.title(colors.textOnPrimary)),
      ),
    );
  }
}

class _DeviceInfoBlock extends StatelessWidget {
  const _DeviceInfoBlock({required this.value, required this.label});

  final String value;
  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(value, style: DuskTypography.subtitle(colors.textPrimary)),
        const SizedBox(height: 2),
        Text(label, style: DuskTypography.caption(colors.textMuted)),
      ],
    );
  }
}

class _AboutRowItem {
  const _AboutRowItem({
    this.key,
    required this.title,
    this.subtitle,
    required this.onTap,
  });

  final Key? key;
  final String title;
  final String? subtitle;
  final VoidCallback onTap;
}

class _AboutGroupCard extends StatelessWidget {
  const _AboutGroupCard({required this.items});

  final List<_AboutRowItem> items;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return SquircleCard(
      borderRadius: DuskRadius.lg,
      padding: EdgeInsets.zero,
      child: Column(
        children: <Widget>[
          for (var i = 0; i < items.length; i++) ...<Widget>[
            InkWell(
              key: items[i].key,
              onTap: items[i].onTap,
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  minHeight: DuskSpacing.minTouchTarget + 10,
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: DuskSpacing.space4,
                    vertical: DuskSpacing.space3,
                  ),
                  child: Row(
                    children: <Widget>[
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            Text(
                              items[i].title,
                              style: DuskTypography.subtitle(
                                colors.textPrimary,
                              ),
                            ),
                            if (items[i].subtitle != null) ...<Widget>[
                              const SizedBox(height: 2),
                              Text(
                                items[i].subtitle!,
                                style: DuskTypography.caption(
                                  colors.textSecondary,
                                ),
                              ),
                            ],
                          ],
                        ),
                      ),
                      Icon(
                        Icons.chevron_right_rounded,
                        color: colors.textMuted,
                      ),
                    ],
                  ),
                ),
              ),
            ),
            if (i < items.length - 1)
              Divider(
                height: 1,
                indent: DuskSpacing.space4,
                endIndent: DuskSpacing.space4,
                color: colors.borderSubtle,
              ),
          ],
        ],
      ),
    );
  }
}
