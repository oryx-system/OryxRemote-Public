// Oryx Remote: 장비 터널을 거쳐 HMI 화면(VNC)을 보는 탭

import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/desktop/widgets/tabbar_widget.dart';
import 'package:flutter_hbb/models/oryx_tunnel_model.dart';
import 'package:flutter_hbb/models/oryx_vnc_client.dart';
import 'package:get/get.dart';

import 'desktop_tab_page.dart';
import 'oryx_equipment_page.dart';

/// 예전에 '기타'로 저장해 둔 VNC 기기에도 버튼이 나오게 한다.
bool oryxIsVnc(OryxDevice d) =>
    d.type == 'vnc' ||
    d.type == 'other' && (d.port == 5912 || d.port >= 5900 && d.port < 5910);

/// 탭을 연 뒤에 주소를 고친 기기를 찾는다. 같은 IP에 VNC 기기가 여럿일 수 있으니 확실할 때만 돌려준다.
/// 다른 기기에 붙으면 엉뚱한 HMI를 누르게 된다.
OryxDevice? oryxVncSameDevice(List<OryxDevice> devices, OryxDevice old) {
  final same = devices
      .firstWhereOrNull((d) => d.code == old.code && d.ip == old.ip);
  if (same != null) return same;
  final named = devices.where((d) => d.name == old.name && oryxIsVnc(d));
  return named.length == 1 ? named.first : null;
}

/// HMI 화면 탭을 연다. 닫힌 터널은 탭이 연다.
void oryxOpenVnc(OryxEquipment e, OryxDevice d) {
  final key = 'oryx-vnc-${e.id}-${d.entry}:${d.port}-${d.ip}';
  Get.find<DesktopTabController>().add(TabInfo(
      key: key,
      label: '${e.name} ${d.name}',
      selectedIcon: Icons.monitor,
      unselectedIcon: Icons.monitor_outlined,
      page: OryxVncPage(key: ValueKey(key), equipment: e, device: d)));
}

// 오릭스를 끌 때까지만 기억한다. 파일에는 남기지 않는다.
final _passwords = <Key?, String>{};

class OryxVncPage extends StatefulWidget {
  final OryxEquipment equipment;
  final OryxDevice device;
  const OryxVncPage({Key? key, required this.equipment, required this.device})
      : super(key: key);

  @override
  State<OryxVncPage> createState() => _OryxVncPageState();
}

class _OryxVncPageState extends State<OryxVncPage>
    with AutomaticKeepAliveClientMixin {
  OryxVncClient? _client;
  bool _viewOnly = false;
  bool _noEntry = false;
  final _password = TextEditingController();
  late OryxEquipment _equipment = widget.equipment;
  late OryxDevice _device = widget.device;

  @override
  bool get wantKeepAlive => true;

  @override
  void initState() {
    super.initState();
    oryxTunnels.addListener(_changed);
    _connect();
  }

  @override
  void dispose() {
    oryxTunnels.removeListener(_changed);
    _client?.dispose();
    _password.dispose();
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  void _connect() {
    _client?.dispose();
    _noEntry = false;
    _reload();
    oryxTunnels.of(widget.equipment.id)?.error = '';
    final c = _client = OryxVncClient()..addListener(_changed);
    c.run(_open, password: _passwords[widget.key] ?? '');
    _changed();
  }

  void _reload() {
    final e = OryxEquipmentStore.load()
        .firstWhereOrNull((e) => e.id == widget.equipment.id);
    final d = e == null ? null : oryxVncSameDevice(e.devices, _device);
    if (e == null || d == null) return;
    _equipment = e;
    _device = d;
  }

  /// 입구가 정말 이 터널의 것일 때만 붙는다. 이 PC에서 도는 다른 VNC에 붙으면 안 된다.
  Future<Socket> _open() async {
    final d = _device;
    var t = oryxTunnels.of(_equipment.id);
    // 다시 열면 붙어 있던 다른 프로그램(PLC 등)이 끊기므로 아무도 안 쓸 때만 연다.
    if (t == null || !t.leadsTo(d.code, d.ip) && !t.inUse) {
      await oryxConnectEquipment(_equipment);
      t = oryxTunnels.of(_equipment.id);
    }
    for (var i = 0; i < 50 && t != null && t.leadsTo(d.code, d.ip); i++) {
      if (t.entries.containsKey('${d.entry}:${d.port}')) {
        return Socket.connect(d.entry, d.port,
            timeout: const Duration(seconds: 5));
      }
      await Future.delayed(const Duration(milliseconds: 200));
      t = oryxTunnels.of(_equipment.id);
    }
    _noEntry = true;
    throw const SocketException('tunnel entry is not open');
  }

  void _submitPassword() {
    if (_password.text.isEmpty) return;
    _passwords[widget.key] = _password.text;
    _password.clear();
    _connect();
  }

  String _failText(OryxVncClient c) {
    if (_noEntry) return translate('oryx-vnc-no-entry');
    final t = oryxTunnels.of(widget.equipment.id);
    if (c.fail == OryxVncFail.closed || c.fail == OryxVncFail.lost) {
      final reason = t == null ? '' : oryxTunnelErrorText(t);
      if (reason.isNotEmpty) return reason;
    }
    final text = translate('oryx-vnc-${c.fail?.name}');
    return c.detail.isEmpty ? text : '$text\n(${c.detail})';
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    final c = _client!;
    return Container(
      color: Theme.of(context).scaffoldBackgroundColor,
      child: Column(children: [
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 4),
          child: Row(children: [
            Expanded(
              child: Text('${_device.name}  ${_device.ip}:${_device.port}',
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontWeight: FontWeight.w500)),
            ),
            Tooltip(
              message: translate('oryx-vnc-view-only-tip'),
              child: Row(children: [
                Text(translate('oryx-vnc-view-only')),
                Switch(
                    value: _viewOnly,
                    onChanged: (v) => setState(() => _viewOnly = v)),
              ]),
            ),
            TextButton.icon(
                icon: const Icon(Icons.refresh, size: 18),
                label: Text(translate('oryx-vnc-retry')),
                onPressed: _connect),
          ]),
        ),
        Expanded(child: _buildBody(context, c)),
      ]),
    );
  }

  Widget _buildBody(BuildContext context, OryxVncClient c) {
    switch (c.state) {
      case OryxVncState.connected:
        return OryxVncView(
            key: ObjectKey(c), client: c, viewOnly: _viewOnly);
      case OryxVncState.connecting:
        return _center([
          const CircularProgressIndicator(),
          const SizedBox(height: 16),
          Text(translate('oryx-vnc-connecting')),
        ]);
      case OryxVncState.password:
        return _center([
          if (c.wrongPassword)
            Text(translate('oryx-vnc-wrong-password'),
                style: const TextStyle(color: Colors.red)),
          const SizedBox(height: 8),
          Text(translate('oryx-vnc-password-tip'), textAlign: TextAlign.center),
          const SizedBox(height: 12),
          TextField(
            controller: _password,
            autofocus: true,
            obscureText: true,
            decoration: InputDecoration(
                labelText: translate('Password'),
                border: const OutlineInputBorder()),
            onSubmitted: (_) => _submitPassword(),
          ),
          const SizedBox(height: 12),
          ElevatedButton(
              onPressed: _submitPassword, child: Text(translate('OK'))),
        ]);
      case OryxVncState.failed:
        return _center([
          const Icon(Icons.desktop_access_disabled, size: 48),
          const SizedBox(height: 12),
          Text(_failText(c),
              textAlign: TextAlign.center,
              style: const TextStyle(fontSize: 15, height: 1.5)),
          const SizedBox(height: 16),
          Row(mainAxisAlignment: MainAxisAlignment.center, children: [
            ElevatedButton(
                onPressed: _connect, child: Text(translate('oryx-vnc-retry'))),
            const SizedBox(width: 12),
            OutlinedButton(
                onPressed: oryxOpenEquipmentTab,
                child: Text(translate('oryx-tunnel-edit'))),
          ]),
        ]);
    }
  }

  Widget _center(List<Widget> children) => Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 460),
          child: Column(mainAxisSize: MainAxisSize.min, children: children),
        ),
      );
}

/// 받은 화면을 창에 맞춰 그리고, 누른 곳을 HMI 좌표로 바꿔 보낸다.
class OryxVncView extends StatefulWidget {
  final OryxVncClient client;
  final bool viewOnly;
  const OryxVncView({Key? key, required this.client, this.viewOnly = false})
      : super(key: key);

  @override
  State<OryxVncView> createState() => _OryxVncViewState();
}

class _OryxVncViewState extends State<OryxVncView> {
  final _focus = FocusNode();
  ui.Image? _image;
  Offset _last = Offset.zero;

  OryxVncClient get _c => widget.client;

  @override
  void initState() {
    super.initState();
    _c.onFrame = _onFrame;
  }

  @override
  void didUpdateWidget(OryxVncView old) {
    super.didUpdateWidget(old);
    if (widget.viewOnly && !old.viewOnly) _releaseAll();
  }

  @override
  void dispose() {
    _c.onFrame = null;
    _image?.dispose();
    _focus.dispose();
    super.dispose();
  }

  Future<void> _onFrame() async {
    final done = Completer<ui.Image>();
    ui.decodeImageFromPixels(_c.pixels, _c.width, _c.height,
        ui.PixelFormat.bgra8888, done.complete);
    final image = await done.future;
    if (!mounted) {
      image.dispose();
      return;
    }
    final old = _image;
    setState(() => _image = image);
    old?.dispose();
  }

  /// 누르고 있는 동안만 움직이는 버튼(조그)이 눌린 채 남지 않게 한다.
  void _releaseAll() {
    if (_c.pressed) _c.pointer(_last.dx.floor(), _last.dy.floor(), 0);
    _c.releaseKeys();
  }

  void _pointer(PointerEvent e, Size size, [int? buttons]) {
    if (widget.viewOnly) return;
    _last = Offset(e.localPosition.dx * _c.width / size.width,
        e.localPosition.dy * _c.height / size.height);
    _c.pointer(
        _last.dx.floor(), _last.dy.floor(), buttons ?? _mask(e.buttons));
  }

  int _mask(int b) =>
      (b & kPrimaryButton != 0 ? 1 : 0) |
      (b & kMiddleMouseButton != 0 ? 2 : 0) |
      (b & kSecondaryButton != 0 ? 4 : 0);

  @override
  Widget build(BuildContext context) {
    final image = _image;
    if (image == null) return const Center(child: CircularProgressIndicator());
    return Focus(
      focusNode: _focus,
      autofocus: true,
      onFocusChange: (has) {
        if (!has) _releaseAll();
      },
      onKeyEvent: (_, e) => !widget.viewOnly && _c.key(e)
          ? KeyEventResult.handled
          : KeyEventResult.ignored,
      child: Center(
        child: AspectRatio(
          aspectRatio: image.width / image.height,
          child: LayoutBuilder(builder: (context, constraints) {
            final size = constraints.biggest;
            return Listener(
              onPointerDown: (e) {
                _focus.requestFocus();
                _pointer(e, size);
              },
              onPointerMove: (e) => _pointer(e, size),
              onPointerHover: (e) => _pointer(e, size),
              onPointerUp: (e) => _pointer(e, size),
              onPointerCancel: (e) => _releaseAll(),
              onPointerSignal: (e) {
                if (e is! PointerScrollEvent || e.scrollDelta.dy == 0) return;
                _pointer(e, size, e.scrollDelta.dy < 0 ? 8 : 16);
                _pointer(e, size, 0);
              },
              child: RawImage(
                  image: image,
                  fit: BoxFit.fill,
                  filterQuality: FilterQuality.medium),
            );
          }),
        ),
      ),
    );
  }
}
