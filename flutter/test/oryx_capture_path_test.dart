import 'dart:io';

import 'package:flutter_hbb/models/oryx_capture_path.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late Directory dir;
  final now = DateTime(2026, 12, 30, 9, 5, 7);
  setUp(() => dir = Directory.systemTemp.createTempSync('oryx_cap'));
  tearDown(() => dir.deleteSync(recursive: true));

  String rel(String p) => p.substring(dir.path.length + 1).replaceAll('\\', '/');

  test('saves in a folder for today and never overwrites', () async {
    const field = r'C:\OryxRemote\Captures\2026-12-30\스크린샷_20261230_090507.png';
    final first = await oryxLocalCapturePath(dir.path, field, now);
    expect(rel(first), '2026-12-30/스크린샷_20261230_090507.png');
    File(first).writeAsStringSync('a');
    final second = await oryxLocalCapturePath(dir.path, field, now);
    expect(rel(second), '2026-12-30/스크린샷_20261230_090507_2.png');
  });

  test('ignores a remote file name that is not a picture', () async {
    for (final bad in ['C:\\a\\run.bat', '/a/..', 'C:\\a\\x.exe:y.png', '']) {
      expect(rel(await oryxLocalCapturePath(dir.path, bad, now)),
          '2026-12-30/스크린샷_20261230_090507.png');
    }
  });
}
