// Oryx Remote: 태블릿·폴더블 등 넓은 화면용 배치 도우미.
// 휴대폰 폭(600dp 미만)에서는 아무것도 바꾸지 않는다.
import 'package:flutter/material.dart';

/// 이 폭 이상이면 아래 탭 막대 대신 왼쪽 세로 탭을 쓰고, 화면 공유 탭을 두 칸으로 나눈다.
const double kOryxWideBreakpoint = 840;

/// 한 칸 화면의 최대 내용 폭. 연결 탭의 ID 입력칸(기존 kMobilePageConstraints)과 폭을 맞춘다.
const double kOryxContentMaxWidth = 600;

/// 두 칸 화면의 최대 내용 폭.
const double kOryxTwoPaneMaxWidth = 1200;

bool oryxIsWide(BuildContext context) =>
    MediaQuery.sizeOf(context).width >= kOryxWideBreakpoint;

/// 내용 폭을 [maxWidth]로 제한해 위쪽 가운데에 둔다. 높이는 부모를 그대로 채운다.
class OryxContentWidth extends StatelessWidget {
  final double maxWidth;
  final Widget child;

  const OryxContentWidth(
      {Key? key, this.maxWidth = kOryxContentMaxWidth, required this.child})
      : super(key: key);

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(builder: (context, c) {
      if (c.maxWidth <= maxWidth) return child;
      return Align(
        alignment: Alignment.topCenter,
        child: SizedBox(width: maxWidth, height: c.maxHeight, child: child),
      );
    });
  }
}
