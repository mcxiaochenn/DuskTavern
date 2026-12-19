import 'package:dusk_tavern/core/providers/core_provider.dart';
import 'package:dusk_tavern/main.dart';
import 'package:dusk_tavern/src/rust/api/types.dart';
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
}
