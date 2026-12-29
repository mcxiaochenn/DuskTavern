import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/core/utils/user_error_formatter.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:dusk_tavern/design_system/widgets/dusk_logo.dart';
import 'package:dusk_tavern/design_system/widgets/squircle_card.dart';
import 'package:dusk_tavern/src/rust/frb_generated.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    await RustLib.init();
    final prefs = await SharedPreferences.getInstance();
    runApp(
      ProviderScope(
        overrides: [sharedPreferencesProvider.overrideWithValue(prefs)],
        child: const DuskTavernApp(),
      ),
    );
  } catch (error) {
    DuskDiagnosticLog.record(
      DuskDiagnosticEntry(
        timestamp: DateTime.now(),
        category: 'system',
        action: 'bootstrap_init',
        detail: error.toString(),
        outcome: 'error',
      ),
    );
    runApp(
      _BootstrapErrorApp(
        friendlyMessage: formatUserFriendlyError(
          error,
          fallback: '应用初始化遇到问题，请尝试重启或重新安装对应版本的安装包。',
        ),
      ),
    );
  }
}

class _BootstrapErrorApp extends StatelessWidget {
  const _BootstrapErrorApp({required this.friendlyMessage});

  final String friendlyMessage;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'DuskTavern',
      debugShowCheckedModeBanner: false,
      theme: DuskTheme.dark(),
      home: Builder(
        builder: (context) {
          final colors = DuskThemeColors.of(context);
          return Scaffold(
            backgroundColor: colors.surfaceCanvas,
            body: SafeArea(
              child: Center(
                child: SingleChildScrollView(
                  padding: const EdgeInsets.all(DuskSpacing.space5),
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 480),
                    child: SquircleCard(
                      borderRadius: DuskRadius.lg,
                      padding: const EdgeInsets.all(DuskSpacing.space5),
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: <Widget>[
                          const DuskLogo(size: 40),
                          const SizedBox(height: DuskSpacing.space3),
                          Text(
                            '应用启动失败',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            friendlyMessage,
                            style: DuskTypography.bodyCompact(
                              colors.textSecondary,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
          );
        },
      ),
    );
  }
}
