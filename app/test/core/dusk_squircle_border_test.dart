import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/features/chat/widgets/message_bubble.dart';
import 'package:dusk_tavern/features/chat/widgets/swipe_branch_bar.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  group('DuskSquircleBorder geometric safety (short card regression)', () {
    test(
      'short single-row card with lg radius never folds backwards along left/right edges',
      () {
        final border = DuskRadius.squircle(
          DuskRadius.lg,
          side: const BorderSide(
            color: Colors.white,
            width: 1,
            strokeAlign: BorderSide.strokeAlignInside,
          ),
        );
        expect(border, isA<DuskSquircleBorder>());

        // Single-row DuskGroupedCard height (~72px) where 24 * 2.3 = 55.2 > 36.
        const rect = Rect.fromLTWH(0, 0, 360, 72);
        final path = border.getOuterPath(rect);
        final bounds = path.getBounds();

        expect(bounds.left, greaterThanOrEqualTo(rect.left - 0.5));
        expect(bounds.right, lessThanOrEqualTo(rect.right + 0.5));
        expect(bounds.top, greaterThanOrEqualTo(rect.top - 0.5));
        expect(bounds.bottom, lessThanOrEqualTo(rect.bottom + 0.5));

        // Walk the single closed contour and confirm points on the right edge
        // descend monotonically (never jumping backwards upward to paint a
        // stray vertical line along x == rect.right).
        final metrics = path.computeMetrics().toList();
        expect(metrics.length, 1);
        final metric = metrics.first;
        double? prevRightY;
        const steps = 200;
        for (var i = 0; i <= steps; i++) {
          final pos =
              metric.getTangentForOffset(metric.length * i / steps)!.position;
          if (pos.dx >= rect.right - 0.25) {
            if (prevRightY != null) {
              expect(
                pos.dy,
                greaterThanOrEqualTo(prevRightY - 0.25),
                reason:
                    'Right edge contour must not fold backwards vertically '
                    '(prevY=$prevRightY, curY=${pos.dy})',
              );
            }
            prevRightY = pos.dy;
          }
        }
      },
    );

    test('tall multi-row card preserves full squircle geometry cleanly', () {
      final border = DuskRadius.squircle(DuskRadius.lg);
      const rect = Rect.fromLTWH(0, 0, 360, 240);
      final path = border.getOuterPath(rect);
      final bounds = path.getBounds();
      expect(bounds.width, closeTo(360, 0.5));
      expect(bounds.height, closeTo(240, 0.5));
    });
  });

  group('Chat external metadata formatters', () {
    test('formatCompactTokenCount formats small and large token counts', () {
      expect(formatCompactTokenCount(215), '215 tokens');
      expect(formatCompactTokenCount(999), '999 tokens');
      expect(formatCompactTokenCount(1250), '1.3k tokens');
      expect(formatCompactTokenCount(82100), '82.1k tokens');
      expect(formatCompactTokenCount(83000), '83k tokens');
    });

    test('formatChatMessageTimestamp formats ISO-8601 safely', () {
      final formatted = formatChatMessageTimestamp('2026-12-19T07:18:06.000Z');
      expect(formatted, isNotNull);
      expect(
        RegExp(r'^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$').hasMatch(formatted!),
        isTrue,
      );
      expect(formatChatMessageTimestamp(''), isNull);
      expect(formatChatMessageTimestamp('not-a-date'), isNull);
    });
  });
}
