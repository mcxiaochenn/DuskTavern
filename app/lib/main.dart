import 'package:dusk_tavern/app.dart';
import 'package:dusk_tavern/core/providers/appearance_provider.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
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
    runApp(_BootstrapErrorApp(errorMessage: error.toString()));
  }
}

class _BootstrapErrorApp extends StatelessWidget {
  const _BootstrapErrorApp({required this.errorMessage});

  final String errorMessage;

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
                          Icon(
                            Icons.error_outline_rounded,
                            size: 32,
                            color: colors.semanticDanger,
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          Text(
                            '核心运行库启动失败',
                            style: DuskTypography.title(colors.textPrimary),
                          ),
                          const SizedBox(height: DuskSpacing.space2),
                          Text(
                            '未能加载 DuskTavern 原生引擎或本地配置。请尝试重新安装对应架构的安装包，或检查系统运行库完整性。',
                            style: DuskTypography.bodyCompact(
                              colors.textSecondary,
                            ),
                          ),
                          const SizedBox(height: DuskSpacing.space3),
                          SelectableText(
                            errorMessage,
                            style: DuskTypography.mono(colors.semanticDanger),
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
