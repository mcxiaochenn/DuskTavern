import 'package:dusk_tavern/design_system/theme/dusk_palette.dart';
import 'package:dusk_tavern/design_system/theme/dusk_theme.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_radius.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_spacing.dart';
import 'package:dusk_tavern/design_system/tokens/dusk_typography.dart';
import 'package:flutter/material.dart';

/// Reusable seed & text color picker with curated presets, hue slider, and HEX input.
class DuskColorPicker extends StatefulWidget {
  const DuskColorPicker({
    super.key,
    required this.selectedColor,
    required this.onChanged,
    this.showPresets = true,
  });

  final Color selectedColor;
  final ValueChanged<Color> onChanged;
  final bool showPresets;

  @override
  State<DuskColorPicker> createState() => _DuskColorPickerState();
}

class _DuskColorPickerState extends State<DuskColorPicker> {
  late TextEditingController _hexController;
  late double _hue;

  @override
  void initState() {
    super.initState();
    _hue = HSLColor.fromColor(widget.selectedColor).hue;
    _hexController = TextEditingController(
      text: _formatHex(widget.selectedColor),
    );
  }

  @override
  void didUpdateWidget(covariant DuskColorPicker oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.selectedColor != widget.selectedColor) {
      _hue = HSLColor.fromColor(widget.selectedColor).hue;
      final nextHex = _formatHex(widget.selectedColor);
      if (_hexController.text.toUpperCase() != nextHex) {
        _hexController.text = nextHex;
      }
    }
  }

  @override
  void dispose() {
    _hexController.dispose();
    super.dispose();
  }

  static String _formatHex(Color c) {
    final rgb = c.toARGB32() & 0x00FFFFFF;
    return '#${rgb.toRadixString(16).padLeft(6, '0').toUpperCase()}';
  }

  void _applyHex(String raw) {
    final cleaned = raw.trim().replaceFirst('#', '');
    if (cleaned.length != 6) return;
    final parsed = int.tryParse(cleaned, radix: 16);
    if (parsed == null) return;
    widget.onChanged(Color(0xFF000000 | parsed));
  }

  @override
  Widget build(BuildContext context) {
    final colors = DuskThemeColors.of(context);
    final hsl = HSLColor.fromColor(widget.selectedColor);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        if (widget.showPresets) ...<Widget>[
          Wrap(
            spacing: DuskSpacing.space2,
            runSpacing: DuskSpacing.space2,
            children: <Widget>[
              for (final preset in kDuskSeedPresets)
                InkWell(
                  key: Key('seed_preset_${preset.id}'),
                  borderRadius: BorderRadius.circular(DuskRadius.pill),
                  onTap: () => widget.onChanged(preset.color),
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: DuskSpacing.space3,
                      vertical: DuskSpacing.space1,
                    ),
                    decoration: ShapeDecoration(
                      color: colors.surfaceElevated2,
                      shape: DuskRadius.pillShape(
                        side: BorderSide(
                          color:
                              widget.selectedColor.toARGB32() ==
                                      preset.color.toARGB32()
                                  ? colors.brandPrimary
                                  : colors.borderSubtle,
                          width:
                              widget.selectedColor.toARGB32() ==
                                      preset.color.toARGB32()
                                  ? 2
                                  : 1,
                        ),
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: <Widget>[
                        Container(
                          width: 14,
                          height: 14,
                          decoration: BoxDecoration(
                            color: preset.color,
                            shape: BoxShape.circle,
                          ),
                        ),
                        const SizedBox(width: DuskSpacing.space1),
                        Text(
                          preset.label,
                          style: DuskTypography.caption(colors.textPrimary),
                        ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: DuskSpacing.space3),
        ],
        Row(
          children: <Widget>[
            Text('色相', style: DuskTypography.caption(colors.textSecondary)),
            Expanded(
              child: Slider(
                value: _hue.clamp(0.0, 360.0),
                min: 0,
                max: 360,
                onChanged: (nextHue) {
                  setState(() => _hue = nextHue);
                  widget.onChanged(
                    hsl
                        .withHue(nextHue)
                        .withSaturation(hsl.saturation.clamp(0.35, 0.85))
                        .withLightness(hsl.lightness.clamp(0.35, 0.65))
                        .toColor(),
                  );
                },
              ),
            ),
            SizedBox(
              width: 96,
              child: TextField(
                controller: _hexController,
                style: DuskTypography.mono(colors.textPrimary),
                decoration: const InputDecoration(
                  isDense: true,
                  hintText: '#13C097',
                  border: OutlineInputBorder(),
                ),
                onSubmitted: _applyHex,
                onChanged: (v) {
                  if (v.trim().replaceFirst('#', '').length == 6) {
                    _applyHex(v);
                  }
                },
              ),
            ),
          ],
        ),
      ],
    );
  }
}
