import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/platform_model.dart';

/// Oryx: 원격 화면 위에 떠 있는 반투명 캡처 버튼(원격을 하는 쪽에만 그려진다).
/// 누르면 원격 PC 화면을 원격 PC 캡처 폴더에 바로 저장한다(⚡ 메뉴의 '스크린샷 찍기'와 같은 동작).
/// 끌어서 옮길 수 있고, 위치는 창 오른쪽·아래에서 떨어진 거리로 기억한다.
class OryxCaptureFab extends StatefulWidget {
  final FFI ffi;
  const OryxCaptureFab({Key? key, required this.ffi}) : super(key: key);

  @override
  State<OryxCaptureFab> createState() => _OryxCaptureFabState();
}

const _kOptionPos = 'oryx-capture-fab-pos';
const _kOptionSize = 'oryx-capture-fab-size';
// 설정의 50%가 이 크기이고, 100%면 두 배다.
const double _kBaseSize = 46;
const double _kDefaultMargin = 24;

/// 떠 있는 버튼들의 크기. 터널 버튼도 이 값을 쓴다.
double oryxFabSize() {
  final pct =
      (int.tryParse(bind.mainGetLocalOption(key: _kOptionSize)) ?? 50).clamp(50, 100);
  return _kBaseSize * pct / 50;
}

/// 저장된 캡처 버튼 자리(창 오른쪽·아래에서 떨어진 거리).
Offset oryxCaptureFabPos() {
  final parts = bind.mainGetLocalOption(key: _kOptionPos).split(',');
  if (parts.length != 2) {
    return const Offset(_kDefaultMargin, _kDefaultMargin);
  }
  return Offset(double.tryParse(parts[0]) ?? _kDefaultMargin,
      double.tryParse(parts[1]) ?? _kDefaultMargin);
}

class _OryxCaptureFabState extends State<OryxCaptureFab> {
  double _right = _kDefaultMargin;
  double _bottom = _kDefaultMargin;
  bool _hover = false;
  bool _dragging = false;

  @override
  void initState() {
    super.initState();
    final parts = bind.mainGetLocalOption(key: _kOptionPos).split(',');
    if (parts.length == 2) {
      _right = double.tryParse(parts[0]) ?? _kDefaultMargin;
      _bottom = double.tryParse(parts[1]) ?? _kDefaultMargin;
    }
  }

  void _save() {
    bind.mainSetLocalOption(
        key: _kOptionPos,
        value: '${_right.toStringAsFixed(0)},${_bottom.toStringAsFixed(0)}');
  }

  @override
  Widget build(BuildContext context) {
    final size = oryxFabSize();
    return LayoutBuilder(builder: (context, constraints) {
      // 창이 작아져도 버튼이 화면 밖으로 나가지 않게 한다.
      final maxRight = (constraints.maxWidth - size).clamp(0.0, double.infinity);
      final maxBottom = (constraints.maxHeight - size).clamp(0.0, double.infinity);
      final right = _right.clamp(0.0, maxRight);
      final bottom = _bottom.clamp(0.0, maxBottom);
      return Stack(children: [
        Positioned(
          right: right,
          bottom: bottom,
          child: MouseRegion(
            cursor: _dragging ? SystemMouseCursors.grabbing : SystemMouseCursors.click,
            onEnter: (_) => setState(() => _hover = true),
            onExit: (_) => setState(() => _hover = false),
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () => widget.ffi.shortcutModel.onTriggered('screenshot'),
              onPanStart: (_) => setState(() => _dragging = true),
              onPanUpdate: (d) => setState(() {
                _right = (right - d.delta.dx).clamp(0.0, maxRight);
                _bottom = (bottom - d.delta.dy).clamp(0.0, maxBottom);
              }),
              onPanEnd: (_) {
                setState(() => _dragging = false);
                _save();
              },
              child: Tooltip(
                message: translate('oryx-capture-button'),
                waitDuration: const Duration(milliseconds: 500),
                child: AnimatedOpacity(
                  duration: const Duration(milliseconds: 150),
                  opacity: _hover || _dragging ? 0.95 : 0.45,
                  child: Container(
                    width: size,
                    height: size,
                    decoration: BoxDecoration(
                      color: const Color(0xFF1F2937),
                      shape: BoxShape.circle,
                      border: Border.all(color: Colors.white54, width: 1),
                    ),
                    child: Icon(Icons.photo_camera_outlined,
                        color: Colors.white, size: size * 0.48),
                  ),
                ),
              ),
            ),
          ),
        ),
      ]);
    });
  }
}
