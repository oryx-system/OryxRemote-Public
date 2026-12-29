// Oryx Remote: 장비 터널 (지시서 4-2, 4-12 즐겨찾기, 4-16 장비별 메모)
//
// 고객사 → 장비(그 장비 폐쇄망에 붙은 현장 PC) → 기기(PLC, HMI …)를 저장해 두고,
// [장비 연결] 한 번으로 그 장비의 기기 전체 터널을 연다.
// 기기마다 입구 주소 127.128.0.N 을 나눠 주므로 XG5000 등에서는 포트는 그대로 두고 IP만 바꿔 넣으면 된다.
// 입구 코드 = (N << 16) | 포트 (Rust `oryx::tunnel_bind_addr`).

import 'dart:convert';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/formatter/id_formatter.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/models/oryx_tunnel_model.dart';
import 'package:flutter_hbb/models/peer_model.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:get/get.dart';

import 'desktop_tab_page.dart';
import 'oryx_vnc_page.dart';

const kOryxOptionEquipments = 'oryx-equipments';

/// 기기 종류와 기본 포트. port 가 0 이면 직접 입력한다.
class OryxDeviceType {
  final String key;
  final String label; // 번역 키
  final String program; // 번역 키
  final int port;
  final bool web;
  const OryxDeviceType(this.key, this.label, this.program, this.port,
      {this.web = false});
}

const kOryxDeviceTypes = <OryxDeviceType>[
  OryxDeviceType('ls-plc', 'oryx-dev-ls-plc', 'XG5000', 2002),
  OryxDeviceType('m2i-top', 'oryx-dev-m2i-top', 'TOP Design Studio', 3510),
  OryxDeviceType('m2i-top-pc', 'oryx-dev-m2i-top-pc', 'TOP Design Studio', 3510),
  OryxDeviceType(
      'hmi-studio', 'oryx-dev-hmi-studio', 'Oryx HMI Studio', 18085),
  OryxDeviceType('vnc', 'oryx-dev-vnc', 'Oryx Remote', 5900),
  OryxDeviceType('web', 'oryx-dev-web', 'oryx-prog-browser', 80, web: true),
  OryxDeviceType('modbus', 'Modbus TCP', 'Modbus TCP', 502),
  OryxDeviceType('other', 'oryx-dev-other', 'oryx-prog-other', 0),
];

OryxDeviceType oryxDeviceType(String key) => kOryxDeviceTypes
    .firstWhere((t) => t.key == key, orElse: () => kOryxDeviceTypes.last);

class OryxDevice {
  String name;
  String type;
  String ip;
  int port;
  int slot; // 입구 주소 마지막 자리 (2..254)
  OryxDevice(this.name, this.type, this.ip, this.port, this.slot);
  factory OryxDevice.fromJson(Map<String, dynamic> j) => OryxDevice(
      j['name'] ?? '',
      j['type'] ?? 'other',
      j['ip'] ?? '',
      (j['port'] ?? 0) as int,
      (j['slot'] ?? 2) as int);
  Map<String, dynamic> toJson() =>
      {'name': name, 'type': type, 'ip': ip, 'port': port, 'slot': slot};
  String get entry => '127.128.0.$slot';
  int get code => (slot << 16) | port;
}

class OryxEquipment {
  String id;
  String customer;
  String name;
  String peerId;
  String memo;
  List<OryxDevice> devices;
  OryxEquipment(this.id, this.customer, this.name, this.peerId, this.memo,
      this.devices);
  factory OryxEquipment.fromJson(Map<String, dynamic> j) => OryxEquipment(
      j['id'] ?? '',
      j['customer'] ?? '',
      j['name'] ?? '',
      j['peerId'] ?? '',
      j['memo'] ?? '',
      ((j['devices'] ?? []) as List)
          .map((e) => OryxDevice.fromJson(Map<String, dynamic>.from(e)))
          .toList());
  Map<String, dynamic> toJson() => {
        'id': id,
        'customer': customer,
        'name': name,
        'peerId': peerId,
        'memo': memo,
        'devices': devices.map((d) => d.toJson()).toList(),
      };

  int nextSlot() {
    final used = devices.map((d) => d.slot).toSet();
    for (var s = 2; s < 255; s++) {
      if (!used.contains(s)) return s;
    }
    return 254;
  }
}

class OryxEquipmentStore {
  static List<OryxEquipment> load() {
    try {
      final s = bind.mainGetLocalOption(key: kOryxOptionEquipments);
      if (s.isEmpty) return [];
      return (jsonDecode(s) as List)
          .map((e) => OryxEquipment.fromJson(Map<String, dynamic>.from(e)))
          .toList();
    } catch (e) {
      debugPrint('oryx equipments load failed: $e');
      return [];
    }
  }

  static Future<void> save(List<OryxEquipment> list) async {
    await bind.mainSetLocalOption(
        key: kOryxOptionEquipments,
        value: jsonEncode(list.map((e) => e.toJson()).toList()));
  }

  /// 현장 PC 터널 창에서 입구 코드로 기기를 찾는다.
  static OryxDevice? findDevice(String peerId, int code) {
    for (final e in load()) {
      if (e.peerId.replaceAll(' ', '') != peerId.replaceAll(' ', '')) continue;
      for (final d in e.devices) {
        if (d.code == code) return d;
      }
    }
    return null;
  }

  static OryxEquipment? findEquipment(String peerId) {
    for (final e in load()) {
      if (e.peerId.replaceAll(' ', '') == peerId.replaceAll(' ', '')) return e;
    }
    return null;
  }
}

/// 장비 연결: 그 현장 PC의 터널 규칙을 기기 목록으로 바꾸고 터널을 연다.
Future<void> oryxConnectEquipment(OryxEquipment e,
    {String? connToken, String loginMethod = ''}) async {
  final peerId = e.peerId.replaceAll(' ', '');
  final rules = e.devices
      .where((d) => d.port > 0 && d.ip.isNotEmpty)
      .map((d) => [d.code, d.ip, d.port])
      .toList();
  await oryxTunnels.open(e.id, peerId, rules,
      connToken: connToken, loginMethod: loginMethod);
}

String _tunnelError(String text) {
  final taken = RegExp(r'oryx-tunnel-taken (\S+) (.+)$').firstMatch(text);
  if (text.contains('oryx-tunnel-updating')) {
    return translate('oryx-tunnel-updating');
  }
  if (taken != null && taken.group(2)!.endsWith('.oryxold')) {
    return translate('oryx-tunnel-old-oryx');
  }
  if (taken != null) {
    return translate('oryx-tunnel-taken')
        .replaceFirst('{}', taken.group(1)!)
        .replaceFirst('{}', taken.group(2)!);
  }
  final addr =
      RegExp(r'^Failed to access remote (\S+)\. ').firstMatch(text)?.group(1);
  if (addr != null && addr.startsWith('LAN:')) {
    return translate('oryx-vlan-old-peer');
  }
  return addr == null
      ? translate(text)
      : translate('oryx-tunnel-unreachable').replaceFirst('{}', addr);
}

String oryxTunnelErrorText(OryxTunnel t) =>
    t.error.isEmpty ? '' : _tunnelError(t.error);

/// 터널을 따로 등록하지 않은 PC에서 원격 화면의 터널 버튼을 눌렀을 때 쓰는 기기 목록.
List<OryxDevice> oryxDefaultDevices() => [
      OryxDevice('PLC', 'ls-plc', '192.168.1.210', 2002, 2),
      OryxDevice(translate('oryx-default-touch'), 'm2i-top', '192.168.1.212',
          3510, 3),
      // 같은 터치라서 입구 주소도 같게 한다.
      OryxDevice(translate('oryx-default-touch-vnc'), 'vnc', '192.168.1.212',
          5900, 3),
    ];

/// 밖에서 추가했거나 보여 달라고 한 장비. 장비 터널 화면이 받아서 목록에 넣고 고른다.
final oryxShownEquipment = ValueNotifier<OryxEquipment?>(null);

/// [oryxShownEquipment]를 보여 준 뒤 기기 추가 창까지 띄운다.
bool _addDeviceWhenShown = false;

/// 원격 창의 터널 버튼(`OryxTunnelFab`)이 메인 창에 부탁하는 일. 터널의 지금 상태를 JSON으로 돌려준다.
Future<String> oryxTunnelCall(Map<String, dynamic> args) async {
  final peerId = '${args['peer']}'.replaceAll(' ', '');
  final cmd = args['cmd'];
  final list = OryxEquipmentStore.load();
  final open = oryxTunnels.ofPeer(peerId);
  if (cmd == 'close' && open != null) {
    await oryxTunnels.close(open.equipmentId);
  } else if ((cmd == 'edit' || cmd == 'add') && open != null) {
    _addDeviceWhenShown = cmd == 'add';
    oryxShownEquipment.value =
        list.firstWhereOrNull((e) => e.id == open.equipmentId);
    await windowOnTop(null);
    oryxOpenEquipmentTab();
  } else if (cmd == 'vnc' && open != null) {
    final e = list.firstWhereOrNull((e) => e.id == open.equipmentId);
    final d = e?.devices.firstWhereOrNull(
        (d) => '${d.entry}:${d.port}' == args['addr'] && oryxIsVnc(d));
    if (e != null && d != null) {
      await windowOnTop(null);
      oryxOpenVnc(e, d);
    }
  } else if (cmd == 'open' && open == null) {
    final mine =
        list.where((e) => e.peerId.replaceAll(' ', '') == peerId).toList();
    if (mine.length > 1 && args['equipmentId'] == null) {
      return jsonEncode({
        'choices': mine.map((e) => {'id': e.id, 'name': e.name}).toList()
      });
    }
    var e = mine.firstWhereOrNull((e) => e.id == args['equipmentId']) ??
        mine.firstOrNull;
    if (e == null || e.devices.isEmpty) {
      if (e == null) {
        final alias = bind.mainGetPeerOptionSync(id: peerId, key: 'alias');
        final name = [alias.trim(), '${args['name'] ?? ''}'.trim()]
            .firstWhere((n) => n.isNotEmpty, orElse: () => formatID(peerId));
        e = OryxEquipment(_newId(), '', name, formatID(peerId), '', []);
        list.add(e);
      }
      e.devices.addAll(oryxDefaultDevices());
      await OryxEquipmentStore.save(list);
      oryxShownEquipment.value = e;
    }
    await oryxConnectEquipment(e,
        connToken: args['connToken'], loginMethod: args['loginMethod'] ?? '');
  }
  final t = oryxTunnels.ofPeer(peerId);
  final e = list.firstWhereOrNull((e) => e.id == t?.equipmentId);
  if (t == null || e == null) return jsonEncode({'open': false});
  return jsonEncode({
    'open': true,
    'name': e.name,
    'state': t.state.name,
    'error': _tunnelError(t.error),
    'devices': e.devices
        .where((d) => d.port > 0 && d.ip.isNotEmpty)
        .map((d) => {
              'ready': t.leadsTo(d.code, d.ip),
              'name': d.name,
              'ip': d.ip,
              'port': d.port,
              'entry': d.entry,
              'vnc': oryxIsVnc(d),
              'busy': t.isBusy('${d.entry}:${d.port}'),
            })
        .toList(),
  });
}

String _newId() =>
    '${DateTime.now().millisecondsSinceEpoch}${Random().nextInt(9999)}';

/// 메인 화면 목록 카드 '⋯' 메뉴의 '장비 터널에 추가'가 넘겨 준 PC. 장비 터널 화면이 받아서 장비 추가 창을 띄운다.
final oryxPendingEquipmentPeer = ValueNotifier<Peer?>(null);

void oryxAddEquipmentFromPeer(Peer p) {
  oryxPendingEquipmentPeer.value = p;
  oryxOpenEquipmentTab();
}

/// 장비 이름으로 쓸 표시 이름: 별칭 > 컴퓨터 이름 > ID
String _peerLabel(Peer p) {
  if (p.alias.trim().isNotEmpty) return p.alias.trim();
  if (p.hostname.trim().isNotEmpty) return p.hostname.trim();
  return formatID(p.id);
}

/// 장비 추가 창 안에 펼치는 최근 접속 PC 목록. 고르면 ID를 채운다.
Widget _recentPeerList(void Function(Peer) onPick) {
  final peers = gFFI.recentPeersModel.peers;
  return Container(
    width: double.infinity,
    margin: const EdgeInsets.only(bottom: 12),
    constraints: const BoxConstraints(maxHeight: 200),
    decoration: BoxDecoration(
      border: Border.all(color: Colors.grey.withOpacity(0.5)),
      borderRadius: BorderRadius.circular(4),
    ),
    child: peers.isEmpty
        ? Padding(
            padding: const EdgeInsets.all(12),
            child: Text(translate('oryx-no-recent-pc')))
        : ListView(
            shrinkWrap: true,
            children: peers
                .map((p) => ListTile(
                      dense: true,
                      leading: const Icon(Icons.computer, size: 18),
                      title: Text(_peerLabel(p)),
                      trailing: Text(formatID(p.id)),
                      onTap: () => onPick(p),
                    ))
                .toList(),
          ),
  );
}

class OryxEquipmentPage extends StatefulWidget {
  const OryxEquipmentPage({Key? key}) : super(key: key);

  @override
  State<OryxEquipmentPage> createState() => _OryxEquipmentPageState();
}

class _OryxEquipmentPageState extends State<OryxEquipmentPage>
    with AutomaticKeepAliveClientMixin {
  List<OryxEquipment> _list = [];
  String? _selectedId;
  String _search = '';

  @override
  bool get wantKeepAlive => true;

  @override
  void initState() {
    super.initState();
    _list = OryxEquipmentStore.load();
    oryxTunnels.addListener(_onTunnels);
    if (_list.isNotEmpty) _selectedId = _list.first.id;
    oryxPendingEquipmentPeer.addListener(_onPendingPeer);
    // 탭이 방금 열린 경우: 첫 화면을 그린 뒤 처리한다.
    WidgetsBinding.instance.addPostFrameCallback((_) => _onPendingPeer());
    oryxShownEquipment.addListener(_onShownEquipment);
    WidgetsBinding.instance.addPostFrameCallback((_) => _onShownEquipment());
  }

  @override
  void dispose() {
    oryxPendingEquipmentPeer.removeListener(_onPendingPeer);
    oryxShownEquipment.removeListener(_onShownEquipment);
    oryxTunnels.removeListener(_onTunnels);
    super.dispose();
  }

  void _onTunnels() => setState(() {});

  void _onShownEquipment() {
    final e = oryxShownEquipment.value;
    if (e == null || !mounted) return;
    oryxShownEquipment.value = null;
    final i = _list.indexWhere((x) => x.id == e.id);
    setState(() {
      i < 0 ? _list.add(e) : _list[i] = e;
      _selectedId = e.id;
      _search = '';
    });
    if (_addDeviceWhenShown) {
      _addDeviceWhenShown = false;
      _editDevice(context, e, null);
    }
  }

  void _onPendingPeer() {
    final p = oryxPendingEquipmentPeer.value;
    if (p == null || !mounted) return;
    oryxPendingEquipmentPeer.value = null;
    _editEquipment(context, null,
        presetPeer: formatID(p.id), presetName: _peerLabel(p));
  }

  OryxEquipment? get _selected =>
      _list.firstWhereOrNull((e) => e.id == _selectedId);

  Future<void> _save() async {
    await OryxEquipmentStore.save(_list);
    setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    return Container(
      color: Theme.of(context).scaffoldBackgroundColor,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(width: 250, child: _buildList(context)),
          VerticalDivider(width: 1, color: Theme.of(context).dividerColor),
          Expanded(
            child: _selected == null
                ? _buildEmpty(context)
                : _buildDetail(context, _selected!),
          ),
        ],
      ),
    );
  }

  Widget _buildList(BuildContext context) {
    final q = _search.trim().toLowerCase();
    final items = _list
        .where((e) =>
            q.isEmpty ||
            e.customer.toLowerCase().contains(q) ||
            e.name.toLowerCase().contains(q))
        .toList();
    final groups = <String, List<OryxEquipment>>{};
    for (final e in items) {
      groups.putIfAbsent(e.customer, () => []).add(e);
    }
    final muted = Theme.of(context).textTheme.bodySmall?.color;
    return Container(
      color: Theme.of(context).colorScheme.background,
      padding: const EdgeInsets.all(12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            decoration: InputDecoration(
              isDense: true,
              prefixIcon: const Icon(Icons.search, size: 18),
              hintText: translate('oryx-search-equipment'),
              border: const OutlineInputBorder(),
            ),
            onChanged: (v) => setState(() => _search = v),
          ),
          const SizedBox(height: 10),
          Expanded(
            child: ListView(
              children: [
                for (final g in groups.entries) ...[
                  Padding(
                    padding: const EdgeInsets.only(top: 8, bottom: 4, left: 4),
                    child: Text(g.key.isEmpty ? '-' : g.key,
                        style: TextStyle(
                            fontSize: 12,
                            fontWeight: FontWeight.bold,
                            color: muted)),
                  ),
                  for (final e in g.value)
                    _equipmentTile(context, e),
                ],
              ],
            ),
          ),
          const SizedBox(height: 8),
          OutlinedButton.icon(
            icon: const Icon(Icons.add),
            label: Text(translate('oryx-add-equipment')),
            onPressed: () => _editEquipment(context, null),
          ),
        ],
      ),
    );
  }

  Widget _equipmentTile(BuildContext context, OryxEquipment e) {
    final selected = e.id == _selectedId;
    return Padding(
      padding: const EdgeInsets.only(bottom: 4),
      child: Material(
        color: selected ? MyTheme.accent : Colors.transparent,
        borderRadius: BorderRadius.circular(8),
        child: InkWell(
          borderRadius: BorderRadius.circular(8),
          onTap: () => setState(() => _selectedId = e.id),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
            child: Row(children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(e.name,
                        style: TextStyle(
                            fontSize: 14,
                            fontWeight: FontWeight.w500,
                            color: selected ? Colors.white : null)),
                    Text(
                        '${translate('oryx-devices')} ${e.devices.length} · ${e.peerId}',
                        style: TextStyle(
                            fontSize: 12,
                            color: selected ? Colors.white70 : null)),
                  ],
                ),
              ),
              if (oryxTunnels.of(e.id) != null)
                _tunnelMark(oryxTunnels.of(e.id)!.state,
                    color: selected ? Colors.white : null),
            ]),
          ),
        ),
      ),
    );
  }

  /// 통신 중이면 도는 표시, 아니면 점(열림은 초록, 오류는 빨강).
  Widget _tunnelMark(OryxTunnelState s, {Color? color}) {
    if (s == OryxTunnelState.busy) {
      return SizedBox(
          width: 14,
          height: 14,
          child: CircularProgressIndicator(
              strokeWidth: 2, color: color ?? MyTheme.accent));
    }
    return Icon(Icons.circle,
        size: 10,
        color: s == OryxTunnelState.error ? Colors.red : Colors.green);
  }

  Widget _tunnelStatus(BuildContext context, OryxTunnel t) {
    final s = t.state;
    final color = s == OryxTunnelState.error ? Colors.red : Colors.green;
    return Container(
      margin: const EdgeInsets.only(bottom: 16),
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
          color: color.withOpacity(0.08),
          border: Border.all(color: color.withOpacity(0.5)),
          borderRadius: BorderRadius.circular(10)),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            child: Row(children: [
              SizedBox(width: 14, child: Center(child: _tunnelMark(s))),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(translate('oryx-tunnel-${s.name}'),
                        style: const TextStyle(
                            fontSize: 14, fontWeight: FontWeight.bold)),
                    Text(
                        s == OryxTunnelState.error
                            ? _tunnelError(t.error)
                            : translate('oryx-tunnel-tip'),
                        style: const TextStyle(fontSize: 12)),
                  ],
                ),
              ),
            ]),
          ),
          SizedBox(
            height: 4,
            child: s == OryxTunnelState.busy
                ? const LinearProgressIndicator(
                    color: Colors.green, backgroundColor: Colors.transparent)
                : null,
          ),
        ],
      ),
    );
  }

  /// 가상 랜카드 켜기·끄기. 포트 하나로는 되지 않는 프로그램(M2I 전송 등)이 기기의 원래 IP로 붙는다.
  Widget _virtualLan(OryxTunnel t) {
    final state =
        oryxTunnels.lanOwner == t.equipmentId ? oryxTunnels.lanState : '';
    final on = state == 'on' || state == 'starting';
    final detail = oryxTunnels.lanDetail;
    final text = translate('oryx-vlan-${state.isEmpty ? 'tip' : state}')
        .replaceFirst('{}', t.lan.keys.join(', '));
    return Padding(
      padding: const EdgeInsets.only(bottom: 16),
      child: SwitchListTile(
        shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(10),
            side: BorderSide(
                color: state == 'on'
                    ? Colors.green
                    : Colors.grey.withOpacity(0.5))),
        value: on,
        title: Text(translate('oryx-vlan'),
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.bold)),
        subtitle: Text(
            state == 'failed' && detail.isNotEmpty
                ? '$text\n${translate(detail)}'
                : text,
            style: TextStyle(
                fontSize: 12, color: state == 'failed' ? Colors.red : null)),
        onChanged: (v) => oryxTunnels.setLan(v ? t : null),
      ),
    );
  }

  /// 기기 이름 아래에 보여 줄 접속 주소. 통로가 열려 있을 때만 나온다.
  Widget _deviceEntry(OryxTunnel t, OryxDevice d) {
    final addr = '${d.entry}:${d.port}';
    if (!t.entries.containsKey(addr)) {
      return Text(translate('oryx-tunnel-not-open'),
          style: const TextStyle(fontSize: 12));
    }
    return InkWell(
      onTap: () {
        Clipboard.setData(ClipboardData(text: d.entry));
        showToast(translate('Copied'));
      },
      child: Row(mainAxisSize: MainAxisSize.min, children: [
        Text(d.entry,
            style: TextStyle(
                fontSize: 16,
                fontWeight: FontWeight.bold,
                color: MyTheme.accent)),
        const SizedBox(width: 4),
        const Icon(Icons.copy, size: 14),
        const SizedBox(width: 6),
        if (t.isBusy(addr)) _tunnelMark(OryxTunnelState.busy),
      ]),
    );
  }

  Widget _buildEmpty(BuildContext context) {
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.lan_outlined, size: 48),
          const SizedBox(height: 12),
          Text(translate('oryx-equipment-empty'),
              textAlign: TextAlign.center),
          const SizedBox(height: 12),
          ElevatedButton.icon(
            icon: const Icon(Icons.add),
            label: Text(translate('oryx-add-equipment')),
            onPressed: () => _editEquipment(context, null),
          ),
        ],
      ),
    );
  }

  Widget _buildDetail(BuildContext context, OryxEquipment e) {
    final muted = Theme.of(context).textTheme.bodySmall?.color;
    final border = Theme.of(context).dividerColor;
    final tunnel = oryxTunnels.of(e.id);
    Widget header(String t, {int flex = 1}) => Expanded(
        flex: flex,
        child: Text(t,
            style: TextStyle(
                fontSize: 12, fontWeight: FontWeight.bold, color: muted)));
    return ListView(
      padding: const EdgeInsets.all(20),
      children: [
        Wrap(
          spacing: 16,
          runSpacing: 12,
          crossAxisAlignment: WrapCrossAlignment.center,
          alignment: WrapAlignment.spaceBetween,
          children: [
            ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 420),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(e.customer, style: TextStyle(fontSize: 13, color: muted)),
                  Text(e.name,
                      style: const TextStyle(
                          fontSize: 24, fontWeight: FontWeight.bold)),
                  const SizedBox(height: 4),
                  Text('${translate('oryx-field-pc')}: ${e.peerId}',
                      style: const TextStyle(fontSize: 14)),
                ],
              ),
            ),
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                TextButton(
                  onPressed: () => _editEquipment(context, e),
                  child: Text(translate('Edit')),
                ),
                const SizedBox(width: 8),
                SizedBox(
                  height: 48,
                  child: tunnel != null
                      ? OutlinedButton.icon(
                          icon: const Icon(Icons.link_off),
                          label: Text(translate('oryx-disconnect-equipment'),
                              style: const TextStyle(
                                  fontSize: 16, fontWeight: FontWeight.bold)),
                          onPressed: () => oryxTunnels.close(e.id),
                        )
                      : ElevatedButton.icon(
                          icon: const Icon(Icons.link),
                          label: Text(translate('oryx-connect-equipment'),
                              style: const TextStyle(
                                  fontSize: 16, fontWeight: FontWeight.bold)),
                          onPressed: e.devices.isEmpty || e.peerId.isEmpty
                              ? null
                              : () => oryxConnectEquipment(e),
                        ),
                ),
              ],
            ),
          ],
        ),
        const SizedBox(height: 16),
        if (tunnel != null) _tunnelStatus(context, tunnel),
        if (tunnel != null && tunnel.lan.isNotEmpty) _virtualLan(tunnel),
        Container(
          decoration: BoxDecoration(
              border: Border.all(color: border),
              borderRadius: BorderRadius.circular(10)),
          child: Column(
            children: [
              Padding(
                padding:
                    const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                child: Row(children: [
                  header(translate('oryx-device'), flex: 3),
                  header(translate('oryx-device-type'), flex: 4),
                  header('IP', flex: 3),
                  header(translate('Port'), flex: 2),
                  const SizedBox(width: 72),
                ]),
              ),
              for (final d in e.devices)
                Container(
                  decoration: BoxDecoration(
                      border: Border(top: BorderSide(color: border))),
                  padding:
                      const EdgeInsets.symmetric(horizontal: 14, vertical: 6),
                  child: Row(children: [
                    Expanded(
                        flex: 3,
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(d.name,
                                style: const TextStyle(
                                    fontWeight: FontWeight.w500)),
                            if (tunnel != null) _deviceEntry(tunnel, d),
                            if (oryxIsVnc(d))
                              TextButton.icon(
                                style: TextButton.styleFrom(
                                    padding: EdgeInsets.zero),
                                icon: const Icon(Icons.monitor, size: 18),
                                label: Text(translate('oryx-vnc-open')),
                                onPressed: e.peerId.isEmpty
                                    ? null
                                    : () => oryxOpenVnc(e, d),
                              ),
                          ],
                        )),
                    Expanded(
                        flex: 4,
                        child: Text(
                            '${translate(oryxDeviceType(d.type).label)} · ${translate(oryxDeviceType(d.type).program)}',
                            softWrap: true)),
                    Expanded(flex: 3, child: Text(d.ip)),
                    Expanded(
                        flex: 2,
                        child: Text(d.port > 0 ? '${d.port}' : '-')),
                    SizedBox(
                      width: 72,
                      child: Row(
                        mainAxisAlignment: MainAxisAlignment.end,
                        children: [
                          IconButton(
                            tooltip: translate('Edit'),
                            icon: const Icon(Icons.edit_outlined, size: 18),
                            onPressed: () => _editDevice(context, e, d),
                          ),
                        ],
                      ),
                    ),
                  ]),
                ),
              Container(
                width: double.infinity,
                decoration: BoxDecoration(
                    border: Border(top: BorderSide(color: border))),
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
                alignment: Alignment.centerLeft,
                child: TextButton.icon(
                  icon: const Icon(Icons.add, size: 18),
                  label: Text(translate('oryx-add-device')),
                  onPressed: () => _editDevice(context, e, null),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 16),
        Container(
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
              border: Border.all(color: border),
              borderRadius: BorderRadius.circular(10)),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(translate('oryx-equipment-memo'),
                  style: TextStyle(
                      fontSize: 13, fontWeight: FontWeight.bold, color: muted)),
              const SizedBox(height: 6),
              Text(e.memo.isEmpty ? '-' : e.memo,
                  style: const TextStyle(height: 1.5)),
            ],
          ),
        ),
        const SizedBox(height: 12),
        Text(translate('oryx-connect-equipment-tip'),
            style: TextStyle(fontSize: 13, color: muted, height: 1.5)),
      ],
    );
  }

  Future<void> _editEquipment(BuildContext context, OryxEquipment? e,
      {String? presetPeer, String? presetName}) async {
    final customer = TextEditingController(text: e?.customer ?? '');
    final name = TextEditingController(text: e?.name ?? presetName ?? '');
    final peer = TextEditingController(text: e?.peerId ?? presetPeer ?? '');
    final memo = TextEditingController(text: e?.memo ?? '');
    // 최근 접속 PC 목록을 창 안에 펼쳐 보이는지(펼침 메뉴는 이 창 뒤에 그려진다).
    bool showRecent = false;
    final result = await gFFI.dialogManager.show<String>(
      (setState, close, context) {
        Widget field(String label, TextEditingController c,
                {int lines = 1,
                String? hint,
                List<TextInputFormatter>? formatters}) =>
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: TextField(
                controller: c,
                maxLines: lines,
                inputFormatters: formatters,
                decoration: InputDecoration(
                  labelText: translate(label),
                  hintText: hint,
                  border: const OutlineInputBorder(),
                ),
              ),
            );
        return CustomAlertDialog(
          title: Text(translate(
              e == null ? 'oryx-add-equipment' : 'oryx-edit-equipment')),
          contentBoxConstraints:
              const BoxConstraints(minWidth: 760, maxWidth: 760),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              field('oryx-customer', customer, hint: 'OO제약 1공장'),
              field('oryx-equipment-name', name, hint: '충전기 1호기'),
              // PC 이름을 넣어 'ID가 존재하지 않습니다'가 나지 않도록 숫자 ID만 받는다.
              Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Expanded(
                  child: field('oryx-field-pc-id', peer,
                      hint: '158 095 120',
                      formatters: [
                        FilteringTextInputFormatter.allow(RegExp(r'[0-9 ]'))
                      ]),
                ),
                const SizedBox(width: 8),
                // Oryx: 최근 접속한 PC에서 골라 ID를 채운다(입력 칸과 같은 높이·테두리의 네모 버튼).
                Tooltip(
                  message: translate('oryx-pick-recent-pc'),
                  child: SizedBox(
                    width: 48,
                    height: 48,
                    child: OutlinedButton(
                      style: OutlinedButton.styleFrom(
                        padding: EdgeInsets.zero,
                        shape: RoundedRectangleBorder(
                            borderRadius: BorderRadius.circular(4)),
                      ),
                      onPressed: () => setState(() => showRecent = !showRecent),
                      child: Icon(
                          showRecent ? Icons.expand_less : Icons.history,
                          size: 20),
                    ),
                  ),
                ),
              ]),
              if (showRecent)
                _recentPeerList((p) => setState(() {
                      peer.text = formatID(p.id);
                      if (name.text.trim().isEmpty) name.text = _peerLabel(p);
                      showRecent = false;
                    })),
              field('oryx-equipment-memo', memo, lines: 3),
            ],
          ),
          actions: [
            if (e != null)
              dialogButton('Delete',
                  onPressed: () => close('delete'), isOutline: true),
            dialogButton('Cancel', onPressed: () => close(), isOutline: true),
            dialogButton('Save', onPressed: () => close('save')),
          ],
          onCancel: () => close(),
        );
      },
    );
    if (result == 'delete' && e != null) {
      oryxTunnels.close(e.id);
      _list.removeWhere((x) => x.id == e.id);
      _selectedId = _list.isEmpty ? null : _list.first.id;
      await _save();
    } else if (result == 'save') {
      if (name.text.trim().isEmpty) return;
      if (e == null) {
        final n = OryxEquipment(_newId(), customer.text.trim(),
            name.text.trim(), peer.text.trim(), memo.text.trim(), []);
        _list.add(n);
        _selectedId = n.id;
      } else {
        e.customer = customer.text.trim();
        e.name = name.text.trim();
        e.peerId = peer.text.trim();
        e.memo = memo.text.trim();
      }
      await _save();
    }
  }

  Future<void> _editDevice(
      BuildContext context, OryxEquipment e, OryxDevice? d) async {
    final name = TextEditingController(text: d?.name ?? '');
    final ip = TextEditingController(text: d?.ip ?? '');
    final port = TextEditingController(text: d != null && d.port > 0 ? '${d.port}' : '');
    String type = d?.type ?? kOryxDeviceTypes.first.key;
    if (d == null) port.text = '${kOryxDeviceTypes.first.port}';
    final result = await gFFI.dialogManager.show<String>(
      (setState, close, context) {
        Widget typeButton(OryxDeviceType t) {
          final sel = t.key == type;
          return OutlinedButton(
            style: OutlinedButton.styleFrom(
              side: BorderSide(
                  color: sel ? MyTheme.accent : Colors.grey, width: sel ? 2 : 1),
              backgroundColor: sel ? MyTheme.accent.withOpacity(0.08) : null,
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 10),
              alignment: Alignment.centerLeft,
            ),
            onPressed: () => setState(() {
              type = t.key;
              port.text = t.port > 0 ? '${t.port}' : '';
            }),
            // 칸이 좁아져도 글자가 겹치지 않게 이름은 줄이고 설명은 한 줄로 자른다.
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                FittedBox(
                  fit: BoxFit.scaleDown,
                  child: Text(translate(t.label),
                      maxLines: 1,
                      style: const TextStyle(fontWeight: FontWeight.bold)),
                ),
                Text(
                    '${translate(t.program)}${t.port > 0 ? ' · ${t.port}' : ''}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 12)),
              ],
            ),
          );
        }

        return CustomAlertDialog(
          title: Text('${e.name} · ${translate(
              d == null ? 'oryx-add-device' : 'oryx-edit-device')}'),
          // 고른 종류에 따라 안내문이 붙었다 빠져도 창 너비가 바뀌지 않게 고정한다.
          contentBoxConstraints:
              const BoxConstraints(minWidth: 520, maxWidth: 520),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              TextField(
                controller: name,
                decoration: InputDecoration(
                    labelText: translate('oryx-device-name'),
                    hintText: 'PLC',
                    border: const OutlineInputBorder()),
              ),
              const SizedBox(height: 12),
              Text(translate('oryx-device-type-tip'),
                  style: const TextStyle(fontSize: 13)),
              const SizedBox(height: 6),
              GridView.count(
                crossAxisCount: 3,
                shrinkWrap: true,
                mainAxisSpacing: 8,
                crossAxisSpacing: 8,
                childAspectRatio: 2.4,
                physics: const NeverScrollableScrollPhysics(),
                children: kOryxDeviceTypes.map(typeButton).toList(),
              ),
              const SizedBox(height: 12),
              Row(children: [
                Expanded(
                  flex: 2,
                  child: TextField(
                    controller: ip,
                    decoration: InputDecoration(
                        labelText: translate('oryx-device-ip'),
                        hintText: '192.168.1.210',
                        border: const OutlineInputBorder()),
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: TextField(
                    controller: port,
                    keyboardType: TextInputType.number,
                    inputFormatters: [FilteringTextInputFormatter.digitsOnly],
                    decoration: InputDecoration(
                        labelText: translate('Port'),
                        border: const OutlineInputBorder()),
                  ),
                ),
              ]),
              if (type == 'm2i-top' || type == 'm2i-top-pc') ...[
                const SizedBox(height: 10),
                Text(translate('oryx-m2i-transfer-tip'),
                    style: const TextStyle(fontSize: 12)),
              ],
              if (type == 'm2i-top-pc') ...[
                const SizedBox(height: 6),
                Text(translate('oryx-top-pc-tip'),
                    style: const TextStyle(fontSize: 12)),
              ],
            ],
          ),
          actions: [
            if (d != null)
              dialogButton('Delete',
                  onPressed: () => close('delete'), isOutline: true),
            dialogButton('Cancel', onPressed: () => close(), isOutline: true),
            dialogButton('Save', onPressed: () => close('save')),
          ],
          onCancel: () => close(),
        );
      },
    );
    if (result == 'delete' && d != null) {
      e.devices.remove(d);
      await _save();
    } else if (result == 'save') {
      final p = int.tryParse(port.text) ?? 0;
      if (name.text.trim().isEmpty || ip.text.trim().isEmpty) return;
      if (d == null) {
        final n = OryxDevice(
            name.text.trim(), type, ip.text.trim(), p, e.nextSlot());
        e.devices.add(n);
        if (p > 0) oryxTunnels.addRule(e.id, [n.code, n.ip, n.port]);
      } else {
        d.name = name.text.trim();
        d.type = type;
        d.ip = ip.text.trim();
        d.port = p;
      }
      await _save();
    }
  }
}
