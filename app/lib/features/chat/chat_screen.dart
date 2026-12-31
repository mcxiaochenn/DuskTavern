import 'dart:async';
import 'dart:io';

import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/providers/backup_storage_provider.dart';
import 'package:dusk_tavern/core/providers/chat_session_provider.dart';
import 'package:dusk_tavern/core/providers/gallery_provider.dart';
import 'package:dusk_tavern/core/providers/group_chat_provider.dart';
import 'package:dusk_tavern/core/providers/settings_providers.dart';
import 'package:dusk_tavern/core/providers/usage_provider.dart';
import 'package:dusk_tavern/core/router/adaptive_scaffold.dart';
import 'package:dusk_tavern/core/router/app_router.dart';
import 'package:dusk_tavern/core/security/credential_store.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/theme/dusk_ui_style.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_motion.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_menu.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_glass_surface.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/chat/widgets/author_note_sheet.dart';
import 'package:dusk_tavern/features/chat/widgets/chat_clipboard.dart';
import 'package:dusk_tavern/features/chat/widgets/chat_summary_sheet.dart';
import 'package:dusk_tavern/features/chat/widgets/composer_dock.dart';
import 'package:dusk_tavern/features/chat/widgets/group_member_sheet.dart';
import 'package:dusk_tavern/features/chat/widgets/group_speaker_bar.dart';
import 'package:dusk_tavern/features/chat/widgets/message_bubble.dart';
import 'package:dusk_tavern/features/chat/widgets/prompt_inspector_panel.dart';
import 'package:dusk_tavern/features/gallery/gallery_screen.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:share_plus/share_plus.dart';

/// Desktop workbench pane widths (`docs/DESIGN_SYSTEM.md` §6).
const double _kWorkbenchSidebarWidth = 280.0;
const double _kWorkbenchInspectorWidth = 320.0;

/// Minimum central reading width preserved before a pane is auto-hidden.
const double _kWorkbenchMinCenterWidth = 480.0;

/// Whether the desktop three-pane workbench fits the current window.
bool isDesktopWorkbench(BuildContext context) =>
    MediaQuery.sizeOf(context).width >= DuskBreakpoints.desktop;

/// Whether the right inspector pane still leaves enough reading width.
bool workbenchInspectorFits(BuildContext context, {required bool sidebarOpen}) {
  final available =
      MediaQuery.sizeOf(context).width - DuskBreakpoints.desktopRailWidth;
  final sidebarWidth = sidebarOpen ? _kWorkbenchSidebarWidth : 0.0;
  return available - sidebarWidth - _kWorkbenchInspectorWidth >=
      _kWorkbenchMinCenterWidth;
}

/// Desktop three-pane workbench: session / member sidebar + stage + inspector.
///
/// Narrow windows (`< 1024`) keep the single-column stage untouched; the
/// inspector is opened from the top bar as a modal sheet instead.
class _ChatWorkbench extends StatelessWidget {
  const _ChatWorkbench({
    required this.stage,
    required this.sidebar,
    required this.inspector,
    required this.sidebarOpen,
    required this.inspectorOpen,
  });

  final Widget stage;
  final Widget sidebar;
  final Widget inspector;
  final bool sidebarOpen;
  final bool inspectorOpen;

  @override
  Widget build(BuildContext context) {
    if (!isDesktopWorkbench(context)) {
      return stage;
    }
    final showInspector =
        inspectorOpen &&
        workbenchInspectorFits(context, sidebarOpen: sidebarOpen);
    return Row(
      key: const Key('chat_workbench'),
      children: <Widget>[
        if (sidebarOpen)
          SizedBox(width: _kWorkbenchSidebarWidth, child: sidebar),
        Expanded(child: stage),
        if (showInspector)
          SizedBox(width: _kWorkbenchInspectorWidth, child: inspector),
      ],
    );
  }
}

/// Flat (zero-blur) frame for the left workbench sidebar.
class _WorkbenchSidebarFrame extends StatelessWidget {
  const _WorkbenchSidebarFrame({required this.title, required this.child});

  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final background =
        uiStyle.hasBackgroundImage
            ? uiStyle.resolveCardColor(colors.surfaceBase)
            : colors.surfaceBase;
    return DecoratedBox(
      key: const Key('chat_workbench_sidebar'),
      decoration: BoxDecoration(
        color: background,
        border: Border(right: BorderSide(color: colors.borderSubtle)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Padding(
            padding: const EdgeInsets.fromLTRB(
              DuskSpacing.space4,
              DuskSpacing.space4,
              DuskSpacing.space4,
              DuskSpacing.space2,
            ),
            child: Text(
              title,
              style: DuskTypography.subtitle(colors.textPrimary),
            ),
          ),
          Expanded(child: child),
        ],
      ),
    );
  }
}

/// Flat (zero-blur) frame for the right inspector pane.
class _WorkbenchInspectorFrame extends StatelessWidget {
  const _WorkbenchInspectorFrame({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final uiStyle = DuskUiStyleTheme.of(context);
    final background =
        uiStyle.hasBackgroundImage
            ? uiStyle.resolveCardColor(colors.surfaceBase)
            : colors.surfaceBase;
    return DecoratedBox(
      key: const Key('chat_workbench_inspector'),
      decoration: BoxDecoration(
        color: background,
        border: Border(left: BorderSide(color: colors.borderSubtle)),
      ),
      child: child,
    );
  }
}

/// Session switcher rendered inside the desktop workbench sidebar.
class _SessionSidebarList extends ConsumerWidget {
  const _SessionSidebarList({this.currentChatId});

  final String? currentChatId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final chats = switch (ref.watch(chatListProvider)) {
      AsyncData(:final value) => value,
      _ => const <ChatSummaryDto>[],
    };
    final groups = switch (ref.watch(groupChatListProvider)) {
      AsyncData(:final value) => value,
      _ => const <GroupChatSummaryDto>[],
    };
    if (chats.isEmpty && groups.isEmpty) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(DuskSpacing.space4),
          child: Text(
            '暂无会话',
            style: DuskTypography.bodyCompact(colors.textMuted),
          ),
        ),
      );
    }
    return ListView(
      key: const Key('chat_workbench_session_list'),
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space2,
        0,
        DuskSpacing.space2,
        DuskSpacing.space4,
      ),
      children: <Widget>[
        for (final group in groups)
          _WorkbenchTile(
            key: Key('workbench_group_${group.id}'),
            title: group.title,
            icon: Icons.groups_rounded,
            selected: false,
            onTap: () => context.go(AppRoutes.groupChatDetail(group.id)),
          ),
        for (final chat in chats)
          _WorkbenchTile(
            key: Key('workbench_chat_${chat.id}'),
            title: chat.title,
            icon: Icons.chat_bubble_outline_rounded,
            selected: chat.id == currentChatId,
            onTap: () => context.go(AppRoutes.chatDetail(chat.id)),
          ),
      ],
    );
  }
}

/// Present group members rendered inside the desktop workbench sidebar.
class _GroupMemberSidebarList extends StatelessWidget {
  const _GroupMemberSidebarList({
    required this.members,
    required this.characters,
  });

  final List<GroupMemberDto> members;
  final Map<String, CharacterSummaryDto> characters;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    if (members.isEmpty) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(DuskSpacing.space4),
          child: Text(
            '暂无在场成员',
            style: DuskTypography.bodyCompact(colors.textMuted),
          ),
        ),
      );
    }
    return ListView(
      key: const Key('chat_workbench_member_list'),
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space2,
        0,
        DuskSpacing.space2,
        DuskSpacing.space4,
      ),
      children: <Widget>[
        for (final member in members)
          _WorkbenchTile(
            key: Key('workbench_member_${member.characterId}'),
            title: characters[member.characterId]?.name ?? member.characterId,
            icon:
                member.muted
                    ? Icons.volume_off_rounded
                    : Icons.record_voice_over_rounded,
            selected: false,
            onTap: null,
          ),
      ],
    );
  }
}

class _WorkbenchTile extends StatelessWidget {
  const _WorkbenchTile({
    super.key,
    required this.title,
    required this.icon,
    required this.selected,
    required this.onTap,
  });

  final String title;
  final IconData icon;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: Material(
        color: selected ? colors.brandTintSubtle : Colors.transparent,
        shape: DuskRadius.squircle(DuskRadius.sm),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: DuskSpacing.space3,
              vertical: DuskSpacing.space2,
            ),
            child: Row(
              children: <Widget>[
                Icon(icon, size: 18, color: colors.textSecondary),
                const SizedBox(width: DuskSpacing.space2),
                Expanded(
                  child: Text(
                    title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.bodyCompact(
                      selected ? colors.brandPrimaryDeep : colors.textPrimary,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Compact icon button used by the workbench top-bar toggles.
class _WorkbenchToggleButton extends StatelessWidget {
  const _WorkbenchToggleButton({
    required this.buttonKey,
    required this.tooltip,
    required this.icon,
    required this.onPressed,
  });

  final Key buttonKey;
  final String tooltip;
  final IconData icon;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return IconButton(
      key: buttonKey,
      tooltip: tooltip,
      constraints: const BoxConstraints(
        minWidth: DuskSpacing.minTouchTarget,
        minHeight: DuskSpacing.minTouchTarget,
      ),
      onPressed: onPressed,
      icon: Icon(
        icon,
        color: onPressed == null ? colors.textMuted : colors.textSecondary,
      ),
    );
  }
}

/// Builds the sidebar / inspector toggles mounted in the chat top bar.
///
/// Desktop windows get collapsible pane toggles; narrow windows get a single
/// button opening the same inspector as a modal sheet.
List<Widget> buildWorkbenchTopBarButtons(
  BuildContext context, {
  required String keyPrefix,
  required bool sidebarOpen,
  required bool inspectorOpen,
  required VoidCallback onToggleSidebar,
  required VoidCallback onToggleInspector,
  required VoidCallback onOpenInspectorSheet,
}) {
  if (!isDesktopWorkbench(context)) {
    return <Widget>[
      _WorkbenchToggleButton(
        buttonKey: Key('${keyPrefix}_inspector_sheet_button'),
        tooltip: '打开检查器',
        icon: Icons.fact_check_outlined,
        onPressed: onOpenInspectorSheet,
      ),
    ];
  }
  final fits = workbenchInspectorFits(context, sidebarOpen: sidebarOpen);
  return <Widget>[
    _WorkbenchToggleButton(
      buttonKey: Key('${keyPrefix}_sidebar_toggle_button'),
      tooltip: sidebarOpen ? '收起侧栏' : '展开侧栏',
      icon:
          sidebarOpen
              ? Icons.view_sidebar_rounded
              : Icons.view_sidebar_outlined,
      onPressed: onToggleSidebar,
    ),
    _WorkbenchToggleButton(
      buttonKey: Key('${keyPrefix}_inspector_toggle_button'),
      tooltip: fits ? (inspectorOpen ? '收起检查器' : '展开检查器') : '打开检查器',
      icon: Icons.fact_check_outlined,
      onPressed: fits ? onToggleInspector : onOpenInspectorSheet,
    ),
  ];
}

/// Immersive Dusklight Glass single-character chat stage (`/chat/:chatId`).
///
/// Performance guardrail (`AGENTS.md` §4.2, `DESIGN_SYSTEM.md` §5.2):
/// - Exactly TWO frosted glass surfaces exist on screen simultaneously in
///   `full` / `balanced` quality: top bar (`GlassTier.standard`) + bottom
///   composer dock (`GlassTier.standard`).
/// - Message items inside `ListView.builder` NEVER use `BackdropFilter`.
/// - In `GlassQuality.lowOverhead`, zero `BackdropFilter` nodes are mounted.
class ChatScreen extends ConsumerStatefulWidget {
  const ChatScreen({super.key, required this.chatId});

  final String chatId;

  @override
  ConsumerState<ChatScreen> createState() => _ChatScreenState();
}

class _ChatScreenState extends ConsumerState<ChatScreen> {
  final TextEditingController _composerController = TextEditingController();
  final FocusNode _composerFocusNode = FocusNode();
  final ScrollController _scrollController = ScrollController();
  bool _hasPerformedInitialScroll = false;
  String? _expandedActionMsgId;
  bool _quickNavVisible = false;
  Timer? _quickNavHideTimer;
  bool _workbenchSidebarOpen = true;
  bool _workbenchInspectorOpen = true;

  static String _sessionSignature(ChatSessionState session) {
    final note = session.meta.authorNote;
    final sum = session.meta.summary;
    return <String>[
      session.activePathMessages.length.toString(),
      session.activeLeafMsgId ?? '',
      for (final m in session.activePathMessages)
        if (m.isHidden) 'H:${m.id}',
      note.enabled.toString(),
      note.depth.toString(),
      note.role.name,
      note.content,
      sum.enabled.toString(),
      sum.injectDepth.toString(),
      sum.coveredUntilMsgId ?? '',
      sum.content,
      session.meta.presetId ?? '',
      session.meta.personaId ?? '',
      session.reasoningOverride?.mode?.name ?? '',
      session.reasoningOverride?.effort?.name ?? '',
      session.reasoningOverride?.budgetTokens?.toString() ?? '',
    ].join('|');
  }

  Future<void> _openSummarySheet(
    ChatSessionState session,
    GlassQuality quality,
  ) async {
    _dismissKeyboard();
    final profiles = switch (ref.read(providerProfilesProvider)) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final notifier = ref.read(chatSessionProvider(widget.chatId).notifier);
    await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder:
          (_) => ChatSummarySheet(
            initialSummary: session.meta.summary,
            quality: quality,
            profiles: profiles,
            onSave: (summary) async {
              await notifier.saveStorySummary(summary);
            },
            onGenerate:
                ({
                  required bool incremental,
                  String? auxProviderProfileId,
                  String? auxModelId,
                  required ValueChanged<String> onPartialText,
                  ValueChanged<String>? onJobStarted,
                  ValueChanged<String>? onErrorMessage,
                }) => notifier.runSummarizeChat(
                  incremental: incremental,
                  auxProviderProfileId: auxProviderProfileId,
                  auxModelId: auxModelId,
                  onPartialText: onPartialText,
                  onJobStarted: onJobStarted,
                  onErrorMessage: onErrorMessage,
                ),
            onCancelJob: notifier.cancelSummaryJob,
          ),
    );
  }

  Future<void> _openInspectorSheet(ChatSessionState session) async {
    final colors = DuskThemeColors.of(context);
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: colors.surfaceBase,
      shape: DuskRadius.squircleTop(DuskRadius.xl),
      builder:
          (sheetContext) => SafeArea(
            child: SizedBox(
              height: MediaQuery.sizeOf(sheetContext).height * 0.82,
              child: Consumer(
                builder: (context, sheetRef, _) {
                  final liveSession = switch (sheetRef.watch(
                    chatSessionProvider(widget.chatId),
                  )) {
                    AsyncData(:final value) => value,
                    _ => session,
                  };
                  return PromptInspectorPanel(
                    chatId: widget.chatId,
                    isGroup: false,
                    composerController: _composerController,
                    reasoningOverride: liveSession.reasoningOverride,
                    sessionSignature: _sessionSignature(liveSession),
                  );
                },
              ),
            ),
          ),
    );
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _hasPerformedInitialScroll) {
        return;
      }
      final current = ref.read(chatSessionProvider(widget.chatId));
      if (current case AsyncData(
        :final value,
      ) when value.activePathMessages.isNotEmpty) {
        _hasPerformedInitialScroll = true;
        _jumpToBottomNow(settleOnceMore: true);
      }
    });
  }

  @override
  void dispose() {
    _quickNavHideTimer?.cancel();
    _composerController.dispose();
    _composerFocusNode.dispose();
    _scrollController.dispose();
    super.dispose();
  }

  void _dismissKeyboard() {
    _composerFocusNode.unfocus();
    FocusManager.instance.primaryFocus?.unfocus();
  }

  void _revealQuickNav() {
    if (!mounted) {
      return;
    }
    if (!_quickNavVisible) {
      setState(() => _quickNavVisible = true);
    }
    _quickNavHideTimer?.cancel();
    _quickNavHideTimer = Timer(const Duration(seconds: 2), () {
      if (mounted && _quickNavVisible) {
        setState(() => _quickNavVisible = false);
      }
    });
  }

  void _animateScrollTo(double targetOffset) {
    if (!_scrollController.hasClients) {
      return;
    }
    final clamped = targetOffset.clamp(
      0.0,
      _scrollController.position.maxScrollExtent,
    );
    _revealQuickNav();
    final motion = ref.read(motionSettingsProvider);
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    if (disableAnimations || motion.level == MotionLevel.off) {
      _scrollController.jumpTo(clamped);
    } else {
      _scrollController.animateTo(
        clamped,
        duration: DuskMotion.medium,
        curve: DuskMotion.decelerate,
      );
    }
  }

  void _scrollPageBy(double direction) {
    if (!_scrollController.hasClients) {
      return;
    }
    final pos = _scrollController.position;
    final step = (pos.viewportDimension * 0.72).clamp(180.0, 560.0);
    _animateScrollTo(pos.pixels + direction * step);
  }

  void _jumpToBottomNow({bool settleOnceMore = false}) {
    if (!mounted || !_scrollController.hasClients) {
      return;
    }
    _scrollController.jumpTo(_scrollController.position.maxScrollExtent);
    if (settleOnceMore) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || !_scrollController.hasClients) {
          return;
        }
        final nextMax = _scrollController.position.maxScrollExtent;
        if ((nextMax - _scrollController.position.pixels).abs() > 1.0) {
          _scrollController.jumpTo(nextMax);
        }
      });
    }
  }

  void _scrollToBottomIfNearEnd({
    bool force = false,
    bool settleTwice = false,
  }) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_scrollController.hasClients) {
        return;
      }
      final position = _scrollController.position;
      final distanceFromBottom = position.maxScrollExtent - position.pixels;
      if (force || distanceFromBottom <= 160) {
        _jumpToBottomNow(settleOnceMore: settleTwice);
      }
    });
  }

  PersonaDto? _resolveActivePersona(
    ChatMetaDto meta,
    List<PersonaDto> personas,
  ) {
    final targetId = meta.personaId;
    if (targetId != null && targetId.isNotEmpty) {
      for (final p in personas) {
        if (p.id == targetId) {
          return p;
        }
      }
      // Align with Rust `api/chat.rs`: if an explicit bound persona was deleted,
      // do not silently fall back to another default persona.
      return null;
    }
    for (final p in personas) {
      if (p.isDefault) {
        return p;
      }
    }
    return null;
  }

  String _resolveUserSpeakerName(ChatMetaDto meta, List<PersonaDto> personas) {
    final active = _resolveActivePersona(meta, personas);
    if (active != null && active.name.trim().isNotEmpty) {
      return active.name.trim();
    }
    return 'User';
  }

  Future<void> _copyMessageContent(String content) =>
      copyMessageToClipboard(context, content);

  ProviderProfile? _resolveDefaultProvider(List<ProviderProfile> profiles) =>
      resolveDefaultProviderProfile(profiles);

  Future<void> _handleSend() async {
    final text = _composerController.text.trim();
    if (text.isEmpty) {
      return;
    }
    await ref
        .read(chatSessionProvider(widget.chatId).notifier)
        .sendMessage(
          text,
          onAccepted: () {
            if (mounted) {
              setState(() => _expandedActionMsgId = null);
              _composerController.clear();
              _scrollToBottomIfNearEnd(force: true);
            }
          },
        );
  }

  Future<void> _openChatUsageSheet() async {
    _dismissKeyboard();
    await showModalBottomSheet<void>(
      context: context,
      builder: (sheetCtx) => _ChatUsageSheet(chatId: widget.chatId),
    );
  }

  Future<void> _exportCurrentChat(ChatExportFormatDto format) async {
    final messenger = ScaffoldMessenger.of(context);
    try {
      final path = await ref
          .read(backupStorageRepositoryProvider)
          .exportChat(widget.chatId, format);
      if (!mounted) return;
      if (!kIsWeb && (Platform.isAndroid || Platform.isIOS)) {
        await Share.shareXFiles(<XFile>[XFile(path)], text: 'DuskTavern 对话导出');
      } else {
        final bytes = await File(path).readAsBytes();
        final ext = format == ChatExportFormatDto.markdown ? 'md' : 'jsonl';
        final saved = await FilePicker.platform.saveFile(
          dialogTitle: '导出当前对话',
          fileName: 'chat_${widget.chatId}.$ext',
          bytes: bytes,
        );
        if (saved != null && mounted) {
          messenger.showSnackBar(SnackBar(content: Text('已导出到 $saved')));
        }
      }
    } catch (err) {
      logSilentWidgetError(
        ref,
        category: 'chat',
        action: 'export_chat',
        error: err,
        contextSummary: '导出对话失败',
      );
      if (!mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            formatUserFriendlyError(err, fallback: '导出对话失败，请检查存储空间后重试。'),
          ),
        ),
      );
    }
  }

  void _cycleReasoningOverride(ChatSessionState session) {
    final cur = session.reasoningOverride?.mode ?? ReasoningModeDto.auto;
    final nextMode = switch (cur) {
      ReasoningModeDto.auto => ReasoningModeDto.enabled,
      ReasoningModeDto.enabled => ReasoningModeDto.disabled,
      ReasoningModeDto.disabled => ReasoningModeDto.auto,
    };
    final next =
        nextMode == ReasoningModeDto.auto
            ? null
            : ReasoningOverrideDto(
              mode: nextMode,
              effort: session.reasoningOverride?.effort,
              budgetTokens: session.reasoningOverride?.budgetTokens,
            );
    ref
        .read(chatSessionProvider(widget.chatId).notifier)
        .setReasoningOverride(next);
  }

  Future<void> _pickReasoningEffort(ChatSessionState session) async {
    _dismissKeyboard();
    final chosen = await showModalBottomSheet<ReasoningEffortDto?>(
      context: context,
      builder:
          (ctx) => SafeArea(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                ListTile(
                  title: const Text('思考强度'),
                  subtitle: const Text('将同时启用本会话的思考模式'),
                ),
                for (final (effort, label) in <(ReasoningEffortDto, String)>[
                  (ReasoningEffortDto.minimal, '极简'),
                  (ReasoningEffortDto.low, '低'),
                  (ReasoningEffortDto.medium, '中'),
                  (ReasoningEffortDto.high, '高'),
                  (ReasoningEffortDto.max, '最大'),
                ])
                  ListTile(
                    title: Text(label),
                    trailing:
                        session.reasoningOverride?.effort == effort
                            ? const Icon(Icons.check_rounded)
                            : null,
                    onTap: () => Navigator.of(ctx).pop(effort),
                  ),
              ],
            ),
          ),
    );
    if (chosen == null || !mounted) return;
    await ref
        .read(chatSessionProvider(widget.chatId).notifier)
        .setReasoningOverride(
          ReasoningOverrideDto(
            mode: ReasoningModeDto.enabled,
            effort: chosen,
            budgetTokens: session.reasoningOverride?.budgetTokens,
          ),
        );
  }

  Future<void> _openAuthorNoteSheet(
    ChatSessionState session,
    GlassQuality quality,
    ProviderProfile? activeProvider,
  ) async {
    _dismissKeyboard();
    await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (sheetContext) {
        return AuthorNoteSheet(
          initialNote: session.meta.authorNote,
          quality: quality,
          session: session,
          activeProvider: activeProvider,
          onSave: (note) async {
            await ref
                .read(chatSessionProvider(widget.chatId).notifier)
                .saveAuthorNote(note);
          },
          onSwitchBranch: (leafMsgId) async {
            await ref
                .read(chatSessionProvider(widget.chatId).notifier)
                .switchBranch(leafMsgId);
          },
        );
      },
    );
  }

  Future<void> _openEditDialog(ChatMessageDto msg, int swipeIndex) async {
    if (swipeIndex < 0 || swipeIndex >= msg.swipes.length) {
      return;
    }
    _dismissKeyboard();
    final edited = await showDialog<String>(
      context: context,
      builder:
          (dialogContext) => _EditMessageDialog(
            initialContent: msg.swipes[swipeIndex].content,
          ),
    );
    if (edited == null || !mounted) {
      return;
    }
    try {
      await ref
          .read(chatSessionProvider(widget.chatId).notifier)
          .editMessage(
            msgId: msg.id,
            swipeIndex: swipeIndex,
            newContent: edited,
          );
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'chat',
        action: 'edit_message',
        error: error,
        contextSummary: '编辑消息失败',
      );
      if (mounted) {
        final detail =
            error is DuskError
                ? formatChatError(error)
                : formatUserFriendlyError(error, fallback: '编辑消息失败，请稍后重试。');
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('编辑消息失败：$detail')));
      }
    }
  }

  Future<void> _confirmDeleteMessage(ChatMessageDto msg) async {
    _dismissKeyboard();
    final colors = DuskThemeColors.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) {
        return AlertDialog(
          key: const Key('delete_message_dialog'),
          backgroundColor: colors.surfaceElevated1,
          shape: DuskRadius.squircle(
            DuskRadius.lg,
            side: BorderSide(color: colors.borderStrong),
          ),
          title: Text('删除消息', style: DuskTypography.title(colors.textPrimary)),
          content: Text(
            '确定删除这条来自「${msg.speakerName}」的消息吗？',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          actions: <Widget>[
            DuskPillButton(
              label: '取消',
              variant: DuskPillButtonVariant.subtle,
              onPressed: () => Navigator.of(dialogContext).pop(false),
            ),
            DuskPillButton(
              key: const Key('delete_message_confirm_button'),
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
    try {
      await ref
          .read(chatSessionProvider(widget.chatId).notifier)
          .deleteMessage(msg.id);
      if (mounted && _expandedActionMsgId == msg.id) {
        setState(() => _expandedActionMsgId = null);
      }
    } catch (error) {
      logSilentWidgetError(
        ref,
        category: 'chat',
        action: 'delete_message',
        error: error,
        contextSummary: '删除消息失败',
      );
      if (mounted) {
        final detail =
            error is DuskError
                ? formatChatError(error)
                : formatUserFriendlyError(error, fallback: '删除消息失败，请稍后重试。');
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('删除消息失败：$detail')));
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final appearance = ref.watch(appearanceProvider);
    final sessionAsync = ref.watch(chatSessionProvider(widget.chatId));
    final profiles = switch (ref.watch(providerProfilesProvider)) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final personas = switch (ref.watch(personaListProvider)) {
      AsyncData(:final value) => value,
      _ => const <PersonaDto>[],
    };
    final activeProvider = _resolveDefaultProvider(profiles);

    ref.listen<AsyncValue<ChatSessionState>>(
      chatSessionProvider(widget.chatId),
      (prev, next) {
        final prevLen = switch (prev) {
          AsyncData(:final value) => value.activePathMessages.length,
          _ => 0,
        };
        final prevAlert = switch (prev) {
          AsyncData(:final value) => value.lastBudgetAlertLevel,
          _ => null,
        };
        final nextData = switch (next) {
          AsyncData(:final value) => value,
          _ => null,
        };
        if (nextData == null) {
          return;
        }
        final nextAlert = nextData.lastBudgetAlertLevel;
        if (nextAlert != null &&
            nextAlert != prevAlert &&
            (nextAlert == 'warn_80' || nextAlert == 'exceeded_100')) {
          final msg =
              nextAlert == 'exceeded_100'
                  ? '本月模型用量已超出设定预算 (100%)'
                  : '本月模型用量已达到设定预算的 80%';
          ScaffoldMessenger.of(
            context,
          ).showSnackBar(SnackBar(content: Text(msg)));
        }
        if (!_hasPerformedInitialScroll &&
            nextData.activePathMessages.isNotEmpty) {
          _hasPerformedInitialScroll = true;
          _scrollToBottomIfNearEnd(force: true, settleTwice: true);
          return;
        }
        if (nextData.activePathMessages.length > prevLen ||
            nextData.isStreaming) {
          _scrollToBottomIfNearEnd();
        }
      },
    );

    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;

    return ColoredBox(
      color: hasBg ? Colors.transparent : colors.surfaceBase,
      child: SafeArea(
        bottom: false,
        child: switch (sessionAsync) {
          AsyncLoading() => Center(
            child: CircularProgressIndicator(color: colors.brandPrimary),
          ),
          AsyncError(:final error) => _ChatErrorFallback(
            error: error,
            onBack: () => context.go(AppRoutes.chat),
            onRetry:
                () =>
                    ref
                        .read(chatSessionProvider(widget.chatId).notifier)
                        .refresh(),
          ),
          AsyncData(:final value) => _buildStage(
            context,
            session: value,
            quality: appearance.glassQuality,
            activeProvider: activeProvider,
            personas: personas,
          ),
        },
      ),
    );
  }

  Widget _buildStage(
    BuildContext context, {
    required ChatSessionState session,
    required GlassQuality quality,
    required ProviderProfile? activeProvider,
    required List<PersonaDto> personas,
  }) {
    final colors = DuskThemeColors.of(context);
    final characterAsync = ref.watch(
      characterDetailProvider(session.meta.characterId),
    );
    final characterDetail = switch (characterAsync) {
      AsyncData(:final value) => value,
      _ => null,
    };
    final charName = characterDetail?.name ?? session.meta.title;
    final charAvatarBlob = characterDetail?.avatarBlob;
    final notifier = ref.read(chatSessionProvider(widget.chatId).notifier);

    final pendingParentMsg =
        session.pendingBranchParentId == null
            ? null
            : session.findMessageById(session.pendingBranchParentId!);

    final showAppendedPendingUser =
        session.isStreaming &&
        !session.isImpersonating &&
        session.streamingTargetMsgId == null &&
        session.pendingUserContent != null;
    final showAppendedStreamingAssistant =
        session.isStreaming &&
        !session.isImpersonating &&
        session.streamingTargetMsgId == null;

    final baseCount = session.activePathMessages.length;
    final totalItems =
        baseCount +
        (showAppendedPendingUser ? 1 : 0) +
        (showAppendedStreamingAssistant ? 1 : 0);

    final leafCount = session.allLeafBranches().length;
    final hasRecoverableBranches = session.hasRecoverableBranches;
    final activePersona = _resolveActivePersona(session.meta, personas);
    final userSpeakerName = _resolveUserSpeakerName(session.meta, personas);
    final userAvatarBlob = activePersona?.avatarBlob;
    final isOnlyRootGreeting =
        session.activePathMessages.length == 1 &&
        session.activeLeafMessage?.parentId == null &&
        session.activeLeafMessage?.role == MessageRoleDto.assistant;

    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;
    final motion = ref.watch(motionSettingsProvider);
    final disableAnimations =
        MediaQuery.maybeOf(context)?.disableAnimations ?? false;
    final quickNavFadeDuration =
        disableAnimations || motion.level == MotionLevel.off
            ? Duration.zero
            : DuskMotion.short;

    final viewInsetsBottom = MediaQuery.viewInsetsOf(context).bottom;
    final safeBottom =
        viewInsetsBottom > 0 ? 0.0 : MediaQuery.viewPaddingOf(context).bottom;
    final hasProviderHint =
        activeProvider == null ||
        (!activeProvider.hasApiKey &&
            !_isLocalEndpoint(activeProvider.baseUrl));
    final topBarReserved = 76.0 + (session.lastError != null ? 84.0 : 0.0);
    final bottomDockReserved =
        136.0 +
        safeBottom +
        (pendingParentMsg != null ? 56.0 : 0.0) +
        (hasProviderHint ? 64.0 : 0.0);

    final featherColor =
        hasBg
            ? colors.surfaceCanvas.withValues(alpha: 0.42)
            : colors.surfaceBase;

    final stage = Stack(
      children: <Widget>[
        Positioned.fill(
          child: GestureDetector(
            behavior: HitTestBehavior.translucent,
            onTap: _dismissKeyboard,
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: DuskSpacing.maxReadingWidth,
                ),
                child:
                    totalItems == 0
                        ? Padding(
                          padding: EdgeInsets.only(
                            top: topBarReserved,
                            bottom: bottomDockReserved,
                          ),
                          child: _EmptyConversationPlaceholder(
                            characterName: charName,
                          ),
                        )
                        : NotificationListener<ScrollNotification>(
                          onNotification: (notification) {
                            if (totalItems >= 4 &&
                                notification.metrics.maxScrollExtent > 80 &&
                                (notification is ScrollUpdateNotification ||
                                    notification is UserScrollNotification)) {
                              _revealQuickNav();
                            }
                            return false;
                          },
                          child: ListView.builder(
                            key: const Key('chat_message_list'),
                            controller: _scrollController,
                            keyboardDismissBehavior:
                                ScrollViewKeyboardDismissBehavior.onDrag,
                            padding: EdgeInsets.fromLTRB(
                              DuskSpacing.pagePaddingHorizontal,
                              topBarReserved,
                              DuskSpacing.pagePaddingHorizontal,
                              bottomDockReserved,
                            ),
                            itemCount: totalItems,
                            itemBuilder: (context, index) {
                              if (index < baseCount) {
                                final msg = session.activePathMessages[index];
                                final prevRole =
                                    index > 0
                                        ? session
                                            .activePathMessages[index - 1]
                                            .role
                                        : null;
                                final topGap =
                                    prevRole == null
                                        ? 0.0
                                        : prevRole == msg.role
                                        ? DuskSpacing.messageGapSameRole
                                        : DuskSpacing.messageGapOtherRole;

                                final isStreamingInPlace =
                                    session.isStreaming &&
                                    !session.isImpersonating &&
                                    session.streamingTargetMsgId == msg.id;

                                final safeSwipeIdx =
                                    msg.swipes.isEmpty
                                        ? 0
                                        : msg.activeSwipe.clamp(
                                          0,
                                          msg.swipes.length - 1,
                                        );
                                final activeSwipe =
                                    msg.swipes.isEmpty
                                        ? null
                                        : msg.swipes[safeSwipeIdx];

                                final isActiveLeaf =
                                    msg.id == session.activeLeafMsgId;
                                final isRootGreeting =
                                    index == 0 &&
                                    msg.parentId == null &&
                                    msg.role == MessageRoleDto.assistant;
                                final canRegenAssistant =
                                    msg.role == MessageRoleDto.assistant &&
                                    !isRootGreeting &&
                                    !msg.isHidden;
                                final canContinueAssistant =
                                    msg.role == MessageRoleDto.assistant &&
                                    !msg.isHidden &&
                                    msg.swipes.isNotEmpty;
                                final canRetryTrailingUser =
                                    msg.role == MessageRoleDto.user &&
                                    isActiveLeaf;
                                final isLatestAssistant =
                                    isActiveLeaf &&
                                    !session.isStreaming &&
                                    (msg.role == MessageRoleDto.assistant ||
                                        (canRetryTrailingUser &&
                                            session.lastError != null));
                                final displayContent =
                                    isStreamingInPlace
                                        ? session.streamingContent
                                        : (activeSwipe?.content ?? '');

                                return Padding(
                                  padding: EdgeInsets.only(top: topGap),
                                  child: MessageBubble(
                                    key: ValueKey<String>(msg.id),
                                    msgId: msg.id,
                                    role: msg.role,
                                    speakerName: msg.speakerName,
                                    createdAt: msg.createdAt,
                                    content: displayContent,
                                    reasoning:
                                        isStreamingInPlace
                                            ? session.streamingReasoning
                                            : activeSwipe?.reasoning,
                                    model: activeSwipe?.model,
                                    tokenCount: activeSwipe?.tokenCount,
                                    avatarBlob:
                                        msg.role == MessageRoleDto.assistant
                                            ? charAvatarBlob
                                            : msg.role == MessageRoleDto.user
                                            ? userAvatarBlob
                                            : null,
                                    activeSwipe: safeSwipeIdx,
                                    swipeCount: msg.swipes.length,
                                    siblingBranches: session.siblingBranchesFor(
                                      msg.id,
                                    ),
                                    isStreaming: isStreamingInPlace,
                                    isHidden: msg.isHidden,
                                    actionsDisabled: session.isStreaming,
                                    canRegenerate:
                                        canRegenAssistant ||
                                        canRetryTrailingUser,
                                    regenerateTooltip:
                                        canRetryTrailingUser
                                            ? '重试生成回复'
                                            : '重新生成',
                                    canContinue: canContinueAssistant,
                                    isLatestAssistant: isLatestAssistant,
                                    isActionsExpanded:
                                        _expandedActionMsgId == msg.id,
                                    onToggleActions: () {
                                      setState(() {
                                        _expandedActionMsgId =
                                            _expandedActionMsgId == msg.id
                                                ? null
                                                : msg.id;
                                      });
                                    },
                                    onSwitchSwipe:
                                        msg.swipes.length > 1
                                            ? (nextIdx) => notifier.switchSwipe(
                                              msg.id,
                                              nextIdx,
                                            )
                                            : null,
                                    onSwitchBranch:
                                        (leafId) =>
                                            notifier.switchBranch(leafId),
                                    onRegenerate:
                                        canRegenAssistant
                                            ? () {
                                              if (isActiveLeaf) {
                                                _scrollToBottomIfNearEnd(
                                                  force: true,
                                                );
                                              }
                                              notifier.regenerateLast(
                                                targetMsgId: msg.id,
                                              );
                                            }
                                            : canRetryTrailingUser
                                            ? () {
                                              _scrollToBottomIfNearEnd(
                                                force: true,
                                              );
                                              notifier.regenerateLast();
                                            }
                                            : null,
                                    onContinue:
                                        canContinueAssistant
                                            ? () {
                                              if (isActiveLeaf) {
                                                _scrollToBottomIfNearEnd(
                                                  force: true,
                                                );
                                              }
                                              notifier.continueMessage(
                                                targetMsgId: msg.id,
                                              );
                                            }
                                            : null,
                                    onToggleHidden:
                                        () => notifier.toggleMessageHidden(
                                          msg.id,
                                          !msg.isHidden,
                                        ),
                                    onForkFromHere:
                                        () => notifier.setPendingBranchParent(
                                          msg.id,
                                        ),
                                    onCopy:
                                        displayContent.isNotEmpty
                                            ? () => _copyMessageContent(
                                              displayContent,
                                            )
                                            : null,
                                    onEdit:
                                        msg.swipes.isNotEmpty
                                            ? () => _openEditDialog(
                                              msg,
                                              safeSwipeIdx,
                                            )
                                            : null,
                                    onDelete: () => _confirmDeleteMessage(msg),
                                  ),
                                );
                              }

                              final extraIdx = index - baseCount;
                              if (showAppendedPendingUser && extraIdx == 0) {
                                return Padding(
                                  padding: const EdgeInsets.only(
                                    top: DuskSpacing.messageGapOtherRole,
                                  ),
                                  child: MessageBubble(
                                    key: const ValueKey<String>(
                                      'pending_user_msg',
                                    ),
                                    msgId: 'pending_user',
                                    role: MessageRoleDto.user,
                                    speakerName: userSpeakerName,
                                    avatarBlob: userAvatarBlob,
                                    content: session.pendingUserContent!,
                                    actionsDisabled: true,
                                  ),
                                );
                              }

                              return Padding(
                                padding: const EdgeInsets.only(
                                  top: DuskSpacing.messageGapOtherRole,
                                ),
                                child: MessageBubble(
                                  key: const ValueKey<String>(
                                    'streaming_assistant_msg',
                                  ),
                                  msgId: 'streaming_assistant',
                                  role: MessageRoleDto.assistant,
                                  speakerName: charName,
                                  content: session.streamingContent,
                                  reasoning: session.streamingReasoning,
                                  avatarBlob: charAvatarBlob,
                                  model: activeProvider?.defaultModelId,
                                  isStreaming: true,
                                  actionsDisabled: true,
                                ),
                              );
                            },
                          ),
                        ),
              ),
            ),
          ),
        ),
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          child: IgnorePointer(
            child: Container(
              height: 72,
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: <Color>[
                    featherColor,
                    featherColor.withValues(alpha: 0.0),
                  ],
                ),
              ),
            ),
          ),
        ),
        Positioned(
          bottom: 0,
          left: 0,
          right: 0,
          child: IgnorePointer(
            child: Container(
              height: 112 + safeBottom,
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.bottomCenter,
                  end: Alignment.topCenter,
                  colors: <Color>[
                    featherColor,
                    featherColor.withValues(alpha: 0.0),
                  ],
                ),
              ),
            ),
          ),
        ),
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Padding(
                padding: const EdgeInsets.fromLTRB(
                  DuskSpacing.pagePaddingHorizontal,
                  DuskSpacing.space2,
                  DuskSpacing.pagePaddingHorizontal,
                  DuskSpacing.space2,
                ),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      maxWidth: DuskSpacing.maxReadingWidth,
                    ),
                    child: DuskGlassSurface(
                      key: const Key('chat_top_glass_bar'),
                      tier: GlassTier.standard,
                      quality: quality,
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.symmetric(
                        horizontal: DuskSpacing.space2,
                        vertical: DuskSpacing.space1,
                      ),
                      child: Row(
                        children: <Widget>[
                          IconButton(
                            key: const Key('chat_back_button'),
                            tooltip: '返回对话列表',
                            constraints: const BoxConstraints(
                              minWidth: DuskSpacing.minTouchTarget,
                              minHeight: DuskSpacing.minTouchTarget,
                            ),
                            onPressed: () {
                              _dismissKeyboard();
                              context.go(AppRoutes.chat);
                            },
                            icon: Icon(
                              Icons.arrow_back_rounded,
                              color: colors.textPrimary,
                            ),
                          ),
                          const SizedBox(width: DuskSpacing.space1),
                          ClipOval(
                            child: SizedBox(
                              width: 34,
                              height: 34,
                              child: CharacterAvatarView(
                                name: charName,
                                avatarBlob: charAvatarBlob,
                              ),
                            ),
                          ),
                          const SizedBox(width: DuskSpacing.space3),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              mainAxisSize: MainAxisSize.min,
                              children: <Widget>[
                                Text(
                                  session.meta.title.trim().isNotEmpty
                                      ? session.meta.title
                                      : charName,
                                  key: const Key('chat_stage_title'),
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: DuskTypography.subtitle(
                                    colors.textPrimary,
                                  ),
                                ),
                                Text(
                                  _buildSubtitle(
                                    session: session,
                                    activeProvider: activeProvider,
                                    leafCount: leafCount,
                                    hasRecoverableBranches:
                                        hasRecoverableBranches,
                                  ),
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: DuskTypography.caption(
                                    session.isStreaming
                                        ? colors.semanticInfo
                                        : colors.textSecondary,
                                  ),
                                ),
                              ],
                            ),
                          ),
                          ...buildWorkbenchTopBarButtons(
                            context,
                            keyPrefix: 'chat',
                            sidebarOpen: _workbenchSidebarOpen,
                            inspectorOpen: _workbenchInspectorOpen,
                            onToggleSidebar:
                                () => setState(
                                  () =>
                                      _workbenchSidebarOpen =
                                          !_workbenchSidebarOpen,
                                ),
                            onToggleInspector:
                                () => setState(
                                  () =>
                                      _workbenchInspectorOpen =
                                          !_workbenchInspectorOpen,
                                ),
                            onOpenInspectorSheet:
                                () => _openInspectorSheet(session),
                          ),
                          IconButton(
                            key: const Key('chat_author_note_button'),
                            tooltip: '作者注释与会话设置',
                            constraints: const BoxConstraints(
                              minWidth: DuskSpacing.minTouchTarget,
                              minHeight: DuskSpacing.minTouchTarget,
                            ),
                            onPressed:
                                () => _openAuthorNoteSheet(
                                  session,
                                  quality,
                                  activeProvider,
                                ),
                            icon: Stack(
                              clipBehavior: Clip.none,
                              children: <Widget>[
                                Icon(
                                  Icons.edit_note_rounded,
                                  color:
                                      session.meta.authorNote.enabled
                                          ? colors.brandPrimary
                                          : colors.textSecondary,
                                ),
                                if (session.meta.authorNote.enabled)
                                  Positioned(
                                    right: -2,
                                    top: -2,
                                    child: Container(
                                      width: 8,
                                      height: 8,
                                      decoration: BoxDecoration(
                                        color: colors.brandPrimary,
                                        shape: BoxShape.circle,
                                      ),
                                    ),
                                  ),
                              ],
                            ),
                          ),
                          DuskPopupMenuButton<String>(
                            key: const Key('chat_more_menu_button'),
                            menuKey: const Key('chat_more_menu_panel'),
                            tooltip: '更多会话操作',
                            quality: quality,
                            onOpened: _dismissKeyboard,
                            icon: Icon(
                              Icons.more_vert_rounded,
                              color: colors.textSecondary,
                            ),
                            onSelected: (value) {
                              switch (value) {
                                case 'summary':
                                  _openSummarySheet(session, quality);
                                case 'usage':
                                  _openChatUsageSheet();
                                case 'export_md':
                                  _exportCurrentChat(
                                    ChatExportFormatDto.markdown,
                                  );
                                case 'export_jsonl':
                                  _exportCurrentChat(ChatExportFormatDto.jsonl);
                              }
                            },
                            items: <DuskMenuItem<String>>[
                              DuskMenuItem<String>(
                                value: 'summary',
                                label:
                                    session.meta.summary.enabled
                                        ? '剧情摘要（已开启）'
                                        : '剧情摘要（短期记忆）',
                                icon: Icons.summarize_outlined,
                                itemKey: const Key('chat_menu_summary'),
                              ),
                              const DuskMenuItem<String>(
                                value: 'usage',
                                label: '本次对话用量',
                                icon: Icons.bar_chart_rounded,
                                itemKey: Key('chat_menu_usage'),
                              ),
                              const DuskMenuItem<String>(
                                value: 'export_md',
                                label: '导出为 Markdown',
                                icon: Icons.description_outlined,
                                itemKey: Key('chat_menu_export_md'),
                              ),
                              const DuskMenuItem<String>(
                                value: 'export_jsonl',
                                label: '导出为 JSONL',
                                icon: Icons.data_object_rounded,
                                itemKey: Key('chat_menu_export_jsonl'),
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
              if (session.lastError != null)
                Padding(
                  padding: const EdgeInsets.fromLTRB(
                    DuskSpacing.pagePaddingHorizontal,
                    0,
                    DuskSpacing.pagePaddingHorizontal,
                    DuskSpacing.space2,
                  ),
                  child: Center(
                    child: ConstrainedBox(
                      constraints: const BoxConstraints(
                        maxWidth: DuskSpacing.maxReadingWidth,
                      ),
                      child: _ChatErrorBanner(
                        error: session.lastError!,
                        canRetry:
                            !session.isStreaming &&
                            session.activeLeafMessage != null &&
                            !isOnlyRootGreeting &&
                            (session.lastError!.retryable ||
                                session.activeLeafMessage?.role ==
                                    MessageRoleDto.user),
                        onRetry: () {
                          _scrollToBottomIfNearEnd(force: true);
                          notifier.regenerateLast();
                        },
                        onDismiss: notifier.clearError,
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
        if (totalItems >= 4)
          Positioned(
            right: DuskSpacing.space3,
            bottom: bottomDockReserved + DuskSpacing.space2,
            child: IgnorePointer(
              ignoring: !_quickNavVisible,
              child: AnimatedOpacity(
                opacity: _quickNavVisible ? 1.0 : 0.0,
                duration: quickNavFadeDuration,
                curve: Curves.easeOutCubic,
                child: _QuickScrollNavOverlay(
                  onJumpTop: () => _animateScrollTo(0),
                  onPageUp: () => _scrollPageBy(-1),
                  onPageDown: () => _scrollPageBy(1),
                  onJumpBottom:
                      () => _animateScrollTo(
                        _scrollController.hasClients
                            ? _scrollController.position.maxScrollExtent
                            : 0,
                      ),
                ),
              ),
            ),
          ),
        Positioned(
          left: 0,
          right: 0,
          bottom: 0,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              ComposerDock(
                controller: _composerController,
                focusNode: _composerFocusNode,
                quality: quality,
                isStreaming: session.isStreaming,
                isImpersonating: session.isImpersonating,
                activeProvider: activeProvider,
                pendingBranchLabel: pendingParentMsg?.speakerName,
                onClearPendingBranch:
                    () => notifier.setPendingBranchParent(null),
                reasoningOverride: session.reasoningOverride,
                onCycleReasoning: () => _cycleReasoningOverride(session),
                onPickReasoningEffort: () => _pickReasoningEffort(session),
                authorNoteEnabled: session.meta.authorNote.enabled,
                onOpenAuthorNote:
                    () =>
                        _openAuthorNoteSheet(session, quality, activeProvider),
                onImpersonate: () {
                  final hint = _composerController.text.trim();
                  notifier.impersonate(
                    draftHint: hint.isEmpty ? null : hint,
                    onDraftUpdated: (draft) {
                      if (!mounted) {
                        return;
                      }
                      _composerController.value = TextEditingValue(
                        text: draft,
                        selection: TextSelection.collapsed(
                          offset: draft.length,
                        ),
                      );
                    },
                  );
                },
                onSend: _handleSend,
                onStop: notifier.stopGeneration,
                onConfigureProvider: () {
                  _dismissKeyboard();
                  context.go(AppRoutes.settingsProviders);
                },
              ),
              SizedBox(height: safeBottom),
            ],
          ),
        ),
      ],
    );

    return _ChatWorkbench(
      stage: stage,
      sidebar: _WorkbenchSidebarFrame(
        title: '会话',
        child: _SessionSidebarList(currentChatId: widget.chatId),
      ),
      inspector: _WorkbenchInspectorFrame(
        child: PromptInspectorPanel(
          chatId: widget.chatId,
          isGroup: false,
          composerController: _composerController,
          reasoningOverride: session.reasoningOverride,
          sessionSignature: _sessionSignature(session),
        ),
      ),
      sidebarOpen: _workbenchSidebarOpen,
      inspectorOpen: _workbenchInspectorOpen,
    );
  }

  static bool _isLocalEndpoint(String rawUrl) {
    final host = Uri.tryParse(rawUrl.trim())?.host.toLowerCase();
    return host == 'localhost' || host == '127.0.0.1' || host == '::1';
  }

  static String _buildSubtitle({
    required ChatSessionState session,
    required ProviderProfile? activeProvider,
    required int leafCount,
    required bool hasRecoverableBranches,
  }) {
    if (session.isImpersonating) {
      return '正在构思草稿…';
    }
    if (session.isStreaming) {
      return '正在回复…';
    }
    final parts = <String>[];
    if (activeProvider != null) {
      parts.add(activeProvider.defaultModelId);
    } else {
      parts.add('未配置模型');
    }
    if (leafCount > 1) {
      parts.add('$leafCount 条分支');
    } else if (hasRecoverableBranches) {
      parts.add('可恢复下游分支');
    }
    if (session.meta.authorNote.enabled) {
      parts.add('作者注释已启用');
    }
    return parts.join(' · ');
  }
}

class _QuickScrollNavOverlay extends StatelessWidget {
  const _QuickScrollNavOverlay({
    required this.onJumpTop,
    required this.onPageUp,
    required this.onPageDown,
    required this.onJumpBottom,
  });

  final VoidCallback onJumpTop;
  final VoidCallback onPageUp;
  final VoidCallback onPageDown;
  final VoidCallback onJumpBottom;

  @override
  Widget build(BuildContext context) {
    return Column(
      key: const Key('chat_quick_scroll_nav'),
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        _QuickScrollButton(
          key: const Key('chat_scroll_top'),
          icon: Icons.keyboard_double_arrow_up_rounded,
          tooltip: '回到顶部',
          onTap: onJumpTop,
        ),
        const SizedBox(height: DuskSpacing.space2),
        _QuickScrollButton(
          key: const Key('chat_scroll_prev'),
          icon: Icons.keyboard_arrow_up_rounded,
          tooltip: '向上翻页',
          onTap: onPageUp,
        ),
        const SizedBox(height: DuskSpacing.space2),
        _QuickScrollButton(
          key: const Key('chat_scroll_next'),
          icon: Icons.keyboard_arrow_down_rounded,
          tooltip: '向下翻页',
          onTap: onPageDown,
        ),
        const SizedBox(height: DuskSpacing.space2),
        _QuickScrollButton(
          key: const Key('chat_scroll_bottom'),
          icon: Icons.keyboard_double_arrow_down_rounded,
          tooltip: '回到底部',
          onTap: onJumpBottom,
        ),
      ],
    );
  }
}

class _QuickScrollButton extends StatelessWidget {
  const _QuickScrollButton({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.onTap,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isLight = Theme.of(context).brightness == Brightness.light;
    final fill = colors.surfaceElevated1.withValues(
      alpha: isLight ? 0.88 : 0.82,
    );

    return Tooltip(
      message: tooltip,
      child: DecoratedBox(
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: fill,
          border: Border.all(
            color:
                isLight
                    ? Colors.white.withValues(alpha: 0.78)
                    : colors.borderSubtle,
          ),
          boxShadow: <BoxShadow>[
            BoxShadow(
              color: colors.glassShadow.withValues(
                alpha: isLight ? 0.10 : 0.30,
              ),
              blurRadius: 10,
              offset: const Offset(0, 3),
            ),
          ],
        ),
        child: Material(
          type: MaterialType.transparency,
          shape: const CircleBorder(),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            customBorder: const CircleBorder(),
            onTap: onTap,
            child: SizedBox.square(
              dimension: 38,
              child: Center(
                child: Icon(icon, size: 19, color: colors.textSecondary),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _EmptyConversationPlaceholder extends StatelessWidget {
  const _EmptyConversationPlaceholder({required this.characterName});

  final String characterName;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space6),
        child: SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Icon(
                Icons.auto_awesome_outlined,
                size: 28,
                color: colors.brandPrimary,
              ),
              const SizedBox(height: DuskSpacing.space3),
              Text(
                '与 $characterName 开始对话',
                style: DuskTypography.title(colors.textPrimary),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '在下方输入第一句话即可开始对话，也可以在右上角设置作者注释。',
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ChatErrorBanner extends StatelessWidget {
  const _ChatErrorBanner({
    required this.error,
    required this.canRetry,
    required this.onRetry,
    required this.onDismiss,
  });

  final DuskError error;
  final bool canRetry;
  final VoidCallback onRetry;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final isCancelled = error.code == DuskErrorCode.cancelled;
    final accent = isCancelled ? colors.semanticInfo : colors.semanticDanger;
    final tint =
        isCancelled ? colors.semanticInfoTint : colors.semanticDangerTint;

    return SquircleCard(
      key: const Key('chat_error_banner'),
      borderRadius: DuskRadius.md,
      color: Color.alphaBlend(tint, colors.surfaceElevated1),
      borderColor: accent,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space3,
        vertical: DuskSpacing.space2,
      ),
      child: Row(
        children: <Widget>[
          Icon(
            isCancelled
                ? Icons.stop_circle_outlined
                : Icons.error_outline_rounded,
            size: 18,
            color: accent,
          ),
          const SizedBox(width: DuskSpacing.space2),
          Expanded(
            child: Text(
              formatChatError(error),
              style: DuskTypography.bodyCompact(colors.textPrimary),
            ),
          ),
          if (canRetry) ...<Widget>[
            const SizedBox(width: DuskSpacing.space2),
            DuskPillButton(
              key: const Key('chat_error_retry_button'),
              label: '重试',
              variant: DuskPillButtonVariant.subtle,
              padding: const EdgeInsets.symmetric(
                horizontal: DuskSpacing.space3,
                vertical: DuskSpacing.space1,
              ),
              onPressed: onRetry,
            ),
          ],
          IconButton(
            key: const Key('chat_error_dismiss_button'),
            tooltip: '关闭提示',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: onDismiss,
            icon: Icon(Icons.close_rounded, size: 18, color: colors.textMuted),
          ),
        ],
      ),
    );
  }
}

class _ChatErrorFallback extends StatelessWidget {
  const _ChatErrorFallback({
    required this.error,
    required this.onBack,
    required this.onRetry,
  });

  final Object error;
  final VoidCallback onBack;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final err = error;
    final detail =
        err is DuskError
            ? formatChatError(err)
            : formatUserFriendlyError(err, fallback: '暂时无法打开此会话，请返回重试。');

    return Center(
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space5),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 480),
          child: SquircleCard(
            borderRadius: DuskRadius.lg,
            padding: const EdgeInsets.all(DuskSpacing.space5),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                Icon(
                  Icons.error_outline_rounded,
                  size: 32,
                  color: colors.semanticDanger,
                ),
                const SizedBox(height: DuskSpacing.space3),
                Text(
                  '无法打开此会话',
                  style: DuskTypography.title(colors.textPrimary),
                ),
                const SizedBox(height: DuskSpacing.space2),
                Text(
                  detail,
                  textAlign: TextAlign.center,
                  style: DuskTypography.bodyCompact(colors.textSecondary),
                ),
                const SizedBox(height: DuskSpacing.space4),
                Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: <Widget>[
                    DuskPillButton(
                      label: '返回列表',
                      variant: DuskPillButtonVariant.subtle,
                      onPressed: onBack,
                    ),
                    const SizedBox(width: DuskSpacing.space2),
                    DuskPillButton(
                      label: '重试',
                      icon: Icons.refresh_rounded,
                      onPressed: onRetry,
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _EditMessageDialog extends StatefulWidget {
  const _EditMessageDialog({required this.initialContent});

  final String initialContent;

  @override
  State<_EditMessageDialog> createState() => _EditMessageDialogState();
}

class _EditMessageDialogState extends State<_EditMessageDialog> {
  late final TextEditingController _controller;

  @override
  void initState() {
    super.initState();
    _controller = TextEditingController(text: widget.initialContent);
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return AlertDialog(
      key: const Key('edit_message_dialog'),
      scrollable: true,
      backgroundColor: colors.surfaceElevated1,
      shape: DuskRadius.squircle(
        DuskRadius.lg,
        side: BorderSide(color: colors.borderStrong),
      ),
      title: Text('编辑消息内容', style: DuskTypography.title(colors.textPrimary)),
      content: SizedBox(
        width: 520,
        child: TextField(
          key: const Key('edit_message_field'),
          controller: _controller,
          minLines: 4,
          maxLines: 12,
          style: DuskTypography.bodyCompact(colors.textPrimary),
          decoration: InputDecoration(
            filled: true,
            fillColor: colors.surfaceBase,
            border: OutlineInputBorder(
              borderRadius: BorderRadius.circular(DuskRadius.sm),
              borderSide: BorderSide(color: colors.borderSubtle),
            ),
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
          key: const Key('edit_message_save_button'),
          label: '保存修改',
          onPressed: () => Navigator.of(context).pop(_controller.text),
        ),
      ],
    );
  }
}

class _ChatUsageSheet extends ConsumerWidget {
  const _ChatUsageSheet({required this.chatId});

  final String chatId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = DuskThemeColors.of(context);
    final usageAsync = ref.watch(chatUsageProvider(chatId));
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space5),
        child: usageAsync.when(
          loading:
              () => const SizedBox(
                height: 120,
                child: Center(child: CircularProgressIndicator()),
              ),
          error:
              (err, _) => Column(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Text(
                    formatUserFriendlyError(
                      err,
                      fallback: '暂时无法读取本次对话用量，请稍后重试。',
                    ),
                    style: DuskTypography.bodyCompact(colors.semanticDanger),
                  ),
                ],
              ),
          data: (report) {
            final t = report.totals;
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                Text('本次对话用量', style: DuskTypography.title(colors.textPrimary)),
                const SizedBox(height: DuskSpacing.space3),
                SquircleCard(
                  borderRadius: DuskRadius.md,
                  padding: const EdgeInsets.all(DuskSpacing.space4),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        '请求次数：${t.requestCount}',
                        style: DuskTypography.bodyCompact(colors.textPrimary),
                      ),
                      const SizedBox(height: DuskSpacing.space1),
                      Text(
                        '输入 Token：${t.promptTokens}（缓存命中 ${t.cachedPromptTokens}）',
                        style: DuskTypography.bodyCompact(colors.textSecondary),
                      ),
                      Text(
                        '输出 Token：${t.completionTokens}（思考 ${t.reasoningTokens}）',
                        style: DuskTypography.bodyCompact(colors.textSecondary),
                      ),
                      if (t.costs.isNotEmpty) ...<Widget>[
                        const SizedBox(height: DuskSpacing.space2),
                        Text(
                          '预估费用：${t.costs.map((c) => '${c.currency} ${c.amount.toStringAsFixed(4)}').join(' · ')}',
                          style: DuskTypography.subtitle(colors.brandPrimary),
                        ),
                      ],
                    ],
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}

/// Resolves the default provider profile (explicit default first, else first).
ProviderProfile? resolveDefaultProviderProfile(List<ProviderProfile> profiles) {
  if (profiles.isEmpty) {
    return null;
  }
  for (final profile in profiles) {
    if (profile.isDefault) {
      return profile;
    }
  }
  return profiles.first;
}

/// Plain-language label for a group scheduling mode.
String groupStrategyLabel(GroupActivationStrategyDto strategy) =>
    switch (strategy) {
      GroupActivationStrategyDto.natural => '自然触发',
      GroupActivationStrategyDto.list => '列表轮询',
      GroupActivationStrategyDto.manual => '手动点名',
    };

/// Immersive Dusklight Glass group chat stage (`/chat/group/:groupId`).
///
/// Performance guardrail (`AGENTS.md` §4.2, `DESIGN_SYSTEM.md` §5.2):
/// - Exactly THREE frosted surfaces exist on screen in `full` / `balanced`
///   quality: top bar + speaker bar + composer dock.
/// - Message items inside `ListView.builder` NEVER use `BackdropFilter`.
/// - In `GlassQuality.lowOverhead`, zero `BackdropFilter` nodes are mounted.
class GroupChatScreen extends ConsumerStatefulWidget {
  const GroupChatScreen({super.key, required this.groupId});

  final String groupId;

  @override
  ConsumerState<GroupChatScreen> createState() => _GroupChatScreenState();
}

class _GroupChatScreenState extends ConsumerState<GroupChatScreen> {
  final TextEditingController _composerController = TextEditingController();
  final FocusNode _composerFocusNode = FocusNode();
  final ScrollController _scrollController = ScrollController();
  bool _hasPerformedInitialScroll = false;
  bool _workbenchSidebarOpen = true;
  bool _workbenchInspectorOpen = true;

  static String _groupSessionSignature(GroupChatSessionState session) {
    final note = session.meta.authorNote;
    final sum = session.meta.summary;
    return <String>[
      session.activePathMessages.length.toString(),
      session.activeLeafMsgId ?? '',
      for (final m in session.activePathMessages)
        if (m.isHidden) 'H:${m.id}',
      note.enabled.toString(),
      note.depth.toString(),
      note.role.name,
      note.content,
      sum.enabled.toString(),
      sum.injectDepth.toString(),
      sum.coveredUntilMsgId ?? '',
      sum.content,
      session.meta.presetId ?? '',
      session.meta.personaId ?? '',
      session.meta.generationMode.name,
      session.meta.activationStrategy.name,
      session.meta.allowSelfResponse.toString(),
      for (final member in session.meta.members)
        '${member.characterId}:${member.enabled}:${member.muted}:${member.talkativeness}:${member.order}',
    ].join('|');
  }

  Future<void> _openInspectorSheet(GroupChatSessionState session) async {
    final colors = DuskThemeColors.of(context);
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: colors.surfaceBase,
      shape: DuskRadius.squircleTop(DuskRadius.xl),
      builder:
          (sheetContext) => SafeArea(
            child: SizedBox(
              height: MediaQuery.sizeOf(sheetContext).height * 0.82,
              child: Consumer(
                builder: (context, sheetRef, _) {
                  final liveSession = switch (sheetRef.watch(
                    groupChatSessionProvider(widget.groupId),
                  )) {
                    AsyncData(:final value) => value,
                    _ => session,
                  };
                  final characters = switch (sheetRef.watch(galleryProvider)) {
                    AsyncData(:final value) => value,
                    _ => const <CharacterSummaryDto>[],
                  };
                  final names = <String, String>{
                    for (final character in characters)
                      character.id: character.name,
                  };
                  return PromptInspectorPanel(
                    chatId: widget.groupId,
                    isGroup: true,
                    composerController: _composerController,
                    sessionSignature: _groupSessionSignature(liveSession),
                    groupMembers: liveSession.presentMembers,
                    memberNames: names,
                  );
                },
              ),
            ),
          ),
    );
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _hasPerformedInitialScroll) {
        return;
      }
      final current = ref.read(groupChatSessionProvider(widget.groupId));
      if (current case AsyncData(
        :final value,
      ) when value.activePathMessages.isNotEmpty) {
        _hasPerformedInitialScroll = true;
        _jumpToBottomNow(settleOnceMore: true);
      }
    });
  }

  @override
  void dispose() {
    _composerController.dispose();
    _composerFocusNode.dispose();
    _scrollController.dispose();
    super.dispose();
  }

  void _jumpToBottomNow({bool settleOnceMore = false}) {
    if (!mounted || !_scrollController.hasClients) {
      return;
    }
    _scrollController.jumpTo(_scrollController.position.maxScrollExtent);
    if (settleOnceMore) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || !_scrollController.hasClients) {
          return;
        }
        final nextMax = _scrollController.position.maxScrollExtent;
        if ((nextMax - _scrollController.position.pixels).abs() > 1.0) {
          _scrollController.jumpTo(nextMax);
        }
      });
    }
  }

  void _scrollToBottomIfNearEnd({
    bool force = false,
    bool settleTwice = false,
  }) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_scrollController.hasClients) {
        return;
      }
      final position = _scrollController.position;
      final distanceFromBottom = position.maxScrollExtent - position.pixels;
      if (force || distanceFromBottom <= 160) {
        _jumpToBottomNow(settleOnceMore: settleTwice);
      }
    });
  }

  Future<void> _openGroupSummarySheet(
    GroupChatSessionState session,
    GlassQuality quality,
  ) async {
    final profiles = switch (ref.read(providerProfilesProvider)) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final notifier = ref.read(
      groupChatSessionProvider(widget.groupId).notifier,
    );
    await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder:
          (_) => ChatSummarySheet(
            initialSummary: session.meta.summary,
            quality: quality,
            profiles: profiles,
            onSave: (summary) async {
              await notifier.saveStorySummary(summary);
            },
            onGenerate:
                ({
                  required bool incremental,
                  String? auxProviderProfileId,
                  String? auxModelId,
                  required ValueChanged<String> onPartialText,
                  ValueChanged<String>? onJobStarted,
                  ValueChanged<String>? onErrorMessage,
                }) => notifier.runSummarizeChat(
                  incremental: incremental,
                  auxProviderProfileId: auxProviderProfileId,
                  auxModelId: auxModelId,
                  onPartialText: onPartialText,
                  onJobStarted: onJobStarted,
                  onErrorMessage: onErrorMessage,
                ),
            onCancelJob: notifier.cancelSummaryJob,
          ),
    );
  }

  Future<void> _openMemberSheet() async {
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (sheetContext) => GroupMemberSheet(groupId: widget.groupId),
    );
  }

  Future<void> _handleSend() async {
    final text = _composerController.text.trim();
    if (text.isEmpty) {
      return;
    }
    await ref
        .read(groupChatSessionProvider(widget.groupId).notifier)
        .sendMessage(
          text,
          onAccepted: () {
            if (mounted) {
              _composerController.clear();
              _scrollToBottomIfNearEnd(force: true);
            }
          },
        );
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final appearance = ref.watch(appearanceProvider);
    final sessionAsync = ref.watch(groupChatSessionProvider(widget.groupId));
    final profiles = switch (ref.watch(providerProfilesProvider)) {
      AsyncData(:final value) => value,
      _ => const <ProviderProfile>[],
    };
    final characters = switch (ref.watch(galleryProvider)) {
      AsyncData(:final value) => <String, CharacterSummaryDto>{
        for (final c in value) c.id: c,
      },
      _ => const <String, CharacterSummaryDto>{},
    };
    final activeProvider = resolveDefaultProviderProfile(profiles);

    ref.listen<AsyncValue<GroupChatSessionState>>(
      groupChatSessionProvider(widget.groupId),
      (prev, next) {
        final nextData = switch (next) {
          AsyncData(:final value) => value,
          _ => null,
        };
        if (nextData == null) {
          return;
        }
        final prevLen = switch (prev) {
          AsyncData(:final value) => value.activePathMessages.length,
          _ => 0,
        };
        final prevAlert = switch (prev) {
          AsyncData(:final value) => value.lastBudgetAlertLevel,
          _ => null,
        };
        final nextAlert = nextData.lastBudgetAlertLevel;
        if (nextAlert != null &&
            nextAlert != prevAlert &&
            (nextAlert == 'warn_80' || nextAlert == 'exceeded_100') &&
            mounted) {
          final msg =
              nextAlert == 'exceeded_100'
                  ? '本月模型用量已超出设定预算 (100%)'
                  : '本月模型用量已达到设定预算的 80%';
          ScaffoldMessenger.of(
            context,
          ).showSnackBar(SnackBar(content: Text(msg)));
        }
        if (!_hasPerformedInitialScroll &&
            nextData.activePathMessages.isNotEmpty) {
          _hasPerformedInitialScroll = true;
          _scrollToBottomIfNearEnd(force: true, settleTwice: true);
          return;
        }
        if (nextData.activePathMessages.length > prevLen ||
            nextData.isStreaming) {
          _scrollToBottomIfNearEnd();
        }
      },
    );

    final hasBg = DuskUiStyleTheme.of(context).hasBackgroundImage;

    return ColoredBox(
      color: hasBg ? Colors.transparent : colors.surfaceBase,
      child: SafeArea(
        bottom: false,
        child: switch (sessionAsync) {
          AsyncLoading() => Center(
            child: CircularProgressIndicator(color: colors.brandPrimary),
          ),
          AsyncError(:final error) => _ChatErrorFallback(
            error: error,
            onBack: () => context.go(AppRoutes.chat),
            onRetry:
                () =>
                    ref
                        .read(groupChatSessionProvider(widget.groupId).notifier)
                        .refresh(),
          ),
          AsyncData(:final value) => _buildStage(
            context,
            session: value,
            quality: appearance.glassQuality,
            activeProvider: activeProvider,
            characters: characters,
          ),
        },
      ),
    );
  }

  Widget _buildStage(
    BuildContext context, {
    required GroupChatSessionState session,
    required GlassQuality quality,
    required ProviderProfile? activeProvider,
    required Map<String, CharacterSummaryDto> characters,
  }) {
    final colors = DuskThemeColors.of(context);
    final notifier = ref.read(
      groupChatSessionProvider(widget.groupId).notifier,
    );
    final members = session.presentMembers;

    final baseCount = session.activePathMessages.length;
    final showAppendedStreamingAssistant =
        session.isStreaming &&
        !session.isImpersonating &&
        session.streamingTargetMsgId == null;
    final totalItems = baseCount + (showAppendedStreamingAssistant ? 1 : 0);

    final stage = Column(
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.fromLTRB(
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.space2,
            DuskSpacing.pagePaddingHorizontal,
            DuskSpacing.space2,
          ),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: DuskSpacing.maxReadingWidth,
              ),
              child: DuskGlassSurface(
                key: const Key('group_top_glass_bar'),
                tier: GlassTier.standard,
                quality: quality,
                borderRadius: DuskRadius.lg,
                padding: const EdgeInsets.symmetric(
                  horizontal: DuskSpacing.space2,
                  vertical: DuskSpacing.space1,
                ),
                child: Row(
                  children: <Widget>[
                    IconButton(
                      key: const Key('group_back_button'),
                      tooltip: '返回对话列表',
                      constraints: const BoxConstraints(
                        minWidth: DuskSpacing.minTouchTarget,
                        minHeight: DuskSpacing.minTouchTarget,
                      ),
                      onPressed: () => context.go(AppRoutes.chat),
                      icon: Icon(
                        Icons.arrow_back_rounded,
                        color: colors.textPrimary,
                      ),
                    ),
                    const SizedBox(width: DuskSpacing.space1),
                    _GroupAvatarCluster(
                      memberIds: <String>[
                        for (final m in members) m.characterId,
                      ],
                      characters: characters,
                    ),
                    const SizedBox(width: DuskSpacing.space3),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: <Widget>[
                          Text(
                            session.meta.title,
                            key: const Key('group_stage_title'),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: DuskTypography.subtitle(colors.textPrimary),
                          ),
                          Text(
                            _groupSubtitle(session),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: DuskTypography.caption(
                              session.isStreaming
                                  ? colors.semanticInfo
                                  : colors.textSecondary,
                            ),
                          ),
                        ],
                      ),
                    ),
                    ...buildWorkbenchTopBarButtons(
                      context,
                      keyPrefix: 'group',
                      sidebarOpen: _workbenchSidebarOpen,
                      inspectorOpen: _workbenchInspectorOpen,
                      onToggleSidebar:
                          () => setState(
                            () =>
                                _workbenchSidebarOpen = !_workbenchSidebarOpen,
                          ),
                      onToggleInspector:
                          () => setState(
                            () =>
                                _workbenchInspectorOpen =
                                    !_workbenchInspectorOpen,
                          ),
                      onOpenInspectorSheet: () => _openInspectorSheet(session),
                    ),
                    IconButton(
                      key: const Key('group_summary_button'),
                      tooltip: '剧情摘要（短期记忆）',
                      constraints: const BoxConstraints(
                        minWidth: DuskSpacing.minTouchTarget,
                        minHeight: DuskSpacing.minTouchTarget,
                      ),
                      onPressed: () => _openGroupSummarySheet(session, quality),
                      icon: Icon(
                        Icons.summarize_outlined,
                        color:
                            session.meta.summary.enabled
                                ? colors.brandPrimary
                                : colors.textSecondary,
                      ),
                    ),
                    IconButton(
                      key: const Key('group_members_button'),
                      tooltip: '成员与发言设置',
                      constraints: const BoxConstraints(
                        minWidth: DuskSpacing.minTouchTarget,
                        minHeight: DuskSpacing.minTouchTarget,
                      ),
                      onPressed: _openMemberSheet,
                      icon: Icon(
                        Icons.groups_rounded,
                        color: colors.textSecondary,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
        if (session.lastError != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(
              DuskSpacing.pagePaddingHorizontal,
              0,
              DuskSpacing.pagePaddingHorizontal,
              DuskSpacing.space2,
            ),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: DuskSpacing.maxReadingWidth,
                ),
                child: _ChatErrorBanner(
                  error: session.lastError!,
                  canRetry:
                      !session.isStreaming &&
                      session.lastError!.retryable &&
                      // Manual mode needs a named speaker, so a blind retry
                      // would fail again; the speaker chips stay available.
                      session.canAutoSchedule,
                  onRetry: () {
                    _scrollToBottomIfNearEnd(force: true);
                    notifier.generateTurn();
                  },
                  onDismiss: notifier.clearError,
                ),
              ),
            ),
          ),
        Expanded(
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: DuskSpacing.maxReadingWidth,
              ),
              child:
                  totalItems == 0
                      ? const _GroupEmptyStage()
                      : ListView.builder(
                        key: const Key('group_message_list'),
                        controller: _scrollController,
                        padding: const EdgeInsets.fromLTRB(
                          DuskSpacing.pagePaddingHorizontal,
                          DuskSpacing.space2,
                          DuskSpacing.pagePaddingHorizontal,
                          DuskSpacing.space4,
                        ),
                        itemCount: totalItems,
                        itemBuilder: (context, index) {
                          if (index < baseCount) {
                            final msg = session.activePathMessages[index];
                            final prevRole =
                                index > 0
                                    ? session.activePathMessages[index - 1].role
                                    : null;
                            final topGap =
                                prevRole == null
                                    ? 0.0
                                    : prevRole == msg.role
                                    ? DuskSpacing.messageGapSameRole
                                    : DuskSpacing.messageGapOtherRole;

                            final isStreamingInPlace =
                                session.isStreaming &&
                                !session.isImpersonating &&
                                session.streamingTargetMsgId == msg.id;
                            final swipeIdx = session.effectiveSwipeIndex(msg);
                            final storedText = session.storedText(
                              msg,
                              swipeIdx,
                            );
                            final displayText =
                                isStreamingInPlace
                                    ? session.streamingContent
                                    : session.displayText(msg, swipeIdx);
                            final activeSwipe =
                                msg.swipes.isEmpty
                                    ? null
                                    : msg.swipes[swipeIdx];
                            final avatarBlob =
                                msg.role == MessageRoleDto.assistant
                                    ? characters[msg.speakerId]?.avatarBlob
                                    : null;
                            final canContinueAssistant =
                                msg.role == MessageRoleDto.assistant &&
                                !msg.isHidden &&
                                msg.swipes.isNotEmpty;

                            return Padding(
                              padding: EdgeInsets.only(top: topGap),
                              child: MessageBubble(
                                key: ValueKey<String>(msg.id),
                                msgId: msg.id,
                                role: msg.role,
                                speakerName: msg.speakerName,
                                content: displayText,
                                reasoning:
                                    isStreamingInPlace
                                        ? session.streamingReasoning
                                        : activeSwipe?.reasoning,
                                model: activeSwipe?.model,
                                tokenCount: activeSwipe?.tokenCount,
                                avatarBlob: avatarBlob,
                                activeSwipe: swipeIdx,
                                swipeCount: msg.swipes.length,
                                mergedSwipeIndexes: session.mergedSwipeIndexes(
                                  msg,
                                ),
                                isStreaming: isStreamingInPlace,
                                isHidden: msg.isHidden,
                                canContinue: canContinueAssistant,
                                actionsDisabled: session.isStreaming,
                                onSwitchSwipe:
                                    msg.swipes.length > 1
                                        ? (nextIdx) => notifier.switchCandidate(
                                          msg.id,
                                          nextIdx,
                                        )
                                        : null,
                                onContinue:
                                    canContinueAssistant
                                        ? () => notifier.continueMessage(
                                          targetMsgId: msg.id,
                                        )
                                        : null,
                                onToggleHidden:
                                    () => notifier.toggleMessageHidden(
                                      msg.id,
                                      !msg.isHidden,
                                    ),
                                onCopy:
                                    storedText.isNotEmpty
                                        ? () => copyMessageToClipboard(
                                          context,
                                          storedText,
                                        )
                                        : null,
                              ),
                            );
                          }

                          return Padding(
                            padding: const EdgeInsets.only(
                              top: DuskSpacing.messageGapOtherRole,
                            ),
                            child: MessageBubble(
                              key: const ValueKey<String>(
                                'group_streaming_assistant',
                              ),
                              msgId: 'group_streaming_assistant',
                              role: MessageRoleDto.assistant,
                              speakerName: session.streamingSpeakerName ?? '角色',
                              content: session.streamingContent,
                              reasoning: session.streamingReasoning,
                              avatarBlob:
                                  characters[session.streamingSpeakerId]
                                      ?.avatarBlob,
                              model: activeProvider?.defaultModelId,
                              isStreaming: true,
                              actionsDisabled: true,
                            ),
                          );
                        },
                      ),
            ),
          ),
        ),
        GroupSpeakerBar(
          members: members,
          characters: characters,
          quality: quality,
          isStreaming: session.isStreaming,
          canAutoSchedule: session.canAutoSchedule,
          activeSpeakerId: session.streamingSpeakerId,
          onCallSpeaker:
              (characterId) =>
                  notifier.generateTurn(manualCharacterId: characterId),
          onNextSpeaker: () => notifier.generateTurn(),
          onStop: notifier.stopGeneration,
        ),
        ComposerDock(
          controller: _composerController,
          focusNode: _composerFocusNode,
          quality: quality,
          isStreaming: session.isStreaming,
          isImpersonating: session.isImpersonating,
          activeProvider: activeProvider,
          onImpersonate: () {
            final hint = _composerController.text.trim();
            notifier.impersonate(
              draftHint: hint.isEmpty ? null : hint,
              onDraftUpdated: (draft) {
                if (!mounted) {
                  return;
                }
                _composerController.value = TextEditingValue(
                  text: draft,
                  selection: TextSelection.collapsed(offset: draft.length),
                );
              },
            );
          },
          onSend: _handleSend,
          onStop: notifier.stopGeneration,
          onConfigureProvider: () => context.go(AppRoutes.settingsProviders),
        ),
        SizedBox(
          height:
              MediaQuery.viewInsetsOf(context).bottom > 0
                  ? 0
                  : MediaQuery.viewPaddingOf(context).bottom,
        ),
      ],
    );

    return _ChatWorkbench(
      stage: stage,
      sidebar: _WorkbenchSidebarFrame(
        title: '在场成员',
        child: _GroupMemberSidebarList(
          members: members,
          characters: characters,
        ),
      ),
      inspector: _WorkbenchInspectorFrame(
        child: PromptInspectorPanel(
          chatId: widget.groupId,
          isGroup: true,
          composerController: _composerController,
          sessionSignature: _groupSessionSignature(session),
          groupMembers: members,
          memberNames: <String, String>{
            for (final character in characters.values)
              character.id: character.name,
          },
        ),
      ),
      sidebarOpen: _workbenchSidebarOpen,
      inspectorOpen: _workbenchInspectorOpen,
    );
  }

  static String _groupSubtitle(GroupChatSessionState session) {
    if (session.isImpersonating) {
      return '正在构思草稿…';
    }
    if (session.isStreaming) {
      return '正在回复…';
    }
    final parts = <String>[
      '${session.presentMembers.length} 位在场',
      groupStrategyLabel(session.meta.activationStrategy),
    ];
    if (session.meta.allowSelfResponse) {
      parts.add('允许连续发言');
    }
    return parts.join(' · ');
  }
}

/// Overlapping avatar cluster distinguishing group chats from single chats.
class _GroupAvatarCluster extends StatelessWidget {
  const _GroupAvatarCluster({
    required this.memberIds,
    required this.characters,
  });

  final List<String> memberIds;
  final Map<String, CharacterSummaryDto> characters;

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final ids = memberIds.take(2).toList(growable: false);
    if (ids.isEmpty) {
      return SizedBox(
        width: 36,
        height: 36,
        child: Icon(Icons.groups_rounded, color: colors.textSecondary),
      );
    }
    return SizedBox(
      width: ids.length == 1 ? 36 : 52,
      height: 36,
      child: Stack(
        children: <Widget>[
          for (var i = 0; i < ids.length; i++)
            Positioned(
              left: i * 16.0,
              child: ClipPath(
                clipper: DuskRadius.clipper(DuskRadius.squircle(DuskRadius.sm)),
                child: SizedBox(
                  width: 36,
                  height: 36,
                  child: CharacterAvatarView(
                    name: characters[ids[i]]?.name ?? ids[i],
                    avatarBlob: characters[ids[i]]?.avatarBlob,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _GroupEmptyStage extends StatelessWidget {
  const _GroupEmptyStage();

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space6),
        child: SquircleCard(
          borderRadius: DuskRadius.lg,
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Icon(Icons.groups_rounded, size: 28, color: colors.brandPrimary),
              const SizedBox(height: DuskSpacing.space3),
              Text('群聊舞台已就绪', style: DuskTypography.title(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '在下方输入第一句话，或点击上方头像点名角色发言。',
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
