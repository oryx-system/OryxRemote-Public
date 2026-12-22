import 'dart:typed_data';

import 'package:flutter_hbb/models/oryx_cursor.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('a fully transparent touch-panel cursor is replaced, a visible one is kept', () {
    final blank = Uint8List(32 * 32 * 4);
    expect(oryxIsInvisibleCursor(blank), isTrue);

    final arrow = Uint8List(32 * 32 * 4);
    arrow[3] = 255;
    expect(oryxIsInvisibleCursor(arrow), isFalse);
  });
}
