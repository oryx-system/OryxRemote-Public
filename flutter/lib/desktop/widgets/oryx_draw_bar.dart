import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/oryx_draw_model.dart';

/// Oryx: 그리기 모드일 때 원격 화면 위쪽 가운데에 뜨는 도구막대(원격을 하는 쪽에만 보인다).
/// 색 고르기, 마지막 선 지우기, 모두 지우기, 그리기 끄기.
class OryxDrawBar extends StatelessWidget {
  final FFI ffi;
  const OryxDrawBar({Key? key, required this.ffi}) : super(key: key);

  @override
  Widget build(BuildContext context) {
    final draw = ffi.inputModel.oryxDraw;
    return ValueListenableBuilder<bool>(
      valueListenable: draw.active,
      builder: (context, active, _) {
        if (!active) return const Offstage();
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
                child: ValueListenableBuilder<int>(
                  valueListenable: draw.color,
                  builder: (context, color, _) => Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(Icons.edit, size: 18),
                      const SizedBox(width: 6),
                      Text(translate('oryx-draw-tip'),
                          style: const TextStyle(fontSize: 12)),
                      const SizedBox(width: 8),
                      for (final c in OryxDrawModel.colors)
                        _colorDot(c, c == color, () => draw.color.value = c),
                      IconButton(
                        tooltip: translate('oryx-draw-undo'),
                        icon: const Icon(Icons.undo, size: 20),
                        onPressed: draw.undo,
                      ),
                      IconButton(
                        tooltip: translate('oryx-draw-clear'),
                        icon: const Icon(Icons.delete_outline, size: 20),
                        onPressed: draw.clear,
                      ),
                      const SizedBox(width: 4),
                      ElevatedButton(
                        onPressed: () => draw.setActive(false),
                        child: Text(translate('oryx-draw-off')),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _colorDot(int argb, bool selected, VoidCallback onTap) {
    return InkWell(
      onTap: onTap,
      customBorder: const CircleBorder(),
      child: Container(
        margin: const EdgeInsets.all(4),
        width: 22,
        height: 22,
        decoration: BoxDecoration(
          color: Color(argb),
          shape: BoxShape.circle,
          border: Border.all(
              color: selected ? Colors.black87 : Colors.black26,
              width: selected ? 3 : 1),
        ),
      ),
    );
  }
}
