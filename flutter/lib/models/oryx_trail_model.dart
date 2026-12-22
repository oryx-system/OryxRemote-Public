import 'dart:math';
import 'dart:ui';

import 'package:flutter/foundation.dart';

class OryxTrailPoint {
  final Offset pos;
  final Duration at;

  /// 새 꼬리의 시작. 앞 점과 잇지 않는다.
  final bool start;
  const OryxTrailPoint(this.pos, this.at, this.start);
}

/// Oryx: 레이저 포인터 '트레일'. 켜져 있는 동안 마우스 입력은 현장 PC로 가지 않고,
/// 움직인 자리에 점과 꼬리가 남았다 사라진다. 현장 화면은 src/oryx_trail.rs가 그리고
/// 화면 캡처에서 빠지므로, 내 화면에는 [points]로 직접 그린다.
class OryxTrailModel {
  static const colors = [0xFFE53935, 0xFF1E63D6, 0xFFFDD835];
  static const widths = [6, 10, 16];
  static const lives = [750, 1500, 3000];
  // 느린 회선을 생각해 초당 50번까지만 보낸다.
  static const _sendGap = Duration(milliseconds: 20);
  // 1000Hz 마우스는 3초 꼬리에 점이 수천 개 쌓여 그리기가 무거워진다.
  static const _pointGap = Duration(milliseconds: 8);
  // 현장 PC는 3초 동안 소식이 없으면 지운다. 재접속한 뒤에도 이어지게 설정까지 다시 보낸다.
  static const _heartbeat = Duration(seconds: 1);

  final active = ValueNotifier(false);
  final void Function(String what) _send;
  final Duration Function() _now;

  int color = colors[0];
  int width = widths[1];
  int life = lives[1];

  final points = <OryxTrailPoint>[];

  /// 지금 포인터 자리(창 좌표). 원격 화면 밖이면 null.
  Offset? dot;

  Point<double>? _remote;
  bool _pending = false;
  bool _start = true;
  Duration _sentAt = Duration.zero;

  /// Alt를 누르고 있는 동안만 켠 것. 도구막대를 띄우지 않고, 떼면 꼬리가 스스로 사라진다.
  bool holding = false;

  /// [release] 뒤 남은 꼬리가 사라지는 중.
  bool fading = false;

  OryxTrailModel(this._send, {Duration Function()? now})
      : _now = now ?? _clock();

  static Duration Function() _clock() {
    final watch = Stopwatch()..start();
    return () => watch.elapsed;
  }

  Duration get now => _now();

  void setActive(bool on) {
    if (active.value == on) return;
    holding = false;
    fading = false;
    points.clear();
    dot = null;
    _remote = null;
    _pending = false;
    _start = true;
    active.value = on;
    if (on) {
      _sendStyle();
    } else {
      _send('draw:toff');
    }
  }

  void toggle() => setActive(!active.value);

  void hold() {
    if (active.value) return;
    holding = true;
    fading = false;
    _start = true;
    active.value = true;
    _sendStyle();
  }

  void release() {
    if (!holding) return;
    leave();
    holding = false;
    fading = true;
    active.value = false;
  }

  String get style => '$color,$width,$life';

  void restore(String style) {
    final v = style.split(',').map(int.tryParse).toList();
    if (v.length != 3) return;
    if (colors.contains(v[0])) color = v[0]!;
    if (widths.contains(v[1])) width = v[1]!;
    if (lives.contains(v[2])) life = v[2]!;
  }

  void setStyle({int? color, int? width, int? life}) {
    this.color = color ?? this.color;
    this.width = width ?? this.width;
    this.life = life ?? this.life;
    if (active.value) _sendStyle();
  }

  /// [local]은 창 좌표, [remote]는 원격 화면 좌표(원격 화면 밖이면 null).
  void move(Offset local, Point<double>? remote) {
    if (!active.value) return;
    if (remote == null) {
      leave();
      return;
    }
    if (local != dot) {
      final t = now;
      if (!_start && points.isNotEmpty && t - points.last.at < _pointGap) {
        final last = points.removeLast();
        points.add(OryxTrailPoint(local, last.at, last.start));
      } else {
        points.add(OryxTrailPoint(local, t, _start));
      }
      _start = false;
    }
    dot = local;
    _remote = remote;
    _pending = true;
    if (now - _sentAt >= _sendGap) _flush();
  }

  /// 포인터가 원격 화면을 벗어나면 점을 숨긴다. 꼬리는 스스로 사라진다.
  void leave() {
    if (dot == null) return;
    dot = null;
    _remote = null;
    _pending = false;
    _start = true;
    _send('draw:th');
  }

  /// 화면을 그릴 때마다 부른다.
  void tick() {
    final t = now;
    final limit = Duration(milliseconds: life);
    // 다음 점도 사라졌을 때만 버려야 꼬리 끝이 뚝 끊기지 않는다.
    while (points.length > 1 && t - points[1].at >= limit) {
      points.removeAt(0);
    }
    if (fading && (points.isEmpty || strength(points.last) == 0)) {
      fading = false;
      points.clear();
      _send('draw:toff');
    }
    if (!active.value || _remote == null) return;
    if (_pending) {
      if (t - _sentAt >= _sendGap) _flush();
    } else if (t - _sentAt >= _heartbeat) {
      _sendStyle();
      _flush();
    }
  }

  /// 세기. 막 지나간 자리가 1, 꼬리 끝이 0이다.
  double strength(OryxTrailPoint p) =>
      (1 - (now - p.at).inMicroseconds / (life * 1000)).clamp(0.0, 1.0);

  void _sendStyle() => _send('draw:ton,$style');

  void _flush() {
    final p = _remote;
    if (p == null) return;
    _pending = false;
    _sentAt = now;
    _send('draw:t,${p.x.round()},${p.y.round()}');
  }
}
