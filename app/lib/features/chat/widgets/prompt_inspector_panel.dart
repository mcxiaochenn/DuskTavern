import 'dart:async';

import 'package:dusk_tavern/core/providers/prompt_inspector_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_option_pill.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_pill_button.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/features/chat/widgets/chat_clipboard.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Inspector tab currently rendered by [PromptInspectorPanel].
enum PromptInspectorTab { tokens, worldInfo, prompt }

/// Cross-platform real-time Prompt Inspector.
///
/// Renders the pure, side-effect-free preview returned by Rust
/// `preview_chat_prompt`: token distribution, World Info / regex diagnostics,
/// and the exact assembled message blocks.
///
/// Performance guardrail (`AGENTS.md` §4.2): every list inside this panel uses
/// zero `BackdropFilter` nodes — only flat surfaces and outlines are mounted.
class PromptInspectorPanel extends ConsumerStatefulWidget {
  const PromptInspectorPanel({
    super.key,
    required this.chatId,
    required this.isGroup,
    this.composerController,
    this.reasoningOverride,
    this.sessionSignature = '',
    this.groupMembers = const <GroupMemberDto>[],
    this.memberNames = const <String, String>{},
  });

  /// Chat (or group chat) whose prompt is previewed.
  final String chatId;

  /// Whether [chatId] points at a group chat.
  final bool isGroup;

  /// Composer controller supplying the not-yet-sent user input.
  final TextEditingController? composerController;

  /// Per-chat reasoning override mirrored into the preview request.
  final ReasoningOverrideDto? reasoningOverride;

  /// Opaque signature describing the session revision; a change triggers a
  /// debounced refresh.
  final String sessionSignature;

  /// Members offered as preview perspectives in group chats.
  final List<GroupMemberDto> groupMembers;

  /// Character ID to display name map used for perspective pills.
  final Map<String, String> memberNames;

  @override
  ConsumerState<PromptInspectorPanel> createState() =>
      _PromptInspectorPanelState();
}

class _PromptInspectorPanelState extends ConsumerState<PromptInspectorPanel> {
  PromptInspectorTab _tab = PromptInspectorTab.tokens;
  String? _speakerId;
  PromptInspectionDto? _inspection;
  Object? _error;
  bool _loading = true;
  Timer? _debounce;
  int _requestSeq = 0;
  String _lastComposerText = '';
  final Set<String> _expandedBlocks = <String>{};

  @override
  void initState() {
    super.initState();
    _lastComposerText = widget.composerController?.text.trim() ?? '';
    widget.composerController?.addListener(_onComposerChanged);
    unawaited(_refresh());
  }

  void _onComposerChanged() {
    final nextText = widget.composerController?.text.trim() ?? '';
    if (nextText == _lastComposerText) {
      return;
    }
    _lastComposerText = nextText;
    _scheduleRefresh();
  }

  @override
  void didUpdateWidget(covariant PromptInspectorPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    final composerChanged =
        !identical(widget.composerController, oldWidget.composerController);
    if (composerChanged) {
      oldWidget.composerController?.removeListener(_onComposerChanged);
      _lastComposerText = widget.composerController?.text.trim() ?? '';
      widget.composerController?.addListener(_onComposerChanged);
    }
    final sessionChanged =
        widget.chatId != oldWidget.chatId ||
        widget.isGroup != oldWidget.isGroup ||
        widget.sessionSignature != oldWidget.sessionSignature ||
        !identical(widget.reasoningOverride, oldWidget.reasoningOverride) ||
        !_sameMembers(widget.groupMembers, oldWidget.groupMembers);
    if (widget.chatId != oldWidget.chatId ||
        widget.isGroup != oldWidget.isGroup) {
      _speakerId = null;
      _expandedBlocks.clear();
    }
    if (sessionChanged || composerChanged) {
      _scheduleRefresh();
    }
  }

  @override
  void dispose() {
    widget.composerController?.removeListener(_onComposerChanged);
    _debounce?.cancel();
    _debounce = null;
    super.dispose();
  }

  static bool _sameMembers(
    List<GroupMemberDto> next,
    List<GroupMemberDto> previous,
  ) {
    if (identical(next, previous)) {
      return true;
    }
    if (next.length != previous.length) {
      return false;
    }
    for (var i = 0; i < next.length; i++) {
      final a = next[i];
      final b = previous[i];
      if (a.characterId != b.characterId ||
          a.enabled != b.enabled ||
          a.muted != b.muted ||
          a.talkativeness != b.talkativeness ||
          a.order != b.order) {
        return false;
      }
    }
    return true;
  }

  String? get _pendingInput {
    final raw = widget.composerController?.text ?? '';
    final trimmed = raw.trim();
    return trimmed.isEmpty ? null : trimmed;
  }

  void _scheduleRefresh() {
    _debounce?.cancel();
    final duration = ref.read(promptInspectorDebounceProvider);
    if (duration <= Duration.zero) {
      unawaited(_refresh());
      return;
    }
    _debounce = Timer(duration, () {
      if (!mounted) {
        return;
      }
      unawaited(_refresh());
    });
  }

  void _markLoading() {
    if (!mounted || _loading) {
      return;
    }
    setState(() => _loading = true);
  }

  Future<void> _refresh() async {
    _debounce?.cancel();
    _debounce = null;
    final seq = ++_requestSeq;
    _markLoading();
    try {
      final repo = ref.read(promptInspectorRepositoryProvider);
      final result = await repo.previewChatPrompt(
        PromptPreviewRequestDto(
          chatId: widget.chatId,
          isGroup: widget.isGroup,
          pendingUserInput: _pendingInput,
          speakerCharacterId: widget.isGroup ? _speakerId : null,
          utcOffsetSeconds: DateTime.now().timeZoneOffset.inSeconds,
          reasoningOverride: widget.reasoningOverride,
        ),
      );
      if (!mounted || seq != _requestSeq) {
        return;
      }
      setState(() {
        _inspection = result;
        _error = null;
        _loading = false;
      });
    } catch (error) {
      if (!mounted || seq != _requestSeq) {
        return;
      }
      logSilentWidgetError(
        ref,
        category: 'prompt_inspector',
        action: 'preview_prompt',
        error: error,
        contextSummary: '生成提示词预览失败',
      );
      setState(() {
        _error = error;
        _loading = false;
      });
    }
  }

  void _selectSpeaker(String? characterId) {
    if (_speakerId == characterId) {
      return;
    }
    setState(() => _speakerId = characterId);
    unawaited(_refresh());
  }

  void _selectTab(PromptInspectorTab tab) {
    if (_tab == tab) {
      return;
    }
    setState(() => _tab = tab);
  }

  void _toggleBlock(String blockKey) {
    setState(() {
      if (!_expandedBlocks.remove(blockKey)) {
        _expandedBlocks.add(blockKey);
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      key: const Key('prompt_inspector_panel'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        _buildHeader(context),
        if (widget.isGroup) _buildPerspectiveRow(context),
        _buildTabRow(context),
        Expanded(child: _buildBody(context)),
      ],
    );
  }

  Widget _buildHeader(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final data = _inspection;
    final subtitle = switch (data) {
      PromptInspectionDto(:final resolvedSpeakerName)
          when widget.isGroup && (resolvedSpeakerName?.isNotEmpty ?? false) =>
        '当前视角：$resolvedSpeakerName',
      _ => '实时预览即将发送的内容',
    };
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space4,
        DuskSpacing.space3,
        DuskSpacing.space2,
        DuskSpacing.space2,
      ),
      child: Row(
        children: <Widget>[
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                Text(
                  '提示词检查器',
                  style: DuskTypography.subtitle(colors.textPrimary),
                ),
                Text(
                  subtitle,
                  key: const Key('inspector_header_subtitle'),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: DuskTypography.caption(colors.textSecondary),
                ),
              ],
            ),
          ),
          IconButton(
            key: const Key('inspector_refresh_button'),
            tooltip: '刷新预览',
            constraints: const BoxConstraints(
              minWidth: DuskSpacing.minTouchTarget,
              minHeight: DuskSpacing.minTouchTarget,
            ),
            onPressed: _loading ? null : () => unawaited(_refresh()),
            icon: Icon(Icons.refresh_rounded, color: colors.textSecondary),
          ),
        ],
      ),
    );
  }

  Widget _buildPerspectiveRow(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final members = widget.groupMembers
        .where((m) => m.enabled)
        .toList(growable: false);
    if (members.isEmpty) {
      return const SizedBox.shrink();
    }
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space4,
        0,
        DuskSpacing.space4,
        DuskSpacing.space2,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text('预览视角', style: DuskTypography.caption(colors.textSecondary)),
          const SizedBox(height: DuskSpacing.space1),
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: <Widget>[
                DuskOptionPill(
                  key: const Key('inspector_speaker_auto'),
                  label: '自动',
                  selected: _speakerId == null,
                  onTap: () => _selectSpeaker(null),
                ),
                for (final member in members) ...<Widget>[
                  const SizedBox(width: DuskSpacing.space2),
                  DuskOptionPill(
                    key: Key('inspector_speaker_${member.characterId}'),
                    label: _memberName(member.characterId),
                    selected: _speakerId == member.characterId,
                    onTap: () => _selectSpeaker(member.characterId),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }

  String _memberName(String characterId) {
    final name = widget.memberNames[characterId]?.trim();
    return (name == null || name.isEmpty) ? characterId : name;
  }

  Widget _buildTabRow(BuildContext context) {
    const entries = <(PromptInspectorTab, String, Key)>[
      (PromptInspectorTab.tokens, 'Token 分布', Key('inspector_tab_tokens')),
      (PromptInspectorTab.worldInfo, '世界书与正则', Key('inspector_tab_world_info')),
      (PromptInspectorTab.prompt, '最终提示词', Key('inspector_tab_prompt')),
    ];
    return Padding(
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space4,
        vertical: DuskSpacing.space2,
      ),
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: Row(
          children: <Widget>[
            for (var i = 0; i < entries.length; i++) ...<Widget>[
              if (i > 0) const SizedBox(width: DuskSpacing.space2),
              DuskOptionPill(
                key: entries[i].$3,
                label: entries[i].$2,
                selected: _tab == entries[i].$1,
                onTap: () => _selectTab(entries[i].$1),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildBody(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final data = _inspection;
    if (data == null) {
      if (_error != null) {
        return _buildErrorState(context);
      }
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(DuskSpacing.space5),
          child: CircularProgressIndicator(color: colors.brandPrimary),
        ),
      );
    }

    final content = switch (_tab) {
      PromptInspectorTab.tokens => _buildTokensTab(context, data),
      PromptInspectorTab.worldInfo => _buildWorldInfoTab(context, data),
      PromptInspectorTab.prompt => _buildPromptTab(context, data),
    };

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        SizedBox(
          height: 2,
          child: _loading ? const LinearProgressIndicator(minHeight: 2) : null,
        ),
        if (_error != null) _buildStaleNotice(context),
        Expanded(child: content),
      ],
    );
  }

  Widget _buildErrorState(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(DuskSpacing.space5),
        child: SquircleCard(
          key: const Key('inspector_error_card'),
          borderRadius: DuskRadius.md,
          borderColor: colors.semanticDanger,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Icon(
                Icons.error_outline_rounded,
                color: colors.semanticDanger,
                size: 24,
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                formatUserFriendlyError(
                  _error!,
                  fallback: '暂时无法生成提示词预览，请稍后重试。',
                ),
                textAlign: TextAlign.center,
                style: DuskTypography.bodyCompact(colors.textPrimary),
              ),
              const SizedBox(height: DuskSpacing.space3),
              DuskPillButton(
                key: const Key('inspector_retry_button'),
                label: '重试',
                variant: DuskPillButtonVariant.subtle,
                onPressed: () => unawaited(_refresh()),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildStaleNotice(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space4,
        DuskSpacing.space1,
        DuskSpacing.space4,
        DuskSpacing.space1,
      ),
      child: Text(
        '预览未能更新，显示的是上一次结果。',
        key: const Key('inspector_stale_notice'),
        style: DuskTypography.caption(colors.semanticWarning),
      ),
    );
  }

  // ---------------------------------------------------------------------
  // Tab 1 — Token distribution
  // ---------------------------------------------------------------------

  List<_TokenSegment> _tokenSegments(
    BuildContext context,
    PromptTokenBreakdownDto breakdown,
  ) {
    final scheme = Theme.of(context).colorScheme;
    final colors = DuskThemeColors.of(context);
    return <_TokenSegment>[
      _TokenSegment('system', '系统提示', breakdown.system, scheme.primary),
      _TokenSegment('character', '角色设定', breakdown.character, scheme.secondary),
      _TokenSegment('persona', '人设', breakdown.persona, scheme.tertiary),
      _TokenSegment(
        'world_info',
        '世界书',
        breakdown.worldInfo,
        colors.semanticInfo,
      ),
      _TokenSegment(
        'author_note',
        '作者注释',
        breakdown.authorNote,
        colors.semanticWarning,
      ),
      _TokenSegment('history', '历史消息', breakdown.history, colors.textSecondary),
      _TokenSegment(
        'reserved',
        '预留回复空间',
        breakdown.reservedResponse,
        colors.borderStrong,
      ),
    ];
  }

  Widget _buildTokensTab(BuildContext context, PromptInspectionDto data) {
    final colors = DuskThemeColors.of(context);
    final breakdown = data.tokenBreakdown;
    final segments = _tokenSegments(context, breakdown);
    final used = segments.fold<int>(0, (sum, s) => sum + s.tokens);
    final maxContext = breakdown.maxContext > 0 ? breakdown.maxContext : 0;
    final denom = maxContext > used ? maxContext : (used > 0 ? used : 1);
    final usedPercent =
        maxContext > 0 ? ((used / maxContext) * 100).round() : 0;

    return ListView(
      key: const Key('inspector_tokens_list'),
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space4,
        DuskSpacing.space2,
        DuskSpacing.space4,
        DuskSpacing.space5,
      ),
      children: <Widget>[
        SquircleCard(
          borderRadius: DuskRadius.md,
          padding: const EdgeInsets.all(DuskSpacing.cardPaddingCompact),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text('上下文占用', style: DuskTypography.subtitle(colors.textPrimary)),
              const SizedBox(height: DuskSpacing.space1),
              Text(
                '提示词 ${breakdown.totalPrompt} · 预留回复 '
                '${breakdown.reservedResponse} · 上限 $maxContext',
                key: const Key('inspector_token_summary'),
                style: DuskTypography.bodyCompact(colors.textSecondary),
              ),
              const SizedBox(height: DuskSpacing.space2),
              Text(
                '已占用 $usedPercent%',
                style: DuskTypography.title(colors.textPrimary),
              ),
              const SizedBox(height: DuskSpacing.space2),
              _buildSegmentedBar(context, segments, used, denom),
            ],
          ),
        ),
        const SizedBox(height: DuskSpacing.space3),
        for (final segment in segments)
          _buildLegendRow(context, segment, maxContext),
        if (breakdown.trimmedHistoryCount > 0) ...<Widget>[
          const SizedBox(height: DuskSpacing.space3),
          SquircleCard(
            key: const Key('inspector_trimmed_note'),
            borderRadius: DuskRadius.md,
            color: Color.alphaBlend(
              colors.semanticWarningTint,
              colors.surfaceElevated1,
            ),
            borderColor: colors.semanticWarning,
            padding: const EdgeInsets.all(DuskSpacing.cardPaddingCompact),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Icon(
                  Icons.content_cut_rounded,
                  size: 18,
                  color: colors.semanticWarning,
                ),
                const SizedBox(width: DuskSpacing.space2),
                Expanded(
                  child: Text(
                    '因上下文上限已裁剪 ${breakdown.trimmedHistoryCount} 条历史消息',
                    style: DuskTypography.bodyCompact(colors.textPrimary),
                  ),
                ),
              ],
            ),
          ),
        ],
      ],
    );
  }

  Widget _buildSegmentedBar(
    BuildContext context,
    List<_TokenSegment> segments,
    int used,
    int denom,
  ) {
    final colors = DuskThemeColors.of(context);
    return ClipRRect(
      borderRadius: BorderRadius.circular(DuskRadius.pill),
      child: SizedBox(
        key: const Key('inspector_token_bar'),
        height: 12,
        width: double.infinity,
        child: Row(
          children: <Widget>[
            for (final segment in segments)
              if (segment.tokens > 0)
                Expanded(
                  flex: segment.tokens,
                  child: ColoredBox(color: segment.color),
                ),
            if (used < denom)
              Expanded(
                flex: denom - used,
                child: ColoredBox(color: colors.surfaceElevated2),
              ),
          ],
        ),
      ),
    );
  }

  Widget _buildLegendRow(
    BuildContext context,
    _TokenSegment segment,
    int maxContext,
  ) {
    final colors = DuskThemeColors.of(context);
    final percent =
        maxContext > 0 ? ((segment.tokens / maxContext) * 100).round() : 0;
    return Padding(
      key: Key('inspector_token_legend_${segment.id}'),
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: Row(
        children: <Widget>[
          Container(
            width: 10,
            height: 10,
            decoration: BoxDecoration(
              color: segment.color,
              borderRadius: BorderRadius.circular(3),
            ),
          ),
          const SizedBox(width: DuskSpacing.space2),
          Expanded(
            child: Text(
              segment.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.bodyCompact(colors.textPrimary),
            ),
          ),
          Text(
            '${segment.tokens} Token',
            style: DuskTypography.bodyCompact(colors.textSecondary),
          ),
          const SizedBox(width: DuskSpacing.space3),
          SizedBox(
            width: 48,
            child: Text(
              '$percent%',
              textAlign: TextAlign.right,
              style: DuskTypography.bodyCompact(colors.textPrimary),
            ),
          ),
        ],
      ),
    );
  }

  // ---------------------------------------------------------------------
  // Tab 2 — World Info activation and regex diagnostics
  // ---------------------------------------------------------------------

  Widget _buildWorldInfoTab(BuildContext context, PromptInspectionDto data) {
    final activated = data.worldInfoActivated;
    final skipped = data.worldInfoSkippedBudget;
    final suppressed = data.worldInfoSuppressedTemporal;
    final diagnostics = data.diagnostics;

    return ListView(
      key: const Key('inspector_world_info_list'),
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space4,
        DuskSpacing.space2,
        DuskSpacing.space4,
        DuskSpacing.space5,
      ),
      children: <Widget>[
        _buildSectionTitle(context, '已激活世界书', activated.length),
        if (activated.isEmpty) _buildEmptyHint(context, '本次没有命中任何世界书条目。'),
        for (final entry in activated) _buildActivatedRow(context, entry),
        const SizedBox(height: DuskSpacing.space3),
        _buildSectionTitle(context, '因预算跳过', skipped.length),
        if (skipped.isEmpty) _buildEmptyHint(context, '没有因预算被跳过的条目。'),
        for (final uid in skipped) _buildUidRow(context, uid, '超出预算，未能加入本次提示词'),
        const SizedBox(height: DuskSpacing.space3),
        _buildSectionTitle(context, '暂未生效', suppressed.length),
        if (suppressed.isEmpty) _buildEmptyHint(context, '没有延迟或冷却中的条目。'),
        for (final entry in suppressed) _buildSuppressedRow(context, entry),
        const SizedBox(height: DuskSpacing.space3),
        _buildSectionTitle(context, '规则诊断', diagnostics.length),
        if (diagnostics.isEmpty) _buildEmptyHint(context, '所有规则均正常生效。'),
        for (var i = 0; i < diagnostics.length; i++)
          _buildDiagnosticCard(context, diagnostics[i], i),
      ],
    );
  }

  Widget _buildSectionTitle(BuildContext context, String title, int count) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: DuskSpacing.space2),
      child: Row(
        children: <Widget>[
          Expanded(
            child: Text(
              title,
              style: DuskTypography.subtitle(colors.textPrimary),
            ),
          ),
          Text('$count 项', style: DuskTypography.caption(colors.textSecondary)),
        ],
      ),
    );
  }

  Widget _buildEmptyHint(BuildContext context, String message) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: Text(message, style: DuskTypography.bodyCompact(colors.textMuted)),
    );
  }

  Widget _buildBadge(
    BuildContext context,
    String label, {
    Key? key,
    Color? foreground,
  }) {
    final colors = DuskThemeColors.of(context);
    return Container(
      key: key,
      padding: const EdgeInsets.symmetric(
        horizontal: DuskSpacing.space2,
        vertical: 2,
      ),
      decoration: BoxDecoration(
        color: colors.brandTintSubtle,
        borderRadius: BorderRadius.circular(DuskRadius.pill),
      ),
      child: Text(
        label,
        style: DuskTypography.caption(foreground ?? colors.brandPrimaryDeep),
      ),
    );
  }

  Widget _buildActivatedRow(BuildContext context, ActivatedWorldInfoDto entry) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      key: Key('inspector_wi_${entry.uid}'),
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: SquircleCard(
        borderRadius: DuskRadius.sm,
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    _entryTitle(entry.uid, entry.name),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.bodyCompact(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  _buildBadge(
                    context,
                    _activationReasonLabel(entry),
                    key: Key('inspector_wi_reason_${entry.uid}'),
                  ),
                ],
              ),
            ),
            const SizedBox(width: DuskSpacing.space2),
            Text(
              '${entry.estimatedTokens} Token',
              style: DuskTypography.caption(colors.textSecondary),
            ),
          ],
        ),
      ),
    );
  }

  String _activationReasonLabel(ActivatedWorldInfoDto entry) {
    return switch (entry.activationReason) {
      'constant' => '常驻',
      'direct_match' => '关键词命中',
      'regex_match' => '正则命中',
      'recursive' => '第 ${entry.step ?? 1} 步递归',
      'sticky' => '持续激活（剩余 ${entry.remainingTurns ?? 0} 轮）',
      _ => '已激活',
    };
  }

  /// Entry title shown to the user; falls back to the raw uid when the
  /// entry carries no comment.
  String _entryTitle(String uid, String name) {
    final trimmed = name.trim();
    return trimmed.isEmpty ? uid : trimmed;
  }

  Widget _buildUidRow(BuildContext context, String uid, String hint) {
    final colors = DuskThemeColors.of(context);
    return Padding(
      key: Key('inspector_skipped_$uid'),
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: SquircleCard(
        borderRadius: DuskRadius.sm,
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              uid,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: DuskTypography.bodyCompact(colors.textPrimary),
            ),
            const SizedBox(height: DuskSpacing.space1),
            Text(hint, style: DuskTypography.caption(colors.textSecondary)),
          ],
        ),
      ),
    );
  }

  Widget _buildSuppressedRow(
    BuildContext context,
    SuppressedTemporalDto entry,
  ) {
    final colors = DuskThemeColors.of(context);
    final reason = switch (entry.reason) {
      'delay' => '延迟中',
      'cooldown' => '冷却中',
      _ => '暂未生效',
    };
    return Padding(
      key: Key('inspector_suppressed_${entry.uid}'),
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: SquircleCard(
        borderRadius: DuskRadius.sm,
        padding: const EdgeInsets.symmetric(
          horizontal: DuskSpacing.space3,
          vertical: DuskSpacing.space2,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    _entryTitle(entry.uid, entry.name),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.bodyCompact(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  _buildBadge(
                    context,
                    '$reason（剩余 ${entry.remainingTurns} 轮）',
                    key: Key('inspector_suppressed_reason_${entry.uid}'),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildDiagnosticCard(
    BuildContext context,
    EngineDiagnosticDto diagnostic,
    int index,
  ) {
    final colors = DuskThemeColors.of(context);
    final presentation = _diagnosticPresentation(diagnostic);
    final accent =
        presentation.severe ? colors.semanticDanger : colors.semanticWarning;
    final tint =
        presentation.severe
            ? colors.semanticDangerTint
            : colors.semanticWarningTint;
    return Padding(
      key: Key('inspector_diagnostic_$index'),
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: SquircleCard(
        borderRadius: DuskRadius.sm,
        color: Color.alphaBlend(tint, colors.surfaceElevated1),
        borderColor: accent,
        padding: const EdgeInsets.all(DuskSpacing.space3),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Icon(
              presentation.severe
                  ? Icons.error_outline_rounded
                  : Icons.warning_amber_rounded,
              size: 18,
              color: accent,
            ),
            const SizedBox(width: DuskSpacing.space2),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    presentation.title,
                    style: DuskTypography.subtitle(colors.textPrimary),
                  ),
                  const SizedBox(height: DuskSpacing.space1),
                  Text(
                    presentation.hint,
                    style: DuskTypography.bodyCompact(colors.textSecondary),
                  ),
                  if (presentation.caption != null) ...<Widget>[
                    const SizedBox(height: DuskSpacing.space1),
                    Text(
                      presentation.caption!,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: DuskTypography.caption(colors.textMuted),
                    ),
                  ],
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  _DiagnosticPresentation _diagnosticPresentation(EngineDiagnosticDto d) {
    final caption = _diagnosticCaption(d);
    return switch (d.code) {
      'RegexUnsupported' => _DiagnosticPresentation(
        title: '正则规则未生效',
        hint: '这条规则包含暂不支持的写法，已跳过该规则。',
        severe: true,
        caption: caption,
      ),
      'RegexBudgetExceeded' => _DiagnosticPresentation(
        title: '正则处理超出预算',
        hint: '内容过长或规则过于复杂，已提前停止处理以保护设备。',
        severe: true,
        caption: caption,
      ),
      'FormatUnsupported' when d.sourceId == 'group_generation_mode' =>
        _DiagnosticPresentation(
          title: '合并发言暂未开放',
          hint: '已自动改为轮流发言，内容不受影响。',
          severe: false,
          caption: null,
        ),
      _ => _DiagnosticPresentation(
        title: '规则提示',
        hint: '有规则未按预期生效，可稍后重试。',
        severe: false,
        caption: caption,
      ),
    };
  }

  String? _diagnosticCaption(EngineDiagnosticDto d) {
    if (d.sourceId == 'group_generation_mode') {
      return null;
    }
    final trimmed = d.sourceId.trim();
    return trimmed.isEmpty ? null : trimmed;
  }

  // ---------------------------------------------------------------------
  // Tab 3 — Final assembled prompt
  // ---------------------------------------------------------------------

  Widget _buildPromptTab(BuildContext context, PromptInspectionDto data) {
    final messages = data.assembledMessages;
    final occurrences = <String, int>{};
    return ListView(
      key: const Key('inspector_prompt_list'),
      padding: const EdgeInsets.fromLTRB(
        DuskSpacing.space4,
        DuskSpacing.space2,
        DuskSpacing.space4,
        DuskSpacing.space5,
      ),
      children: <Widget>[
        if (messages.isEmpty) _buildEmptyHint(context, '暂时没有可预览的内容。'),
        for (var i = 0; i < messages.length; i++)
          _buildPromptBlock(
            context,
            messages[i],
            i,
            _blockKey(messages[i].sourceTag, occurrences),
          ),
      ],
    );
  }

  /// Stable per-block key: the source tag plus its occurrence index, so an
  /// expanded block keeps its state when a refresh reorders the messages.
  String _blockKey(String sourceTag, Map<String, int> occurrences) {
    final seen = occurrences[sourceTag] ?? 0;
    occurrences[sourceTag] = seen + 1;
    return '$sourceTag#$seen';
  }

  Widget _buildPromptBlock(
    BuildContext context,
    AssembledMessageDto message,
    int index,
    String blockKey,
  ) {
    final colors = DuskThemeColors.of(context);
    final expanded = _expandedBlocks.contains(blockKey);
    return Padding(
      key: Key('inspector_prompt_block_$index'),
      padding: const EdgeInsets.symmetric(vertical: DuskSpacing.space1),
      child: SquircleCard(
        borderRadius: DuskRadius.sm,
        padding: const EdgeInsets.all(DuskSpacing.space3),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                _buildBadge(
                  context,
                  _roleLabel(message.role),
                  key: Key('inspector_prompt_role_$index'),
                ),
                const SizedBox(width: DuskSpacing.space2),
                Expanded(
                  child: Text(
                    _sourceLabel(message.sourceTag),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: DuskTypography.bodyCompact(colors.textPrimary),
                  ),
                ),
                Text(
                  '${message.estimatedTokens} Token',
                  style: DuskTypography.caption(colors.textSecondary),
                ),
                IconButton(
                  key: Key('inspector_prompt_toggle_$index'),
                  tooltip: expanded ? '收起内容' : '展开内容',
                  constraints: const BoxConstraints(
                    minWidth: DuskSpacing.minTouchTarget,
                    minHeight: DuskSpacing.minTouchTarget,
                  ),
                  padding: EdgeInsets.zero,
                  onPressed: () => _toggleBlock(blockKey),
                  icon: Icon(
                    expanded
                        ? Icons.expand_less_rounded
                        : Icons.expand_more_rounded,
                    size: 18,
                    color: colors.textSecondary,
                  ),
                ),
                IconButton(
                  key: Key('inspector_prompt_copy_$index'),
                  tooltip: '复制这一段',
                  constraints: const BoxConstraints(
                    minWidth: DuskSpacing.minTouchTarget,
                    minHeight: DuskSpacing.minTouchTarget,
                  ),
                  padding: EdgeInsets.zero,
                  onPressed:
                      message.content.isEmpty
                          ? null
                          : () => copyMessageToClipboard(
                            context,
                            message.content,
                            successHint: '已复制这一段内容',
                          ),
                  icon: Icon(
                    Icons.copy_rounded,
                    size: 16,
                    color: colors.textSecondary,
                  ),
                ),
              ],
            ),
            if (expanded) ...<Widget>[
              const SizedBox(height: DuskSpacing.space2),
              ConstrainedBox(
                constraints: const BoxConstraints(maxHeight: 260),
                child: SingleChildScrollView(
                  child: SelectableText(
                    message.content,
                    key: Key('inspector_prompt_content_$index'),
                    style: DuskTypography.bodyCompact(colors.textPrimary),
                  ),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  String _roleLabel(MessageRoleDto role) {
    return switch (role) {
      MessageRoleDto.system => '系统',
      MessageRoleDto.user => '用户',
      MessageRoleDto.assistant => '助手',
    };
  }

  String _sourceLabel(String sourceTag) {
    if (sourceTag.startsWith('world_info')) {
      return '世界书';
    }
    return switch (sourceTag) {
      'main_system' => '全局系统提示词',
      'persona' => '人设',
      'author_note' => '作者注释',
      'chat_summary' => '剧情摘要',
      'chat_history' => '历史消息',
      'char_system_prompt' => '角色系统提示',
      'char_description' => '角色描述',
      'char_personality' => '角色性格',
      'scenario' => '场景',
      'dialogue_examples' => '对话示例',
      'post_history' => '历史后指令',
      'group_roster' => '群成员名单',
      _ => '其他内容',
    };
  }
}

class _TokenSegment {
  const _TokenSegment(this.id, this.label, this.tokens, this.color);

  final String id;
  final String label;
  final int tokens;
  final Color color;
}

class _DiagnosticPresentation {
  const _DiagnosticPresentation({
    required this.title,
    required this.hint,
    required this.severe,
    required this.caption,
  });

  final String title;
  final String hint;
  final bool severe;
  final String? caption;
}
