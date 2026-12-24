import 'dart:math';
import 'dart:ui';

import 'package:flutter/foundation.dart';

/// 현장 화면에 넣은 글자 하나. 자리와 크기는 원격 화면 픽셀이고, [pos]는 글자 상자의 왼쪽 위다.
class OryxText {
  final int id;
  String text;
  Offset pos;
  double size;
  int color;
  OryxText(this.id, this.text, this.pos, this.size, this.color);
}

/// Oryx: 그리기의 '글자' 모드. 글자는 현장 PC가 그리고(src/whiteboard/oryx_text.rs), 여기에는
/// 다시 골라 옮기고 키울 수 있게 목록만 둔다.
class OryxTextModel extends ChangeNotifier {
  static const minSize = 12.0;
  static const maxSize = 800.0;
  static const maxLength = 200;
  static const _sendEvery = Duration(milliseconds: 30);

  final void Function(String what) _send;
  final items = <OryxText>[];
  OryxText? selected;
  double? lastSize;
  final _sinceSend = Stopwatch();
  // 두 사람이 같은 현장에 접속해도 서로의 글자를 바꾸지 않게 접속마다 다른 번호에서 시작한다.
  int _nextId = Random().nextInt(1 << 31);

  OryxTextModel(this._send);

  OryxText? add(String text, Offset pos, double size, int color) {
    final clean = _clean(text);
    if (clean.isEmpty) return null;
    final t = OryxText(_nextId++, clean, pos, size, color);
    items.add(t);
    lastSize = size;
    selected = t;
    _sendText(t);
    notifyListeners();
    return t;
  }

  void select(OryxText? t) {
    if (selected == t) return;
    selected = t;
    notifyListeners();
  }

  /// 끄는 동안([dragging])에는 드문드문 보내고, 놓을 때 마지막 값을 꼭 보낸다.
  void change(OryxText t,
      {String? text,
      Offset? pos,
      double? size,
      int? color,
      bool dragging = false}) {
    if (text != null) {
      final clean = _clean(text);
      if (clean.isEmpty) return remove(t);
      t.text = clean;
    }
    t.pos = pos ?? t.pos;
    t.size = (size ?? t.size).clamp(minSize, maxSize);
    t.color = color ?? t.color;
    lastSize = t.size;
    if (!dragging ||
        !_sinceSend.isRunning ||
        _sinceSend.elapsed >= _sendEvery) {
      _sendText(t);
    }
    notifyListeners();
  }

  void remove(OryxText t) {
    if (!items.remove(t)) return;
    if (selected == t) selected = null;
    _send('draw:x,${t.id}');
    notifyListeners();
  }

  /// 현장에서는 이미 지워졌을 때 목록만 비운다.
  void forget() {
    items.clear();
    selected = null;
    notifyListeners();
  }

  void _sendText(OryxText t) {
    _sinceSend
      ..reset()
      ..start();
    _send('draw:x,${t.id},${t.pos.dx.round()},${t.pos.dy.round()},'
        '${t.size.toStringAsFixed(1)},${t.color},${t.text}');
  }

  static String _clean(String text) {
    final s = text.replaceAll(RegExp(r'[\r\n\t]+'), ' ').trim();
    return s.runes.length <= maxLength
        ? s
        : String.fromCharCodes(s.runes.take(maxLength));
  }
}

/// 모서리를 끌 때의 새 크기와 자리. [box]는 끌기 시작할 때의 상자, [corner]는 잡은 모서리
/// (0 왼쪽 위, 1 오른쪽 위, 2 왼쪽 아래, 3 오른쪽 아래). 반대쪽 모서리는 제자리에 있다.
({double size, Offset pos}) oryxResizeText(
    Rect box, double size, int corner, Offset pointer) {
  final left = corner.isEven, top = corner < 2;
  final anchor = Offset(
      left ? box.right : box.left, top ? box.bottom : box.top);
  final d = pointer - anchor;
  final w = left ? -d.dx : d.dx, h = top ? -d.dy : d.dy;
  // 대각선 방향으로 끈 만큼만 키워 비율을 지킨다.
  final ratio = (w * box.width + h * box.height) /
      (box.width * box.width + box.height * box.height);
  final newSize =
      (size * ratio).clamp(OryxTextModel.minSize, OryxTextModel.maxSize);
  final k = newSize / size;
  return (
    size: newSize,
    pos: Offset(left ? anchor.dx - box.width * k : anchor.dx,
        top ? anchor.dy - box.height * k : anchor.dy)
  );
}
