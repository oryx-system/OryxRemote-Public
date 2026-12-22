import 'dart:math';
import 'dart:ui';

import 'package:flutter_hbb/models/oryx_trail_model.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('moving sends at most 50 positions a second and always the last one',
      () {
    var now = const Duration(seconds: 10);
    final sent = <String>[];
    final trail = OryxTrailModel(sent.add, now: () => now);
    trail.setActive(true);
    expect(sent, ['draw:ton,${OryxTrailModel.colors[0]},10,1500']);
    sent.clear();

    for (var i = 0; i < 1000; i++) {
      trail.move(Offset(i.toDouble(), 0), Point(i.toDouble(), 5));
      now += const Duration(milliseconds: 1);
    }
    now += const Duration(milliseconds: 20);
    trail.tick();
    expect(sent.length, inInclusiveRange(40, 51));
    expect(sent.last, 'draw:t,999,5');
    // 1000Hz 마우스라도 점은 8ms에 하나만 쌓이고, 꼬리 앞은 늘 포인터에 닿는다.
    expect(trail.points.length, lessThanOrEqualTo(126));
    expect(trail.points.last.pos, trail.dot);
  });

  test('the tail fades toward its end and only the dot stays after a stop', () {
    var now = Duration.zero;
    final trail = OryxTrailModel((_) {}, now: () => now);
    trail.setActive(true);
    for (var i = 0; i < 10; i++) {
      trail.move(Offset(i * 10.0, 0), Point(i * 10.0, 0));
      now += const Duration(milliseconds: 50);
    }
    final s = trail.points.map(trail.strength).toList();
    expect(s, orderedEquals([...s]..sort()));
    expect(s.first, lessThan(s.last));

    now += const Duration(milliseconds: 1500);
    trail.tick();
    expect(trail.points.map(trail.strength), everyElement(0));
    expect(trail.dot, const Offset(90, 0));
  });

  test('turning off tells the remote PC to remove everything', () {
    final sent = <String>[];
    final trail = OryxTrailModel(sent.add);
    trail.setActive(true);
    trail.move(Offset.zero, const Point(1, 1));
    trail.setActive(false);
    trail.move(Offset.zero, const Point(2, 2));
    expect(sent.last, 'draw:toff');
    expect(trail.dot, isNull);
    expect(trail.points, isEmpty);
  });

  test('letting go of Alt lets the tail fade before it is removed', () {
    var now = Duration.zero;
    final sent = <String>[];
    final trail = OryxTrailModel(sent.add, now: () => now);
    trail.hold();
    trail.move(Offset.zero, const Point(1, 1));
    now += const Duration(milliseconds: 50);
    trail.move(const Offset(30, 0), const Point(30, 1));
    trail.release();
    trail.tick();
    expect(trail.active.value, isFalse);
    expect(sent.last, 'draw:th');
    expect(trail.points, isNotEmpty);

    now += const Duration(milliseconds: 1500);
    trail.tick();
    expect(sent.last, 'draw:toff');
    expect(trail.points, isEmpty);
  });
}
