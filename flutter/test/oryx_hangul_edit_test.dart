import 'package:flutter_hbb/models/oryx_hangul_edit.dart';
import 'package:flutter_test/flutter_test.dart';

/// 휴대폰 자판이 보여 주는 글을 차례로 넣었을 때 원격 PC에 남는 글.
String typed(List<String> steps) {
  var remote = '';
  for (var i = 1; i < steps.length; i++) {
    final e = oryxHangulEdit(steps[i - 1], steps[i])!;
    remote = remote.substring(0, remote.length - e.backspaces) + e.insert;
  }
  return remote;
}

void main() {
  test('조합 중인 한글이 원격 PC에 완성된 글자로 남는다', () {
    expect(
        typed(['11', '11ㅎ', '11하', '11한', '11한ㄱ', '11한그', '11한글']), '한글');
    // 받침이 다음 글자로 넘어가는 경우
    expect(typed(['11', '11ㄱ', '11가', '11간', '11가나']), '가나');
  });

  test('한글이 아닌 입력은 원래 처리에 맡긴다', () {
    expect(oryxHangulEdit('11', '11a'), null);
    expect(oryxHangulEdit('11한글', '11한글\n'), null);
    expect(oryxHangulEdit('11한글', '11한'), null);
  });
}
