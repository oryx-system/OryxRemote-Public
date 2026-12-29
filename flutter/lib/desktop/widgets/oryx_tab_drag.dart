import 'dart:convert';

import 'package:desktop_multi_window/desktop_multi_window.dart';
import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/desktop/pages/remote_page.dart';
import 'package:flutter_hbb/desktop/widgets/tabbar_widget.dart';
import 'package:flutter_hbb/models/oryx_tab_drop.dart';
import 'package:flutter_hbb/native/win32.dart'
    if (dart.library.html) 'package:flutter_hbb/web/win32.dart';
import 'package:flutter_hbb/models/state_model.dart';

/// Oryx: 원격 탭을 웹 브라우저처럼 끈다. 탭 줄 밖에 놓으면 새 창으로 떼고, 다른 원격 창의
/// 탭 줄에 놓으면 그 창에 붙인다. 탭이 하나뿐이면 창째 움직인다.
class OryxTabDrag extends StatefulWidget {
  final DesktopTabController controller;
  final String tabKey;
  final Widget child;
  const OryxTabDrag(
      {Key? key,
      required this.controller,
      required this.tabKey,
      required this.child})
      : super(key: key);

  @override
  State<OryxTabDrag> createState() => _OryxTabDragState();
}

class _OryxTabDragState extends State<OryxTabDrag> {
  // 탭을 고르다 손이 조금 흔들린 것은 떼는 것이 아니다.
  static const _leave = kDesktopRemoteTabBarHeight + 24;

  int _source = 0;
  bool _single = false;
  OverlayEntry? _tip;
  final _at = ValueNotifier(Offset.zero);

  @override
  void dispose() {
    _clearTip();
    _at.dispose();
    super.dispose();
  }

  void _clearTip() {
    _tip?.remove();
    _tip = null;
  }

  void _start(DragStartDetails d) async {
    _single = widget.controller.length == 1;
    if (!_single) {
      widget.controller.jumpToByKey(widget.tabKey);
      return;
    }
    // 마우스를 놓아야 돌아온다.
    await WindowController.fromWindowId(stateGlobal.windowId).startDragging();
    final drop = _drop(below: true);
    if (drop != null && drop.onTabBar) _send(drop, target: drop.window);
  }

  void _update(DragUpdateDetails d) {
    if (_single) return;
    _at.value = d.globalPosition;
    final size = MediaQuery.of(context).size;
    final outside = d.globalPosition.dy > _leave ||
        d.globalPosition.dy < 0 ||
        d.globalPosition.dx < 0 ||
        d.globalPosition.dx > size.width;
    if (!outside) {
      _clearTip();
    } else if (_tip == null) {
      final tip = OverlayEntry(builder: _buildTip);
      _tip = tip;
      Overlay.of(context).insert(tip);
    }
  }

  void _end(DragEndDetails d) {
    _clearTip();
    if (_single) return;
    final drop = _drop(below: false);
    if (drop == null) return;
    if (drop.onSource) {
      if (_at.value.dy <= _leave) return;
      _send(drop, frame: drop.newWindow);
    } else {
      _send(drop,
          target: drop.onTabBar ? drop.window : null, frame: drop.newWindow);
    }
  }

  OryxTabDrop? _drop({required bool below}) => _source == 0
      ? null
      : oryxTabDropAtCursor_(_source,
          below: below, tabBarHeight: kDesktopRemoteTabBarHeight);

  void _send(OryxTabDrop drop, {Rect? target, Rect? frame}) {
    final page = widget.controller.widget(widget.tabKey);
    if (page is! RemotePage) return;
    DesktopMultiWindow.invokeMethod(
        kMainWindowId,
        kWindowOryxTabDrop,
        jsonEncode({
          'window': stateGlobal.windowId,
          'id': widget.tabKey,
          'session': page.ffi.sessionId.toString(),
          'target': target == null ? null : oryxRectToJson(target),
          'frame': frame == null ? null : oryxRectToJson(frame),
        }));
  }

  Widget _buildTip(BuildContext context) => ValueListenableBuilder<Offset>(
        valueListenable: _at,
        builder: (context, at, child) => Positioned(
            left: at.dx + 14,
            top: at.dy + 14,
            child: child ?? const Offstage()),
        child: IgnorePointer(
          child: Material(
            elevation: 6,
            borderRadius: BorderRadius.circular(6),
            color: Theme.of(context).colorScheme.surface,
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 320),
              child: Padding(
                padding: const EdgeInsets.all(8),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(DesktopTab.tablabelGetter(widget.tabKey).value,
                        style: const TextStyle(
                            fontSize: 13, fontWeight: FontWeight.bold)),
                    const SizedBox(height: 2),
                    Text(translate('oryx-tab-drop-tip'),
                        style: const TextStyle(fontSize: 12)),
                  ],
                ),
              ),
            ),
          ),
        ),
      );

  @override
  Widget build(BuildContext context) => GestureDetector(
        // 빠르게 끌면 끌기로 알아챌 때는 커서가 이미 다른 창 위에 있다.
        onPanDown: (_) => _source = oryxWindowAtCursor_(),
        onPanStart: _start,
        onPanUpdate: _update,
        onPanEnd: _end,
        onPanCancel: _clearTip,
        child: widget.child,
      );
}
