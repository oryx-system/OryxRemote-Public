import 'dart:io';

import 'package:intl/intl.dart';

/// 제어 PC에 캡처를 저장할 경로: `<캡처 폴더>\2026-12-30\<현장 PC의 파일명>`. 날짜 폴더가 없으면 만든다.
///
/// 파일명은 원격 PC가 보낸 값이라 그림 파일 이름이 아니면 쓰지 않는다.
/// 여러 현장의 캡처가 한 폴더에 모이므로 같은 이름이 있으면 덮어쓰지 않고 번호를 붙인다.
Future<String> oryxLocalCapturePath(
    String dir, String fieldPath, DateTime now) async {
  final sep = Platform.pathSeparator;
  final day = Directory('$dir$sep${DateFormat('yyyy-MM-dd').format(now)}');
  await day.create(recursive: true);
  final name = fieldPath.split(RegExp(r'[\\/]')).last;
  final base = RegExp(r'^[^:*?"<>|\x00-\x1f]+\.png$').hasMatch(name)
      ? name.substring(0, name.length - 4)
      : '스크린샷_${DateFormat('yyyyMMdd_HHmmss').format(now)}';
  var path = '${day.path}$sep$base.png';
  for (var n = 2; await File(path).exists(); n++) {
    path = '${day.path}$sep${base}_$n.png';
  }
  return path;
}
