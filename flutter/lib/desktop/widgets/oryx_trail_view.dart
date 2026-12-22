import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/oryx_trail_model.dart';
import 'package:flutter_hbb/models/platform_model.dart';

const _kOptionStyle = 'oryx-trail-style';

/// Oryx: 트레일이 켜져 있을 때 내 화면의 점·꼬리와, 위쪽 가운데 도구막대(색·굵기·길이·끄기).
class OryxTrailView extends StatefulWidget {
  final FFI ffi;
  const OryxTrailView({Key? key, required this.ffi}) : super(key: key);

  @override
  State<OryxTrailView> createState() => _OryxTrailViewState();
}

class _OryxTrailViewState extends State<OryxTrailView>
    with SingleTickerProviderStateMixin {
  late final OryxTrailModel _trail = widget.ffi.inputModel.oryxTrail;
  late final Ticker _ticker;
  final _frame = ValueNotifier(0);

  @override
  void initState() {
    super.initState();
    _trail.restore(bind.mainGetLocalOption(key: _kOptionStyle));
    _ticker = createTicker((_) {
      _trail.tick();
      _frame.value++;
      if (!_trail.active.value && !_trail.fading) _onActive();
    });
    _trail.active.addListener(_onActive);
    _onActive();
  }

  @override
  void dispose() {
    _trail.active.removeListener(_onActive);
    _ticker.dispose();
    _frame.dispose();
    super.dispose();
  }

  void _onActive() {
    if (_trail.active.value || _trail.fading) {
      if (!_ticker.isActive) _ticker.start();
    } else {
      _ticker.stop();
    }
    if (mounted) setState(() {});
  }

  void _setStyle({int? color, int? width, int? life}) {
    setState(() => _trail.setStyle(color: color, width: width, life: life));
    bind.mainSetLocalOption(key: _kOptionStyle, value: _trail.style);
  }

  @override
  Widget build(BuildContext context) {
    if (!_trail.active.value && !_trail.fading) return const Offstage();
    return Stack(children: [
      IgnorePointer(
        child: CustomPaint(
          size: Size.infinite,
          painter: _TrailPainter(
            _trail,
            () => context.findRenderObject() as RenderBox?,
            () => widget.ffi.canvasModel.scale,
            repaint: _frame,
          ),
        ),
      ),
      if (_trail.active.value && !_trail.holding) _bar(context),
    ]);
  }

  Widget _bar(BuildContext context) {
    return Align(
      alignment: Alignment.topCenter,
      child: Padding(
        padding: const EdgeInsets.only(top: 48),
        child: Material(
          elevation: 4,
          borderRadius: BorderRadius.circular(8),
          color: Theme.of(context).colorScheme.surface,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Icon(Icons.gesture, size: 18),
                const SizedBox(width: 6),
                Text(translate('oryx-trail-tip'),
                    style: const TextStyle(fontSize: 12)),
                const SizedBox(width: 8),
                for (final c in OryxTrailModel.colors)
                  _choice(
                    selected: c == _trail.color,
                    onTap: () => _setStyle(color: c),
                    child: _circle(Color(c), 18),
                  ),
                const SizedBox(width: 8),
                for (final w in OryxTrailModel.widths)
                  _choice(
                    tooltip: translate('oryx-trail-width'),
                    selected: w == _trail.width,
                    onTap: () => _setStyle(width: w),
                    child: _circle(Theme.of(context).colorScheme.onSurface,
                        w.toDouble()),
                  ),
                const SizedBox(width: 8),
                for (final ms in OryxTrailModel.lives)
                  _choice(
                    tooltip: translate('oryx-trail-length'),
                    selected: ms == _trail.life,
                    onTap: () => _setStyle(life: ms),
                    child: Text(
                        '${ms % 1000 == 0 ? ms ~/ 1000 : ms / 1000}s',
                        style: const TextStyle(fontSize: 12)),
                  ),
                const SizedBox(width: 8),
                ElevatedButton(
                  onPressed: () => _trail.setActive(false),
                  child: Text(translate('oryx-trail-off')),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _circle(Color color, double size) => Container(
        width: size,
        height: size,
        decoration: BoxDecoration(color: color, shape: BoxShape.circle),
      );

  Widget _choice(
      {required bool selected,
      required VoidCallback onTap,
      required Widget child,
      String tooltip = ''}) {
    final button = InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(6),
      child: Container(
        width: 36,
        height: 28,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(6),
          border: Border.all(
              color: selected
                  ? Theme.of(context).colorScheme.primary
                  : Colors.transparent,
              width: 2),
        ),
        child: child,
      ),
    );
    return tooltip.isEmpty ? button : Tooltip(message: tooltip, child: button);
  }
}

class _TrailPainter extends CustomPainter {
  final OryxTrailModel trail;
  final RenderBox? Function() box;
  final double Function() scale;
  _TrailPainter(this.trail, this.box, this.scale, {required Listenable repaint})
      : super(repaint: repaint);

  @override
  void paint(Canvas canvas, Size size) {
    final origin = box()?.localToGlobal(Offset.zero) ?? Offset.zero;
    // 현장 화면에 보이는 굵기와 같은 비율로, 너무 가늘어지지는 않게.
    final width = max(4.0, trail.width * scale());
    final color = Color(trail.color);
    final paint = Paint()
      ..strokeCap = StrokeCap.round
      // 옅은 쪽부터 덮어쓰면 겹친 자리가 더 진해지지 않아 얼룩이 없다.
      ..blendMode = BlendMode.src;
    canvas.saveLayer(Offset.zero & size, Paint());
    final pts = trail.points;
    for (var i = 1; i < pts.length; i++) {
      if (pts[i].start) continue;
      final a = pts[i - 1].pos - origin, b = pts[i].pos - origin;
      final sa = trail.strength(pts[i - 1]), sb = trail.strength(pts[i]);
      final steps = ((sb - sa).abs() * 50).ceil().clamp(1, 50);
      var from = a;
      for (var k = 1; k <= steps; k++) {
        final t = k / steps;
        final to = Offset.lerp(a, b, t)!;
        final s = sa + (sb - sa) * t;
        paint
          ..color = color.withOpacity(s)
          ..strokeWidth = width * (0.2 + 0.8 * s);
        canvas.drawLine(from, to, paint);
        from = to;
      }
    }
    final dot = trail.dot;
    if (dot != null) {
      canvas.drawCircle(dot - origin, width * 0.8, paint..color = color);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_TrailPainter old) => true;
}
