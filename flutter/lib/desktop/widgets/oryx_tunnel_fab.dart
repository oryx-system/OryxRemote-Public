import 'dart:async';
import 'dart:convert';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_hbb/utils/multi_window_manager.dart';

import 'oryx_capture_fab.dart';

const _kOptionPos = 'oryx-tunnel-fab-pos';
const double _kGap = 12;
const double _kPanelWidth = 330;

/// Oryx: 원격 화면 위에 떠 있는 반투명 터널 버튼. 누르면 보고 있는 PC의 장비 터널을 바로 열고
/// 접속 주소를 옆에 보여 준다. 터널은 메인 창이 들고 있으므로(`oryxTunnelCall`) 창 사이 호출로 부탁한다.
class OryxTunnelFab extends StatefulWidget {
  final String id;
  final FFI ffi;
  const OryxTunnelFab({Key? key, required this.id, required this.ffi})
      : super(key: key);

  @override
  State<OryxTunnelFab> createState() => _OryxTunnelFabState();
}

class _OryxTunnelFabState extends State<OryxTunnelFab> {
  double? _right;
  double? _bottom;
  bool _hover = false;
  bool _dragging = false;
  bool _panel = false;
  bool _calling = false;
  Map<String, dynamic> _status = {};
  Timer? _poll;

  bool get _open => _status['open'] == true;

  @override
  void initState() {
    super.initState();
    final parts = bind.mainGetLocalOption(key: _kOptionPos).split(',');
    if (parts.length == 2) {
      _right = double.tryParse(parts[0]);
      _bottom = double.tryParse(parts[1]);
    }
    _call('status');
  }

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  Future<void> _call(String cmd, {String? equipmentId, String? addr}) async {
    if (_calling) return;
    _calling = true;
    try {
      final res = await rustDeskWinManager.call(
          WindowType.Main,
          kWindowOryxTunnel,
          jsonEncode({
            'cmd': cmd,
            'peer': widget.id,
            'name': widget.ffi.ffiModel.pi.hostname,
            'equipmentId': equipmentId,
            'addr': addr,
            if (cmd == 'open') ...{
              'connToken':
                  bind.sessionGetConnToken(sessionId: widget.ffi.sessionId),
              'loginMethod': bind.sessionGetCommonSync(
                  sessionId: widget.ffi.sessionId,
                  key: 'login_method',
                  param: ''),
            },
          }));
      if (!mounted) return;
      setState(() => _status = jsonDecode(res.result));
    } catch (e) {
      debugPrint('oryx tunnel $cmd: $e');
      if (mounted && cmd != 'status') showToast(translate('Failed'));
    } finally {
      _calling = false;
    }
    if (!mounted) return;
    if (_open) {
      _poll ??= Timer.periodic(
          const Duration(milliseconds: 700), (_) => _call('status'));
    } else {
      _poll?.cancel();
      _poll = null;
    }
  }

  void _onTap() {
    setState(() => _panel = !_panel);
    if (_panel && !_open) _call('open');
  }

  Color get _color {
    if (!_open) return const Color(0xFF1F2937);
    return _status['state'] == 'error'
        ? const Color(0xFFB91C1C)
        : const Color(0xFF15803D);
  }

  @override
  Widget build(BuildContext context) {
    final size = oryxFabSize();
    return LayoutBuilder(builder: (context, constraints) {
      final maxRight =
          (constraints.maxWidth - size).clamp(0.0, double.infinity);
      final maxBottom =
          (constraints.maxHeight - size).clamp(0.0, double.infinity);
      // 옮긴 적이 없으면 캡처 버튼 바로 위(자리가 없으면 아래)에 둔다.
      final capture = oryxCaptureFabPos();
      final above = capture.dy + size + _kGap;
      final right = (_right ?? capture.dx).clamp(0.0, maxRight);
      final bottom =
          (_bottom ?? (above <= maxBottom ? above : capture.dy - size - _kGap))
              .clamp(0.0, maxBottom);
      final panelWidth = min(_kPanelWidth, constraints.maxWidth);
      final beside = right + size + _kGap;
      return Stack(children: [
        if (_panel && (_open || _status['choices'] != null))
          Positioned(
            // 왼쪽에 자리가 없으면 버튼 오른쪽에 편다.
            right: beside + panelWidth <= constraints.maxWidth
                ? beside
                : (right - _kGap - panelWidth).clamp(0.0, double.infinity),
            bottom: bottom + size / 2 < constraints.maxHeight / 2
                ? bottom
                : null,
            top: bottom + size / 2 < constraints.maxHeight / 2
                ? null
                : constraints.maxHeight - bottom - size,
            width: panelWidth,
            child: _buildPanel(
                context,
                bottom + size / 2 < constraints.maxHeight / 2
                    ? constraints.maxHeight - bottom
                    : bottom + size),
          ),
        Positioned(
          right: right,
          bottom: bottom,
          child: MouseRegion(
            cursor: _dragging
                ? SystemMouseCursors.grabbing
                : SystemMouseCursors.click,
            onEnter: (_) => setState(() => _hover = true),
            onExit: (_) => setState(() => _hover = false),
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: _onTap,
              onPanStart: (_) => setState(() => _dragging = true),
              onPanUpdate: (d) => setState(() {
                _right = (right - d.delta.dx).clamp(0.0, maxRight);
                _bottom = (bottom - d.delta.dy).clamp(0.0, maxBottom);
              }),
              onPanEnd: (_) {
                setState(() => _dragging = false);
                bind.mainSetLocalOption(
                    key: _kOptionPos,
                    value:
                        '${right.toStringAsFixed(0)},${bottom.toStringAsFixed(0)}');
              },
              child: Tooltip(
                message: translate('oryx-tunnel-button'),
                waitDuration: const Duration(milliseconds: 500),
                child: AnimatedOpacity(
                  duration: const Duration(milliseconds: 150),
                  opacity: _hover || _dragging || _open ? 0.95 : 0.45,
                  child: Container(
                    width: size,
                    height: size,
                    decoration: BoxDecoration(
                      color: _color,
                      shape: BoxShape.circle,
                      border: Border.all(color: Colors.white54, width: 1),
                    ),
                    child: Icon(Icons.lan_outlined,
                        color: Colors.white, size: size * 0.48),
                  ),
                ),
              ),
            ),
          ),
        ),
      ]);
    });
  }

  Widget _buildPanel(BuildContext context, double room) {
    final choices = _status['choices'] as List?;
    return Material(
      elevation: 6,
      borderRadius: BorderRadius.circular(8),
      color: Theme.of(context).colorScheme.surface,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(14, 6, 6, 8),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(children: [
              Expanded(
                child: Text(
                    choices != null
                        ? translate('oryx-tunnel-choose')
                        : '${_status['name']}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                        fontSize: 14, fontWeight: FontWeight.bold)),
              ),
              IconButton(
                icon: const Icon(Icons.close, size: 16),
                splashRadius: 16,
                onPressed: () => setState(() => _panel = false),
              ),
            ]),
            if (choices != null)
              for (final c in choices)
                TextButton(
                  onPressed: () => _call('open', equipmentId: c['id']),
                  child: Text('${c['name']}'),
                )
            else ...[
              Text(
                  _status['state'] == 'error'
                      ? '${_status['error']}'
                      : translate('oryx-tunnel-${_status['state']}'),
                  style: TextStyle(
                      fontSize: 12,
                      color: _status['state'] == 'error' ? Colors.red : null)),
              const SizedBox(height: 6),
              // 기기가 많으면 목록만 스크롤한다. 220은 목록을 뺀 나머지의 높이다.
              ConstrainedBox(
                constraints: BoxConstraints(maxHeight: max(80, room - 220)),
                child: SingleChildScrollView(
                  child: Column(children: [
                    for (final d in _status['devices']) _buildDevice(d),
                  ]),
                ),
              ),
              TextButton.icon(
                icon: const Icon(Icons.add, size: 16),
                label: Text(translate('oryx-add-device')),
                onPressed: () => _call('add'),
              ),
              Text(translate('oryx-tunnel-fab-tip'),
                  style: const TextStyle(fontSize: 12)),
              Row(mainAxisAlignment: MainAxisAlignment.end, children: [
                TextButton(
                    onPressed: () => _call('edit'),
                    child: Text(translate('oryx-tunnel-edit'))),
                TextButton(
                    onPressed: () {
                      setState(() => _panel = false);
                      _call('close');
                    },
                    child: Text(translate('oryx-disconnect-equipment'))),
              ]),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildDevice(Map<String, dynamic> d) {
    final ready = d['ready'] == true;
    return InkWell(
      onTap: () {
        if (!ready) return;
        Clipboard.setData(ClipboardData(text: d['entry']));
        showToast(translate('Copied'));
      },
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Row(children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('${d['name']}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 13)),
                Text('${d['ip']}:${d['port']}',
                    style: const TextStyle(fontSize: 11)),
                if (!ready)
                  Text(translate('oryx-tunnel-not-open'),
                      style: const TextStyle(fontSize: 11)),
              ],
            ),
          ),
          if (d['busy'] == true)
            const Padding(
              padding: EdgeInsets.only(right: 6),
              child: Icon(Icons.circle, size: 9, color: Colors.green),
            ),
          if (ready && d['vnc'] == true)
            IconButton(
              tooltip: translate('oryx-vnc-open'),
              icon: const Icon(Icons.monitor, size: 18),
              splashRadius: 16,
              onPressed: () =>
                  _call('vnc', addr: '${d['entry']}:${d['port']}'),
            ),
          if (ready) ...[
            Text('${d['entry']}',
                style: TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.bold,
                    color: MyTheme.accent)),
            const Padding(
              padding: EdgeInsets.symmetric(horizontal: 8),
              child: Icon(Icons.copy, size: 14),
            ),
          ],
        ]),
      ),
    );
  }
}
