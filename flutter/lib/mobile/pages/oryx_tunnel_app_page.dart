import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';
import 'package:url_launcher/url_launcher_string.dart';

import '../../common.dart';
import '../../models/platform_model.dart';
import '../../models/server_model.dart';
import '../widgets/oryx_adaptive.dart';
import '../widgets/oryx_dnd_permission_row.dart';
import 'server_page.dart';

/// 터널 전용 앱(Oryx Tunnel)으로 빌드했는가. app/build.gradle의 ORYX_TUNNEL_APP=Y와 함께 쓴다.
const kOryxTunnelApp = bool.fromEnvironment('ORYX_TUNNEL_APP');

const _channel = MethodChannel('mChannel');
const _version = String.fromEnvironment('ORYX_TUNNEL_VERSION');
const _sourceUrl = 'https://github.com/oryx-system/OryxRemote-Public';
const _privacyUrl = 'https://oryxdatasafe.co.kr/oryx-tunnel/privacy';
const _networkKeys = {
  'wifi': 'oryx-tn-wifi',
  'ethernet': 'oryx-tn-ethernet',
  'cellular': 'oryx-tn-cellular',
};

String _networkName(String kind) =>
    translate(_networkKeys[kind] ?? 'oryx-tn-other');

/// 이 앱에는 언어 설정 화면이 없으므로 휴대폰 언어를 따른다. 번역은 한국어와 영어만 있다.
Future<void> setOryxTunnelLanguage() => bind.mainSetLocalOption(
    key: 'lang', value: localeName.startsWith('ko') ? 'ko' : 'en');

/// 터널 전용 앱의 화면은 이것 하나다: 켜기, ID·코드, 현장 연결 상태, 장비 연결 확인.
class OryxTunnelAppPage extends StatefulWidget {
  const OryxTunnelAppPage({Key? key}) : super(key: key);

  @override
  State<OryxTunnelAppPage> createState() => _OryxTunnelAppPageState();
}

class _OryxTunnelAppPageState extends State<OryxTunnelAppPage> {
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    gFFI.invokeMethod('check_service');
    _timer = periodic_immediate(const Duration(seconds: 3), () async {
      await gFFI.serverModel.fetchID();
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _start() async {
    await gFFI.serverModel.checkRequestNotificationPermission();
    await gFFI.serverModel.startService();
  }

  Future<void> _stop() async {
    final ok = await gFFI.dialogManager
        .show<bool>((setState, close, context) => CustomAlertDialog(
              title: Text(translate('oryx-tn-stop')),
              content: Text(translate('oryx-tn-stop-confirm')),
              actions: [
                dialogButton('Cancel', onPressed: close, isOutline: true),
                dialogButton('OK', onPressed: () => close(true)),
              ],
              onSubmit: () => close(true),
              onCancel: close,
            ));
    if (ok == true) await gFFI.serverModel.stopService();
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      // 로고가 남색이라 어두운 테마에서도 맨 위는 흰 바탕으로 둔다.
      appBar: AppBar(
        backgroundColor: Colors.white,
        surfaceTintColor: Colors.white,
        systemOverlayStyle: SystemUiOverlayStyle.dark,
        centerTitle: true,
        toolbarHeight: 68,
        title: Image.asset('assets/oryx_datasafe_logo.png',
            height: 48, semanticLabel: 'Oryx DataSafe'),
        bottom: const PreferredSize(
          preferredSize: Size.fromHeight(36),
          child: Padding(
            padding: EdgeInsets.only(bottom: 10),
            child: Text(
              'Oryx Remote Tunnel',
              style: TextStyle(
                  color: Color(0xFF17324F),
                  fontSize: 18,
                  fontWeight: FontWeight.w600),
            ),
          ),
        ),
      ),
      body: OryxContentWidth(
        child: ChangeNotifierProvider.value(
          value: gFFI.serverModel,
          child: Consumer<ServerModel>(
            builder: (context, model, child) => SingleChildScrollView(
              controller: gFFI.serverModel.controller,
              child: Column(children: [
                if (model.isStart) ServerInfo(),
                const ConnectionManager(),
                PaddingCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Text(translate('oryx-tn-off-tip')),
                      const SizedBox(height: 12),
                      model.isStart
                          ? OutlinedButton.icon(
                              icon: const Icon(Icons.stop),
                              onPressed: _stop,
                              label: Text(translate('oryx-tn-stop')))
                          : ElevatedButton.icon(
                              icon: const Icon(Icons.play_arrow),
                              onPressed: _start,
                              label: Text(translate('oryx-tn-start'))),
                      const OryxDndPermissionRow(),
                    ],
                  ),
                ),
                const OryxTunnelNetworkCard(),
                const OryxTunnelTestCard(),
                TextButton(
                  onPressed: () => launchUrlString(_privacyUrl,
                      mode: LaunchMode.externalApplication),
                  child: Text(translate('Privacy Statement')),
                ),
                TextButton(
                  onPressed: () => launchUrlString(_sourceUrl,
                      mode: LaunchMode.externalApplication),
                  child: Text(
                      '${translate('oryx-tn-source')} · v$_version'),
                ),
                const SizedBox(height: 15),
              ]),
            ),
          ),
        ),
      ),
    );
  }
}

/// 현장망(와이파이·USB 랜)과 인터넷 상태.
class OryxTunnelNetworkCard extends StatefulWidget {
  const OryxTunnelNetworkCard({Key? key}) : super(key: key);

  @override
  State<OryxTunnelNetworkCard> createState() => _OryxTunnelNetworkCardState();
}

class _OryxTunnelNetworkCardState extends State<OryxTunnelNetworkCard> {
  Timer? _timer;
  Map<String, dynamic>? _status;

  @override
  void initState() {
    super.initState();
    _refresh();
    _timer = Timer.periodic(const Duration(seconds: 3), (_) => _refresh());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _refresh() async {
    final json = await _channel.invokeMethod<String>('oryx_tunnel_networks');
    if (json != null && mounted) setState(() => _status = jsonDecode(json));
  }

  Widget _row(IconData icon, String name, String value, bool ok) => Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
          Icon(icon, size: 22, color: ok ? Colors.green : Colors.orange),
          const SizedBox(width: 12),
          SizedBox(width: 72, child: Text(name)),
          Expanded(child: Text(value)),
        ]),
      );

  @override
  Widget build(BuildContext context) {
    final status = _status;
    if (status == null) return const SizedBox.shrink();
    final sites = (status['sites'] as List).cast<Map<String, dynamic>>();
    final internet = status['internet'] as String;
    final usb = (status['usb'] as Map?)?['state'] as String? ?? '';
    final usbDetail = (status['usb'] as Map?)?['detail'] as String? ?? '';
    return PaddingCard(
      title: translate('oryx-tn-network'),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        if (sites.isEmpty && usb.isEmpty)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: Text(translate('oryx-tn-no-site')),
          ),
        if (usb.isNotEmpty)
          _row(
            Icons.settings_ethernet,
            _networkName('ethernet'),
            translate('oryx-tn-usb-$usb') +
                (usb == 'failed' && usbDetail.isNotEmpty
                    ? '\n($usbDetail)'
                    : ''),
            usb == 'ready',
          ),
        if (usb == 'permission')
          ElevatedButton(
            onPressed: () => _channel.invokeMethod('oryx_tunnel_usb'),
            child: Text(translate('oryx-tn-usb-allow')),
          ),
        for (final site in sites)
          _row(
            site['kind'] == 'ethernet' ? Icons.settings_ethernet : Icons.wifi,
            _networkName(site['kind']),
            site['address'] == ''
                ? translate('oryx-tn-no-address')
                : site['address'],
            site['address'] != '',
          ),
        _row(
          Icons.public,
          translate('oryx-tn-internet'),
          internet.isEmpty
              ? translate('oryx-tn-no-internet')
              : _networkName(internet),
          internet.isNotEmpty,
        ),
        TextButton(
          onPressed: () => _channel.invokeMethod('oryx_tunnel_settings'),
          child: Text(translate('oryx-tn-open-settings')),
        ),
      ]),
    );
  }
}

/// 터널을 쓰기 전에 휴대폰에서 장비까지 닿는지 확인한다.
class OryxTunnelTestCard extends StatefulWidget {
  const OryxTunnelTestCard({Key? key}) : super(key: key);

  @override
  State<OryxTunnelTestCard> createState() => _OryxTunnelTestCardState();
}

class _OryxTunnelTestCardState extends State<OryxTunnelTestCard> {
  final _host = TextEditingController();
  final _port = TextEditingController();
  bool _busy = false;
  String _answer = '';

  @override
  void dispose() {
    _host.dispose();
    _port.dispose();
    super.dispose();
  }

  Future<void> _check() async {
    FocusScope.of(context).unfocus();
    setState(() {
      _busy = true;
      _answer = '';
    });
    final answer = await _channel.invokeMethod<String>('oryx_tunnel_test', {
      'host': _host.text.trim(),
      'port': int.tryParse(_port.text.trim()) ?? 0,
    });
    if (!mounted) return;
    setState(() {
      _busy = false;
      _answer = answer ?? 'timeout';
    });
  }

  String get _message {
    if (!_answer.startsWith('ok:')) return translate('oryx-tn-test-$_answer');
    final kind = _answer.substring(3);
    final ok = translate('oryx-tn-test-ok');
    return kind.isEmpty ? ok : '$ok (${_networkName(kind)})';
  }

  @override
  Widget build(BuildContext context) {
    final ok = _answer.startsWith('ok:');
    return PaddingCard(
      title: translate('oryx-tn-test'),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        Text(translate('oryx-tn-test-tip')),
        Row(children: [
          Expanded(
            flex: 3,
            child: TextField(
              controller: _host,
              keyboardType:
                  const TextInputType.numberWithOptions(decimal: true),
              decoration:
                  InputDecoration(labelText: translate('oryx-tn-address')),
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: TextField(
              controller: _port,
              keyboardType: TextInputType.number,
              inputFormatters: [FilteringTextInputFormatter.digitsOnly],
              decoration: InputDecoration(labelText: translate('oryx-tn-port')),
            ),
          ),
        ]),
        const SizedBox(height: 12),
        ElevatedButton(
          onPressed: _busy ? null : _check,
          child: Text(translate('oryx-tn-check')),
        ),
        if (_answer.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 12),
            child: Row(children: [
              Icon(ok ? Icons.check_circle : Icons.warning_amber,
                  color: ok ? Colors.green : Colors.orange),
              const SizedBox(width: 8),
              Expanded(child: Text(_message)),
            ]),
          ),
      ]),
    );
  }
}
