import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/desktop/widgets/oryx_text_view.dart';
import 'package:flutter_hbb/models/oryx_draw_model.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('typed text is placed, then moved and enlarged by dragging',
      (tester) async {
    final sent = <String>[];
    final draw = OryxDrawModel(sent.add);
    final siteFocus = FocusNode();
    // 원격 화면 1600x1200을 반으로 줄여 (20, 10)에서 시작하게 보여 준다.
    await tester.pumpWidget(MaterialApp(
      home: Scaffold(
        body: Stack(children: [
          Focus(focusNode: siteFocus, autofocus: true, child: Container()),
          OryxTextLayer(
            model: draw.texts,
            color: draw.color,
            remote: const Rect.fromLTWH(0, 0, 1600, 1200),
            origin: const Offset(20, 10),
            scale: 0.5,
          ),
        ]),
      ),
    ));
    await tester.pumpAndSettle();
    expect(siteFocus.hasFocus, isFalse);

    await tester.tapAt(const Offset(120, 110));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), '밸브, 여기');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(find.byType(TextField), findsNothing);
    final t = draw.texts.items.single;
    expect(t.pos.dx, 200);
    expect(sent.last, endsWith(',${t.color},밸브, 여기'));

    Rect local() =>
        t.pos / 2 + const Offset(20, 10) &
        oryxTextSize(t.text, t.size) / 2;
    await tester.dragFrom(local().center, const Offset(50, 30));
    expect(t.pos.dx, closeTo(300, 0.1));
    expect(sent.last, startsWith('draw:x,${t.id},300,'));

    final before = local();
    await tester.dragFrom(before.bottomRight, before.size.bottomRight(Offset.zero));
    await tester.pump();
    expect(local().topLeft, before.topLeft);
    expect(local().width, closeTo(before.width * 2, 2));
    expect(sent.last, contains(',${t.size.toStringAsFixed(1)},'));
  });

  test('undo removes the last drawn thing, whether a line or a text', () {
    final sent = <String>[];
    final draw = OryxDrawModel(sent.add);
    final first = draw.texts.add('A', Offset.zero, 40, draw.color.value)!;
    draw.setActive(true);
    draw.onDown(const Point(100, 100));
    draw.onMove(const Point(120, 100));
    draw.onUp(const Point(130, 100));

    draw.undo();
    expect(sent.last, 'draw:u');
    draw.undo();
    expect(sent.last, 'draw:x,${first.id}');
    expect(draw.texts.items, isEmpty);
  });
}
