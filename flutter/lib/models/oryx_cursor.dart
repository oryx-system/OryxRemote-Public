import 'dart:typed_data';

/// Oryx: 터치 전용 패널 PC(감압식 1024×768 등)는 화면에 포인터가 보이지 않게 완전히 투명한 커서를 쓴다.
/// 원격 쪽이 그 모양을 그대로 보내면 제어 쪽 포인터가 사라지므로, 이런 커서는 기본 커서로 바꿔 그린다.
bool oryxIsInvisibleCursor(Uint8List rgba) {
  for (var i = 3; i < rgba.length; i += 4) {
    if (rgba[i] > 8) return false;
  }
  return true;
}
