import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_hbb/desktop/pages/oryx_equipment_page.dart';
import 'package:flutter_hbb/desktop/pages/oryx_vnc_page.dart';
import 'package:flutter_hbb/models/oryx_vnc_client.dart';
import 'package:flutter_test/flutter_test.dart';

/// 4x2 화면을 가진 비밀번호 있는 HMI. 받은 자료는 [got]에 쌓인다.
class _Hmi {
  final List<int> got = [];
  final List<int> screen;
  final bool accept;
  late ServerSocket _server;
  late Socket _s;
  _Hmi(this.screen, {this.accept = true});

  int get port => _server.port;

  Future<void> start() async {
    _server = await ServerSocket.bind('127.0.0.1', 0);
    _server.listen((s) async {
      _s = s;
      s.listen(got.addAll, onError: (_) {});
      s.add('RFB 003.003\n'.codeUnits);
      await until(12);
      s.add([0, 0, 0, 2, for (var i = 0; i < 16; i++) i]);
      await until(28);
      s.add([0, 0, 0, accept ? 0 : 1]);
      if (!accept) return;
      await until(29);
      s.add([0, 4, 0, 2, ...List.filled(16, 0), 0, 0, 0, 1, 65]);
      s.add([0, 0, ...screen]);
    });
  }

  Future<void> until(int n) async {
    while (got.length < n) {
      await Future.delayed(const Duration(milliseconds: 5));
    }
  }

  Future<void> stop() async {
    _s.destroy();
    await _server.close();
  }
}

List<int> _rect(int x, int y, int w, int h, int enc) =>
    [0, x, 0, y, 0, w, 0, h, 0, 0, 0, enc];

void main() {
  test('logs in and draws raw, copied, hextile and ZRLE areas', () async {
    final deflate = RawZLibFilter.deflateFilter();
    // 1x2 칸 한 장을 한 가지 색(BGR 7,8,9)으로 채운 ZRLE
    final tile = [1, 7, 8, 9];
    deflate.process(tile, 0, tile.length);
    final z = <int>[];
    for (List<int>? b; (b = deflate.processed(flush: true)) != null;) {
      z.addAll(b!);
    }
    final hmi = _Hmi([
      0, 4, //
      ..._rect(0, 0, 1, 2, 0), 1, 2, 3, 0, 4, 5, 6, 0,
      ..._rect(1, 0, 1, 2, 1), 0, 0, 0, 0,
      // 바탕 10,11,12 위에 (0,1) 한 점만 13,14,15
      ..._rect(2, 0, 1, 2, 5), 2 | 4 | 8, 10, 11, 12, 0, 13, 14, 15, 0, 1, 1, 0,
      ..._rect(3, 0, 1, 2, 16), 0, 0, 0, z.length, ...z,
    ]);
    await hmi.start();
    final c = OryxVncClient();
    final frame = Completer<void>();
    c.onFrame = () async => frame.isCompleted ? null : frame.complete();
    unawaited(c.run(() => Socket.connect('127.0.0.1', hmi.port),
        password: 'password'));
    await frame.future.timeout(const Duration(seconds: 5));

    expect(c.pixels, [
      1, 2, 3, 255, 1, 2, 3, 255, 10, 11, 12, 255, 7, 8, 9, 255, //
      4, 5, 6, 255, 4, 5, 6, 255, 13, 14, 15, 255, 7, 8, 9, 255,
    ]);
    expect(c.state, OryxVncState.connected);

    // 누른 채 닫으면 떼는 신호까지 보낸다.
    c.pointer(3, 1, 1);
    c.dispose();
    await Future.delayed(const Duration(milliseconds: 200));
    expect(hmi.got.sublist(hmi.got.length - 12),
        [5, 1, 0, 3, 0, 1, 5, 0, 0, 3, 0, 1]);
    await hmi.stop();
  });

  test('a wrong password asks again, a non-VNC port says so', () async {
    // 공개된 DES 시험 값
    expect(
        oryxDes(
            Uint8List.fromList(
                [0x13, 0x34, 0x57, 0x79, 0x9B, 0xBC, 0xDF, 0xF1]),
            Uint8List.fromList(
                [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF])),
        [0x85, 0xE8, 0x13, 0x54, 0x0F, 0x0A, 0xB4, 0x05]);

    final hmi = _Hmi([], accept: false);
    await hmi.start();
    final c = OryxVncClient();
    await c.run(() => Socket.connect('127.0.0.1', hmi.port), password: 'x');
    expect(c.state, OryxVncState.password);
    expect(c.wrongPassword, true);
    await hmi.stop();

    final web = await ServerSocket.bind('127.0.0.1', 0);
    web.listen((s) => s.add('HTTP/1.1 400 Bad Request\r\n'.codeUnits));
    final w = OryxVncClient();
    await w.run(() => Socket.connect('127.0.0.1', web.port));
    expect(w.fail, OryxVncFail.notVnc);
    await web.close();
  });

  testWidgets('a press on the shrunken screen lands on the same HMI spot',
      (tester) async {
    final c = _FakeClient();
    Widget view(bool viewOnly) => MaterialApp(
        home: Center(
            child: SizedBox(
                width: 400,
                height: 400,
                child: OryxVncView(client: c, viewOnly: viewOnly))));
    await tester.pumpWidget(view(false));
    await tester.runAsync(() => c.onFrame!());
    await tester.pump();

    // 800x600 화면이 400x300으로 줄어 위아래 가운데에 놓인다.
    final area = tester.getRect(find.byType(RawImage));
    expect(area.size, const Size(400, 300));
    final g = await tester.startGesture(area.topLeft + const Offset(100, 50),
        kind: PointerDeviceKind.mouse);
    expect(c.sent.last, (200, 100, 1));

    // 누르는 중에 보기만으로 바꾸면 HMI에서는 뗀다.
    await tester.pumpWidget(view(true));
    expect(c.sent.last, (200, 100, 0));
    await g.up();
    await tester.tapAt(area.center);
    expect(c.sent.last, (200, 100, 0));
  });

  test('주소를 고친 뒤에도 같은 IP의 다른 HMI에는 붙지 않는다', () {
    final old = OryxDevice('2번 HMI', 'other', '192.168.1.9', 5912, 3);
    final other = OryxDevice('1번 HMI', 'vnc', '192.168.1.9', 5900, 3);
    final edited = OryxDevice('2번 HMI', 'other', '192.168.1.9', 5903, 3);
    expect(oryxVncSameDevice([other, edited], old), edited);
    expect(oryxVncSameDevice([other], old), null);
  });
}

class _FakeClient extends OryxVncClient {
  final sent = <(int, int, int)>[];
  _FakeClient() {
    width = 800;
    height = 600;
    pixels = Uint8List(800 * 600 * 4);
  }
  @override
  bool get pressed => sent.isNotEmpty && sent.last.$3 != 0;
  @override
  void pointer(int x, int y, int buttons) => sent.add((x, y, buttons));
}
