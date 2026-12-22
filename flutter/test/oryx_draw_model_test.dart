import 'dart:math';

import 'package:flutter_hbb/models/oryx_draw_model.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('dragging draws a line, a short click shows a red circle', () {
    final sent = <String>[];
    final draw = OryxDrawModel(sent.add);
    draw.setActive(true);

    draw.onDown(const Point(100, 100));
    draw.onMove(const Point(120, 100));
    draw.onUp(const Point(130, 100));

    draw.onDown(const Point(50, 60));
    draw.onMove(const Point(51, 60));
    draw.onUp(const Point(51, 60));

    expect(sent, [
      'draw:on',
      'draw:b,100,100,${OryxDrawModel.colors[0]}',
      'draw:m,120,100',
      'draw:m,130,100',
      'draw:d,50,60',
    ]);
  });
}
