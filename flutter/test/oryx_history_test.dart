import 'package:flutter_hbb/desktop/pages/oryx_history_page.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('this week starts on Monday and this month on the 1st', () {
    final thursday = DateTime(2026, 12, 3, 18, 30);
    expect(oryxPresetRange('week', thursday),
        (DateTime(2026, 11, 30), DateTime(2026, 12, 3)));
    expect(oryxPresetRange('month', thursday),
        (DateTime(2026, 12, 1), DateTime(2026, 12, 3)));
    expect(oryxPresetRange('yesterday', thursday),
        (DateTime(2026, 12, 2), DateTime(2026, 12, 2)));
  });
}
