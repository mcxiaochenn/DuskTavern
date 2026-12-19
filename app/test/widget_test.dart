import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/main.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
import 'package:dusk_tavern/src/rust/domain/common.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

class _MockCoreStatusNotifier extends CoreStatusNotifier {
  @override
  Future<CoreStatus> build() async {
    return const CoreStatus(
      initialized: true,
      coreVersion: '0.1.0',
      deviceId: 'test-device',
      activeJobs: 0,
    );
  }
}

void main() {
  testWidgets('Counter increments smoke test', (WidgetTester tester) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          coreStatusProvider.overrideWith(_MockCoreStatusNotifier.new),
        ],
        child: const MyApp(),
      ),
    );
    await tester.pump();

    expect(find.text('Core: v0.1.0'), findsOneWidget);
    expect(find.text('0'), findsOneWidget);
    expect(find.text('1'), findsNothing);

    await tester.tap(find.byIcon(Icons.add));
    await tester.pump();

    expect(find.text('0'), findsNothing);
    expect(find.text('1'), findsOneWidget);
  });

  test('coreStatusProvider supports override without native library', () async {
    final container = ProviderContainer(
      overrides: [coreStatusProvider.overrideWith(_MockCoreStatusNotifier.new)],
    );
    addTearDown(container.dispose);

    final status = await container.read(coreStatusProvider.future);
    expect(status.initialized, isTrue);
    expect(status.coreVersion, '0.1.0');
    expect(status.deviceId, 'test-device');
    expect(status.activeJobs, 0);
  });

  test('watchHeartbeat emits DuskError for non-positive intervalMs', () async {
    final stream = watchHeartbeat(intervalMs: 0, maxTicks: 1);
    await expectLater(
      stream,
      emitsError(
        isA<DuskError>().having(
          (e) => e.code,
          'code',
          DuskErrorCode.invalidInput,
        ),
      ),
    );
  });

  test('watchHeartbeat emits DuskError for negative maxTicks', () async {
    final stream = watchHeartbeat(intervalMs: 100, maxTicks: -1);
    await expectLater(
      stream,
      emitsError(
        isA<DuskError>().having(
          (e) => e.code,
          'code',
          DuskErrorCode.invalidInput,
        ),
      ),
    );
  });

  test('watchHeartbeat forwards events from streamFactory', () async {
    final stream = watchHeartbeat(
      intervalMs: 50,
      maxTicks: 2,
      streamFactory: ({required BigInt intervalMs, required int maxTicks}) {
        expect(intervalMs, BigInt.from(50));
        expect(maxTicks, 2);
        return Stream.fromIterable([
          CoreHeartbeat(
            jobId: 'job-1',
            seq: BigInt.one,
            timestampMs: 1000,
          ),
          CoreHeartbeat(
            jobId: 'job-1',
            seq: BigInt.from(2),
            timestampMs: 1050,
          ),
        ]);
      },
    );

    final items = await stream.toList();
    expect(items.length, 2);
    expect(items.first.seq, BigInt.one);
    expect(items.last.seq, BigInt.from(2));
  });
}
