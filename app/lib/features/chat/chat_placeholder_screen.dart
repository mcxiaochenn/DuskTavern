import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// Dusklight placeholder screen for the chat stage route.
class ChatPlaceholderScreen extends StatelessWidget {
  const ChatPlaceholderScreen({super.key, this.chatId});

  final String? chatId;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final iconBg = Color.alphaBlend(
      colors.brandTintSubtle,
      colors.surfaceElevated2,
    );

    final bottomPadding =
        MediaQuery.paddingOf(context).bottom +
        DuskSpacing.pagePaddingHorizontal;

    return SafeArea(
      bottom: false,
      child: Center(
        child: SingleChildScrollView(
          padding: EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.pagePaddingHorizontal,
            bottomPadding,
          ),
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              maxWidth: DuskSpacing.maxReadingWidth,
            ),
            child: SquircleCard(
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
                      Icons.chat_bubble_outline,
                      size: 28,
                      color: colors.brandPrimary,
                    ),
                  ),
                  const SizedBox(height: DuskSpacing.space4),
                  Text('对话', style: DuskTypography.display(colors.textPrimary)),
                  if (chatId != null && chatId!.trim().isNotEmpty) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space2),
                    Text(
                      '已创建会话：$chatId',
                      key: const Key('chat_placeholder_session_id'),
                      style: DuskTypography.mono(colors.brandPrimary),
                    ),
                  ],
                  const SizedBox(height: DuskSpacing.space2),
                  Text(
                    '流式对话与分支树舞台将在后续版本开放。消息列表严格保持零毛玻璃开销以保障高刷流畅度。',
                    textAlign: TextAlign.center,
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  const SizedBox(height: DuskSpacing.space5),
                  DuskPillButton(
                    label: '返回角色库',
                    icon: Icons.style_outlined,
                    variant: DuskPillButtonVariant.subtle,
                    onPressed: () => context.go(AppRoutes.gallery),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
