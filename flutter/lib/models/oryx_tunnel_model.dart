import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/platform_model.dart';

/// 입구 하나(127.128.0.N:포트)의 상태. Rust `oryx_tunnel::status`가 세어 준다.
class OryxTunnelEntry {
  static const _quietAfter = Duration(seconds: 2);

  int conns = 0;
  int _bytes = 0;
  DateTime? _movedAt;

  void update(int conns, int bytes, DateTime now) {
    if (bytes != _bytes) _movedAt = now;
    this.conns = conns;
    _bytes = bytes;
  }

  /// 붙은 프로그램이 있고 방금까지 데이터가 오갔다.
  bool busy(DateTime now) =>
      conns > 0 && _movedAt != null && now.difference(_movedAt!) < _quietAfter;
}

enum OryxTunnelState { waiting, idle, busy, error }

class OryxTunnel {
  final String equipmentId;
  final String peerId;
  final Set<String> addrs;
  final FFI ffi;

  /// 가상 랜카드가 쓰는 입구. 기기 IP → 입구 주소.
  final Map<String, String> lan;

  /// 실제로 열린 입구만 들어 있다.
  final Map<String, OryxTunnelEntry> entries = {};
  String error = '';

  /// 열 때 쓴 규칙. 그 뒤에 고친 주소는 다시 열어야 반영된다.
  List<List<dynamic>> rules = const [];

  bool leadsTo(int code, String ip) =>
      rules.any((r) => r[0] == code && r[1] == ip);

  bool get inUse => entries.values.any((e) => e.conns > 0);

  OryxTunnel(this.equipmentId, this.peerId, this.addrs, this.ffi,
      [this.lan = const {}]);

  bool isBusy(String addr) => entries[addr]?.busy(DateTime.now()) ?? false;

  OryxTunnelState get state {
    if (entries.keys.any(isBusy)) return OryxTunnelState.busy;
    if (error.isNotEmpty) return OryxTunnelState.error;
    if (entries.values.any((e) => e.conns > 0)) return OryxTunnelState.idle;
    return OryxTunnelState.waiting;
  }
}

/// 규칙의 입구 주소.
String oryxEntry(List<dynamic> r) => '127.128.0.${r[0] >> 16}:${r[0] & 0xFFFF}';

/// 가상 랜카드(Rust `oryx_vlan`)가 쓸 규칙: 기기 IP마다 하나. 포트에 상관없이 그 기기 전체로 통한다.
const _kLanPort = 47110;
List<List<dynamic>> oryxLanRules(List<List<dynamic>> rules) {
  final slots = <String, int>{};
  for (final r in rules) {
    slots.putIfAbsent('${r[1]}', () => (r[0] as int) >> 16);
  }
  return slots.entries
      .map((e) => [(e.value << 16) | _kLanPort, 'LAN:${e.key}', 1])
      .toList();
}

/// 열린 터널에 [rule]을 더할 때 새로 열 규칙들. 가상 랜카드를 쓰는 중이면 그 몫은 다시 열 때 더한다.
/// 지운 기기의 입구가 아직 열려 있어 겹치면 비어 있고, 다시 열어야 반영된다.
List<List<dynamic>> oryxRulesToAdd(
    List<List<dynamic>> rules, Map<String, String> lan, List<dynamic> rule,
    {required bool lanOn}) {
  if (rules.any((r) => r[0] == rule[0])) return [];
  return [
    rule,
    if (lan.isNotEmpty && !lanOn)
      ...oryxLanRules([rule]).where((l) =>
          !lan.containsKey('${rule[1]}') && !lan.containsValue(oryxEntry(l))),
  ];
}

/// Oryx: 장비 터널을 별도 창 없이 메인 창에서 연다. 화면은 '장비 터널' 탭이 그린다.
class OryxTunnels extends ChangeNotifier {
  final Map<String, OryxTunnel> _open = {};
  final Set<String> _relayNext = {};
  Timer? _poll;
  String _shown = '';
  // 비밀번호처럼 답이 필요한 창을 띄운 장비. 그 창의 '취소'는 이 터널을 닫는다.
  String? _asking;

  /// 가상 랜카드를 쓰는 장비. 이 PC에 하나만 켠다.
  String? lanOwner;
  String lanState = '';
  String lanDetail = '';

  /// 가상 랜카드를 켠다. null이면 끈다. 켤 때 Windows가 관리자 허용을 묻는다.
  void setLan(OryxTunnel? t) {
    lanOwner = t?.equipmentId;
    lanState = t == null ? '' : 'starting';
    lanDetail = '';
    bind.mainSetCommon(key: 'oryx-vlan', value: jsonEncode(t?.lan ?? {}));
    notifyListeners();
  }

  bool get isEmpty => _open.isEmpty;
  OryxTunnel? of(String equipmentId) => _open[equipmentId];
  OryxTunnel? ofPeer(String peerId) =>
      _open.values.where((t) => t.peerId == peerId).firstOrNull;
  bool hasPeer(String peerId) => _open.values.any((t) => t.peerId == peerId);

  /// rules: [[입구 코드, 기기 IP, 포트], ...]
  Future<void> open(
      String equipmentId, String peerId, List<List<dynamic>> rules,
      {String? connToken, String loginMethod = ''}) async {
    String entry(List<dynamic> r) =>
        '127.128.0.${r[0] >> 16}:${r[0] & 0xFFFF}';
    final addrs = rules.map(entry).toSet();
    final lanRules = isWindows ? oryxLanRules(rules) : <List<dynamic>>[];
    final lan = {
      for (final r in lanRules) '${r[1]}'.substring('LAN:'.length): entry(r)
    };
    // 터널 규칙은 현장 PC마다 하나라서 같은 PC의 터널은 한 번에 하나만 연다.
    // 입구가 겹치는 다른 PC의 터널도 닫는다. 두면 프로그램이 엉뚱한 PC의 기기에 붙을 수 있다.
    for (final t in _open.values
        .where((t) =>
            t.peerId == peerId ||
            t.addrs.any(addrs.contains) ||
            t.lan.values.any(lan.containsValue))
        .toList()) {
      await close(t.equipmentId);
      await Future.delayed(const Duration(milliseconds: 300));
    }
    bind.mainOryxSetPeerTunnels(id: peerId, json: jsonEncode([...rules, ...lanRules]));
    final t = OryxTunnel(equipmentId, peerId, addrs, FFI(null), lan)
      ..rules = rules;
    _open[equipmentId] = t;
    _shown = '';
    t.ffi.start(peerId,
        isPortForward: true,
        connToken: connToken,
        loginMethod: loginMethod,
        forceRelay: _relayNext.remove(peerId));
    _poll ??=
        Timer.periodic(const Duration(milliseconds: 500), (_) => _refresh());
    notifyListeners();
  }

  /// 터널이 열려 있으면 끊지 않고 기기 하나를 더 연다.
  void addRule(String equipmentId, List<dynamic> rule) {
    final t = _open[equipmentId];
    if (t == null) return;
    final added =
        oryxRulesToAdd(t.rules, t.lan, rule, lanOn: lanOwner == equipmentId);
    if (added.isEmpty) return;
    for (final r in added) {
      bind.sessionAddPortForward(
          sessionId: t.ffi.sessionId,
          localPort: r[0],
          remoteHost: r[1],
          remotePort: r[2]);
    }
    t.rules = [...t.rules, rule];
    t.addrs.add(oryxEntry(rule));
    if (added.length > 1) t.lan['${rule[1]}'] = oryxEntry(added[1]);
    notifyListeners();
  }

  Future<void> close(String equipmentId) async {
    final t = _open.remove(equipmentId);
    if (t == null) return;
    if (_asking == equipmentId) _asking = null;
    if (lanOwner == equipmentId) setLan(null);
    if (_open.isEmpty) {
      _poll?.cancel();
      _poll = null;
    }
    notifyListeners();
    t.ffi.dialogManager.dismissAll();
    await t.ffi.close();
  }

  void _refresh() {
    final Map<String, dynamic> all;
    try {
      all = jsonDecode(bind.mainGetCommonSync(key: 'oryx-tunnels'));
    } catch (e) {
      debugPrint('oryx tunnel status: $e');
      return;
    }
    if (lanOwner != null) {
      try {
        final lan = jsonDecode(bind.mainGetCommonSync(key: 'oryx-vlan'));
        lanState = lan['state'];
        lanDetail = lan['detail'];
      } catch (e) {
        debugPrint('oryx virtual lan status: $e');
      }
    }
    final now = DateTime.now();
    for (final t in _open.values) {
      for (final a in t.addrs) {
        final s = all[a];
        if (s == null) {
          t.entries.remove(a);
        } else {
          t.entries
              .putIfAbsent(a, () => OryxTunnelEntry())
              .update(s[0], s[1], now);
        }
      }
      if (t.state == OryxTunnelState.busy) t.error = '';
    }
    final shown = _open.values
            .map((t) =>
                '${t.state} ${t.entries.keys.map((a) => '$a${t.isBusy(a)}')}')
            .join() +
        lanState +
        lanDetail;
    if (shown != _shown) {
      _shown = shown;
      notifyListeners();
    }
  }

  /// 메인 창 터널의 오류는 창 대신 탭에 적고 true. 비밀번호처럼 답이 필요한 것은 원래 창에 맡긴다.
  bool onMsg(FFI? ffi, Map<String, dynamic> evt) {
    final t = _open.values.where((t) => t.ffi == ffi).firstOrNull;
    if (t == null) return false;
    final type = '${evt['type']}';
    if (type == 'error' ||
        type.startsWith('restarting') ||
        type.startsWith('relay-hint')) {
      if (type.startsWith('relay-hint')) _relayNext.add(t.peerId);
      t.ffi.dialogManager.dismissAll();
      t.error = '${evt['text']}';
      notifyListeners();
      return true;
    }
    _asking = t.equipmentId;
    // 현장 승인을 기다리는 알림 등은 할 일이 없으므로, 쓰고 있던 프로그램을 가리지 않는다.
    if (type.contains('password') ||
        type == 'input-2fa' ||
        type.startsWith('insecure-connection')) {
      // 자동 승인 현장에서는 비밀번호 창이 잠깐 떴다 저절로 닫힌다.
      Future.delayed(const Duration(milliseconds: 1500), () {
        if (_open[t.equipmentId] == t && t.ffi.dialogManager.hasDialog) {
          windowOnTop(null);
        }
      });
    }
    return false;
  }

  /// `closeConnection`이 부른다. 메인 창 터널이 띄운 창에서 취소했으면 그 터널만 닫고 true.
  bool cancelAsking() {
    final id = _asking;
    if (id == null) return false;
    close(id);
    return true;
  }
}

final oryxTunnels = OryxTunnels();
