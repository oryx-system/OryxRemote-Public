final _hangul = RegExp(r'[\u1100-\u11ff\u3131-\u318e\uac00-\ud7a3]');

/// 휴대폰 한글 자판은 조합 중인 글자를 제자리에서 바꾼다("ㅎ" → "하" → "한"). 글자 수가 그대로라
/// 길이만 비교하면 놓치므로, 지울 글자 수와 새로 넣을 글자를 돌려준다. 한글이 아닌 변화는 null.
({int backspaces, String insert})? oryxHangulEdit(String before, String after) {
  var common = 0;
  while (common < before.length &&
      common < after.length &&
      before[common] == after[common]) {
    common++;
  }
  final insert = after.substring(common);
  if (!_hangul.hasMatch(insert)) return null;
  return (backspaces: before.length - common, insert: insert);
}
