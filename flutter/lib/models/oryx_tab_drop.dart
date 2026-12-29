import 'dart:math';
import 'dart:ui';

/// Oryx: 끌던 탭을 놓은 자리. 모두 실제 픽셀인 화면 좌표다.
class OryxTabDrop {
  final Offset cursor;

  /// 커서 아래 창의 자리와, 커서가 그 창의 탭 줄 위에 있는지.
  final Rect? window;
  final bool onTabBar;

  /// 끌기를 시작한 창 위에 놓았는지.
  final bool onSource;
  final Rect source;
  final bool sourceMaximized;

  /// 커서가 있는 모니터에서 작업 표시줄을 뺀 자리.
  final Rect work;
  final double scale;

  const OryxTabDrop({
    required this.cursor,
    required this.window,
    required this.onTabBar,
    required this.onSource,
    required this.source,
    required this.sourceMaximized,
    required this.work,
    required this.scale,
  });

  /// 새 창의 자리. 놓은 탭이 커서 아래에 오게 하고, 제목 줄은 늘 화면 안에 둔다.
  Rect get newWindow {
    final width = sourceMaximized ? work.width * 0.6 : source.width;
    final height = sourceMaximized ? work.height * 0.6 : source.height;
    final keep = 120 * scale;
    final left = (cursor.dx - 100 * scale)
        .clamp(work.left - max(0, width - keep), work.right - keep);
    final top = (cursor.dy - 14 * scale)
        .clamp(work.top, max(work.top, work.bottom - 60 * scale));
    return Rect.fromLTWH(left.toDouble(), top.toDouble(), width, height);
  }
}

List<double> oryxRectToJson(Rect r) => [r.left, r.top, r.width, r.height];

Rect? oryxRectFromJson(dynamic v) => v is List && v.length == 4
    ? Rect.fromLTWH(
        v[0].toDouble(), v[1].toDouble(), v[2].toDouble(), v[3].toDouble())
    : null;
