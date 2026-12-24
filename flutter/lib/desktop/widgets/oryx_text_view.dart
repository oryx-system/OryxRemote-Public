import 'dart:math';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/models/input_model.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/oryx_text_model.dart';

/// 현장 PC가 글자를 그리는 글꼴과 같아야 상자가 글자에 맞는다(src/whiteboard/oryx_text.rs).
TextStyle oryxTextStyle(double size, Color color) => TextStyle(
    fontFamily: 'Malgun Gothic',
    fontWeight: FontWeight.bold,
    fontSize: size,
    letterSpacing: 0,
    color: color);

Size oryxTextSize(String text, double size) {
  final p = TextPainter(
      text: TextSpan(text: text, style: oryxTextStyle(size, Colors.black)),
      textDirection: TextDirection.ltr,
      maxLines: 1)
    ..layout();
  final s = p.size;
  p.dispose();
  return s;
}

/// Oryx: 그리기의 '글자' 모드일 때 원격 화면을 덮는 투명 판. 빈 곳을 누르면 입력칸이 열리고,
/// 넣은 글자는 끌어서 옮기고 모서리를 끌어 키운다. 덮는 동안 마우스와 키보드는 현장 PC로 가지 않는다.
class OryxTextView extends StatelessWidget {
  final FFI ffi;
  const OryxTextView({Key? key, required this.ffi}) : super(key: key);

  @override
  Widget build(BuildContext context) {
    final draw = ffi.inputModel.oryxDraw;
    return ValueListenableBuilder<bool>(
      valueListenable: draw.textMode,
      builder: (context, on, _) => on
          ? AnimatedBuilder(
              animation: Listenable.merge([ffi.canvasModel, ffi.ffiModel]),
              builder: (context, _) => _layer(context),
            )
          : const Offstage(),
    );
  }

  Widget _layer(BuildContext context) {
    final rect = ffi.ffiModel.rect;
    final canvas = CanvasCoords.fromCanvasModel(ffi.canvasModel);
    if (rect == null || canvas.scale <= 0) return const Offstage();
    return OryxTextLayer(
      model: ffi.inputModel.oryxDraw.texts,
      color: ffi.inputModel.oryxDraw.color,
      remote: rect,
      origin: _origin(canvas, rect),
      scale: canvas.scale,
      onScroll: ffi.inputModel.onPointerSignalImage,
    );
  }

  /// 원격 화면의 왼쪽 위가 보이는 자리. InputModel._handlePointerDevicePos의 역계산.
  static Offset _origin(CanvasCoords c, Rect rect) {
    if (c.scrollStyle == ScrollStyle.scrollauto) return Offset(c.x, c.y);
    final w = rect.width * c.scale, h = rect.height * c.scale;
    return Offset(max(0.0, (c.size.width - w) / 2) - w * c.scrollX,
        max(0.0, (c.size.height - h) / 2) - h * c.scrollY);
  }
}

class OryxTextLayer extends StatefulWidget {
  final OryxTextModel model;
  final ValueNotifier<int> color;
  final Rect remote;
  final Offset origin;
  final double scale;
  final void Function(PointerSignalEvent)? onScroll;
  const OryxTextLayer(
      {Key? key,
      required this.model,
      required this.color,
      required this.remote,
      required this.origin,
      required this.scale,
      this.onScroll})
      : super(key: key);

  @override
  State<OryxTextLayer> createState() => _OryxTextLayerState();
}

class _OryxTextLayerState extends State<OryxTextLayer> {
  static const _handle = 12.0;

  final _idle = FocusNode(debugLabel: 'oryxTextIdle');
  final _input = FocusNode(debugLabel: 'oryxTextInput');
  final _typing = TextEditingController();
  Offset? _editPos;
  OryxText? _editing;
  OryxText? _dragging;
  int? _corner;
  Offset _grab = Offset.zero;
  Rect _startBox = Rect.zero;
  double _startSize = 0;
  DateTime? _lastDown;

  OryxTextModel get _model => widget.model;

  @override
  void initState() {
    super.initState();
    _input.addListener(_onInputFocus);
    widget.color.addListener(_onColor);
    // 원격 화면이 잡고 있던 키보드를 바로 가져와, 치는 글자가 현장 PC로 가지 않게 한다.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _editPos == null) _idle.requestFocus();
    });
  }

  @override
  void dispose() {
    // 글자를 치다가 바로 '그리기 끄기'를 눌러도 친 글자는 남긴다. 화면이 사라지는 중이라 다음에 알린다.
    final commit = _takeEdit();
    if (commit != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => commit());
    }
    widget.color.removeListener(_onColor);
    _input.removeListener(_onInputFocus);
    _input.dispose();
    _idle.dispose();
    _typing.dispose();
    super.dispose();
  }

  void _onInputFocus() {
    if (!_input.hasFocus) _commit();
  }

  void _onColor() {
    final t = _model.selected;
    if (_editPos == null && t != null) {
      _model.change(t, color: widget.color.value);
    }
    setState(() {});
  }

  double get _newSize =>
      _model.lastSize ?? max(24.0, widget.remote.height / 24);

  Offset _toRemote(Offset p) =>
      (p - widget.origin) / widget.scale + widget.remote.topLeft;

  Offset _toLocal(Offset p) =>
      (p - widget.remote.topLeft) * widget.scale + widget.origin;

  Rect _box(OryxText t) => t.pos & oryxTextSize(t.text, t.size);

  Rect _localBox(OryxText t) {
    final b = _box(t);
    return _toLocal(b.topLeft) & b.size * widget.scale;
  }

  void _edit(Offset pos, [OryxText? t]) {
    setState(() {
      _editPos = pos;
      _editing = t;
      _typing.text = t?.text ?? '';
      _typing.selection =
          TextSelection(baseOffset: 0, extentOffset: _typing.text.length);
    });
    _model.select(null);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _input.requestFocus();
    });
  }

  VoidCallback? _takeEdit() {
    final pos = _editPos;
    if (pos == null) return null;
    _editPos = null;
    final t = _editing, text = _typing.text;
    final size = _newSize, color = widget.color.value, model = _model;
    return () => t == null
        ? model.add(text, pos, size, color)
        : model.change(t, text: text);
  }

  void _commit() {
    final commit = _takeEdit();
    if (commit == null || !mounted) return;
    setState(() {});
    commit();
    if (_editing != null && _model.items.contains(_editing)) {
      _model.select(_editing);
    }
    _idle.requestFocus();
  }

  void _cancel() {
    setState(() => _editPos = null);
    _idle.requestFocus();
  }

  void _onDown(PointerDownEvent e) {
    if (e.buttons != kPrimaryButton) return;
    if (_editPos != null) return _commit();
    final p = e.localPosition;
    final now = DateTime.now();
    final again = _lastDown != null &&
        now.difference(_lastDown!) < kDoubleTapTimeout;
    _lastDown = now;

    final chosen = _model.selected;
    if (chosen != null) {
      final corner = _corners(_localBox(chosen))
          .indexWhere((c) => (c - p).distance <= _handle);
      if (corner >= 0) return _startDrag(chosen, p, corner);
    }
    for (final t in _model.items.reversed) {
      if (!_localBox(t).inflate(4).contains(p)) continue;
      if (again && t == chosen) return _edit(t.pos, t);
      _model.select(t);
      return _startDrag(t, p, null);
    }
    final at = _toRemote(p);
    if (widget.remote.contains(at)) {
      // 누른 자리가 글자의 세로 가운데가 되게 한다.
      _edit(at - Offset(0, oryxTextSize('가', _newSize).height / 2));
    } else {
      _model.select(null);
    }
  }

  void _startDrag(OryxText t, Offset p, int? corner) {
    _startBox = _box(t);
    _startSize = t.size;
    _corner = corner;
    // 모서리를 살짝 빗겨 잡아도 글자가 튀지 않게 어긋난 만큼 기억한다.
    final from = corner == null ? _startBox.topLeft : _corners(_startBox)[corner];
    _grab = from - _toRemote(p);
    _dragging = t;
  }

  void _onMove(PointerMoveEvent e) => _drag(e.localPosition, true);

  void _onUp(PointerUpEvent e) {
    if (_dragging == null) return;
    _drag(e.localPosition, false);
    _dragging = null;
  }

  void _onCancel(PointerCancelEvent e) {
    final t = _dragging;
    _dragging = null;
    // 드문드문 보내던 중이라 마지막 자리를 보내야 현장의 글자가 상자와 어긋나지 않는다.
    if (t != null) _model.change(t);
  }

  void _drag(Offset p, bool dragging) {
    final t = _dragging;
    if (t == null) return;
    final at = _toRemote(p) + _grab;
    final corner = _corner;
    if (corner == null) {
      _model.change(t, pos: at, dragging: dragging);
    } else {
      final r = oryxResizeText(_startBox, _startSize, corner, at);
      _model.change(t, pos: r.pos, size: r.size, dragging: dragging);
    }
  }

  static List<Offset> _corners(Rect r) =>
      [r.topLeft, r.topRight, r.bottomLeft, r.bottomRight];

  @override
  Widget build(BuildContext context) {
    return Focus(
      focusNode: _idle,
      onKeyEvent: _onKey,
      child: AnimatedBuilder(
        animation: _model,
        builder: (context, _) {
          final t = _editPos == null ? _model.selected : null;
          return Stack(clipBehavior: Clip.hardEdge, children: [
            Positioned.fill(
              child: MouseRegion(
                cursor: SystemMouseCursors.text,
                child: Listener(
                  behavior: HitTestBehavior.opaque,
                  onPointerDown: _onDown,
                  onPointerMove: _onMove,
                  onPointerUp: _onUp,
                  onPointerCancel: _onCancel,
                  onPointerSignal: widget.onScroll,
                ),
              ),
            ),
            if (t != null) ..._selection(t),
            if (_editPos != null) _editor(_toLocal(_editPos!)),
          ]);
        },
      ),
    );
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent e) {
    if (e is! KeyDownEvent) return KeyEventResult.ignored;
    if (_editPos != null) {
      if (e.logicalKey != LogicalKeyboardKey.escape) {
        return KeyEventResult.ignored;
      }
      _cancel();
      return KeyEventResult.handled;
    }
    final t = _model.selected;
    if (t != null && e.logicalKey == LogicalKeyboardKey.delete) {
      _model.remove(t);
    } else if (e.logicalKey == LogicalKeyboardKey.escape) {
      _model.select(null);
    }
    return KeyEventResult.handled;
  }

  List<Widget> _selection(OryxText t) {
    final box = _localBox(t);
    const line = Color(0xFF1E63D6);
    final corners = _corners(box);
    return [
      Positioned.fromRect(
        rect: box,
        child: const MouseRegion(
          cursor: SystemMouseCursors.move,
          opaque: false,
          hitTestBehavior: HitTestBehavior.translucent,
          child: IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                  border: Border.fromBorderSide(
                      BorderSide(color: line, width: 1.5))),
            ),
          ),
        ),
      ),
      for (var i = 0; i < 4; i++)
        Positioned.fromRect(
          rect: Rect.fromCenter(
              center: corners[i], width: _handle, height: _handle),
          child: MouseRegion(
            cursor: i == 0 || i == 3
                ? SystemMouseCursors.resizeUpLeftDownRight
                : SystemMouseCursors.resizeUpRightDownLeft,
            hitTestBehavior: HitTestBehavior.translucent,
            child: IgnorePointer(
              child: DecoratedBox(
                decoration: BoxDecoration(
                    color: Colors.white,
                    border: Border.all(color: line, width: 2)),
              ),
            ),
          ),
        ),
      Positioned(
        left: box.right + 10,
        top: max(0.0, box.top - 30),
        child: Material(
          color: Colors.white,
          shape: const CircleBorder(side: BorderSide(color: line)),
          child: InkWell(
            customBorder: const CircleBorder(),
            onTap: () => _model.remove(t),
            child: const Padding(
              padding: EdgeInsets.all(3),
              child: Icon(Icons.close, size: 16, color: Colors.black87),
            ),
          ),
        ),
      ),
    ];
  }

  Widget _editor(Offset at) {
    final size = (_editing?.size ?? _newSize) * widget.scale;
    final color = Color(_editing?.color ?? widget.color.value);
    // 노랑처럼 밝은 글자는 어두운 바탕에서 친다.
    final dark = color.computeLuminance() > 0.5;
    return Positioned(
      left: at.dx - 4,
      top: at.dy - 2,
      child: Material(
        color: dark ? const Color(0xFF333333) : Colors.white,
        elevation: 3,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 2),
          child: IntrinsicWidth(
            child: ConstrainedBox(
              constraints: const BoxConstraints(minWidth: 120),
              child: TextField(
                controller: _typing,
                focusNode: _input,
                style: oryxTextStyle(size, color),
                cursorColor: color,
                maxLength: OryxTextModel.maxLength,
                decoration: const InputDecoration(
                    isCollapsed: true,
                    filled: false,
                    counterText: '',
                    border: InputBorder.none,
                    enabledBorder: InputBorder.none,
                    focusedBorder: InputBorder.none),
                onEditingComplete: _commit,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
