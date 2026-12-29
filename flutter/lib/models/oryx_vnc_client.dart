// Oryx Remote: HMI 화면을 보는 VNC(RFB 3.3/3.7/3.8) 클라이언트
//
// 장비 터널의 입구(127.128.0.N:포트)에 붙는다. 현장 PC에는 아무것도 필요 없다.

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

enum OryxVncState { connecting, password, connected, failed }

/// 어디까지 갔다가 실패했는지. 화면이 원인에 맞는 안내를 고른다.
enum OryxVncFail { closed, noReply, notVnc, security, refused, lost }

class _VncError implements Exception {
  final OryxVncFail fail;
  final String detail;
  _VncError(this.fail, [this.detail = '']);
}

class _NeedPassword implements Exception {
  final bool wrong;
  _NeedPassword(this.wrong);
}

/// 소켓에서 필요한 만큼씩 꺼내 읽는다.
class _Reader {
  Uint8List _buf = Uint8List(1 << 16);
  int _start = 0;
  int _end = 0;
  bool _closed = false;
  Completer<void>? _more;

  void add(Uint8List data) {
    if (_end + data.length > _buf.length) {
      final used = _end - _start;
      var size = _buf.length;
      while (size < used + data.length) {
        size *= 2;
      }
      final next = size == _buf.length ? _buf : Uint8List(size);
      next.setRange(0, used, _buf, _start);
      _buf = next;
      _start = 0;
      _end = used;
    }
    _buf.setRange(_end, _end + data.length, data);
    _end += data.length;
    _wake();
  }

  void close() {
    _closed = true;
    _wake();
  }

  void _wake() {
    final m = _more;
    _more = null;
    m?.complete();
  }

  /// 다음 `bytes`나 `add` 전까지만 유효한 조각이다. 오래 둘 것은 복사한다.
  Future<Uint8List> bytes(int n) async {
    while (_end - _start < n) {
      if (_closed) throw _VncError(OryxVncFail.closed);
      await (_more = Completer<void>()).future;
    }
    final out = Uint8List.sublistView(_buf, _start, _start + n);
    _start += n;
    return out;
  }

  Future<int> u8() async => (await bytes(1))[0];
  Future<int> u16() async {
    final b = await bytes(2);
    return b[0] << 8 | b[1];
  }

  Future<int> u32() async {
    final b = await bytes(4);
    return b[0] << 24 | b[1] << 16 | b[2] << 8 | b[3];
  }

  Future<String> text() async {
    final n = await u32();
    if (n > 1 << 16) throw _VncError(OryxVncFail.notVnc);
    return utf8.decode(await bytes(n), allowMalformed: true);
  }
}

class OryxVncClient extends ChangeNotifier {
  static const _maxPixels = 8192 * 8192;
  static const _raw = 0;
  static const _copyRect = 1;
  static const _hextile = 5;
  static const _zrle = 16;
  static const _desktopSize = -223;

  /// 화면 한 장을 다 받을 때마다 부른다. 끝나야 다음 화면을 청하므로 느린 회선에서 밀리지 않는다.
  Future<void> Function()? onFrame;

  OryxVncState state = OryxVncState.connecting;
  OryxVncFail? fail;
  String detail = '';
  bool wrongPassword = false;
  String name = '';
  int width = 0;
  int height = 0;

  /// BGRA, 한 줄에 width * 4 바이트.
  Uint8List pixels = Uint8List(0);

  Socket? _socket;
  final RawZLibFilter _zlib = RawZLibFilter.inflateFilter();
  bool _disposed = false;
  int _buttons = 0;
  int _x = 0;
  int _y = 0;
  final Map<PhysicalKeyboardKey, int> _keys = {};

  /// 끝날 때까지 돌아오지 않는다. 결과는 `state`에 남는다.
  Future<void> run(Future<Socket> Function() connect,
      {String password = '',
      Duration replyTimeout = const Duration(seconds: 60)}) async {
    final r = _Reader();
    try {
      final s = await connect();
      if (_disposed) {
        s.destroy();
        return;
      }
      _socket = s;
      s.setOption(SocketOption.tcpNoDelay, true);
      s.listen(r.add,
          onError: (_) => r.close(), onDone: r.close, cancelOnError: true);
      // 쓰기 오류는 여기로 온다. 끊긴 것은 읽는 쪽이 알아챈다.
      unawaited(s.done.catchError((_) {}));
      await _handshake(r, password, replyTimeout);
      _set(OryxVncState.connected);
      _requestUpdate(incremental: false);
      while (!_disposed) {
        await _serverMessage(r);
      }
    } on _NeedPassword catch (e) {
      wrongPassword = e.wrong;
      _set(OryxVncState.password);
    } on _VncError catch (e) {
      fail = state == OryxVncState.connected && e.fail == OryxVncFail.closed
          ? OryxVncFail.lost
          : e.fail;
      detail = e.detail;
      _set(OryxVncState.failed);
    } on SocketException catch (e) {
      debugPrint('oryx vnc: $e');
      fail = OryxVncFail.closed;
      _set(OryxVncState.failed);
    } catch (e) {
      // 압축이 깨졌거나 약속에 없는 자료가 왔다.
      debugPrint('oryx vnc: $e');
      fail = OryxVncFail.lost;
      _set(OryxVncState.failed);
    } finally {
      // 닫는 중이면 dispose가 마지막 신호까지 보내고 끊는다.
      if (!_disposed) _socket?.destroy();
      _socket = null;
    }
  }

  void _set(OryxVncState s) {
    if (_disposed) return;
    state = s;
    notifyListeners();
  }

  @override
  void dispose() {
    // 누른 채 닫아도 HMI의 버튼이 눌린 채 남지 않게, 떼는 신호를 보낸 뒤 끊는다.
    if (pressed) pointer(_x, _y, 0);
    releaseKeys();
    _disposed = true;
    final s = _socket;
    if (s != null) {
      s.close().catchError((_) {});
      Timer(const Duration(seconds: 2), s.destroy);
    }
    super.dispose();
  }

  Future<void> _handshake(
      _Reader r, String password, Duration replyTimeout) async {
    final banner = ascii.decode(
        await r.bytes(12).timeout(replyTimeout,
            onTimeout: () => throw _VncError(OryxVncFail.noReply)),
        allowInvalid: true);
    final m = RegExp(r'^RFB (\d{3})\.(\d{3})\n$').firstMatch(banner);
    if (m == null) throw _VncError(OryxVncFail.notVnc);
    final major = int.parse(m[1]!);
    final theirs = int.parse(m[2]!);
    final minor = major > 3 || theirs >= 8 ? 8 : (theirs == 7 ? 7 : 3);
    _send(ascii.encode('RFB 003.00$minor\n'));

    int type;
    if (minor == 3) {
      type = await r.u32();
    } else {
      final types = (await r.bytes(await r.u8())).toList();
      type = types.isEmpty
          ? 0
          : types.contains(1)
              ? 1
              : types.contains(2)
                  ? 2
                  : throw _VncError(OryxVncFail.security, types.join(', '));
      if (type != 0) _send([type]);
    }
    if (type == 0) throw _VncError(OryxVncFail.refused, await r.text());
    if (type != 1 && type != 2) {
      throw _VncError(OryxVncFail.security, '$type');
    }
    if (type == 2) {
      final challenge = Uint8List.fromList(await r.bytes(16));
      // 입력을 기다리는 동안 HMI가 끊을 수 있으므로, 받은 뒤에 새로 접속한다.
      if (password.isEmpty) throw _NeedPassword(false);
      _send(oryxVncResponse(password, challenge));
    }
    if (type == 2 || minor == 8) {
      if (await r.u32() != 0) {
        if (type == 2) throw _NeedPassword(true);
        throw _VncError(
            OryxVncFail.refused, minor == 8 ? await r.text() : '');
      }
    }

    _send([1]); // 다른 사람이 보고 있어도 끊지 않는다.
    final w = await r.u16();
    final h = await r.u16();
    await r.bytes(16);
    name = await r.text();
    _resize(w, h);
    // 32비트 BGRX로 받는다.
    _send([0, 0, 0, 0, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    final enc = [_zrle, _hextile, _copyRect, _raw, _desktopSize];
    final b = ByteData(4 + enc.length * 4)
      ..setUint8(0, 2)
      ..setUint16(2, enc.length);
    for (var i = 0; i < enc.length; i++) {
      b.setInt32(4 + i * 4, enc[i]);
    }
    _send(b.buffer.asUint8List());
  }

  void _resize(int w, int h) {
    if (w == 0 || h == 0 || w * h > _maxPixels) {
      throw _VncError(OryxVncFail.lost, '${w}x$h');
    }
    width = w;
    height = h;
    pixels = Uint8List(w * h * 4);
    for (var i = 3; i < pixels.length; i += 4) {
      pixels[i] = 255;
    }
  }

  void _send(List<int> data) {
    try {
      _socket?.add(data);
    } catch (e) {
      debugPrint('oryx vnc send: $e');
    }
  }

  void _requestUpdate({required bool incremental}) {
    _send((ByteData(10)
          ..setUint8(0, 3)
          ..setUint8(1, incremental ? 1 : 0)
          ..setUint16(6, width)
          ..setUint16(8, height))
        .buffer
        .asUint8List());
  }

  Future<void> _serverMessage(_Reader r) async {
    switch (await r.u8()) {
      case 0:
        await _update(r);
        break;
      case 1: // 색상표. 32비트 색에서는 쓰지 않는다.
        await r.bytes(3);
        await r.bytes(await r.u16() * 6);
        break;
      case 2: // 벨
        break;
      case 3: // 클립보드
        await r.bytes(3);
        var left = await r.u32();
        while (left > 0) {
          final n = left < 4096 ? left : 4096;
          await r.bytes(n);
          left -= n;
        }
        break;
      default:
        throw _VncError(OryxVncFail.lost);
    }
  }

  Future<void> _update(_Reader r) async {
    await r.u8();
    final count = await r.u16();
    var resized = false;
    for (var i = 0; i < count; i++) {
      final x = await r.u16();
      final y = await r.u16();
      final w = await r.u16();
      final h = await r.u16();
      final enc = (await r.u32()).toSigned(32);
      if (enc == _desktopSize) {
        _resize(w, h);
        resized = true;
        continue;
      }
      if (x + w > width || y + h > height) throw _VncError(OryxVncFail.lost);
      switch (enc) {
        case _raw:
          for (var row = 0; row < h; row++) {
            _putRow(x, y + row, await r.bytes(w * 4), w);
          }
          break;
        case _copyRect:
          final sx = await r.u16();
          final sy = await r.u16();
          if (sx + w > width || sy + h > height) {
            throw _VncError(OryxVncFail.lost);
          }
          _copy(sx, sy, x, y, w, h);
          break;
        case _hextile:
          await _readHextile(r, x, y, w, h);
          break;
        case _zrle:
          await _readZrle(r, x, y, w, h);
          break;
        default:
          throw _VncError(OryxVncFail.lost, 'encoding $enc');
      }
    }
    if (_disposed) return;
    await onFrame?.call();
    if (_disposed) return;
    _requestUpdate(incremental: !resized);
  }

  void _putRow(int x, int y, Uint8List src, int w) {
    var o = (y * width + x) * 4;
    pixels.setRange(o, o + w * 4, src);
    for (final end = o + w * 4; o < end; o += 4) {
      pixels[o + 3] = 255;
    }
  }

  void _copy(int sx, int sy, int x, int y, int w, int h) {
    for (var i = 0; i < h; i++) {
      // 겹쳐도 되도록 아래로 옮길 때는 밑줄부터 옮긴다.
      final row = y > sy ? h - 1 - i : i;
      final from = ((sy + row) * width + sx) * 4;
      final to = ((y + row) * width + x) * 4;
      pixels.setRange(
          to, to + w * 4, Uint8List.fromList(Uint8List.sublistView(pixels, from, from + w * 4)));
    }
  }

  void _fill(int x, int y, int w, int h, int b, int g, int r) {
    for (var row = y; row < y + h; row++) {
      var o = (row * width + x) * 4;
      for (final end = o + w * 4; o < end; o += 4) {
        pixels[o] = b;
        pixels[o + 1] = g;
        pixels[o + 2] = r;
        pixels[o + 3] = 255;
      }
    }
  }

  Future<void> _readHextile(_Reader r, int x, int y, int w, int h) async {
    var bg = Uint8List(4);
    var fg = Uint8List(4);
    for (var ty = 0; ty < h; ty += 16) {
      final th = h - ty < 16 ? h - ty : 16;
      for (var tx = 0; tx < w; tx += 16) {
        final tw = w - tx < 16 ? w - tx : 16;
        final sub = await r.u8();
        if (sub & 1 != 0) {
          for (var row = 0; row < th; row++) {
            _putRow(x + tx, y + ty + row, await r.bytes(tw * 4), tw);
          }
          continue;
        }
        if (sub & 2 != 0) bg = Uint8List.fromList(await r.bytes(4));
        if (sub & 4 != 0) fg = Uint8List.fromList(await r.bytes(4));
        _fill(x + tx, y + ty, tw, th, bg[0], bg[1], bg[2]);
        if (sub & 8 == 0) continue;
        final colored = sub & 16 != 0;
        final n = await r.u8();
        final size = colored ? 6 : 2;
        final data = await r.bytes(n * size);
        for (var i = 0; i < n; i++) {
          final o = i * size;
          final c = colored ? Uint8List.sublistView(data, o, o + 4) : fg;
          final xy = data[o + size - 2];
          final wh = data[o + size - 1];
          final sx = xy >> 4, sy = xy & 15;
          final sw = (wh >> 4) + 1, sh = (wh & 15) + 1;
          if (sx + sw > tw || sy + sh > th) throw _VncError(OryxVncFail.lost);
          _fill(x + tx + sx, y + ty + sy, sw, sh, c[0], c[1], c[2]);
        }
      }
    }
  }

  Future<void> _readZrle(_Reader r, int x, int y, int w, int h) async {
    final packed = Uint8List.fromList(await r.bytes(await r.u32()));
    final out = BytesBuilder(copy: false);
    _zlib.process(packed, 0, packed.length);
    for (List<int>? b; (b = _zlib.processed(flush: false)) != null;) {
      out.add(b!);
    }
    final d = out.takeBytes();
    var p = 0;
    int runLength() {
      var n = 1;
      int b;
      do {
        b = d[p++];
        n += b;
      } while (b == 255);
      return n;
    }

    for (var ty = 0; ty < h; ty += 64) {
      final th = h - ty < 64 ? h - ty : 64;
      for (var tx = 0; tx < w; tx += 64) {
        final tw = w - tx < 64 ? w - tx : 64;
        final sub = d[p++];
        final rle = sub & 128 != 0;
        final colors = sub & 127;
        final palette = p;
        p += colors * 3;
        final total = tw * th;
        var at = 0;
        void put(int c, int n) {
          if (at + n > total) throw _VncError(OryxVncFail.lost);
          for (; n > 0; n--, at++) {
            final o = ((y + ty + at ~/ tw) * width + x + tx + at % tw) * 4;
            pixels[o] = d[c];
            pixels[o + 1] = d[c + 1];
            pixels[o + 2] = d[c + 2];
            pixels[o + 3] = 255;
          }
        }

        if (!rle && colors == 0) {
          for (; at < total; p += 3) {
            put(p, 1);
          }
        } else if (!rle && colors == 1) {
          put(palette, total);
        } else if (!rle) {
          final bits = colors == 2 ? 1 : (colors <= 4 ? 2 : 4);
          for (var row = 0; row < th; row++) {
            for (var col = 0; col < tw; col++) {
              final bit = col * bits;
              final v = d[p + (bit >> 3)] >> (8 - bits - (bit & 7));
              put(palette + (v & ((1 << bits) - 1)) * 3, 1);
            }
            p += (tw * bits + 7) >> 3;
          }
        } else if (colors == 0) {
          while (at < total) {
            final c = p;
            p += 3;
            put(c, runLength());
          }
        } else {
          while (at < total) {
            final i = d[p++];
            put(palette + (i & 127) * 3, i & 128 != 0 ? runLength() : 1);
          }
        }
      }
    }
  }

  /// buttons: 1 왼쪽, 2 가운데, 4 오른쪽, 8·16 휠 위·아래
  void pointer(int x, int y, int buttons) {
    if (state != OryxVncState.connected) return;
    _buttons = buttons;
    _x = x.clamp(0, width - 1);
    _y = y.clamp(0, height - 1);
    _send((ByteData(6)
          ..setUint8(0, 5)
          ..setUint8(1, buttons)
          ..setUint16(2, _x)
          ..setUint16(4, _y))
        .buffer
        .asUint8List());
  }

  bool get pressed => _buttons != 0;

  void _key(int keysym, bool down) {
    _send((ByteData(8)
          ..setUint8(0, 4)
          ..setUint8(1, down ? 1 : 0)
          ..setUint32(4, keysym))
        .buffer
        .asUint8List());
  }

  /// 보낸 키면 true. 누를 때 보낸 값 그대로 떼야 글자가 눌린 채 남지 않는다.
  bool key(KeyEvent e) {
    if (state != OryxVncState.connected) return false;
    if (e is KeyUpEvent) {
      final sym = _keys.remove(e.physicalKey);
      if (sym != null) _key(sym, false);
      return sym != null;
    }
    final sym = _keys[e.physicalKey] ?? oryxKeysym(e.logicalKey, e.character);
    if (sym == null) return false;
    _keys[e.physicalKey] = sym;
    _key(sym, true);
    return true;
  }

  void releaseKeys() {
    for (final sym in _keys.values) {
      _key(sym, false);
    }
    _keys.clear();
  }
}

final _keysyms = <LogicalKeyboardKey, int>{
  LogicalKeyboardKey.backspace: 0xff08,
  LogicalKeyboardKey.tab: 0xff09,
  LogicalKeyboardKey.enter: 0xff0d,
  LogicalKeyboardKey.numpadEnter: 0xff0d,
  LogicalKeyboardKey.escape: 0xff1b,
  LogicalKeyboardKey.home: 0xff50,
  LogicalKeyboardKey.arrowLeft: 0xff51,
  LogicalKeyboardKey.arrowUp: 0xff52,
  LogicalKeyboardKey.arrowRight: 0xff53,
  LogicalKeyboardKey.arrowDown: 0xff54,
  LogicalKeyboardKey.pageUp: 0xff55,
  LogicalKeyboardKey.pageDown: 0xff56,
  LogicalKeyboardKey.end: 0xff57,
  LogicalKeyboardKey.insert: 0xff63,
  LogicalKeyboardKey.delete: 0xffff,
  LogicalKeyboardKey.shiftLeft: 0xffe1,
  LogicalKeyboardKey.shiftRight: 0xffe2,
  LogicalKeyboardKey.controlLeft: 0xffe3,
  LogicalKeyboardKey.controlRight: 0xffe4,
  LogicalKeyboardKey.altLeft: 0xffe9,
  LogicalKeyboardKey.altRight: 0xffea,
  LogicalKeyboardKey.f1: 0xffbe,
  LogicalKeyboardKey.f2: 0xffbf,
  LogicalKeyboardKey.f3: 0xffc0,
  LogicalKeyboardKey.f4: 0xffc1,
  LogicalKeyboardKey.f5: 0xffc2,
  LogicalKeyboardKey.f6: 0xffc3,
  LogicalKeyboardKey.f7: 0xffc4,
  LogicalKeyboardKey.f8: 0xffc5,
  LogicalKeyboardKey.f9: 0xffc6,
  LogicalKeyboardKey.f10: 0xffc7,
  LogicalKeyboardKey.f11: 0xffc8,
  LogicalKeyboardKey.f12: 0xffc9,
};

/// VNC가 쓰는 키 번호(X11 keysym). 모르는 키는 null.
int? oryxKeysym(LogicalKeyboardKey key, String? character) {
  final special = _keysyms[key];
  if (special != null) return special;
  var c = character != null && character.isNotEmpty ? character.runes.first : 0;
  // Ctrl과 함께 누르면 글자가 비거나 제어 문자로 온다.
  if (c < 0x20) c = key.keyId;
  if (c >= 0x20 && c < 0x7f || c >= 0xa0 && c < 0x100) return c;
  return c >= 0x100 && c <= 0x10ffff ? 0x01000000 | c : null;
}

/// VNC 비밀번호 답: 비밀번호 앞 8바이트(바이트마다 비트를 뒤집음)를 열쇠로 한 DES.
Uint8List oryxVncResponse(String password, Uint8List challenge) {
  final pw = utf8.encode(password);
  final key = Uint8List(8);
  for (var i = 0; i < 8 && i < pw.length; i++) {
    for (var b = 0; b < 8; b++) {
      if (pw[i] & (1 << b) != 0) key[i] |= 0x80 >> b;
    }
  }
  return Uint8List.fromList([
    for (var i = 0; i < challenge.length; i += 8)
      ...oryxDes(key, Uint8List.sublistView(challenge, i, i + 8))
  ]);
}

const _ip = [
  58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, //
  62, 54, 46, 38, 30, 22, 14, 6, 64, 56, 48, 40, 32, 24, 16, 8,
  57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3,
  61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7
];
const _p = [
  16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, //
  2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4, 25
];
const _pc1 = [
  57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, //
  10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52, 44, 36,
  63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22,
  14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 28, 20, 12, 4
];
const _pc2 = [
  14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, //
  26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31, 37, 47, 55, 30, 40,
  51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32
];
const _shifts = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
const _s = [
  'e4d12fb83a6c5907' '0f74e2d1a6cb9538' '41e8d62bfc973a50' 'fc8249175b3ea06d',
  'f18e6b34972dc05a' '3d47f28ec01a69b5' '0e7ba4d158c6932f' 'd8a13f42b67c05e9',
  'a09e63f51dc7b428' 'd709346a285ecbf1' 'd6498f30b12c5ae7' '1ad069874fe3b52c',
  '7de3069a1285bc4f' 'd8b56f03472c1ae9' 'a690cb7df13e5284' '3f06a1d8945bc72e',
  '2c417ab6853fd0e9' 'eb2c47d150fa3986' '421bad78f9c5630e' 'b8c71e2d6f09a453',
  'c1af92680d34e75b' 'af427c9561de0b38' '9ef528c3704a1db6' '432c95fabe17608d',
  '4b2ef08d3c975a61' 'd0b7491ae35c2f86' '14bdc37eaf680592' '6bd814a7950fe23c',
  'd2846fb1a93e50c7' '1fd8a374c56b0e92' '7b419ce206adf358' '21e74a8dfc90356b',
];

/// DES 한 블록(8바이트) 암호화. VNC 인증이 이 방식만 쓴다.
Uint8List oryxDes(Uint8List key, Uint8List block) {
  List<int> bits(Uint8List b) =>
      [for (var i = 0; i < 64; i++) b[i >> 3] >> (7 - (i & 7)) & 1];
  List<int> pick(List<int> from, List<int> table) =>
      [for (final t in table) from[t - 1]];
  var cd = pick(bits(key), _pc1);
  final data = pick(bits(block), _ip);
  var l = data.sublist(0, 32);
  var r = data.sublist(32);
  for (final n in _shifts) {
    cd = [
      ...cd.sublist(n, 28), ...cd.sublist(0, n), //
      ...cd.sublist(28 + n), ...cd.sublist(28, 28 + n)
    ];
    final k = pick(cd, _pc2);
    final f = <int>[];
    for (var i = 0; i < 8; i++) {
      var v = 0;
      for (var j = 0; j < 6; j++) {
        v = v << 1 | (r[(i * 4 + j + 31) % 32] ^ k[i * 6 + j]);
      }
      final row = (v >> 4 & 2) | (v & 1);
      final out = int.parse(_s[i][row * 16 + (v >> 1 & 15)], radix: 16);
      f.addAll([out >> 3 & 1, out >> 2 & 1, out >> 1 & 1, out & 1]);
    }
    final pf = pick(f, _p);
    final next = [for (var i = 0; i < 32; i++) l[i] ^ pf[i]];
    l = r;
    r = next;
  }
  final pre = [...r, ...l];
  final out = Uint8List(8);
  for (var i = 0; i < 64; i++) {
    final at = _ip[i] - 1;
    out[at >> 3] |= pre[i] << (7 - (at & 7));
  }
  return out;
}
