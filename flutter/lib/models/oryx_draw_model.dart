import 'dart:math';

import 'package:flutter/foundation.dart';

import 'oryx_text_model.dart';

/// Oryx: 원격 화면 '그리기'(통화하며 설명할 때). 켜져 있는 동안 왼쪽 버튼 입력은 현장 PC로 가지 않고,
/// 끌면 선, 짧게 누르면 빨간 원이 현장 화면 맨 위 투명 창에 그려진다(src/oryx_draw.rs).
/// 선은 모두 지우기나 접속이 끝날 때까지 남는다. 좌표는 원격 마우스와 같은 원격 화면 좌표다.
class OryxDrawModel {
  static const colors = [0xFFE53935, 0xFF1E63D6, 0xFFFDD835];
  // 이보다 적게 움직이고 떼면 클릭(빨간 원)으로 본다.
  static const _dragThreshold = 6;

  final active = ValueNotifier(false);
  final color = ValueNotifier(colors[0]);
  // 선 대신 글자를 넣고 고치는 중(oryx_text_view.dart가 입력을 받는다).
  final textMode = ValueNotifier(false);
  late final texts = OryxTextModel(_send);
  // 그린 순서. 선은 null, 글자는 그 글자. '마지막 것 지우기'가 무엇을 지울지 정한다.
  final _order = <OryxText?>[];
  final void Function(String what) _send;
  Point<double>? _down;
  Point<double>? _last;
  bool _drawing = false;

  OryxDrawModel(this._send) {
    texts.addListener(() {
      _order.removeWhere((t) => t != null && !texts.items.contains(t));
      for (final t in texts.items) {
        if (!_order.contains(t)) _order.add(t);
      }
    });
  }

  void setActive(bool on) {
    active.value = on;
    textMode.value = false;
    texts.select(null);
    _down = null;
    _drawing = false;
    // 현장 PC가 투명 창을 미리 띄워 두게 해서 첫 선이 빠지지 않게 한다.
    if (on) _send('draw:on');
  }

  void undo() {
    final last = _order.isEmpty ? null : _order.last;
    if (last != null) {
      texts.remove(last);
      return;
    }
    if (_order.isNotEmpty) _order.removeLast();
    _send('draw:u');
  }

  void clear() {
    forget();
    _send('draw:c');
  }

  /// 다시 접속하면 현장 화면에 그린 것이 없으므로 목록도 비운다.
  void forget() {
    _order.clear();
    texts.forget();
  }

  void onDown(Point<double>? p) {
    _down = p;
    _last = p;
    _drawing = false;
  }

  void onMove(Point<double>? p) {
    final down = _down;
    if (down == null || p == null) return;
    if (!_drawing) {
      if ((p.x - down.x).abs() + (p.y - down.y).abs() < _dragThreshold) return;
      _drawing = true;
      _order.add(null);
      _send('draw:b,${down.x.round()},${down.y.round()},${color.value}');
    }
    final last = _last ?? down;
    if ((p.x - last.x).abs() + (p.y - last.y).abs() < 2) return;
    _last = p;
    _send('draw:m,${p.x.round()},${p.y.round()}');
  }

  void onUp(Point<double>? p) {
    final down = _down;
    _down = null;
    if (down == null) return;
    if (_drawing) {
      if (p != null) _send('draw:m,${p.x.round()},${p.y.round()}');
    } else {
      _send('draw:d,${down.x.round()},${down.y.round()}');
    }
    _drawing = false;
  }
}
