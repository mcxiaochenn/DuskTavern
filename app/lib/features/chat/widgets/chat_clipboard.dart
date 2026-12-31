import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Copies [content] to the system clipboard with plain-language feedback.
///
/// Shared by chat message actions and the Prompt Inspector so clipboard
/// feedback stays identical across the chat stage.
Future<void> copyMessageToClipboard(
  BuildContext context,
  String content, {
  String successHint = '已复制消息内容',
}) async {
  try {
    await Clipboard.setData(ClipboardData(text: content));
    if (!context.mounted) {
      return;
    }
    final messenger = ScaffoldMessenger.of(context);
    messenger.hideCurrentSnackBar();
    messenger.showSnackBar(SnackBar(content: Text(successHint)));
  } catch (_) {
    if (!context.mounted) {
      return;
    }
    final messenger = ScaffoldMessenger.of(context);
    messenger.hideCurrentSnackBar();
    messenger.showSnackBar(const SnackBar(content: Text('复制失败，请检查系统剪贴板权限')));
  }
}
