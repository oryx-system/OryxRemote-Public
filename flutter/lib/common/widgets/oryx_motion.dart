import 'package:flutter/material.dart';

import '../../common.dart';

/// Oryx: 버튼·카드 색이 바뀌는 시간. Windows에서 애니메이션 효과를 끄면 0이 된다.
const kOryxMotion = Duration(milliseconds: 160);

Duration oryxMotion(BuildContext context, [Duration d = kOryxMotion]) =>
    (MediaQuery.maybeOf(context)?.disableAnimations ?? false)
        ? Duration.zero
        : d;

/// Oryx: 창·알림이 살짝 올라오며 나타나게 한다. 내용과 동작은 그대로다.
class OryxEntrance extends StatelessWidget {
  final Widget child;
  final double offsetY;
  final Duration duration;
  const OryxEntrance(
      {Key? key,
      required this.child,
      this.offsetY = 8,
      this.duration = const Duration(milliseconds: 200)})
      : super(key: key);

  @override
  Widget build(BuildContext context) {
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: 1),
      duration: oryxMotion(context, duration),
      curve: Curves.easeOutCubic,
      child: child,
      builder: (context, v, child) => Opacity(
        opacity: v,
        child: Transform.translate(
            offset: Offset(0, (1 - v) * offsetY), child: child),
      ),
    );
  }
}

/// Oryx: showToast와 같은 모양이지만 아래에서 올라오며 나타나고, 긴 경로도 줄을 바꿔 다 보인다.
void oryxShowToast(String text,
    {Duration timeout = const Duration(seconds: 3),
    Alignment alignment = const Alignment(0.0, 0.8)}) {
  final overlayState = globalKey.currentState?.overlay;
  if (overlayState == null) return;
  final entry = OverlayEntry(builder: (context) {
    return IgnorePointer(
        child: Align(
            alignment: alignment,
            child: OryxEntrance(
              offsetY: 10,
              duration: const Duration(milliseconds: 220),
              child: Container(
                constraints: const BoxConstraints(maxWidth: 560),
                margin: const EdgeInsets.symmetric(horizontal: 16),
                decoration: BoxDecoration(
                  color: MyTheme.color(context).toastBg,
                  borderRadius: const BorderRadius.all(
                    Radius.circular(20),
                  ),
                ),
                padding:
                    const EdgeInsets.symmetric(horizontal: 20, vertical: 5),
                child: Text(
                  text,
                  textAlign: TextAlign.center,
                  softWrap: true,
                  style: TextStyle(
                      decoration: TextDecoration.none,
                      fontWeight: FontWeight.w300,
                      fontSize: 18,
                      color: MyTheme.color(context).toastText),
                ),
              ),
            )));
  });
  overlayState.insert(entry);
  Future.delayed(timeout, () {
    entry.remove();
  });
}
