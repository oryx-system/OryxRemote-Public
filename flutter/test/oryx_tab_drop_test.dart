import 'dart:ui';

import 'package:flutter_hbb/models/oryx_tab_drop.dart';
import 'package:flutter_test/flutter_test.dart';

OryxTabDrop drop(Offset cursor, {Rect? source, bool maximized = false}) =>
    OryxTabDrop(
      cursor: cursor,
      window: null,
      onTabBar: false,
      onSource: false,
      source: source ?? const Rect.fromLTWH(100, 100, 1280, 720),
      sourceMaximized: maximized,
      work: const Rect.fromLTWH(1920, 0, 1920, 1040),
      scale: 1,
    );

void main() {
  test('the new window opens under the cursor with the same size', () {
    expect(drop(const Offset(2500, 300)).newWindow,
        const Rect.fromLTWH(2400, 286, 1280, 720));
  });

  test('its title bar stays reachable at the edges of the monitor', () {
    for (final cursor in const [
      Offset(1920, 0),
      Offset(3839, 1079),
      Offset(1920, 1079),
      Offset(3839, 0)
    ]) {
      for (final maximized in [false, true]) {
        final r = drop(cursor, maximized: maximized).newWindow;
        expect(r.top, inInclusiveRange(0, 980));
        expect(r.right - 1920, greaterThanOrEqualTo(120));
        expect(3840 - r.left, greaterThanOrEqualTo(120));
      }
    }
  });
}
