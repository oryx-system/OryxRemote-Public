// Oryx Remote: 작업 이력과 보고서
//
// 기록은 Rust(src/oryx_history.rs)가 접속할 때마다 남긴다. 이 화면은 기간을 골라 보고,
// 작업 내용(메모)을 고치고, 보고서(HTML)나 엑셀(CSV)로 뽑는다.

import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:url_launcher/url_launcher.dart';
import 'package:window_manager/window_manager.dart';

String oryxDay(DateTime d) =>
    '${d.year.toString().padLeft(4, '0')}-${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')}';

/// 빠른 기간 버튼. 이번 주는 월요일부터, 이번 달은 1일부터 오늘까지.
(DateTime, DateTime) oryxPresetRange(String preset, DateTime now) {
  final today = DateTime(now.year, now.month, now.day);
  switch (preset) {
    case 'yesterday':
      final y = today.subtract(const Duration(days: 1));
      return (y, y);
    case 'week':
      return (today.subtract(Duration(days: today.weekday - 1)), today);
    case 'month':
      return (DateTime(today.year, today.month, 1), today);
    default:
      return (today, today);
  }
}

String oryxMinutes(int m) {
  if (m <= 0) return translate('oryx-history-lt1');
  if (m < 60) return translate('oryx-history-m').replaceFirst('{}', '$m');
  if (m % 60 == 0) {
    return translate('oryx-history-h').replaceFirst('{}', '${m ~/ 60}');
  }
  return translate('oryx-history-hm')
      .replaceFirst('{}', '${m ~/ 60}')
      .replaceFirst('{}', '${m % 60}');
}

String _hhmm(int ms) {
  final t = DateTime.fromMillisecondsSinceEpoch(ms);
  return '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';
}

String _siteOf(Map e) {
  final s = (e['site'] ?? '').toString().trim();
  return s.isEmpty ? (e['peer'] ?? '').toString() : s;
}

String _pcOf(Map e) {
  final device = (e['device'] ?? '').toString();
  final site = _siteOf(e);
  return device.isEmpty || device == site ? site : '$site · $device';
}

/// 작업 내용 입력 창. 저장하면 true.
Future<bool> oryxEditHistoryMemo(Map e) async {
  final controller = TextEditingController(text: (e['memo'] ?? '').toString());
  final recent = ((e['recent'] ?? []) as List).map((x) => x.toString()).toList();
  final device = (e['device'] ?? '').toString();
  final end = (e['end'] ?? 0) as int;
  final start = (e['start'] ?? 0) as int;
  final uses = (e['uses'] ?? '').toString();
  final saved = await gFFI.dialogManager.show<bool>((setState, close, context) {
    submit() {
      bind.mainOryxHistorySetMemo(id: e['id'], memo: controller.text);
      close(true);
    }

    Widget fact(String k, String v) => Padding(
          padding: const EdgeInsets.only(bottom: 4),
          child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
            SizedBox(
                width: 84,
                child: Text(k,
                    softWrap: false,
                    style: const TextStyle(color: Colors.grey))),
            Expanded(child: Text(v)),
          ]),
        );

    return CustomAlertDialog(
      title: Row(children: [
        Image.asset('assets/icon.png', width: 30, height: 30),
        const SizedBox(width: 10),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(translate('oryx-history-memo-title'),
                  style: const TextStyle(
                      fontSize: 15, fontWeight: FontWeight.bold)),
              Text(device.isEmpty ? _siteOf(e) : '${_siteOf(e)} · $device',
                  style: const TextStyle(fontSize: 12, color: Colors.grey)),
            ],
          ),
        ),
      ]),
      content: SizedBox(
        width: 440,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            fact(
                translate('oryx-history-col-time'),
                end > 0
                    ? '${_hhmm(start)} ~ ${_hhmm(end)} (${oryxMinutes(e['minutes'] ?? ((end - start) / 60000).round())})'
                    : '${_hhmm(start)} ~'),
            if (uses.isNotEmpty) fact(translate('oryx-history-col-uses'), uses),
            const SizedBox(height: 8),
            Text(translate('oryx-history-memo-label'),
                style: const TextStyle(fontWeight: FontWeight.bold)),
            const SizedBox(height: 6),
            TextField(
              controller: controller,
              autofocus: true,
              minLines: 3,
              maxLines: 6,
              decoration: const InputDecoration(border: OutlineInputBorder()),
            ),
            if (recent.isNotEmpty) ...[
              const SizedBox(height: 8),
              Wrap(
                spacing: 6,
                runSpacing: 4,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Text(translate('oryx-history-memo-recent'),
                      style: const TextStyle(fontSize: 12, color: Colors.grey)),
                  for (final r in recent)
                    ActionChip(
                      label: Text(r, style: const TextStyle(fontSize: 12)),
                      visualDensity: VisualDensity.compact,
                      onPressed: () => controller.text = r,
                    ),
                ],
              ),
            ],
          ],
        ),
      ),
      actions: [
        dialogButton('oryx-history-later',
            onPressed: () => close(false), isOutline: true),
        dialogButton('Save', onPressed: submit),
      ],
      onCancel: () => close(false),
    );
  });
  return saved == true;
}

bool _oryxPromptBusy = false;

/// 메인 창이 1초마다 부른다. 원격 창을 닫은 접속이 있으면 작업 내용을 묻는다.
Future<void> oryxHandleHistoryPrompt() async {
  if (_oryxPromptBusy) return;
  final s = bind.mainOryxHistoryTakePrompt();
  if (s.isEmpty) return;
  if (bind.mainGetLocalOption(key: kOryxOptionAskMemo) == 'N') return;
  _oryxPromptBusy = true;
  try {
    final wasVisible = await windowManager.isVisible();
    await windowManager.show();
    await windowManager.focus();
    await oryxEditHistoryMemo(jsonDecode(s));
    if (!wasVisible) await windowManager.hide();
  } catch (e) {
    debugPrint('oryx history prompt: $e');
  } finally {
    _oryxPromptBusy = false;
  }
}

class OryxHistoryPage extends StatefulWidget {
  const OryxHistoryPage({Key? key}) : super(key: key);

  @override
  State<OryxHistoryPage> createState() => _OryxHistoryPageState();
}

class _OryxHistoryPageState extends State<OryxHistoryPage> {
  String _preset = 'week';
  late DateTime _from;
  late DateTime _to;
  String _peer = '';
  List<Map> _all = [];

  @override
  void initState() {
    super.initState();
    _setPreset('week');
  }

  void _setPreset(String p) {
    final r = oryxPresetRange(p, DateTime.now());
    _preset = p;
    _from = r.$1;
    _to = r.$2;
    _load();
  }

  void _load() {
    try {
      final s = bind.mainOryxHistoryList(from: oryxDay(_from), to: oryxDay(_to));
      _all = (jsonDecode(s) as List).map((e) => e as Map).toList();
    } catch (e) {
      debugPrint('oryx history load: $e');
      _all = [];
    }
    // 원격 PC마다 따로 본다. 고른 PC가 이 기간에 없으면 가장 최근에 접속한 PC로.
    if (!_all.any((e) => e['peer'] == _peer)) {
      _peer = _all.isEmpty ? '' : (_all.last['peer'] ?? '').toString();
    }
    if (mounted) setState(() {});
  }

  List<Map> get _shown => _all.where((e) => e['peer'] == _peer).toList();

  Future<void> _pickRange() async {
    final r = await showDateRangePicker(
      context: context,
      firstDate: DateTime(2025),
      lastDate: DateTime.now(),
      initialDateRange: DateTimeRange(start: _from, end: _to),
    );
    if (r == null) return;
    _preset = '';
    _from = r.start;
    _to = r.end;
    _load();
  }

  Future<void> _export(bool csv) async {
    final path = bind.mainOryxHistoryReport(
        from: oryxDay(_from), to: oryxDay(_to), peer: _peer, csv: csv);
    if (path.isEmpty) {
      showToast(translate('oryx-history-save-failed'));
      return;
    }
    await launchUrl(Uri.file(path));
  }

  Future<void> _edit(Map e) async {
    if (await oryxEditHistoryMemo(e)) _load();
  }

  @override
  Widget build(BuildContext context) {
    final list = _shown;
    // 같은 PC는 가장 최근 기록의 이름으로 보인다.
    final pcs = <String, String>{};
    for (final e in _all) {
      pcs[(e['peer'] ?? '').toString()] = _pcOf(e);
    }
    final totalMin = list.fold<int>(0, (a, e) => a + ((e['minutes'] ?? 0) as int));
    final noMemo = list.where((e) => (e['memo'] ?? '').toString().trim().isEmpty).length;
    final range = _from == _to ? oryxDay(_from) : '${oryxDay(_from)} ~ ${oryxDay(_to)}';

    Widget preset(String key) => Padding(
          padding: const EdgeInsets.only(right: 6),
          child: _preset == key
              ? ElevatedButton(
                  onPressed: () => _setPreset(key),
                  child: Text(translate('oryx-history-$key')))
              : OutlinedButton(
                  onPressed: () => _setPreset(key),
                  child: Text(translate('oryx-history-$key'))),
        );

    // 날짜별로 묶는다(최근 날짜가 위, 하루 안에서는 늦은 접속이 위).
    final days = <String, List<Map>>{};
    for (final e in list.reversed) {
      days
          .putIfAbsent(
              oryxDay(DateTime.fromMillisecondsSinceEpoch(e['start'] as int)),
              () => [])
          .add(e);
    }

    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: 0,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              preset('today'),
              preset('yesterday'),
              preset('week'),
              preset('month'),
              OutlinedButton.icon(
                onPressed: _pickRange,
                icon: const Icon(Icons.date_range, size: 18),
                label: Text(range),
              ),
              const SizedBox(width: 6),
              if (pcs.isNotEmpty)
                DropdownButton<String>(
                  value: _peer,
                  underline: const SizedBox.shrink(),
                  items: [
                    for (final p in pcs.entries)
                      DropdownMenuItem(
                          value: p.key, child: Text('${p.value}  (${p.key})')),
                  ],
                  onChanged: (v) => setState(() => _peer = v ?? _peer),
                ),
              const SizedBox(width: 16),
              OutlinedButton(
                  onPressed: _peer.isEmpty ? null : () => _export(true),
                  child: Text(translate('oryx-history-excel'))),
              const SizedBox(width: 6),
              ElevatedButton(
                  onPressed: _peer.isEmpty ? null : () => _export(false),
                  child: Text(translate('oryx-history-report'))),
            ],
          ),
          const SizedBox(height: 10),
          Container(
            width: double.infinity,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
            decoration: BoxDecoration(
              color: Theme.of(context).hoverColor,
              borderRadius: BorderRadius.circular(6),
            ),
            child: Text.rich(TextSpan(children: [
              TextSpan(
                  text: translate('oryx-history-summary')
                      .replaceFirst('{}', '${list.length}')
                      .replaceFirst('{}', oryxMinutes(totalMin))),
              if (noMemo > 0)
                TextSpan(
                    text: '  ·  ${translate('oryx-history-nomemo-count').replaceFirst('{}', '$noMemo')}',
                    style: const TextStyle(color: Color(0xFFB3261E))),
            ])),
          ),
          const SizedBox(height: 8),
          Expanded(
            child: list.isEmpty
                ? Center(child: Text(translate('oryx-history-empty')))
                : ListView(
                    children: [
                      _header(context),
                      for (final d in days.entries) ...[
                        _dayRow(context, d.key, d.value),
                        for (final e in d.value) _row(context, e),
                      ],
                    ],
                  ),
          ),
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Text(translate('oryx-history-hint'),
                style: const TextStyle(fontSize: 12, color: Colors.grey)),
          ),
        ],
      ),
    );
  }

  static const _wTime = 96.0;
  static const _wMin = 70.0;
  static const _wUses = 190.0;

  Widget _header(BuildContext context) {
    const st = TextStyle(fontWeight: FontWeight.bold, color: Colors.grey);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
      decoration: BoxDecoration(
          border: Border(
              bottom: BorderSide(color: Theme.of(context).dividerColor, width: 2))),
      child: Row(children: [
        SizedBox(width: _wTime, child: Text(translate('oryx-history-col-time'), style: st)),
        SizedBox(width: _wMin, child: Text(translate('oryx-history-col-min'), style: st)),
        SizedBox(width: _wUses, child: Text(translate('oryx-history-col-uses'), style: st)),
        Expanded(child: Text(translate('oryx-history-col-work'), style: st)),
      ]),
    );
  }

  Widget _dayRow(BuildContext context, String day, List<Map> items) {
    final d = DateTime.parse(day);
    final wd = translate('oryx-history-weekdays').split(',');
    final total = items.fold<int>(0, (a, e) => a + ((e['minutes'] ?? 0) as int));
    return Container(
      color: Theme.of(context).hoverColor,
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
      child: Row(children: [
        Expanded(
          child: Text(
              '$day (${wd.length == 7 ? wd[d.weekday - 1] : ''})',
              style: const TextStyle(fontWeight: FontWeight.bold, fontSize: 12)),
        ),
        Text(
            translate('oryx-history-day-sum')
                .replaceFirst('{}', '${items.length}')
                .replaceFirst('{}', oryxMinutes(total)),
            style: const TextStyle(fontSize: 12, color: Colors.grey)),
      ]),
    );
  }

  Widget _row(BuildContext context, Map e) {
    final start = e['start'] as int;
    final end = (e['end'] ?? 0) as int;
    final memo = (e['memo'] ?? '').toString().trim();
    return InkWell(
      onTap: () => _edit(e),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
        decoration: BoxDecoration(
            border: Border(
                bottom: BorderSide(color: Theme.of(context).dividerColor))),
        child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
          SizedBox(
              width: _wTime,
              child: Text(end > 0
                  ? '${_hhmm(start)}~${_hhmm(end)}'
                  : '${_hhmm(start)}~')),
          SizedBox(
              width: _wMin,
              child: Text(end > 0
                  ? oryxMinutes((e['minutes'] ?? 0) as int)
                  : translate('oryx-history-ongoing'))),
          SizedBox(
              width: _wUses,
              child: Padding(
                padding: const EdgeInsets.only(right: 12),
                child: Text((e['uses'] ?? '').toString(),
                    style: const TextStyle(fontSize: 12)),
              )),
          Expanded(
            child: memo.isEmpty
                ? Text(
                    '${translate('oryx-history-nomemo')} · ${translate('oryx-history-write')}',
                    style: const TextStyle(fontSize: 12, color: Color(0xFFB3261E)))
                : Text(memo),
          ),
        ]),
      ),
    );
  }
}
